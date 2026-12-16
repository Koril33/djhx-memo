use super::*;
use sha2::Digest;
use std::io::Read;

#[derive(Default)]
pub(super) struct MemoryCredentials(Mutex<HashMap<String, String>>);
impl CredentialStore for MemoryCredentials {
    fn load(&self, id: String) -> Option<String> {
        self.0.lock().unwrap().get(&id).cloned()
    }
    fn save(&self, id: String, token: String) -> bool {
        self.0.lock().unwrap().insert(id, token);
        true
    }
    fn remove(&self, id: String) {
        self.0.lock().unwrap().remove(&id);
    }
}

pub(super) fn engine() -> Engine {
    Engine::open(
        std::env::temp_dir().join(format!("djhx-core-test-{}", id())),
        Arc::new(MemoryCredentials::default()),
        true,
    )
    .unwrap()
}
fn invoke(engine: &Engine, request: Value) -> Value {
    engine.dispatch(&request).unwrap()
}
fn account() -> Profile {
    Profile {
        id: id(),
        kind: "account".into(),
        label: "测试账号".into(),
        server_url: Some("http://127.0.0.1:1".into()),
        user_id: Some(id()),
        username: Some("tester".into()),
        device_id: Some(id()),
        read_only: false,
    }
}
fn wire(note_id: &str, content: &str, rev: i64, seq: i64) -> WireNote {
    WireNote {
        purged: false,
        id: note_id.into(),
        content: content.into(),
        deleted: false,
        rev: rev.to_string(),
        seq: seq.to_string(),
        created_at: now(),
        updated_at: now(),
        conflict: None,
    }
}
fn confirmation(op: &Operation, mut value: Value) -> Value {
    value["op_id"] = json!(op.op_id);
    value["note_id"] = json!(op.note_id);
    value
}
fn seed(db: &mut Connection, note_id: &str) -> LocalNote {
    db::apply_page(db, &[wire(note_id, "初始", 1, 1)], "1", "1", false).unwrap();
    db::note(db, note_id).unwrap()
}
fn edit(db: &Connection, note_id: &str, content: &str) {
    let mut n = db::note(db, note_id).unwrap();
    n.generation += 1;
    n.content = content.into();
    db::put(db, &n).unwrap();
}

#[test]
fn update_checkpoint_preserves_all_spaces_and_frozen_outbox_and_recovers_from_busy_reader() {
    let app = engine();
    let account = account();
    let mut recovery = account.clone();
    recovery.id = id();
    recovery.kind = "recovery".into();
    recovery.read_only = true;
    let profiles = [app.local_profile(), account, recovery];
    {
        let mut registry = app.registry.lock().unwrap();
        for profile in &profiles[1..] {
            app.dataset.add_fixture(&mut registry, profile.clone());
        }
        app.persist_device(&registry).unwrap();
        assert_eq!(registry.selected, app.dataset.local_id);
    }
    let core = MemoApp {
        inner: Arc::new(app),
    };
    // Keep every writer open: closing a connection must not perform the checkpoint for us.
    let mut spaces = Vec::new();
    for profile in &profiles {
        let mut db = db::open(&core.inner.path(profile)).unwrap();
        db.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
        let note_id = id();
        let initial = LocalNote {
            id: note_id.clone(),
            content: "更新前的合成笔记😀".into(),
            deleted: false,
            purge_state: "none".into(),
            generation: 1,
            acknowledged: 0,
            base_rev: 0,
            created_at: now(),
            updated_at: now(),
            conflict: None,
        };
        db::put(&db, &initial).unwrap();
        if profile.kind != "local" {
            let (frozen, generation) = db::freeze(&mut db).unwrap().unwrap();
            assert_eq!(generation, 1);
            assert_eq!(frozen.content, initial.content);
            edit(&db, &note_id, "冻结后继续输入的中文😀");
        }
        if profile.read_only {
            db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)").unwrap();
        }
        spaces.push((profile, db, note_id));
    }
    // Pin an older account snapshot, then add a newer WAL frame. TRUNCATE must fail safely.
    let reader = Connection::open(core.inner.path(&profiles[1])).unwrap();
    reader.execute_batch("BEGIN").unwrap();
    let _: i64 = reader
        .query_row("SELECT count(*) FROM notes", [], |r| r.get(0))
        .unwrap();
    edit(&spaces[1].1, &spaces[1].2, "安装屏障前最后保存的中文😀");
    type FrozenRow = (String, String, i64, Option<String>);
    let snapshot = |profile: &Profile, db: &Connection, note_id: &str| {
        let note = db::note(db, note_id).unwrap();
        let frozen: Option<FrozenRow> = db
            .query_row(
                "SELECT op_id,snapshot,frozen_generation,blocked FROM outbox WHERE note_id=?",
                [note_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()
            .unwrap();
        (
            note.view(profile.kind == "account", false),
            note.acknowledged,
            note.base_rev,
            frozen,
        )
    };
    let expected: Vec<_> = spaces
        .iter()
        .map(|(profile, db, note_id)| snapshot(profile, db, note_id))
        .collect();
    assert!(expected[0].3.is_none());
    assert!(expected[1].3.is_some());
    assert!(expected[2].3.is_some());
    assert!(core.pause_for_update().is_err());
    assert!(core.inner.dispatch(&json!({"action":"state"})).is_ok());
    reader.execute_batch("ROLLBACK").unwrap();
    drop(reader);
    core.pause_for_update().unwrap();
    assert_eq!(
        core.inner
            .dispatch(&json!({"action":"create","request_id":id(),"content":"不应写入"}))
            .unwrap_err()
            .code,
        "UPDATE_BUSY"
    );
    for (index, (profile, db, note_id)) in spaces.iter().enumerate() {
        let wal = PathBuf::from(format!("{}-wal", core.inner.path(profile).display()));
        assert_eq!(std::fs::metadata(wal).unwrap().len(), 0);
        assert_eq!(snapshot(profile, db, note_id), expected[index]);
    }
    core.resume_after_update();
    assert!(core.inner.dispatch(&json!({"action":"state"})).is_ok());
    let root = core.inner.root.parent().unwrap().to_path_buf();
    let note_ids: Vec<_> = spaces.iter().map(|(_, _, id)| id.clone()).collect();
    drop(spaces);
    drop(core);
    let reopened =
        Engine::open(root.clone(), Arc::new(MemoryCredentials::default()), true).unwrap();
    assert_eq!(reopened.registry.lock().unwrap().profiles.len(), 3);
    for (index, profile) in profiles.iter().enumerate() {
        let db = db::open(&reopened.path(profile)).unwrap();
        assert_eq!(snapshot(profile, &db, &note_ids[index]), expected[index]);
        let count: i64 = db
            .query_row("SELECT count(*) FROM notes", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 1);
    }
    drop(reopened);
    assert!(root.starts_with(std::env::temp_dir().canonicalize().unwrap()));
    assert!(
        root.file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("djhx-core-test-")
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn instance_lock_and_credential_session_replacement_are_safe() {
    let app = engine();
    assert!(
        Engine::open(
            app.root.parent().unwrap().to_path_buf(),
            Arc::new(MemoryCredentials::default()),
            true
        )
        .is_err()
    );
    let profile = account();
    app.dataset
        .add_fixture(&mut app.registry.lock().unwrap(), profile.clone());
    app.tokens
        .lock()
        .unwrap()
        .insert(profile.id.clone(), "old-session".into());
    app.tokens
        .lock()
        .unwrap()
        .insert(profile.id.clone(), "new-session".into());
    assert!(
        !app.forget_token_if_current(&profile, Some("old-session"))
            .unwrap()
    );
    assert_eq!(app.token(&profile).unwrap(), "new-session");
    assert!(
        app.forget_token_if_current(&profile, Some("new-session"))
            .unwrap()
    );
    assert_eq!(app.token(&profile).unwrap_err().code, "AUTH_REQUIRED");
    assert!(
        app.registry
            .lock()
            .unwrap()
            .logged_out
            .contains(&profile.id)
    );
}

pub(super) fn status_server(
    body: Value,
    status: &str,
    headers: &str,
    requests: usize,
) -> (String, std::thread::JoinHandle<()>) {
    use std::net::TcpListener;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.to_string().len()
    );
    let handle = std::thread::spawn(move || {
        for stream in listener.incoming().take(requests) {
            let mut stream = stream.unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut received = Vec::new();
            let mut byte = [0];
            while !received.ends_with(b"\r\n\r\n") {
                stream.read_exact(&mut byte).unwrap();
                received.push(byte[0]);
            }
            stream.write_all(response.as_bytes()).unwrap();
        }
    });
    (address, handle)
}

pub(super) fn install_account(app: &Engine, server: String) -> Profile {
    let mut profile = account();
    profile.server_url = Some(server);
    app.dataset
        .add_fixture(&mut app.registry.lock().unwrap(), profile.clone());
    app.registry.lock().unwrap().selected = profile.id.clone();
    app.tokens
        .lock()
        .unwrap()
        .insert(profile.id.clone(), "test-session".into());
    profile
}

#[test]
fn only_current_account_revocation_invalidates_picture_selection() {
    let app = engine();
    let profile = install_account(&app, "https://example.org".to_owned());
    let before = app.attachment_state(&profile).unwrap();
    assert!(
        !app.forget_token_if_current(&profile, Some("old-session"))
            .unwrap()
    );
    assert_eq!(before, app.attachment_state(&profile).unwrap());
    assert!(
        app.forget_token_if_current(&profile, Some("test-session"))
            .unwrap()
    );
    let after = app.attachment_state(&profile).unwrap();
    assert_ne!(after["selection_revision"], before["selection_revision"]);
    assert_ne!(after["revision"], before["revision"]);
    assert_eq!(app.profile(&json!({})).unwrap().id, profile.id);
}

#[test]
fn unreadable_session_registry_is_not_an_expired_login() {
    let dir = tempfile::tempdir().unwrap();
    let app = Engine::open(
        dir.path().join("qa"),
        Arc::new(MemoryCredentials::default()),
        true,
    )
    .unwrap();
    let profile = install_account(&app, "http://127.0.0.1:1".into());
    let request = json!({"action":"state"});
    let before = app.dispatch(&request).unwrap();
    let path = app.root.join("profiles.json");
    let saved = app.root.join("profiles.saved");
    std::fs::rename(&path, &saved).unwrap();
    let error = app.dispatch(&request).unwrap_err();
    assert_eq!(error.code, "LOCAL_STORAGE_FAILED");
    assert_eq!(error.storage_cause, Some(StorageCause::Io));
    std::fs::rename(&saved, &path).unwrap();
    let restored = app.dispatch(&request).unwrap();
    assert_eq!(restored["sync"], before["sync"]);
    assert_ne!(restored["sync"]["state"], "auth_required");
    app.tokens.lock().unwrap().remove(&profile.id);
    assert_eq!(
        app.dispatch(&request).unwrap()["sync"]["state"],
        "auth_required"
    );
}

#[test]
fn damaged_registry_stops_sync_before_network_and_releases_lease() {
    let app = engine();
    let epoch = id();
    let (server, handle) = status_server(
        json!({"protocol_version":2,"epoch":epoch,"head_seq":"0"}),
        "200 OK",
        "",
        0,
    );
    let profile = install_account(&app, server);
    let db = db::open(&app.path(&profile)).unwrap();
    db::set_state(&db, "epoch", &id()).unwrap();
    std::fs::remove_file(app.root.join("profiles.json")).unwrap();
    std::fs::create_dir(app.root.join("profiles.json")).unwrap();
    for _ in 0..2 {
        assert_eq!(
            app.synchronize(&profile).unwrap_err().code,
            "LOCAL_STORAGE_FAILED"
        );
        assert!(app.running.lock().unwrap().is_empty());
        assert_eq!(app.fixed_profile(&profile.id).unwrap().kind, "account");
    }
    handle.join().unwrap();
}

#[test]
fn list_refresh_joins_the_round_before_syncing_is_visible_and_rechecks_selection() {
    use std::net::TcpListener;
    for switch in [false, true] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let app = Arc::new(engine());
        let profile = install_account(&app, format!("http://{}", listener.local_addr().unwrap()));
        let deadline = Instant::now() + Duration::from_secs(10);
        let background = {
            let app = app.clone();
            let profile = profile.clone();
            std::thread::spawn(move || app.synchronize(&profile))
        };
        listener.set_nonblocking(true).unwrap();
        let mut stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    assert!(Instant::now() < deadline && !background.is_finished());
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(error) => panic!("{error}"),
            }
        };
        drop(listener);
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut request = Vec::new();
        let mut byte = [0];
        while !request.ends_with(b"\r\n\r\n") {
            stream.read_exact(&mut byte).unwrap();
            request.push(byte[0]);
        }
        assert_ne!(app.sync_info(&profile).unwrap().state, "syncing");
        let pull = {
            let app = app.clone();
            let request =
                json!({"action":"sync","profile_id":profile.id,"wait":true,"join_running":true});
            std::thread::spawn(move || app.dispatch(&request))
        };
        while app
            .running
            .lock()
            .unwrap()
            .get(&profile.id)
            .is_none_or(|round| round.followers.is_empty())
        {
            assert!(Instant::now() < deadline && !pull.is_finished());
            std::thread::sleep(Duration::from_millis(10));
        }
        if switch {
            invoke(&app, json!({"action":"switch","profile_id":"local"}));
        }
        let body = r#"{"protocol_version":99}"#;
        write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
        drop(stream);
        assert_eq!(
            background.join().unwrap().unwrap_err().code,
            "PROTOCOL_UNSUPPORTED"
        );
        let result = pull.join().unwrap();
        if switch {
            assert_eq!(result.unwrap_err().code, "PROFILE_CHANGED");
        } else {
            let info = result.unwrap();
            assert_eq!(info["state"], "error");
            assert_eq!(info["error"]["code"], "PROTOCOL_UNSUPPORTED");
        }
        assert!(app.running.lock().unwrap().is_empty());
    }
}

#[test]
fn list_refresh_requires_an_explicit_account_and_runs_when_idle() {
    let app = engine();
    let request = json!({"action":"sync","wait":true,"join_running":true});
    assert_eq!(app.dispatch(&request).unwrap_err().code, "INVALID_REQUEST");
    let (server, handle) = status_server(
        json!({"error":{"code":"RATE_LIMITED","retryable":true}}),
        "429 Too Many Requests",
        "Retry-After: 60\r\n",
        1,
    );
    let profile = install_account(&app, server);
    assert_eq!(app.dispatch(&request).unwrap_err().code, "INVALID_REQUEST");
    let result = invoke(
        &app,
        json!({"action":"sync","wait":true,"join_running":true,"profile_id":profile.id}),
    );
    assert_eq!(result["state"], "offline");
    assert_eq!(result["error"]["code"], "RATE_LIMITED");
    handle.join().unwrap();
}

#[test]
fn cli_wait_uses_session_checks_even_if_supplied_the_refresh_option() {
    let mut app = engine();
    app.cli_mode = true;
    let profile = install_account(&app, "http://127.0.0.1:1".to_owned());
    // A GUI credential does not establish an active CLI session.
    for join in [false, true] {
        let request =
            json!({"action":"sync","wait":true,"profile_id":profile.id,"join_running":join});
        assert_eq!(app.dispatch(&request).unwrap_err().code, "AUTH_REQUIRED");
        assert!(app.running.lock().unwrap().is_empty());
    }
}

#[test]
fn retry_after_blocks_requests_and_wait_returns_sync_info() {
    let app = engine();
    let (server, handle) = status_server(
        json!({"error":{"code":"RATE_LIMITED","retryable":true}}),
        "429 Too Many Requests",
        "Retry-After: 60\r\n",
        1,
    );
    let profile = install_account(&app, server);
    let result = invoke(
        &app,
        json!({"action":"sync","wait":true,"profile_id":profile.id}),
    );
    assert_eq!(result["state"], "offline");
    assert_eq!(result["error"]["code"], "RATE_LIMITED");
    handle.join().unwrap();
    // The server is gone. A request would now produce NETWORK_UNAVAILABLE.
    assert_eq!(app.synchronize(&profile).unwrap_err().code, "RATE_LIMITED");
}

#[test]
fn explicit_sync_wakes_the_coordinator_with_a_hidden_window() {
    let app = Arc::new(engine());
    let (server, handle) = status_server(
        json!({"protocol_version":2,"epoch":id(),"head_seq":"0"}),
        "200 OK",
        "",
        1,
    );
    let profile = install_account(&app, server);
    app.foreground.store(false, Ordering::SeqCst);
    Engine::start(&app);
    invoke(&app, json!({"action":"sync","profile_id":profile.id}));
    let deadline = Instant::now() + Duration::from_secs(3);
    while !handle.is_finished() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        handle.is_finished(),
        "explicit tray sync must send the status request while hidden"
    );
    handle.join().unwrap();
}

#[test]
fn malformed_confirmation_keeps_the_frozen_operation() {
    let mut db = db::open(&engine().root.join("malformed.sqlite")).unwrap();
    let note_id = id();
    seed(&mut db, &note_id);
    edit(&db, &note_id, "待确认内容");
    let (op, generation) = db::freeze(&mut db).unwrap().unwrap();
    for result in [
        confirmation(&op, json!({"status":"accepted"})),
        json!({"op_id":id(),"note_id":note_id,"status":"accepted","rev":"2","seq":"2"}),
    ] {
        assert!(db::acknowledge(&mut db, &op, generation, &result, &account()).is_err());
        let (retry, retry_generation) = db::freeze(&mut db).unwrap().unwrap();
        assert_eq!(retry.op_id, op.op_id);
        assert_eq!(retry_generation, generation);
        assert_eq!(db::note(&db, &note_id).unwrap().content, "待确认内容");
    }
}

#[test]
fn replay_of_an_acknowledged_revision_keeps_the_ui_generation_valid() {
    let app = engine();
    let profile = install_account(&app, "http://127.0.0.1:1".into());
    let created = invoke(
        &app,
        json!({"action":"create","content":"首段","request_id":id(),"profile_id":profile.id}),
    );
    let mut database = db::open(&app.path(&profile)).unwrap();
    let (op, generation) = db::freeze(&mut database).unwrap().unwrap();
    db::acknowledge(
        &mut database,
        &op,
        generation,
        &confirmation(&op, json!({"status":"accepted","rev":"1","seq":"1"})),
        &profile,
    )
    .unwrap();
    let mut acknowledged = wire(&op.note_id, &op.content, 1, 1);
    acknowledged.created_at = "2020-01-01T00:00:00.000Z".into();
    db::apply_page(&mut database, &[acknowledged.clone()], "1", "1", false).unwrap();
    assert_eq!(
        db::note(&database, &op.note_id).unwrap().generation,
        generation
    );
    assert_eq!(
        db::note(&database, &op.note_id).unwrap().created_at,
        acknowledged.created_at
    );
    let saved = invoke(
        &app,
        json!({"action":"save","profile_id":profile.id,"id":created["id"],"expected_generation":created["generation"],"content":"首段续写"}),
    );
    assert_eq!(saved["content"], "首段续写");
    let (next, _) = db::freeze(&mut database).unwrap().unwrap();
    assert_eq!(next.base_rev, "1");
    assert_eq!(next.content, "首段续写");
    assert_eq!(
        db::apply_page(
            &mut database,
            &[wire(&op.note_id, "同版本错误正文", 1, 2)],
            "2",
            "2",
            false
        )
        .unwrap_err()
        .code,
        "INVALID_REQUEST"
    );
    assert_eq!(
        db::get_state(&database, "cursor").unwrap().as_deref(),
        Some("1")
    );
    assert_eq!(
        db::note(&database, &op.note_id).unwrap().content,
        "首段续写"
    );
    assert_eq!(
        db::freeze(&mut database).unwrap().unwrap().0.op_id,
        next.op_id
    );
}

#[test]
fn local_creation_is_idempotent_lf_and_generation_checked() {
    let app = engine();
    let request = id();
    let created = invoke(
        &app,
        json!({"action":"create","content":"# 会议\r\n\r\n内容🙂","request_id":request}),
    );
    assert_eq!(created["content"], "# 会议\n\n内容🙂");
    assert_eq!(created["title"], "会议");
    let repeated = invoke(
        &app,
        json!({"action":"create","content":"重试不应再创建","request_id":request}),
    );
    assert_eq!(created["id"], repeated["id"]);
    let saved = invoke(
        &app,
        json!({"action":"save","id":created["id"],"expected_generation":"1","content":"新版"}),
    );
    assert_eq!(saved["generation"], "2");
    let error=app.dispatch(&json!({"action":"save","id":created["id"],"expected_generation":"1","content":"旧缓冲"})).unwrap_err();
    assert_eq!(error.code, "LOCAL_GENERATION_CONFLICT");
    let root = app.root.parent().unwrap().to_path_buf();
    drop(app);
    let reloaded = Engine::open(root, Arc::new(MemoryCredentials::default()), true).unwrap();
    assert_eq!(
        invoke(&reloaded, json!({"action":"get","id":created["id"]}))["content"],
        "新版"
    );
}

#[test]
fn search_is_literal_short_chinese_ascii_and_tombstones_are_preserved() {
    let app = engine();
    let n = invoke(
        &app,
        json!({"action":"create","content":"会议 ABC 100% _ \" OR *","request_id":id()}),
    );
    for query in ["会", "会议", "abc", "%", "_", "\" OR"] {
        assert_eq!(
            invoke(&app, json!({"action":"list","query":query}))
                .as_array()
                .unwrap()
                .len(),
            1
        );
    }
    invoke(
        &app,
        json!({"action":"set_deleted","id":n["id"],"expected_generation":"1","deleted":true}),
    );
    assert!(
        invoke(&app, json!({"action":"list"}))
            .as_array()
            .unwrap()
            .is_empty()
    );
    let trash = invoke(&app, json!({"action":"list","deleted":true}));
    assert_eq!(trash[0]["content"], "会议 ABC 100% _ \" OR *");
    invoke(
        &app,
        json!({"action":"set_deleted","id":n["id"],"expected_generation":"2","deleted":false}),
    );
    assert_eq!(
        invoke(&app, json!({"action":"list"}))
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn search_notes_ranks_title_hits_first_and_returns_segments() {
    let app = engine();
    let a = invoke(
        &app,
        json!({"action":"create","content":"会议安排\n明天下午三点","request_id":id()}),
    );
    let b = invoke(
        &app,
        json!({"action":"create","content":"随笔\n关于会议纪要我写了一点","request_id":id()}),
    );
    let result = invoke(
        &app,
        json!({"action":"search_notes","query":"会议","scope":{"kind":"current","include_deleted":false}}),
    );
    let hits = result["hits"].as_array().unwrap();
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0]["note_id"], a["id"]);
    assert_eq!(hits[0]["title_segments"][0]["hit"], true);
    assert!(
        hits[0]["segments"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["hit"] == true)
    );
    assert_eq!(hits[0]["hit_count"].as_i64().unwrap(), 1);
    assert_eq!(hits[0]["space_kind"], "local");
    assert_eq!(hits[1]["note_id"], b["id"]);
    assert_eq!(result["truncated"], false);
}

#[test]
fn search_notes_include_deleted_scope() {
    let app = engine();
    let n = invoke(
        &app,
        json!({"action":"create","content":"回收站里的会议","request_id":id()}),
    );
    invoke(
        &app,
        json!({"action":"set_deleted","id":n["id"],"expected_generation":n["generation"],"deleted":true}),
    );
    let none = invoke(
        &app,
        json!({"action":"search_notes","query":"会议","scope":{"kind":"current","include_deleted":false}}),
    );
    assert_eq!(none["hits"].as_array().unwrap().len(), 0);
    let some = invoke(
        &app,
        json!({"action":"search_notes","query":"会议","scope":{"kind":"current","include_deleted":true}}),
    );
    let hits = some["hits"].as_array().unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0]["deleted"], true);
    assert_eq!(hits[0]["note_id"], n["id"]);
}

#[test]
fn search_notes_trigram_path_case_special_and_miss() {
    let app = engine();
    invoke(
        &app,
        json!({"action":"create","content":"标题\nMeeting notes with Python code 100%","request_id":id()}),
    );
    invoke(
        &app,
        json!({"action":"create","content":"杂记\nnothing relevant here","request_id":id()}),
    );
    // >=3 chars goes through the trigram candidate path; ASCII case-insensitive.
    let hits = invoke(
        &app,
        json!({"action":"search_notes","query":"MEETING","scope":{"kind":"current","include_deleted":false}}),
    )["hits"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(hits.len(), 1);
    // "MEETING" is in the body (not the title), so the snippet highlights it.
    assert!(
        hits[0]["segments"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["hit"] == true)
    );
    // Special characters match literally, never interpreted as FTS syntax.
    let percent = invoke(
        &app,
        json!({"action":"search_notes","query":"%","scope":{"kind":"current","include_deleted":false}}),
    );
    assert_eq!(percent["hits"].as_array().unwrap().len(), 1);
    // No match yields an empty result.
    let miss = invoke(
        &app,
        json!({"action":"search_notes","query":"zzzmissing","scope":{"kind":"current","include_deleted":false}}),
    );
    assert_eq!(miss["hits"].as_array().unwrap().len(), 0);
}

#[test]
fn search_notes_local_and_current_account_scope_and_anchors() {
    let app = engine();
    let local_note = invoke(
        &app,
        json!({"action":"create","content":"本地笔记内容","request_id":id()}),
    );
    let account = account();
    let account_id = account.id.clone();
    {
        let mut registry = app.registry.lock().unwrap();
        app.dataset.add_fixture(&mut registry, account);
        app.persist_device(&registry).unwrap();
    }
    invoke(&app, json!({"action":"switch","profile_id":account_id}));
    let account_note = invoke(
        &app,
        json!({"action":"create","content":"账号笔记内容","request_id":id()}),
    );
    // Fixed scope from the account selection: local space plus the one account.
    let result = invoke(
        &app,
        json!({"action":"search_notes","query":"内容","profile_id":account_id,"scope":{"kind":"local_and_current_account","include_deleted":false}}),
    );
    let hits = result["hits"].as_array().unwrap();
    let ids: Vec<&str> = hits
        .iter()
        .map(|h| h["note_id"].as_str().unwrap())
        .collect();
    assert!(ids.contains(&local_note["id"].as_str().unwrap()));
    assert!(ids.contains(&account_note["id"].as_str().unwrap()));
    // Anchors: a mismatched profile_id is rejected without leaking other spaces.
    let mismatched = app.dispatch(&json!({
        "action":"search_notes","query":"内容","profile_id":"local",
        "scope":{"kind":"local_and_current_account","include_deleted":false}
    }));
    assert_eq!(mismatched.unwrap_err().code, "PROFILE_CHANGED");
    let missing = app.dispatch(&json!({
        "action":"search_notes","query":"内容",
        "scope":{"kind":"local_and_current_account","include_deleted":false}
    }));
    assert_eq!(missing.unwrap_err().code, "INVALID_REQUEST");
    let mixed = app.dispatch(&json!({
        "action":"search_notes","query":"内容","profile_id":account_id,
        "scope":{"kind":"local_and_current_account","space_ids":["x"],"include_deleted":false}
    }));
    assert_eq!(mixed.unwrap_err().code, "INVALID_REQUEST");
}

#[test]
fn search_trigger_skips_unchanged_content_on_current_schema() {
    let app = engine();
    let db = db::open(&app.path(&app.local_profile())).unwrap();
    let sql: String = db
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type='trigger' AND name='notes_update'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        sql.contains("WHEN old.content IS NOT new.content"),
        "trigger missing WHEN guard: {sql}"
    );
    let version: i64 = db
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!(version, 8);
}

#[test]
fn tasks_modify_only_the_marker_and_skip_all_code_blocks() {
    let source = "- [ ] 中文\n```md\n- [ ] 围栏\n```\n\n    - [ ] 缩进代码\n\n- [x] 完成\n";
    assert_eq!(
        toggle_task(source, 0).unwrap(),
        source.replacen("[ ]", "[x]", 1)
    );
    assert!(toggle_task(source, 2).is_err());
    assert!(toggle_task(source, 5).is_err());
    assert!(toggle_task(source, 7).unwrap().contains("- [ ] 完成"));
}

#[test]
fn pull_preserves_stale_edit_base_and_transaction_rolls_back_with_cursor() {
    let app = engine();
    let mut db = db::open(&app.root.join("isolation.sqlite")).unwrap();
    let n = id();
    seed(&mut db, &n);
    edit(&db, &n, "离线修改");
    db::apply_page(&mut db, &[wire(&n, "远端新版", 2, 2)], "2", "2", false).unwrap();
    assert_eq!(db::note(&db, &n).unwrap().content, "离线修改");
    assert_eq!(db::note(&db, &n).unwrap().base_rev, 1);
    assert!(db::apply_page(&mut db, &[wire(&n, "再次更新", 3, 3)], "3", "3", true).is_err());
    assert_eq!(db::get_state(&db, "cursor").unwrap().unwrap(), "2");
    assert_eq!(db::shadow(&db, &n).unwrap().unwrap().rev, "2");
    let (op, _) = db::freeze(&mut db).unwrap().unwrap();
    assert_eq!(op.base_rev, "1");
}

#[test]
fn accepted_old_generation_cannot_clear_new_input_and_freeze_is_immutable() {
    let app = engine();
    let profile = account();
    let mut db = db::open(&app.root.join("transaction-fixture.sqlite")).unwrap();
    let n = id();
    seed(&mut db, &n);
    edit(&db, &n, "甲");
    let (op, g) = db::freeze(&mut db).unwrap().unwrap();
    edit(&db, &n, "甲乙");
    let (retry, retry_g) = db::freeze(&mut db).unwrap().unwrap();
    assert_eq!(retry.op_id, op.op_id);
    assert_eq!(retry.content, "甲");
    assert_eq!(retry_g, g);
    db::acknowledge(
        &mut db,
        &op,
        g,
        &confirmation(&op, json!({"status":"accepted","rev":"2","seq":"2"})),
        &profile,
    )
    .unwrap();
    let latest = db::note(&db, &n).unwrap();
    assert_eq!(latest.content, "甲乙");
    assert!(latest.generation > latest.acknowledged);
    let (next, _) = db::freeze(&mut db).unwrap().unwrap();
    assert_eq!(next.content, "甲乙");
    assert_eq!(next.base_rev, "2");
    assert_ne!(next.op_id, op.op_id);
}

#[test]
fn conflict_moves_continued_input_and_unknown_result_keeps_newer_copy() {
    for continued in [false, true] {
        let app = engine();
        let profile = account();
        let mut db = db::open(&app.root.join("transaction-fixture.sqlite")).unwrap();
        let n = id();
        let copy = id();
        seed(&mut db, &n);
        edit(&db, &n, "原发送");
        let (op, g) = db::freeze(&mut db).unwrap().unwrap();
        if continued {
            edit(&db, &n, "发送期间继续输入");
        }
        db::apply_page(
            &mut db,
            &[
                wire(&n, "对方更新", 2, 2),
                wire(&copy, "副本被远端再次修改", 2, 4),
            ],
            "4",
            "4",
            false,
        )
        .unwrap();
        db::acknowledge(&mut db,&op,g,&confirmation(&op,json!({"status":"conflict","rev":"2","conflict_note_id":copy,"conflict_rev":"1","conflict_seq":"3"})),&profile).unwrap();
        assert_eq!(db::note(&db, &n).unwrap().content, "对方更新");
        let copy = db::note(&db, &copy).unwrap();
        if continued {
            assert_eq!(copy.content, "发送期间继续输入");
            assert_eq!(copy.base_rev, 1);
            assert!(copy.generation > copy.acknowledged);
        } else {
            assert_eq!(copy.content, "副本被远端再次修改");
            assert_eq!(copy.base_rev, 2);
            assert_eq!(copy.generation, copy.acknowledged);
        }
    }
}

#[test]
fn conflict_confirmation_preserves_two_independent_pending_branches() {
    let app = engine();
    let p = account();
    let mut db = db::open(&app.root.join("transaction-fixture.sqlite")).unwrap();
    let n = id();
    let copy = id();
    seed(&mut db, &n);
    edit(&db, &n, "原发送");
    let (op, g) = db::freeze(&mut db).unwrap().unwrap();
    edit(&db, &n, "原笔记继续输入");
    db::apply_page(
        &mut db,
        &[wire(&n, "权威原文", 2, 2), wire(&copy, "已知副本", 1, 3)],
        "3",
        "3",
        false,
    )
    .unwrap();
    edit(&db, &copy, "副本另一次本地编辑");
    db::acknowledge(&mut db,&op,g,&confirmation(&op,json!({"status":"conflict","rev":"2","conflict_note_id":copy,"conflict_rev":"1","conflict_seq":"3"})),&p).unwrap();
    assert_eq!(db::note(&db, &copy).unwrap().content, "副本另一次本地编辑");
    let notes = db::list(&db, "", false).unwrap();
    assert_eq!(notes.len(), 3);
    assert!(notes.iter().any(|n| n.content == "原笔记继续输入"));
}

#[test]
fn local_import_is_account_scoped_and_generation_idempotent() {
    let app = engine();
    invoke(
        &app,
        json!({"action":"create","content":"本机来源","request_id":id()}),
    );
    let p = account();
    {
        let mut registry = app.registry.lock().unwrap();
        app.dataset.add_fixture(&mut registry, p.clone());
        registry.selected = p.id.clone();
    }
    assert_eq!(
        invoke(&app, json!({"action":"import","profile_id":p.id}))["imported"],
        1
    );
    assert_eq!(
        invoke(&app, json!({"action":"import","profile_id":p.id}))["imported"],
        0
    );
    let other = account();
    {
        let mut registry = app.registry.lock().unwrap();
        app.dataset.add_fixture(&mut registry, other.clone());
        registry.selected = other.id.clone();
    }
    assert_eq!(
        invoke(&app, json!({"action":"import","profile_id":other.id}))["imported"],
        1
    );
    assert_eq!(
        app.dispatch(&json!({"action":"list","profile_id":p.id}))
            .unwrap_err()
            .code,
        "PROFILE_CHANGED"
    );
    let local = db::open(&app.path(&app.local_profile())).unwrap();
    assert_eq!(db::list(&local, "", false).unwrap().len(), 1);
}

#[test]
fn zip_export_has_exact_manifest_and_no_path_or_secrets() {
    let app = engine();
    let note = invoke(
        &app,
        json!({"action":"create","content":"# 标题\n正文🙂","request_id":id()}),
    );
    let output = invoke(&app, json!({"action":"export"}));
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(output["bytes_base64"].as_str().unwrap())
        .unwrap();
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    assert_eq!(zip.len(), 2);
    let mut content = String::new();
    zip.by_name(&format!("{}.md", note["id"].as_str().unwrap()))
        .unwrap()
        .read_to_string(&mut content)
        .unwrap();
    assert_eq!(content, "# 标题\n正文🙂");
    let manifest: Value = serde_json::from_reader(zip.by_name("manifest.json").unwrap()).unwrap();
    assert_eq!(manifest["source_kind"], "local");
    assert_eq!(manifest["notes"][0]["title"], "标题");
    assert!(manifest.get("token").is_none());
}

#[test]
fn trash_export_contains_only_tombstones() {
    let app = engine();
    let active = invoke(
        &app,
        json!({"action":"create","content":"保留活跃","request_id":id()}),
    );
    let trashed = invoke(
        &app,
        json!({"action":"create","content":"回收站正文","request_id":id()}),
    );
    invoke(
        &app,
        json!({"action":"set_deleted","id":trashed["id"],"expected_generation":trashed["generation"],"deleted":true}),
    );
    let output = invoke(
        &app,
        json!({"action":"export","include_deleted":true,"deleted_only":true}),
    );
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(output["bytes_base64"].as_str().unwrap())
        .unwrap();
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let manifest: Value = serde_json::from_reader(zip.by_name("manifest.json").unwrap()).unwrap();
    assert_eq!(manifest["notes"].as_array().unwrap().len(), 1);
    assert_eq!(manifest["notes"][0]["id"], trashed["id"]);
    assert_eq!(manifest["notes"][0]["deleted"], true);
    assert!(
        zip.by_name(&format!("{}.md", active["id"].as_str().unwrap()))
            .is_err()
    );
}

#[test]
fn migration_backup_checksum_and_newer_schema_are_enforced() {
    let app = engine();
    let path = app.root.join("v1.sqlite");
    let db = Connection::open(&path).unwrap();
    db.execute_batch("CREATE TABLE schema_migrations(version INTEGER PRIMARY KEY,checksum TEXT NOT NULL,applied_at TEXT NOT NULL)").unwrap();
    db.execute_batch(include_str!("../migrations/0001_local.sql"))
        .unwrap();
    let legacy_id = id();
    let legacy_op = Operation {
        op_id: id(),
        note_id: legacy_id.clone(),
        base_rev: "1".into(),
        content: "migration pending trash".into(),
        deleted: true,
    };
    db.execute(
        "INSERT INTO notes VALUES(?1,?2,1,2,1,1,?3,?3,NULL)",
        params![legacy_id, legacy_op.content, now()],
    )
    .unwrap();
    db.execute(
        "INSERT INTO outbox(op_id,note_id,snapshot,frozen_generation) VALUES(?1,?2,?3,2)",
        params![
            legacy_op.op_id,
            legacy_id,
            serde_json::to_string(&legacy_op).unwrap()
        ],
    )
    .unwrap();
    db.execute(
        "INSERT INTO schema_migrations VALUES(1,?1,?2)",
        params![
            format!(
                "{:x}",
                sha2::Sha256::digest(include_str!("../migrations/0001_local.sql").as_bytes())
            ),
            now()
        ],
    )
    .unwrap();
    db.pragma_update(None, "user_version", 1).unwrap();
    drop(db);
    let db = db::open(&path).unwrap();
    let preserved = db::note(&db, &legacy_id).unwrap();
    assert_eq!(preserved.content, legacy_op.content);
    assert_eq!(preserved.purge_state, "none");
    assert!(preserved.deleted);
    assert_eq!((preserved.generation, preserved.acknowledged), (2, 1));
    let snapshot: String = db
        .query_row(
            "SELECT snapshot FROM outbox WHERE op_id=?",
            [&legacy_op.op_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(snapshot, serde_json::to_string(&legacy_op).unwrap());
    assert!(path.with_extension("before-v2.sqlite").exists());
    assert_eq!(
        db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
            .unwrap(),
        8
    );
    db.pragma_update(None, "user_version", 99).unwrap();
    drop(db);
    assert_eq!(db::open(&path).unwrap_err().code, "LOCAL_SCHEMA_TOO_NEW");
    let bad = app.root.join("bad.sqlite");
    let db = db::open(&bad).unwrap();
    db.execute(
        "UPDATE schema_migrations SET checksum='invalid' WHERE version=1",
        [],
    )
    .unwrap();
    drop(db);
    assert_eq!(db::open(&bad).unwrap_err().code, "LOCAL_STORAGE_FAILED");
}

// PURGE-01/02/03/04/05/06: local visibility, durable requests and immutable deletion.
#[test]
fn permanent_delete_local_and_pending_conformance() {
    let app = engine();
    let n = invoke(
        &app,
        json!({"action":"create","content":"purge fixture","request_id":id()}),
    );
    let n = invoke(
        &app,
        json!({"action":"set_deleted","id":n["id"],"expected_generation":n["generation"],"deleted":true}),
    );
    let removed = invoke(
        &app,
        json!({"action":"purge","id":n["id"],"expected_generation":n["generation"]}),
    );
    assert_eq!(removed["purge_state"], "purged");
    assert_eq!(removed["content"], "");
    assert!(
        invoke(&app, json!({"action":"list","deleted":true}))
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(app.dispatch(&json!({"action":"set_deleted","id":n["id"],"expected_generation":removed["generation"],"deleted":false})).unwrap_err().code,"NOTE_PURGED");
    let exported = invoke(&app, json!({"action":"export","include_deleted":true}));
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(exported["bytes_base64"].as_str().unwrap())
        .unwrap();
    let zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    assert_eq!(zip.len(), 1);
    let p = account();
    let path = app.root.join("purge-fixture.sqlite");
    let mut db = db::open(&path).unwrap();
    let nid = id();
    let mut deleted = wire(&nid, "cloud trash", 2, 2);
    deleted.deleted = true;
    db::apply_page(&mut db, &[deleted.clone()], "2", "2", false).unwrap();
    let old = db::note(&db, &nid).unwrap();
    let pending = purge::request(&mut db, &nid, old.generation, true).unwrap();
    assert_eq!(pending.purge_state, "pending");
    let frozen = purge::next(&db).unwrap().unwrap();
    drop(db);
    let mut db = db::open(&path).unwrap();
    assert_eq!(purge::next(&db).unwrap().unwrap(), frozen);
    let mut restored = wire(&nid, "restored remotely", 3, 3);
    restored.deleted = false;
    db::apply_page(&mut db, &[restored], "3", "3", false).unwrap();
    assert!(purge::next(&db).unwrap().is_none());
    assert_eq!(db::note(&db, &nid).unwrap().purge_state, "rejected");
    // A device with a frozen edit must consume deletion instead of creating a copy.
    edit(&db, &nid, "offline edit");
    let (op, g) = db::freeze(&mut db).unwrap().unwrap();
    let mut permanent = wire(&nid, "", 4, 4);
    permanent.deleted = true;
    permanent.purged = true;
    db::apply_page(&mut db, &[permanent.clone()], "4", "4", false).unwrap();
    assert!(db::freeze(&mut db).unwrap().is_none());
    assert!(db::list(&db, "", true).unwrap().is_empty());
    db::acknowledge(
        &mut db,
        &op,
        g,
        &confirmation(&op, json!({"status":"accepted","rev":"4","seq":"4"})),
        &p,
    )
    .unwrap();
    db::apply_page(&mut db, &[deleted, permanent], "4", "4", false).unwrap();
    assert_eq!(db::note(&db, &nid).unwrap().purge_state, "purged");
}

#[test]
fn permanent_delete_waits_for_unknown_write_and_original_delete_ack() {
    let app = engine();
    let p = account();
    let mut db = db::open(&app.root.join("transaction-fixture.sqlite")).unwrap();
    let nid = id();
    seed(&mut db, &nid);
    let mut n = db::note(&db, &nid).unwrap();
    n.deleted = true;
    n.generation += 1;
    db::put(&db, &n).unwrap();
    purge::request(&mut db, &nid, n.generation, true).unwrap();
    assert!(purge::next(&db).unwrap().is_none());
    let (op, g) = db::freeze(&mut db).unwrap().unwrap();
    db::acknowledge(
        &mut db,
        &op,
        g,
        &confirmation(&op, json!({"status":"accepted","rev":"2","seq":"2"})),
        &p,
    )
    .unwrap();
    assert_eq!(purge::next(&db).unwrap().unwrap().2, 2);
}

#[test]
fn permanent_delete_request_does_not_follow_a_conflicting_soft_delete_copy() {
    let app = engine();
    let p = account();
    let mut db = db::open(&app.root.join("transaction-fixture.sqlite")).unwrap();
    let nid = id();
    seed(&mut db, &nid);
    let mut n = db::note(&db, &nid).unwrap();
    n.deleted = true;
    n.generation += 1;
    db::put(&db, &n).unwrap();
    purge::request(&mut db, &nid, n.generation, true).unwrap();
    let (op, generation) = db::freeze(&mut db).unwrap().unwrap();
    db::apply_page(&mut db, &[wire(&nid, "remote edit", 2, 2)], "2", "2", false).unwrap();
    let copy = id();
    let result = confirmation(
        &op,
        json!({"status":"conflict","rev":"2","conflict_note_id":copy,"conflict_rev":"1","conflict_seq":"3"}),
    );
    db::acknowledge(&mut db, &op, generation, &result, &p).unwrap();
    assert_eq!(db::note(&db, &nid).unwrap().purge_state, "rejected");
    assert_eq!(db::note(&db, &copy).unwrap().purge_state, "none");
    assert!(purge::next(&db).unwrap().is_none());
}

#[test]
fn content_size_and_root_url_tls_policy_are_checked() {
    let app = engine();
    assert!(content("中".repeat(MAX_CONTENT / 3 + 1)).is_err());
    assert!(app.normalized_server("http://localhost:8080").is_ok());
    assert!(app.normalized_server("https://example.com/sub").is_err());
    let strict = Engine::open(
        app.root.join("strict"),
        Arc::new(MemoryCredentials::default()),
        false,
    )
    .unwrap();
    assert!(strict.normalized_server("http://localhost:8080").is_err());
    assert_eq!(
        strict.normalized_server("HTTPS://EXAMPLE.COM/").unwrap(),
        "https://example.com"
    );
}

#[test]
fn database_failure_rolls_back_visible_content_and_fts() {
    let app = engine();
    let mut db = db::open(&app.root.join("transaction-fixture.sqlite")).unwrap();
    let n = id();
    seed(&mut db, &n);
    db.execute_batch("CREATE TRIGGER reject_update BEFORE UPDATE ON notes BEGIN SELECT RAISE(ABORT,'injected'); END;").unwrap();
    assert!(db::apply_page(&mut db, &[wire(&n, "不应提交", 2, 2)], "2", "2", false).is_err());
    assert_eq!(db::note(&db, &n).unwrap().content, "初始");
    assert_eq!(db::get_state(&db, "cursor").unwrap().unwrap(), "1");
    assert_eq!(db::shadow(&db, &n).unwrap().unwrap().rev, "1");
}

// PURGE-04/05: a successful old conflict response is weaker than later deletion.
#[test]
fn lost_conflict_acknowledgement_preserves_target_deletion_state() {
    for continued in [false, true] {
        for state in ["pending", "purged"] {
            let app = engine();
            let p = account();
            let mut db = db::open(&app.root.join("transaction-fixture.sqlite")).unwrap();
            let source = id();
            let target = id();
            seed(&mut db, &source);
            edit(&db, &source, "sent stale text");
            let (op, generation) = db::freeze(&mut db).unwrap().unwrap();
            if continued {
                edit(&db, &source, "continued offline input");
            }
            let mut trash = wire(&target, "conflict copy now in trash", 2, 4);
            trash.deleted = true;
            db::apply_page(
                &mut db,
                &[wire(&source, "new remote source", 2, 2), trash],
                "4",
                "4",
                false,
            )
            .unwrap();
            let n = db::note(&db, &target).unwrap();
            purge::request(&mut db, &target, n.generation, true).unwrap();
            if state == "purged" {
                let mut permanent = wire(&target, "", 3, 5);
                permanent.deleted = true;
                permanent.purged = true;
                db::apply_page(&mut db, &[permanent], "5", "5", false).unwrap();
            }
            let before = db::note(&db, &target).unwrap().view(true, false);
            let pending = purge::next(&db).unwrap();
            let result = confirmation(
                &op,
                json!({"status":"conflict","rev":"2","conflict_note_id":target,"conflict_rev":"1","conflict_seq":"3"}),
            );
            db::acknowledge(&mut db, &op, generation, &result, &p).unwrap();
            assert_eq!(db::note(&db, &target).unwrap().view(true, false), before);
            assert_eq!(purge::next(&db).unwrap(), pending);
            assert_eq!(db::note(&db, &source).unwrap().content, "new remote source");
            if state == "purged" {
                assert_eq!(db::list(&db, "", false).unwrap().len(), 1);
                assert!(db::list(&db, "", true).unwrap().is_empty());
                assert!(db::freeze(&mut db).unwrap().is_none());
                assert_eq!(db::redirects(&db).unwrap()[&source], target);
            }
        }
    }
}

#[test]
fn redirects_cannot_bypass_target_deletion_barrier() {
    for state in ["pending", "purged"] {
        let app = engine();
        let p = account();
        {
            let mut registry = app.registry.lock().unwrap();
            registry.selected = p.id.clone();
            app.dataset.add_fixture(&mut registry, p.clone());
        }
        let mut db = db::open(&app.path(&p)).unwrap();
        let source = id();
        let target = id();
        seed(&mut db, &source);
        edit(&db, &source, "authoritative source after conflict");
        let mut trash = wire(&target, "- [ ] old conflict copy", 2, 4);
        trash.deleted = true;
        db::apply_page(&mut db, &[trash], "4", "4", false).unwrap();
        let n = db::note(&db, &target).unwrap();
        purge::request(&mut db, &target, n.generation, true).unwrap();
        if state == "purged" {
            let mut permanent = wire(&target, "", 3, 5);
            permanent.deleted = true;
            permanent.purged = true;
            db::apply_page(&mut db, &[permanent], "5", "5", false).unwrap();
        }
        let target_note = db::note(&db, &target).unwrap();
        db.execute(
            "INSERT INTO redirects VALUES(?1,?2,1,?3)",
            params![source, target, target_note.generation],
        )
        .unwrap();
        for action in ["save", "set_deleted", "toggle_task"] {
            let error = app
                .dispatch(&json!({"action":action,"profile_id":p.id,"id":source,"expected_generation":"1","content":"must not revive","deleted":false,"line":0}))
                .unwrap_err();
            assert_eq!(
                error.code,
                if state == "purged" {
                    "NOTE_PURGED"
                } else {
                    "PURGE_PENDING"
                }
            );
            assert_eq!(
                db::note(&db, &target).unwrap().view(true, false),
                target_note.view(true, false)
            );
        }
    }
}

#[test]
fn markdown_file_import_is_bounded_utf8_idempotent_and_profile_scoped() {
    let app = engine();
    let request = json!({"action":"import_markdown","profile_id":"local","filename":"example.MD","request_id":id(),"bytes_base64":base64::prelude::BASE64_STANDARD.encode("\u{feff}\r\n# 中文😀\r\n```rust\rlet x = 1;\r```\n")});
    let note = invoke(&app, request.clone());
    assert_eq!(note["content"], "\n# 中文😀\n```rust\nlet x = 1;\n```\n");
    assert_eq!(note["title"], "中文😀");
    assert_eq!(invoke(&app, request.clone())["id"], note["id"]);
    let mut duplicate = request.clone();
    duplicate["request_id"] = json!(id());
    assert_ne!(invoke(&app, duplicate)["id"], note["id"]);
    let mut wrong = request.clone();
    wrong["profile_id"] = json!("different");
    assert_eq!(app.dispatch(&wrong).unwrap_err().code, "PROFILE_CHANGED");
    let before = invoke(&app, json!({"action":"list"}))
        .as_array()
        .unwrap()
        .len();
    for (bytes, code) in [
        (vec![0xff], "IMPORT_INVALID_ENCODING"),
        (b" \r\n\t".to_vec(), "IMPORT_EMPTY"),
        (vec![b'x'; MAX_CONTENT + 1], "NOTE_TOO_LARGE"),
        (vec![b'\r'; MAX_CONTENT * 2 + 4], "NOTE_TOO_LARGE"),
    ] {
        let mut invalid = request.clone();
        invalid["request_id"] = json!(id());
        invalid["bytes_base64"] = json!(base64::prelude::BASE64_STANDARD.encode(bytes));
        assert_eq!(app.dispatch(&invalid).unwrap_err().code, code);
    }
    assert_eq!(
        invoke(&app, json!({"action":"list"}))
            .as_array()
            .unwrap()
            .len(),
        before
    );
    let mut boundary = request;
    boundary["request_id"] = json!(id());
    boundary["bytes_base64"] = json!(
        base64::prelude::BASE64_STANDARD.encode(format!("\u{feff}{}", "\r\n".repeat(MAX_CONTENT)))
    );
    assert_eq!(app.dispatch(&boundary).unwrap_err().code, "IMPORT_EMPTY");
}

#[test]
fn batch_trash_is_partial_durable_and_undo_never_overwrites_a_new_generation() {
    let app = engine();
    let one = invoke(
        &app,
        json!({"action":"create","content":"first","request_id":id()}),
    );
    let two = invoke(
        &app,
        json!({"action":"create","content":"second","request_id":id()}),
    );
    let items = json!([{"id":one["id"],"expected_generation":"1"},{"id":two["id"],"expected_generation":"99"},{"id":one["id"],"expected_generation":"1"}]);
    let result = invoke(
        &app,
        json!({"action":"batch_set_deleted","profile_id":"local","deleted":true,"items":items}),
    );
    assert_eq!(result["results"][0]["note"]["generation"], "2");
    assert_eq!(
        result["results"][1]["error"]["code"],
        "LOCAL_GENERATION_CONFLICT"
    );
    assert_eq!(result["results"][2]["ok"], false);
    assert_eq!(
        invoke(&app, json!({"action":"list","deleted":true}))
            .as_array()
            .unwrap()
            .len(),
        1
    );
    invoke(
        &app,
        json!({"action":"save","id":one["id"],"expected_generation":"2","content":"newer"}),
    );
    let stale = invoke(
        &app,
        json!({"action":"batch_set_deleted","deleted":false,"items":[{"id":one["id"],"expected_generation":"2"}]}),
    );
    assert_eq!(
        stale["results"][0]["error"]["code"],
        "LOCAL_GENERATION_CONFLICT"
    );
    let current = invoke(&app, json!({"action":"get","id":one["id"]}));
    assert_eq!(current["content"], "newer");
    assert_eq!(current["deleted"], true);
    invoke(
        &app,
        json!({"action":"purge","id":one["id"],"expected_generation":"3"}),
    );
    let purged = invoke(
        &app,
        json!({"action":"batch_set_deleted","deleted":false,"items":[{"id":one["id"],"expected_generation":"4"}]}),
    );
    assert_eq!(purged["results"][0]["error"]["code"], "NOTE_PURGED");
}

#[test]
fn batch_undo_keeps_the_frozen_delete_and_enqueues_a_new_restore() {
    let app = engine();
    let account = account();
    {
        let mut registry = app.registry.lock().unwrap();
        registry.selected = account.id.clone();
        app.dataset.add_fixture(&mut registry, account.clone());
    }
    let mut database = db::open(&app.path(&account)).unwrap();
    let note = seed(&mut database, &id());
    let deleted = invoke(
        &app,
        json!({"action":"batch_set_deleted","deleted":true,"items":[{"id":note.id,"expected_generation":note.generation.to_string()}]}),
    );
    let (frozen, generation) = db::freeze(&mut database).unwrap().unwrap();
    let original = serde_json::to_value(&frozen).unwrap();
    let undo = invoke(
        &app,
        json!({"action":"batch_set_deleted","deleted":false,"items":[{"id":note.id,"expected_generation":deleted["results"][0]["note"]["generation"]}]}),
    );
    assert_eq!(undo["results"][0]["note"]["deleted"], false);
    let (retry, retry_generation) = db::freeze(&mut database).unwrap().unwrap();
    assert_eq!(serde_json::to_value(retry).unwrap(), original);
    assert_eq!(retry_generation, generation);
    assert!(db::note(&database, &note.id).unwrap().generation > generation);
    db::acknowledge(
        &mut database,
        &frozen,
        generation,
        &confirmation(&frozen, json!({"status":"accepted","rev":"2","seq":"2"})),
        &account,
    )
    .unwrap();
    let (restore, _) = db::freeze(&mut database).unwrap().unwrap();
    assert!(!restore.deleted);
    assert_eq!(restore.content, note.content);
    assert_eq!(restore.base_rev, "2");
    assert_ne!(restore.op_id, frozen.op_id);
}

#[test]
fn batch_purge_is_partial_idempotent_and_reduced() {
    let app = engine();
    let one = invoke(
        &app,
        json!({"action":"create","content":"first","request_id":id()}),
    );
    let two = invoke(
        &app,
        json!({"action":"create","content":"second","request_id":id()}),
    );
    let active = invoke(
        &app,
        json!({"action":"create","content":"active","request_id":id()}),
    );
    for note in [&one, &two] {
        invoke(
            &app,
            json!({"action":"set_deleted","id":note["id"],"expected_generation":note["generation"],"deleted":true}),
        );
    }
    let items = json!([
        {"id":one["id"],"expected_generation":"2"},
        {"id":two["id"],"expected_generation":"99"},
        {"id":active["id"],"expected_generation":"1"},
        {"id":one["id"],"expected_generation":"2"}
    ]);
    let result = invoke(
        &app,
        json!({"action":"batch_purge","profile_id":"local","items":items}),
    );
    let results = result["results"].as_array().unwrap();
    assert_eq!(results.len(), 4);
    assert_eq!(results[0]["ok"], true);
    assert_eq!(results[0]["purge_state"], "purged");
    // Reduced acknowledgement: no body/title/conflict is shipped back.
    assert!(results[0].get("note").is_none());
    assert!(results[0].get("content").is_none());
    assert_eq!(results[1]["error"]["code"], "LOCAL_GENERATION_CONFLICT");
    assert_eq!(results[2]["error"]["code"], "PURGE_CONFLICT");
    assert_eq!(results[3]["error"]["code"], "INVALID_REQUEST");
    // The purged note disappears from the trash list; the conflict remains.
    assert_eq!(
        invoke(&app, json!({"action":"list","deleted":true}))
            .as_array()
            .unwrap()
            .len(),
        1
    );
    // Idempotent: an already purged id with a stale generation is ok:purged.
    let again = invoke(
        &app,
        json!({"action":"batch_purge","profile_id":"local","items":[{"id":one["id"],"expected_generation":"1"}]}),
    );
    assert_eq!(again["results"][0]["ok"], true);
    assert_eq!(again["results"][0]["purge_state"], "purged");
}

#[test]
fn batch_purge_account_pending_is_idempotent_without_double_enqueue() {
    let app = engine();
    let p = account();
    {
        let mut registry = app.registry.lock().unwrap();
        registry.selected = p.id.clone();
        app.dataset.add_fixture(&mut registry, p.clone());
    }
    let mut database = db::open(&app.path(&p)).unwrap();
    let note = seed(&mut database, &id());
    let mut n = db::note(&database, &note.id).unwrap();
    n.deleted = true;
    n.generation += 1;
    db::put(&database, &n).unwrap();
    let generation = n.generation.to_string();
    let result = invoke(
        &app,
        json!({"action":"batch_purge","profile_id":p.id,"items":[{"id":note.id,"expected_generation":generation}]}),
    );
    assert_eq!(result["results"][0]["ok"], true);
    assert_eq!(result["results"][0]["purge_state"], "pending");
    let count = |db: &Connection| -> i64 {
        db.query_row(
            "SELECT count(*) FROM purge_requests WHERE note_id=?",
            [&note.id],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(count(&database), 1);
    // A pending item is idempotent and never enqueued a second time.
    let again = invoke(
        &app,
        json!({"action":"batch_purge","profile_id":p.id,"items":[{"id":note.id,"expected_generation":generation}]}),
    );
    assert_eq!(again["results"][0]["ok"], true);
    assert_eq!(again["results"][0]["purge_state"], "pending");
    assert_eq!(count(&database), 1);
}

#[test]
fn batch_never_redirects_or_restores_pending_purge_or_writes_recovery() {
    let app = engine();
    let account = account();
    {
        let mut registry = app.registry.lock().unwrap();
        registry.selected = account.id.clone();
        app.dataset.add_fixture(&mut registry, account.clone());
    }
    let mut database = db::open(&app.path(&account)).unwrap();
    let mut source = seed(&mut database, &id());
    source.deleted = true;
    source.generation = 3;
    db::put(&database, &source).unwrap();
    let target = seed(&mut database, &id());
    database
        .execute(
            "INSERT INTO redirects VALUES(?1,?2,2,?3)",
            params![source.id, target.id, target.generation],
        )
        .unwrap();
    let request = json!({"action":"batch_set_deleted","deleted":false,"items":[{"id":source.id,"expected_generation":"2"}]});
    assert_eq!(
        invoke(&app, request.clone())["results"][0]["error"]["code"],
        "LOCAL_GENERATION_CONFLICT"
    );
    assert_eq!(
        db::note(&database, &target.id).unwrap().generation,
        target.generation
    );
    source.purge_state = "pending".into();
    db::put(&database, &source).unwrap();
    assert_eq!(
        invoke(&app, request.clone())["results"][0]["error"]["code"],
        "PURGE_PENDING"
    );
    {
        let mut registry = app.registry.lock().unwrap();
        let p = registry
            .profiles
            .iter_mut()
            .find(|p| p.id == account.id)
            .unwrap();
        p.read_only = true;
        p.kind = "recovery".into();
    }
    assert_eq!(
        invoke(&app, request)["results"][0]["error"]["code"],
        "RECOVERY_REQUIRED"
    );
}
