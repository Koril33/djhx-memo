use super::*;
use crate::tests::{engine, install_account, status_server};
use std::thread;

fn refresh_request(profile: &Profile) -> Value {
    json!({"action":"sync","profile_id":profile.id,"wait":true,"join_running":true})
}

fn expired_account(app: &Engine) -> (Profile, thread::JoinHandle<()>) {
    let (server, handle) = status_server(
        json!({"error":{"code":"AUTH_REQUIRED","retryable":false}}),
        "401 Unauthorized",
        "",
        1,
    );
    (install_account(app, server), handle)
}

// Delay delivery of the actual lease notification, not the network result.
// This gives a second round or a session change a deterministic opportunity to
// finish after the first lease was released but before the refresh resumes.
fn delayed_refresh(
    app: &Arc<Engine>,
    profile: &Profile,
    before_delivery: impl FnOnce(Result<()>),
) -> Result<Value> {
    let gate = app.retry_after.lock().unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let background = {
        let app = app.clone();
        let profile = profile.clone();
        thread::spawn(move || app.synchronize(&profile))
    };
    while !app.running.lock().unwrap().contains_key(&profile.id) {
        assert!(Instant::now() < deadline && !background.is_finished());
        thread::sleep(Duration::from_millis(5));
    }
    let refresh = {
        let app = app.clone();
        let request = refresh_request(profile);
        thread::spawn(move || app.dispatch(&request))
    };
    let (forward, receive) = std::sync::mpsc::channel();
    let follower = loop {
        if let Some(sender) = app
            .running
            .lock()
            .unwrap()
            .get_mut(&profile.id)
            .unwrap()
            .followers
            .first_mut()
        {
            break std::mem::replace(sender, forward);
        }
        assert!(Instant::now() < deadline && !refresh.is_finished());
        thread::sleep(Duration::from_millis(5));
    };
    drop(gate);
    let result = background.join().unwrap();
    let snapshot = receive.recv_timeout(Duration::from_secs(5)).unwrap();
    before_delivery(result);
    assert!(follower.send(snapshot).is_ok());
    refresh.join().unwrap()
}

#[test]
fn list_refresh_reports_current_401_and_revokes_picture_grants() {
    for join in [false, true] {
        let app = Arc::new(engine());
        let (profile, handle) = expired_account(&app);
        let before = app.attachment_state(&profile).unwrap();
        let info = if join {
            delayed_refresh(&app, &profile, |result| {
                assert_eq!(result.unwrap_err().code, "AUTH_REQUIRED");
            })
        } else {
            app.dispatch(&refresh_request(&profile))
        }
        .unwrap();
        handle.join().unwrap();
        assert_eq!(info["state"], "auth_required");
        assert_eq!(info["error"]["code"], "AUTH_REQUIRED");
        assert_eq!(app.profile(&json!({})).unwrap().id, profile.id);
        assert_eq!(app.token(&profile).unwrap_err().code, "AUTH_REQUIRED");
        assert!(app.auto_blocked.lock().unwrap().contains(&profile.id));
        let after = app.attachment_state(&profile).unwrap();
        assert_ne!(before["selection_revision"], after["selection_revision"]);
    }
}

#[test]
fn list_refresh_discards_expired_session_after_switch_back_or_relogin() {
    for relogin in [false, true] {
        let app = Arc::new(engine());
        let (profile, handle) = expired_account(&app);
        let result = delayed_refresh(&app, &profile, |result| {
            assert_eq!(result.unwrap_err().code, "AUTH_REQUIRED");
            if relogin {
                let response = json!({"protocol_version":2, "epoch":id(), "token":id(),
                    "user_id":profile.user_id, "device_id":profile.device_id});
                app.commit_auth(
                    &response,
                    profile.server_url.clone().unwrap(),
                    profile.username.clone().unwrap(),
                    profile.device_id.clone().unwrap(),
                    Some(&profile),
                )
                .unwrap();
            } else {
                for target in ["local", profile.id.as_str()] {
                    app.dispatch(&json!({"action":"switch","profile_id":target}))
                        .unwrap();
                }
            }
        });
        handle.join().unwrap();
        assert_eq!(app.profile(&json!({})).unwrap().id, profile.id);
        assert_eq!(result.unwrap_err().code, "PROFILE_CHANGED");
        if relogin {
            assert!(app.token(&profile).is_ok());
            assert!(!app.auto_blocked.lock().unwrap().contains(&profile.id));
        }
    }
}

#[test]
fn list_refresh_keeps_success_or_item_error_when_later_round_is_rate_limited() {
    for blocked in [false, true] {
        let app = Arc::new(engine());
        // Serve status and two empty pulls for the first round.
        let (server, handle) = status_server(
            json!({"protocol_version":2,"epoch":id(),"head_seq":"0",
                "changes":[],"next_cursor":"0","until":"0","has_more":false}),
            "200 OK",
            "",
            3,
        );
        let profile = install_account(&app, server);
        if blocked {
            app.dispatch(&json!({"action":"create","profile_id":profile.id,
                "request_id":id(),"content":"fixture"}))
                .unwrap();
            let mut db = app.open_db(&profile).unwrap();
            let (op, generation) = db::freeze(&mut db).unwrap().unwrap();
            let refusal = json!({"op_id":op.op_id,"status":"error",
                "error":{"code":"INVALID_REQUEST","retryable":false}});
            assert_eq!(
                db::acknowledge(&mut db, &op, generation, &refusal, &profile)
                    .unwrap_err()
                    .code,
                "INVALID_REQUEST"
            );
        }
        let mut first = Value::Null;
        let result = delayed_refresh(&app, &profile, |result| {
            result.unwrap();
            first = json!(app.sync_info(&profile).unwrap());
            if blocked {
                assert_eq!(first["error"]["code"], "INVALID_REQUEST");
                assert_eq!(first["pending"], 1);
            } else {
                assert_eq!(first["state"], "synced");
                assert!(first["last_success"].is_string());
            }
            app.retry_after
                .lock()
                .unwrap()
                .insert(profile.id.clone(), Instant::now() + Duration::from_secs(60));
            assert_eq!(app.synchronize(&profile).unwrap_err().code, "RATE_LIMITED");
        });
        handle.join().unwrap();
        assert_eq!(result.unwrap(), first);
        assert_eq!(app.sync_info(&profile).unwrap().state, "offline");
    }
}

#[test]
fn list_refresh_after_relogin_waits_for_old_lease_then_uses_new_session() {
    use std::net::TcpListener;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let app = Arc::new(engine());
    let profile = install_account(&app, format!("http://{}", listener.local_addr().unwrap()));
    let background = {
        let app = app.clone();
        let profile = profile.clone();
        thread::spawn(move || app.synchronize(&profile))
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    listener.set_nonblocking(true).unwrap();
    let mut stream = loop {
        match listener.accept() {
            Ok((stream, _)) => break stream,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                assert!(Instant::now() < deadline && !background.is_finished());
                thread::sleep(Duration::from_millis(5));
            }
            Err(error) => panic!("{error}"),
        }
    };
    drop(listener);
    stream.set_nonblocking(false).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut bytes = Vec::new();
    let mut byte = [0];
    while !bytes.ends_with(b"\r\n\r\n") {
        stream.read_exact(&mut byte).unwrap();
        bytes.push(byte[0]);
    }
    let response = json!({"protocol_version":2, "epoch":id(), "token":id(),
        "user_id":profile.user_id, "device_id":profile.device_id});
    app.commit_auth(
        &response,
        profile.server_url.clone().unwrap(),
        profile.username.clone().unwrap(),
        profile.device_id.clone().unwrap(),
        Some(&profile),
    )
    .unwrap();
    // A limit established for the new login must take precedence over an old 401.
    app.retry_after
        .lock()
        .unwrap()
        .insert(profile.id.clone(), Instant::now() + Duration::from_secs(60));
    let leases = Arc::strong_count(&app.activity);
    let pull = {
        let app = app.clone();
        let request = refresh_request(&profile);
        thread::spawn(move || app.dispatch(&request))
    };
    // No automatic workers in this fixture. Both the bridge and the coordinator
    // hold activity leases when the refresh waits behind the first round.
    while Arc::strong_count(&app.activity) < leases + 2 {
        assert!(Instant::now() < deadline && !pull.is_finished());
        thread::sleep(Duration::from_millis(5));
    }
    let body = r#"{"error":{"code":"AUTH_REQUIRED","retryable":false}}"#;
    write!(stream,"HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
    drop(stream);
    assert_eq!(
        background.join().unwrap().unwrap_err().code,
        "SESSION_CHANGED"
    );
    let info = pull.join().unwrap().unwrap();
    assert!(app.token(&profile).is_ok());
    assert_eq!(info["error"]["code"], "RATE_LIMITED");
    assert_eq!(
        app.sync_info(&profile).unwrap().error.unwrap().code,
        "RATE_LIMITED"
    );
    assert!(app.running.lock().unwrap().is_empty());
}
