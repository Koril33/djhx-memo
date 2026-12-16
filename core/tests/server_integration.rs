//! Black-box conformance and recovery against the actual Go HTTP server.
//! Run with DJHX_SERVER_BIN=/absolute/memo-server cargo test --test server_integration -- --ignored.
use djhx_memo_core::{CredentialStore, MemoApp};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

fn uid() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// Shared DR scenarios exercise the real bridge without losing a pending local edit.
#[test]
#[ignore = "requires DJHX_SERVER_BIN or an isolated DJHX_DEVICE_TEST_URL and two invitations"]
fn device_record_removal_shared_scenarios() {
    let service = std::env::var("DJHX_DEVICE_TEST_URL")
        .is_err()
        .then(Service::new);
    let url = service
        .as_ref()
        .map(|s| s.url.clone())
        .unwrap_or_else(|| std::env::var("DJHX_DEVICE_TEST_URL").unwrap());
    let invite = |key: &str| {
        service
            .as_ref()
            .map(Service::invitation)
            .unwrap_or_else(|| std::env::var(key).expect("isolated device fixture invitation"))
    };
    let owner = format!("records_{}", &uid()[..8]);
    let other = format!("other_{}", &uid()[..8]);
    let a = Client::new();
    let b = Client::new();
    let c = Client::new();
    for (client, username, key) in [
        (&a, &owner, "DJHX_DEVICE_TEST_INVITE_A"),
        (&c, &other, "DJHX_DEVICE_TEST_INVITE_B"),
    ] {
        call(
            &client.app,
            json!({"action":"register","server_url":url,"username":username,
            "password":"integration fixture password","device_name":"Record integration",
            "invite_code":invite(key)}),
        );
    }
    a.sync();
    c.sync();
    b.login(&owner, &url);
    b.sync();
    let retained = a.create("device removal must retain this pending local edit");
    let before = a.state()["sync"]["pending"].clone();
    let target = b.state()["profile"]["device_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let other_id = c.state()["profile"]["device_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let suite: Value =
        serde_json::from_str(include_str!("../../spec/conformance/device-removal.json")).unwrap();
    for case in suite["cases"].as_array().unwrap() {
        let kind = case["target"].as_str().unwrap();
        if kind == "revoked" {
            call(
                &a.app,
                json!({"action":"revoke_device","profile_id":a.profile(),"id":target}),
            );
        }
        if kind == "reauthorized" {
            b.login(&owner, &url);
        }
        let id = match kind {
            "other_account" => other_id.clone(),
            "missing" => uid(),
            _ => target.clone(),
        };
        let result = envelope(
            &a.app,
            json!({"action":"forget_device","profile_id":a.profile(),"id":id}),
        );
        if case["http"] == 204 {
            assert_eq!(result["data"]["forgotten"], true, "{}", case["id"]);
        } else {
            assert_eq!(result["error"]["code"], case["code"], "{}", case["id"]);
        }
        assert_eq!(
            a.get(retained["id"].as_str().unwrap())["content"],
            retained["content"]
        );
        assert_eq!(a.state()["sync"]["pending"], before);
        let devices = call(&a.app, json!({"action":"devices","profile_id":a.profile()}));
        if kind == "revoked" || kind == "hidden" {
            assert!(
                !devices
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|d| d["id"] == target)
            );
        }
        if kind == "reauthorized" {
            assert!(
                devices
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|d| d["id"] == target && d["can_remove"] == false)
            );
        }
    }
    assert_eq!(
        envelope(
            &a.app,
            json!({"action":"forget_device","profile_id":"local","id":target})
        )["error"]["code"],
        "PROFILE_CHANGED"
    );
    assert_eq!(
        envelope(
            &a.app,
            json!({"action":"forget_device","profile_id":a.profile(),"id":"invalid"})
        )["error"]["code"],
        "INVALID_REQUEST"
    );
}

/// SHARE-01/04/05/07 via the real bridge and the Go share and sync endpoints.
#[test]
#[ignore = "requires isolated DJHX_SERVER_BIN or DJHX_SHARE_TEST_URL and DJHX_SHARE_TEST_INVITE"]
fn share_lifecycle_through_core_and_go() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let service = std::env::var("DJHX_SHARE_TEST_URL").is_err().then(|| {
        let mut service = Service::new();
        service.stop();
        service.start_with_options(None, true);
        service
    });
    let server = service
        .as_ref()
        .map(|s| s.url.clone())
        .unwrap_or_else(|| std::env::var("DJHX_SHARE_TEST_URL").unwrap());
    let invite = service
        .as_ref()
        .map(Service::invitation)
        .unwrap_or_else(|| std::env::var("DJHX_SHARE_TEST_INVITE").unwrap());
    let username = format!("share_{}", &uid()[..8]);
    let a = Client::new();
    let b = Client::new();
    call(
        &a.app,
        json!({"action":"register","server_url":server,"username":username,
        "password":"integration fixture password","device_name":"A","invite_code":invite}),
    );
    assert!(call(&a.app, json!({"action":"state"}))["share_session"].is_null());
    a.sync();
    b.login(&username, &server);
    b.sync();
    let binding = call(&a.app, json!({"action":"state"}))["share_session"].clone();
    assert!(binding.is_string());
    let note = a.create("# Share fixture");
    let id = note["id"].as_str().unwrap();
    a.sync();
    let read = || {
        call(
            &a.app,
            json!({"action":"share_get","profile_id":a.profile(),
        "share_session":binding,"note_id":id,"expected_generation":a.get(id)["generation"]}),
        )
    };
    let create = |state: &Value| {
        json!({"action":"share_write","profile_id":a.profile(),
        "share_session":binding,"note_id":id,"operation":"create","request_id":uid(),
        "expected_version":state["version"],"expected_note_rev":state["note_rev"],
        "expected_generation":a.get(id)["generation"],"expires_in":86400})
    };
    let op = create(&read());
    let before = call(&a.app, json!({"action":"state"}))["sync"]["pending"].clone();
    let first = call(&a.app, op.clone());
    assert_eq!(first, call(&a.app, op.clone()));
    assert_eq!(
        before,
        call(&a.app, json!({"action":"state"}))["sync"]["pending"]
    );
    let initial = reqwest::Url::parse(first["share"]["url"].as_str().unwrap()).unwrap();
    let visitor = reqwest::blocking::Client::new();
    let read_page = |url: &reqwest::Url| {
        visitor
            .get(format!("{server}{}", url.path()))
            .send()
            .unwrap()
    };
    assert!(
        read_page(&initial)
            .text()
            .unwrap()
            .contains("<h1>Share fixture</h1>")
    );
    b.sync();
    b.save(id, "# Updated on another device");
    b.sync();
    assert!(
        read_page(&initial)
            .text()
            .unwrap()
            .contains("<h1>Updated on another device</h1>")
    );
    a.sync();
    let status = read();
    let mut rotate = create(&status);
    rotate["operation"] = json!("rotate");
    let current = call(&a.app, rotate);
    let replacement = reqwest::Url::parse(current["share"]["url"].as_str().unwrap()).unwrap();
    assert_eq!(read_page(&initial).status().as_u16(), 404);
    assert_eq!(read_page(&replacement).status().as_u16(), 200);
    call(
        &a.app,
        json!({"action":"set_deleted","id":id,"expected_generation":a.get(id)["generation"],"deleted":true}),
    );
    a.sync();
    assert_eq!(read_page(&replacement).status().as_u16(), 404);
    call(
        &a.app,
        json!({"action":"set_deleted","id":id,"expected_generation":a.get(id)["generation"],"deleted":false}),
    );
    a.sync();
    assert!(read()["share"].is_null());
    assert_eq!(read_page(&replacement).status().as_u16(), 404);
    let profile = a.profile();
    call(&a.app, json!({"action":"switch","profile_id":"local"}));
    call(&a.app, json!({"action":"switch","profile_id":profile}));
    assert_eq!(envelope(&a.app, op)["error"]["code"], "SESSION_CHANGED");
}

/// File import, per-note partial trash and restore across two actual HTTP clients.
#[test]
#[ignore = "requires isolated DJHX_SERVER_BIN"]
fn markdown_import_batch_trash_and_undo_converge() {
    use base64::Engine as _;
    let service = Service::new();
    let a = Client::new();
    let b = Client::new();
    let name = format!("batch_{}", &uid()[..8]);
    a.register(&service, &name, &service.url);
    b.login(&name, &service.url);
    a.sync(); // An uninstalled first account cannot write/import yet.
    let content = "# Imported 中文😀\n```rust\nlet x = 1;\n```";
    let imported = call(
        &a.app,
        json!({"action":"import_markdown","profile_id":a.profile(),"filename":"fixture.Md","request_id":uid(),"bytes_base64":base64::prelude::BASE64_STANDARD.encode(content)}),
    );
    let id = imported["id"].as_str().unwrap();
    a.sync();
    b.sync();
    assert_eq!(b.get(id)["content"], content);
    let batch = call(
        &a.app,
        json!({"action":"batch_set_deleted","profile_id":a.profile(),"deleted":true,"items":[{"id":id,"expected_generation":a.get(id)["generation"]},{"id":uid(),"expected_generation":"1"}]}),
    );
    assert_eq!(batch["results"][0]["ok"], true);
    assert_eq!(batch["results"][1]["ok"], false);
    a.sync();
    b.sync();
    assert_eq!(b.get(id)["deleted"], true);
    let restored = call(
        &a.app,
        json!({"action":"batch_set_deleted","profile_id":a.profile(),"deleted":false,"items":[{"id":id,"expected_generation":batch["results"][0]["note"]["generation"]}]}),
    );
    assert_eq!(restored["results"][0]["ok"], true);
    a.sync();
    b.sync();
    assert_eq!(b.get(id)["deleted"], false);
    assert_eq!(b.get(id)["content"], content);
    let b = b.restart();
    assert_eq!(b.get(id)["content"], content);
}

/// PURGE-02/03/05/06 through the actual Go HTTP handler, without a Unix CLI dependency.
#[test]
#[ignore = "requires isolated DJHX_PURGE_TEST_URL and DJHX_PURGE_TEST_INVITE"]
fn permanent_delete_http_conformance() {
    let service = if std::env::var("DJHX_PURGE_TEST_URL").is_err() {
        Some(Service::new())
    } else {
        None
    };
    let url = std::env::var("DJHX_PURGE_TEST_URL")
        .unwrap_or_else(|_| service.as_ref().unwrap().url.clone());
    let invitation = std::env::var("DJHX_PURGE_TEST_INVITE")
        .unwrap_or_else(|_| service.as_ref().unwrap().invitation());
    let a = Client::new();
    let b = Client::new();
    call(
        &a.app,
        json!({"action":"register","server_url":url,"username":"purgeintegration","password":"integration fixture password","device_name":"A","invite_code":invitation}),
    );
    b.login("purgeintegration", &url);
    let n = a.create("permanent deletion fixture");
    let id = n["id"].as_str().unwrap();
    a.sync();
    b.sync();
    let delete = |c: &Client| {
        let n = c.get(id);
        call(
            &c.app,
            json!({"action":"set_deleted","id":id,"expected_generation":n["generation"],"deleted":true}),
        )
    };
    let purge = |c: &Client| {
        let n = c.get(id);
        call(
            &c.app,
            json!({"action":"purge","id":id,"expected_generation":n["generation"]}),
        )
    };
    delete(&a);
    a.sync();
    b.sync();
    assert_eq!(purge(&a)["purge_state"], "pending");
    let a = a.restart();
    assert_eq!(a.get(id)["purge_state"], "pending");
    let bn = b.get(id);
    call(
        &b.app,
        json!({"action":"set_deleted","id":id,"expected_generation":bn["generation"],"deleted":false}),
    );
    b.sync();
    a.sync();
    assert_eq!(a.get(id)["purge_state"], "rejected");
    assert_eq!(a.get(id)["deleted"], false);
    // Queue ordinary deletion and purge together while hidden/offline; resolve in order.
    delete(&a);
    assert_eq!(purge(&a)["purge_state"], "pending");
    a.sync();
    assert_eq!(a.get(id)["purge_state"], "purged");
    // The other device submits an old edit after deletion; it must not become a conflict copy.
    b.save(id, "offline input from old device");
    b.sync();
    assert_eq!(b.get(id)["purge_state"], "purged");
    assert_eq!(b.get(id)["content"], "");
    assert!(b.list(false).is_empty());
    assert!(b.list(true).is_empty());
}
/// Uses a seeded isolated account (51+ current rows), and a separate authorized writer session.
#[test]
#[ignore = "requires DJHX_SERVER_BIN or isolated DJHX_BOOTSTRAP_TEST_URL"]
fn first_sync_hides_partial_pages_cancels_and_chases_real_http() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let mut fixture = None;
    let (url, username, password, writer) = if let Ok(url) =
        std::env::var("DJHX_BOOTSTRAP_TEST_URL")
    {
        (
            url,
            std::env::var("DJHX_BOOTSTRAP_TEST_USER").expect("synthetic fixture user"),
            std::env::var("DJHX_BOOTSTRAP_TEST_PASSWORD").expect("synthetic fixture password"),
            std::env::var("DJHX_BOOTSTRAP_TEST_WRITER").expect("separate fixture device token"),
        )
    } else {
        let mut service = Service::new();
        let seed = Client::new();
        seed.register(&service, "bootstrap_test_fixture", &service.url);
        let writer = seed.token();
        let user = seed.state()["profile"]["user_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let status = wire(&service.url, &writer, "GET", "/v1/sync/status", None);
        for count in [50, 5] {
            let ops = (0..count).map(|_| json!({"op_id":uid(),"note_id":uid(),"base_rev":"0","deleted":false,"content":"Bootstrap fixture revision"})).collect::<Vec<_>>();
            let reply = wire(
                &service.url,
                &writer,
                "POST",
                "/v1/sync/push",
                Some(json!({"epoch":status["epoch"], "ops":ops})),
            );
            assert!(
                reply["results"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|v| v["status"] == "accepted")
            );
        }
        service.stop();
        service.start_with_bootstrap(Some(&user));
        let url = service.url.clone();
        fixture = Some(service);
        (
            url,
            "bootstrap_test_fixture".into(),
            "integration fixture password".into(),
            writer,
        )
    };
    let proxy = LossProxy::new(url.clone());
    let client = Client::new();
    call(
        &client.app,
        json!({"action":"login","server_url":proxy.url,"username":username,"password":password,"device_name":"Core bootstrap QA"}),
    );
    let profile = client.profile();
    assert_eq!(client.state()["sync"]["bootstrap"]["phase"], "preparing");
    proxy.hold_second_bootstrap_page();
    let app = client.app.clone();
    let work = thread::spawn(move || envelope(&app, json!({"action":"sync","wait":true})));
    proxy.wait_for_held_status();
    assert_eq!(client.state()["sync"]["bootstrap"]["phase"], "downloading");
    for request in [
        json!({"action":"list"}),
        json!({"action":"export"}),
        json!({"action":"create","content":"must not write","request_id":uid()}),
    ] {
        assert_eq!(
            envelope(&client.app, request)["error"]["code"],
            "BOOTSTRAP_NOT_READY"
        );
    }
    let staged_search = call(
        &client.app,
        json!({"action":"search_notes","query":"Bootstrap"}),
    );
    assert_eq!(staged_search["hits"], json!([]));
    assert_eq!(staged_search["initializing_profile_ids"], json!([profile]));
    let db = rusqlite::Connection::open(client.space_database(&profile)).unwrap();
    let count = |table: &str| {
        db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| {
            r.get::<_, i64>(0)
        })
        .unwrap()
    };
    assert_eq!(count("bootstrap_notes"), 50);
    assert_eq!(count("notes"), 0);
    assert_eq!(
        call(
            &client.app,
            json!({"action":"cancel_bootstrap","profile_id":profile})
        )["canceled"],
        true
    );
    assert_eq!(count("bootstrap_notes"), 0);
    proxy.release_status();
    work.join().unwrap();
    client.sync();
    assert_eq!(client.state()["sync"]["bootstrap"]["phase"], "paused");
    assert_eq!(count("notes"), 0);

    let status = wire(&url, &writer, "GET", "/v1/sync/status", None);
    assert_eq!(status["capabilities"], json!(["bootstrap_snapshot_v1"]));
    let epoch = status["epoch"].as_str().unwrap();
    let tail = uid();
    let mark = format!("Bootstrap catch-up {}", &tail[..8]);
    let pushed = wire(
        &url,
        &writer,
        "POST",
        "/v1/sync/push",
        Some(
            json!({"epoch":epoch,"ops":[{"op_id":uid(),"note_id":tail,"base_rev":"0","deleted":false,"content":mark}]}),
        ),
    );
    assert_eq!(pushed["results"][0]["status"], "accepted");
    proxy.hold_second_bootstrap_page();
    call(
        &client.app,
        json!({"action":"resume_bootstrap","profile_id":profile}),
    );
    proxy.wait_for_held_status();
    assert_eq!(count("notes"), 0);
    proxy.release_status();
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let state = client.state();
        if state["sync"]["bootstrap"].is_null() {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "bootstrap did not activate: {}",
            state["sync"]
        );
        thread::sleep(Duration::from_millis(30));
    }
    assert_eq!(client.get(&tail)["content"], mark);
    assert_eq!(count("bootstrap_notes"), 0);
    assert_eq!(count("outbox"), 0);
    assert!(count("notes") >= 52);
    assert_eq!(count("notes"), count("note_shadows"));
    let found = call(&client.app, json!({"action":"search_notes","query":mark}));
    assert_eq!(found["hits"][0]["note_id"], tail);
    drop(db);
    let client = client.restart();
    assert!(client.state()["sync"]["bootstrap"].is_null());
    assert_eq!(client.get(&tail)["content"], mark);
    client.sync();
    drop(fixture);
}

#[test]
#[ignore = "requires isolated DJHX_SERVER_BIN"]
fn image_batch_round_trips_in_order_and_transfers_each_digest_once() {
    use base64::Engine as _;
    use djhx_memo_core::attachments::image_references;

    let mut service = Service::new();
    let writer = Client::new();
    writer.register(&service, "batch_images", &service.url);
    writer.sync();
    let user = writer.state()["profile"]["user_id"]
        .as_str()
        .unwrap()
        .to_owned();
    service.stop();
    service.start_with_capabilities(None, false, Some(&user));
    writer.sync();

    let fixtures: Value = serde_json::from_str(include_str!(
        "../../spec/conformance/attachment-images.json"
    ))
    .unwrap();
    let input = |i: usize| {
        base64::engine::general_purpose::STANDARD
            .decode(fixtures["cases"][i]["bytes_base64"].as_str().unwrap())
            .unwrap()
    };
    let (png, jpg) = (input(0), input(1));
    let anchor = |client: &Client| {
        call(
            &client.app,
            json!({"action":"attachment_editor_anchor","profile_id":client.profile()}),
        )["selection_revision"]
            .clone()
    };
    let request = json!({"profile_id":writer.profile(),"selection_revision":anchor(&writer),
        "request_id":uid(),"source":"","start":0,"end":0})
    .to_string();
    let response: Value = serde_json::from_str(
        &writer
            .app
            .insert_local_images_from(&request, vec![&png[..], &jpg[..], &png[..]]),
    )
    .unwrap();
    assert_eq!(response["ok"], true);
    assert_eq!(writer.state()["attachments"]["uploads"], 2);
    let note = &response["data"]["note"];
    let writer = writer.restart();
    writer.sync();
    call(&writer.app, json!({"action":"foreground","active":true}));
    let deadline = Instant::now() + Duration::from_secs(10);
    while writer.state()["attachments"]["uploads"] != 0 {
        assert!(
            Instant::now() < deadline,
            "image batch did not finish uploading"
        );
        thread::sleep(Duration::from_millis(50));
    }

    let reader = Client::new();
    reader.login("batch_images", &service.url);
    reader.sync();
    call(&reader.app, json!({"action":"foreground","active":true}));
    let saved = reader.get(note["id"].as_str().unwrap());
    assert!(saved["content"] == note["content"]);
    let refs = image_references(saved["content"].as_str().unwrap()).unwrap();
    assert_eq!(refs.len(), 3);
    assert_eq!(refs[0].digest, refs[2].digest);
    assert_ne!(refs[0].digest, refs[1].digest);
    for image in &refs[..2] {
        let lookup = json!({"profile_id":reader.profile(),"selection_revision":anchor(&reader),
             "id":saved["id"],"expected_generation":saved["generation"],"digest":image.digest});
        let deadline = Instant::now() + Duration::from_secs(10);
        let object = loop {
            if let Ok(object) = reader.app.read_local_image(lookup.to_string()) {
                break object;
            }
            assert!(
                Instant::now() < deadline,
                "image batch did not finish downloading"
            );
            thread::sleep(Duration::from_millis(50));
        };
        assert_eq!(
            format!(
                "{:x}",
                <sha2::Sha256 as sha2::Digest>::digest(&object.bytes)
            ),
            image.digest
        );
    }
}

#[test]
#[ignore = "requires DJHX_SERVER_BIN; exercises Linux private objects and both real bootstrap routes"]
fn account_attachments_resume_and_wait_for_both_bootstrap_publications() {
    use base64::Engine as _;
    use djhx_memo_core::attachments::image_references;

    let mut service = Service::new();
    let cases = [
        ("attachments_snapshot", true),
        ("attachments_staged_pull", false),
    ];
    let writers: Vec<_> = cases
        .iter()
        .map(|(name, _)| {
            let writer = Client::new();
            writer.register(&service, name, &service.url);
            writer.sync();
            assert_eq!(writer.state()["attachments"]["insert"], false);
            writer
        })
        .collect();
    let users: Vec<String> = writers
        .iter()
        .map(|writer| {
            writer.state()["profile"]["user_id"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect();
    service.stop();
    service.start_with_capabilities(Some(&users[0]), true, Some(&users.join(",")));
    let fixture: Value = serde_json::from_str(include_str!(
        "../../spec/conformance/attachment-images.json"
    ))
    .unwrap();
    let pixels = base64::engine::general_purpose::STANDARD
        .decode(fixture["cases"][0]["bytes_base64"].as_str().unwrap())
        .unwrap();

    let until = |condition: &mut dyn FnMut() -> bool| {
        let deadline = Instant::now() + Duration::from_secs(6);
        while !condition() {
            assert!(
                Instant::now() < deadline,
                "durable attachment did not advance"
            );
            thread::sleep(Duration::from_millis(40));
        }
    };

    for ((name, snapshot), writer) in cases.into_iter().zip(writers) {
        writer.sync();
        assert_eq!(writer.state()["attachments"]["insert"], true);
        assert!(writer.state()["share_session"].is_string());
        let profile = writer.profile();
        let anchor = call(
            &writer.app,
            json!({"action":"attachment_editor_anchor","profile_id":profile}),
        );
        let image = serde_json::from_str::<Value>(
            &writer.app.insert_local_image_from(
                &json!({"profile_id":profile,"selection_revision":anchor["selection_revision"],
                "request_id":uid(),"source":"Fixture image","start":13,"end":13})
                .to_string(),
                pixels.as_slice(),
            ),
        )
        .unwrap();
        assert_eq!(image["ok"], true, "synthetic image insert failed: {image}");
        let note = image["data"]["note"]["id"].as_str().unwrap().to_owned();
        let digest = image_references(image["data"]["note"]["content"].as_str().unwrap())
            .unwrap()
            .remove(0)
            .digest;
        assert_eq!(writer.state()["attachments"]["uploads"], 1);
        assert!(
            writer
                .root
                .0
                .join(format!("data/spaces/{profile}/attachments"))
                .is_dir()
        );
        let local = writer.state()["profiles"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["kind"] == "local")
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!(
            std::fs::read_dir(
                writer
                    .root
                    .0
                    .join(format!("data/spaces/{local}/attachments"))
            )
            .unwrap()
            .count(),
            0
        );
        let writer = writer.restart();
        assert_eq!(writer.state()["attachments"]["uploads"], 1);
        writer.sync();
        call(&writer.app, json!({"action":"foreground","active":true}));
        until(&mut || writer.state()["attachments"]["uploads"] == 0);

        let token = writer.token();
        let epoch = wire(&service.url, &token, "GET", "/v1/sync/status", None)["epoch"].clone();
        let obsolete = "00000000-0000-4000-8000-000000000001".to_owned();
        let historical = "1".repeat(64);
        let mut rows = vec![
            json!({"op_id":uid(),"note_id":obsolete,"base_rev":"0","deleted":false,
            "content":format!("![obsolete](djhx:attachment/sha256/{historical})")}),
        ];
        rows.extend((0..49).map(|_| {
            json!({"op_id":uid(),"note_id":uid(),"base_rev":"0",
            "deleted":false,"content":"Synthetic image bootstrap fixture"})
        }));
        let push_fixture = |ops| {
            let reply = wire(
                &service.url,
                &token,
                "POST",
                "/v1/sync/push",
                Some(json!({"epoch":epoch,"ops":ops})),
            );
            assert!(
                reply["results"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|v| v["status"] == "accepted")
            );
        };
        let remove_image = || {
            push_fixture(vec![
                json!({"op_id":uid(),"note_id":obsolete,"base_rev":"1",
                "deleted":false,"content":"Image removed before publication"}),
            ]);
        };
        push_fixture(rows);
        if !snapshot {
            remove_image();
        }

        let proxy = LossProxy::new(service.url.clone());
        let reader = Client::new();
        reader.login(name, &proxy.url);
        let target = reader.profile();
        if snapshot {
            proxy.hold_second_bootstrap_page()
        } else {
            proxy.hold_second_pull_page()
        }
        let core = reader.app.clone();
        let syncing = thread::spawn(move || envelope(&core, json!({"action":"sync","wait":true})));
        proxy.wait_for_held_status();
        assert_eq!(
            reader.state()["sync"]["bootstrap"]["mode"],
            if snapshot { "snapshot" } else { "legacy_pull" }
        );
        let db = rusqlite::Connection::open(reader.space_database(&target)).unwrap();
        let count = |table: &str| {
            db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap()
        };
        assert!(count("bootstrap_notes") >= 49);
        let staged: String = db
            .query_row(
                "SELECT projection FROM bootstrap_notes WHERE id=?1",
                [&obsolete],
                |r| r.get(0),
            )
            .unwrap();
        assert!(staged.contains(&historical));
        assert_eq!(count("notes"), 0);
        assert_eq!(count("attachment_transfers"), 0);
        assert_eq!(
            envelope(
                &reader.app,
                json!({"action":"attachment_editor_anchor","profile_id":target})
            )["error"]["code"],
            "BOOTSTRAP_NOT_READY"
        );
        call(&reader.app, json!({"action":"foreground","active":true}));
        thread::sleep(Duration::from_millis(700));
        assert_eq!(proxy.control.attachment_requests.load(Ordering::SeqCst), 0);
        if snapshot {
            remove_image();
        }
        proxy.release_status();
        syncing.join().unwrap();
        until(&mut || reader.state()["sync"]["bootstrap"].is_null());
        assert_eq!(
            reader.get(&obsolete)["content"],
            "Image removed before publication"
        );
        assert_eq!(count("note_attachment_refs"), 1);
        assert_eq!(count("bootstrap_notes"), 0);
        assert_eq!(proxy.control.attachment_requests.load(Ordering::SeqCst), 0);
        let confirmed = reader.get(&note);
        let anchor = call(
            &reader.app,
            json!({"action":"attachment_editor_anchor","profile_id":target}),
        );
        let request = json!({"profile_id":target,"selection_revision":anchor["selection_revision"],
            "id":note,"expected_generation":confirmed["generation"]})
        .to_string();
        let nodes = reader.app.prepare_local_preview(&request).unwrap();
        let grant = nodes[0].object.as_ref().unwrap();
        let original_token = reader.token();
        if snapshot {
            proxy
                .control
                .bare_attachment_401
                .store(true, Ordering::SeqCst);
        } else {
            proxy
                .control
                .absent_attachment_once
                .store(true, Ordering::SeqCst);
        }
        assert!(reader.app.read_preview_object(grant).is_err());
        until(&mut || reader.state()["attachments"]["stalled"] == 1);
        assert_eq!(reader.token(), original_token);
        assert_eq!(count("attachment_objects"), 0);
        assert_eq!(
            count("attachment_observations"),
            if snapshot { 0 } else { 1 }
        );
        until(&mut || count("attachment_objects") == 1);
        let nodes = reader.app.prepare_local_preview(&request).unwrap();
        let bytes = reader
            .app
            .read_preview_object(nodes[0].object.as_ref().unwrap())
            .unwrap()
            .bytes;
        let filename = reader
            .root
            .0
            .join(format!("data/spaces/{target}/attachments"));
        assert!(filename.is_dir());
        assert_eq!(count("attachment_transfers"), 0);
        assert_eq!(
            format!("{:x}", <sha2::Sha256 as sha2::Digest>::digest(&bytes)),
            digest
        );
        assert_eq!(proxy.control.attachment_requests.load(Ordering::SeqCst), 2);
        assert_eq!(
            db.query_row(
                "SELECT present FROM attachment_observations WHERE digest=?1",
                [&digest],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            1
        );

        if snapshot {
            writer.sync();
            let binding = writer.state()["share_session"].clone();
            let revision = writer.get(&note)["generation"].clone();
            let state = call(
                &writer.app,
                json!({"action":"share_get","profile_id":profile,
                "share_session": binding,"note_id":note,"expected_generation":revision}),
            );
            let share = call(
                &writer.app,
                json!({"action":"share_write","profile_id":profile,
                "share_session":binding,"note_id":note,"operation":"create","request_id":uid(),
                "expected_version":state["version"], "expected_note_rev":state["note_rev"],
                "expected_generation":revision, "expires_in":86400}),
            );
            let public = reqwest::Url::parse(share["share"]["url"].as_str().unwrap()).unwrap();
            let response =
                reqwest::blocking::get(format!("{}{}", service.url, public.path())).unwrap();
            assert_eq!(response.status().as_u16(), 200);
            let markup = response.text().unwrap();
            assert!(markup.contains("Fixture image"));
            assert!(!markup.contains(&digest) && !markup.contains("/v1/attachments/"));
            // New grants publish an opaque, note-scoped URL, never a private object address.
            let src = markup
                .split_once("<img ")
                .unwrap()
                .1
                .split_once("src=\"")
                .unwrap()
                .1
                .split('"')
                .next()
                .unwrap();
            let handle = src.strip_prefix(&format!("{}/i/", public.path())).unwrap();
            assert_eq!(handle.len(), 32);
            assert!(handle.bytes().all(|b| b.is_ascii_hexdigit()));
            let image = reqwest::blocking::get(format!("{}{src}", service.url)).unwrap();
            assert_eq!(image.status().as_u16(), 200);
            assert_eq!(image.bytes().unwrap().as_ref(), bytes.as_slice());

            let other_reader = Client::new();
            other_reader.login(name, &proxy.url);
            other_reader.sync();
            until(&mut || other_reader.state()["sync"]["bootstrap"].is_null());
            let target = other_reader.profile();
            let anchor = call(
                &other_reader.app,
                json!({"action":"attachment_editor_anchor","profile_id":target}),
            );
            let request =
                json!({"profile_id":target,"selection_revision":anchor["selection_revision"],
                "id":note,"expected_generation":other_reader.get(&note)["generation"]})
                .to_string();
            let nodes = other_reader.app.prepare_local_preview(&request).unwrap();
            proxy
                .control
                .corrupt_attachment_once
                .store(true, Ordering::SeqCst);
            assert!(
                other_reader
                    .app
                    .read_preview_object(nodes[0].object.as_ref().unwrap())
                    .is_err()
            );
            call(
                &other_reader.app,
                json!({"action":"foreground","active":true}),
            );
            until(&mut || other_reader.state()["attachments"]["stalled"] == 1);
            let private = rusqlite::Connection::open(other_reader.space_database(&target)).unwrap();
            assert_eq!(
                private
                    .query_row("SELECT count(*) FROM attachment_objects", [], |r| r
                        .get::<_, i64>(0))
                    .unwrap(),
                0
            );
            let requested = proxy.control.attachment_requests.load(Ordering::SeqCst);
            call(
                &other_reader.app,
                json!({"action":"attachment_retry_downloads","profile_id":target}),
            );
            thread::sleep(Duration::from_millis(700));
            assert_eq!(
                proxy.control.attachment_requests.load(Ordering::SeqCst),
                requested
            );
        }
    }
}

struct Temporary(PathBuf);
impl Temporary {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("djhx-core-integration-{}", uid()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}
impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
#[derive(Clone, Default)]
struct Credentials {
    tokens: Arc<Mutex<HashMap<String, String>>>,
    ignore_remove: Arc<AtomicBool>,
}
impl CredentialStore for Credentials {
    fn load(&self, id: String) -> Option<String> {
        self.tokens.lock().unwrap().get(&id).cloned()
    }
    fn save(&self, id: String, token: String) -> bool {
        self.tokens.lock().unwrap().insert(id, token);
        true
    }
    fn remove(&self, id: String) {
        if !self.ignore_remove.load(Ordering::SeqCst) {
            self.tokens.lock().unwrap().remove(&id);
        }
    }
}
struct Service {
    binary: PathBuf,
    root: Temporary,
    url: String,
    port: u16,
    child: Option<Child>,
    web_enabled: bool,
}
impl Service {
    fn new() -> Self {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let binary = PathBuf::from(
            std::env::var("DJHX_SERVER_BIN").expect("set DJHX_SERVER_BIN to the built Go service"),
        );
        assert!(
            binary.is_absolute() && binary.is_file(),
            "DJHX_SERVER_BIN must be an existing absolute path"
        );
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let mut service = Self {
            binary,
            root: Temporary::new(),
            url: format!("http://127.0.0.1:{port}"),
            port,
            child: None,
            web_enabled: false,
        };
        service.start();
        service
    }
    fn cli(&self, action: &str, extra: &[&str]) -> String {
        let result = Command::new(&self.binary)
            .arg(action)
            .arg("--db")
            .arg(self.root.0.join("db/memo.db"))
            .arg("--epoch-file")
            .arg(self.root.0.join("runtime/epoch"))
            .args(extra)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "administrative command {action} failed: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        String::from_utf8(result.stdout).unwrap()
    }
    fn invitation(&self) -> String {
        self.cli("invite-create", &[])
            .lines()
            .find_map(|s| s.strip_prefix("invite_code="))
            .unwrap()
            .to_owned()
    }
    fn start(&mut self) {
        self.start_with_bootstrap(None);
    }
    fn start_with_bootstrap(&mut self, pilot_user: Option<&str>) {
        self.start_with_options(pilot_user, false);
    }
    fn start_with_options(&mut self, pilot_user: Option<&str>, sharing: bool) {
        self.start_with_capabilities(pilot_user, sharing, None);
    }
    fn start_with_capabilities(
        &mut self,
        pilot_user: Option<&str>,
        sharing: bool,
        attachments: Option<&str>,
    ) {
        let mut command = Command::new(&self.binary);
        let child = command
            .arg("serve")
            .arg("--dev-http")
            .arg("--listen")
            .arg(format!("127.0.0.1:{}", self.port))
            .arg("--db")
            .arg(self.root.0.join("db/memo.db"))
            .arg("--epoch-file")
            .arg(self.root.0.join("runtime/epoch"))
            .args(["--register-attempts", "1000", "--login-failures", "1000"])
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if let Some(user) = pilot_user {
            child
                .arg("--bootstrap-dir")
                .arg(self.root.0.join("jobs"))
                .args(["--bootstrap-users", user]);
        }
        if sharing {
            child.args(["--share-origin", "https://shares.example.test"]);
        }
        if let Some(users) = attachments {
            child
                .arg("--attachments-dir")
                .arg(self.root.0.join("attachments"))
                .args(["--attachments-users", users, "--attachments-uploads"]);
        }
        if self.web_enabled {
            child.arg("--web-origin").arg(&self.url);
        }
        let child = child.spawn().unwrap();
        self.child = Some(child);
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if reqwest::blocking::get(format!("{}/healthz", self.url))
                .is_ok_and(|r| r.status().is_success())
            {
                return;
            }
            assert!(
                self.child.as_mut().unwrap().try_wait().unwrap().is_none(),
                "Go service exited during startup"
            );
            thread::sleep(Duration::from_millis(20));
        }
        panic!("Go service did not become healthy");
    }
    fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
    fn backup(&self) -> PathBuf {
        let path = self.root.0.join(format!("snapshot-{}.db", uid()));
        self.cli("backup", &["--output", path.to_str().unwrap()]);
        path
    }
    fn restore(&mut self, snapshot: &Path) {
        self.stop();
        let dbdir = self.root.0.join("db");
        std::fs::rename(&dbdir, self.root.0.join(format!("preserved-{}", uid()))).unwrap();
        std::fs::create_dir_all(&dbdir).unwrap();
        std::fs::copy(snapshot, dbdir.join("memo.db")).unwrap();
        self.cli("epoch-rotate", &[]);
        self.start();
    }
}
impl Drop for Service {
    fn drop(&mut self) {
        self.stop();
    }
}

#[test]
#[ignore = "requires DJHX_SERVER_BIN; exercises the actual browser API and Rust core"]
fn browser_and_core_edit_the_same_account() {
    let mut service = Service::new();
    service.stop();
    service.web_enabled = true;
    service.start();
    let native = Client::new();
    native.register(&service, "web_core_fixture", &service.url);
    let native_note = native.create("# Rust core\n\n初始内容");
    let note_id = native_note["id"].as_str().unwrap();
    native.sync();

    let http = reqwest::blocking::Client::new();
    let login = http
        .post(format!("{}/web-api/login", service.url))
        .header("Origin", &service.url)
        .json(&json!({
            "username":"web_core_fixture", "password":"integration fixture password",
            "device_name":"Browser fixture", "device_id":uid(),
        }))
        .send()
        .unwrap()
        .error_for_status()
        .unwrap();
    let cookie = login.headers()["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned();
    let session: Value = login.json().unwrap();
    assert!(session.get("token").is_none());
    let tag = session["session_tag"].as_str().unwrap();
    let read = || -> Value {
        http.get(format!("{}/web-api/notes/{note_id}", service.url))
            .header("Cookie", &cookie)
            .header("X-Memo-Web-Session", tag)
            .send()
            .unwrap()
            .error_for_status()
            .unwrap()
            .json()
            .unwrap()
    };
    let write =
        |rev: &Value, source: &str| -> Value {
            http.post(format!("{}/web-api/v1/sync/push", service.url))
            .header("Cookie", &cookie).header("Origin", &service.url)
            .header("X-Memo-Web-Session", tag).header("X-Memo-Protocol", "2")
            .json(&json!({"epoch":session["epoch"], "ops":[{
                "op_id":uid(), "note_id":note_id, "base_rev":rev, "content":source, "deleted":false,
            }]}))
            .send().unwrap().error_for_status().unwrap().json().unwrap()
        };
    let seen = read();
    assert_eq!(seen["content"], "# Rust core\n\n初始内容");
    let accepted = write(&seen["rev"], "# Browser\n\n已提交");
    assert_eq!(accepted["results"][0]["status"], "accepted");
    native.sync();
    assert_eq!(native.get(note_id)["content"], "# Browser\n\n已提交");
    native.save(note_id, "# Rust core\n\n另一端的版本");
    native.sync();

    let concurrent = write(&accepted["results"][0]["rev"], "# Browser\n\n并发草稿");
    assert_eq!(concurrent["results"][0]["status"], "conflict");
    assert_eq!(read()["content"], "# Rust core\n\n另一端的版本");
    native.sync();
    let copy_id = concurrent["results"][0]["conflict_note_id"]
        .as_str()
        .unwrap();
    assert_eq!(native.get(copy_id)["content"], "# Browser\n\n并发草稿");
}

struct Client {
    root: Temporary,
    credentials: Credentials,
    app: Arc<MemoApp>,
}
impl Client {
    fn new() -> Self {
        let root = Temporary::new();
        let credentials = Credentials::default();
        let app = MemoApp::new(
            root.0.to_str().unwrap().into(),
            Box::new(credentials.clone()),
            true,
        )
        .unwrap();
        call(&app, json!({"action":"foreground","active":false}));
        Self {
            root,
            credentials,
            app,
        }
    }
    fn restart(self) -> Self {
        let Self {
            root,
            credentials,
            app,
        } = self;
        drop(app);
        let app = MemoApp::new(
            root.0.to_str().unwrap().into(),
            Box::new(credentials.clone()),
            true,
        )
        .unwrap();
        call(&app, json!({"action":"foreground","active":false}));
        Self {
            root,
            credentials,
            app,
        }
    }
    fn register(&self, service: &Service, name: &str, server: &str) {
        call(
            &self.app,
            json!({"action":"register","server_url":server,"username":name,"password":"integration fixture password","device_name":"Fixture A","invite_code":service.invitation()}),
        );
    }
    fn login(&self, name: &str, server: &str) {
        call(
            &self.app,
            json!({"action":"login","server_url":server,"username":name,"password":"integration fixture password","device_name":"Fixture B"}),
        );
    }
    fn state(&self) -> Value {
        call(&self.app, json!({"action":"state"}))
    }
    fn profile(&self) -> String {
        self.state()["profile"]["id"].as_str().unwrap().into()
    }
    fn token(&self) -> String {
        let state = std::fs::read(self.root.0.join("state/device-state.json")).unwrap();
        let device: Value = serde_json::from_slice(&state).unwrap();
        let profile = self.profile();
        let key = device["bindings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|binding| binding["profile_id"] == profile)
            .unwrap()["credential_ref"]
            .as_str()
            .unwrap();
        self.credentials.load(key.to_owned()).unwrap()
    }
    fn space_database(&self, profile: &str) -> PathBuf {
        self.root
            .0
            .join("data")
            .join("spaces")
            .join(profile)
            .join("notes.sqlite")
    }
    fn sync(&self) {
        let result = call(&self.app, json!({"action":"sync","wait":true}));
        assert!(result["error"].is_null(), "sync status error: {result}");
    }
    fn create(&self, content: &str) -> Value {
        if self.state()["sync"]["bootstrap"].is_object() {
            self.sync(); // Business scenarios start after first account activation.
        }
        call(
            &self.app,
            json!({"action":"create","profile_id":self.profile(),"request_id":uid(),"content":content}),
        )
    }
    fn get(&self, id: &str) -> Value {
        call(
            &self.app,
            json!({"action":"get","profile_id":self.profile(),"id":id}),
        )
    }
    fn save(&self, id: &str, content: &str) -> Value {
        let note = self.get(id);
        call(
            &self.app,
            json!({"action":"save","profile_id":self.profile(),"id":id,"expected_generation":note["generation"],"content":content}),
        )
    }
    fn list(&self, deleted: bool) -> Vec<Value> {
        call(
            &self.app,
            json!({"action":"list","profile_id":self.profile(),"deleted":deleted}),
        )
        .as_array()
        .unwrap()
        .clone()
    }
}
fn envelope(app: &MemoApp, request: Value) -> Value {
    serde_json::from_str(&app.invoke(request.to_string())).unwrap()
}
fn sync_error(result: &Value) -> &Value {
    let error = if result["ok"] == true {
        &result["data"]["error"]
    } else {
        &result["error"]
    };
    assert!(
        error["code"].is_string(),
        "synchronization unexpectedly succeeded: {result}"
    );
    error
}
fn call(app: &MemoApp, request: Value) -> Value {
    let action = request["action"].clone();
    let result = envelope(app, request);
    assert_eq!(
        result["ok"], true,
        "bridge action {action} failed: {result}"
    );
    result["data"].clone()
}
fn wire(server: &str, token: &str, method: &str, path: &str, body: Option<Value>) -> Value {
    let client = reqwest::blocking::Client::new();
    let request = client
        .request(method.parse().unwrap(), format!("{server}{path}"))
        .bearer_auth(token)
        .header("X-Memo-Protocol", "2");
    let response = if let Some(body) = body {
        request.json(&body)
    } else {
        request
    }
    .send()
    .unwrap();
    assert!(
        response.status().is_success(),
        "wire request {method} {path} failed ({})",
        response.status()
    );
    if response.status().as_u16() == 204 {
        Value::Null
    } else {
        response.json().unwrap()
    }
}

#[derive(Default)]
struct StatusGate {
    waiting: bool,
    released: bool,
}
#[derive(Default)]
struct ProxyControl {
    drop_push: AtomicBool,
    hold_status: AtomicBool,
    hold_bootstrap_tail: AtomicBool,
    hold_pull_tail: AtomicBool,
    attachment_requests: AtomicUsize,
    bare_attachment_401: AtomicBool,
    absent_attachment_once: AtomicBool,
    corrupt_attachment_once: AtomicBool,
    status_gate: Mutex<StatusGate>,
    status_cv: Condvar,
    captured: Mutex<Option<Value>>,
    captured_cv: Condvar,
}
struct LossProxy {
    url: String,
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
    control: Arc<ProxyControl>,
}
impl LossProxy {
    fn new(upstream: String) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let stop = Arc::new(AtomicBool::new(false));
        let control = Arc::new(ProxyControl::default());
        let child_stop = stop.clone();
        let child_control = control.clone();
        let thread = thread::spawn(move || {
            while !child_stop.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let upstream = upstream.clone();
                        let control = child_control.clone();
                        thread::spawn(move || proxy_request(stream, &upstream, &control));
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5))
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            url,
            stop,
            thread: Some(thread),
            control,
        }
    }
    fn drop_next_push(&self) {
        *self.control.captured.lock().unwrap() = None;
        self.control.drop_push.store(true, Ordering::SeqCst);
    }
    fn hold_next_status(&self) {
        *self.control.status_gate.lock().unwrap() = StatusGate::default();
        self.control.hold_status.store(true, Ordering::SeqCst);
    }
    fn hold_second_bootstrap_page(&self) {
        *self.control.status_gate.lock().unwrap() = StatusGate::default();
        self.control
            .hold_bootstrap_tail
            .store(true, Ordering::SeqCst);
    }
    fn hold_second_pull_page(&self) {
        *self.control.status_gate.lock().unwrap() = StatusGate::default();
        self.control.hold_pull_tail.store(true, Ordering::SeqCst);
    }
    fn wait_for_held_status(&self) {
        let gate = self.control.status_gate.lock().unwrap();
        let (_gate, result) = self
            .control
            .status_cv
            .wait_timeout_while(gate, Duration::from_secs(5), |gate| !gate.waiting)
            .unwrap();
        assert!(
            !result.timed_out(),
            "proxy never intercepted the old credential status request"
        );
    }
    fn release_status(&self) {
        self.control.status_gate.lock().unwrap().released = true;
        self.control.status_cv.notify_all();
    }
    fn captured(&self) -> Value {
        let guard = self.control.captured.lock().unwrap();
        let (guard, result) = self
            .control
            .captured_cv
            .wait_timeout_while(guard, Duration::from_secs(5), |g| g.is_none())
            .unwrap();
        assert!(
            !result.timed_out(),
            "proxy did not capture committed Push response"
        );
        guard.clone().unwrap()
    }
}
impl Drop for LossProxy {
    fn drop(&mut self) {
        self.release_status();
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }
}
fn proxy_request(mut stream: TcpStream, upstream: &str, control: &ProxyControl) {
    // The listener polls for shutdown. Accepted sockets on Windows may inherit its nonblocking mode.
    stream.set_nonblocking(false).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut reader = BufReader::new(&mut stream);
    let mut first = String::new();
    if reader.read_line(&mut first).is_err() {
        return;
    }
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("GET");
    let path = parts.next().unwrap_or("/");
    if path.starts_with("/v1/attachments/") {
        control.attachment_requests.fetch_add(1, Ordering::SeqCst);
    }
    let mut headers = HashMap::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).is_err() {
            return;
        }
        if line == "\r\n" || line.is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.to_ascii_lowercase(), v.trim().to_owned());
        }
    }
    let size = headers
        .get("content-length")
        .and_then(|n| n.parse::<usize>().ok())
        .unwrap_or(0);
    if size > 8 * 1024 * 1024 {
        return;
    }
    let mut body = vec![0; size];
    if reader.read_exact(&mut body).is_err() {
        return;
    }
    drop(reader);
    let object_get = method == "GET" && path.starts_with("/v1/attachments/sha256/");
    if object_get && control.bare_attachment_401.swap(false, Ordering::SeqCst) {
        let _ = stream.write_all(
            b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
        return;
    }
    if object_get && control.absent_attachment_once.swap(false, Ordering::SeqCst) {
        let body = br#"{"error":{"code":"NOT_FOUND","retryable":false}}"#;
        let header = format!(
            "HTTP/1.1 404 Not Found\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let _ = stream.write_all(header.as_bytes());
        let _ = stream.write_all(body);
        return;
    }
    if method == "GET"
        && ((path == "/v1/sync/status" && control.hold_status.swap(false, Ordering::SeqCst))
            || (path.starts_with("/v1/sync/bootstrap/")
                && path.contains("/pages/1?")
                && control.hold_bootstrap_tail.swap(false, Ordering::SeqCst))
            || (path.starts_with("/v1/sync/pull?")
                && path.contains("&cursor=50&")
                && control.hold_pull_tail.swap(false, Ordering::SeqCst)))
    {
        let mut gate = control.status_gate.lock().unwrap();
        gate.waiting = true;
        control.status_cv.notify_all();
        let (_gate, result) = control
            .status_cv
            .wait_timeout_while(gate, Duration::from_secs(10), |gate| !gate.released)
            .unwrap();
        if result.timed_out() {
            return;
        }
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .unwrap();
    let mut request = client.request(method.parse().unwrap(), format!("{upstream}{path}"));
    for key in [
        "authorization",
        "content-type",
        "accept",
        "x-memo-protocol",
        "x-memo-epoch",
        "content-length",
    ] {
        if let Some(value) = headers.get(key) {
            request = request.header(key, value);
        }
    }
    let Ok(response) = request.body(body).send() else {
        return;
    };
    let status = response.status();
    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|s| s.to_str().ok())
        .unwrap_or("application/json")
        .to_owned();
    let forwarded = [
        "X-Memo-Epoch",
        "X-Attachment-Width",
        "X-Attachment-Height",
        "X-Memo-Error-Code",
        "X-Memo-Error-Retryable",
        "Retry-After",
    ]
    .into_iter()
    .filter_map(|key| {
        Some(format!(
            "{key}: {}\r\n",
            response.headers().get(key)?.to_str().ok()?
        ))
    })
    .collect::<String>();
    let head_length = response
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<usize>().ok());
    let Ok(bytes) = response.bytes() else {
        return;
    };
    let mut bytes = bytes.to_vec();
    if object_get
        && status.is_success()
        && !bytes.is_empty()
        && control
            .corrupt_attachment_once
            .swap(false, Ordering::SeqCst)
    {
        bytes[0] ^= 1;
    }
    if method == "POST"
        && path == "/v1/sync/push"
        && status.is_success()
        && control.drop_push.swap(false, Ordering::SeqCst)
    {
        *control.captured.lock().unwrap() = Some(serde_json::from_slice(&bytes).unwrap());
        control.captured_cv.notify_all();
        return;
    }
    let header = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\n{forwarded}Connection: close\r\n\r\n",
        status.as_u16(),
        status.canonical_reason().unwrap_or("Response"),
        content_type,
        if method == "HEAD" {
            head_length.unwrap_or(0)
        } else {
            bytes.len()
        }
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(&bytes);
}

#[test]
#[ignore = "requires DJHX_SERVER_BIN; starts the actual Go service"]
fn shared_fixtures_over_real_http() {
    let service = Service::new();
    let suite: Value =
        serde_json::from_str(include_str!("../../spec/conformance/fixtures.json")).unwrap();
    assert_eq!(suite["schema_version"], 1);
    assert!(suite["cases"].as_array().unwrap().len() >= 11);
    for (index, case) in suite["cases"].as_array().unwrap().iter().enumerate() {
        let client = Client::new();
        let username = format!("fixture_{index}");
        client.register(&service, &username, &service.url);
        let token_a = client.token();
        let session_b:Value=reqwest::blocking::Client::new().post(format!("{}/v1/auth/login",service.url)).json(&json!({"username":username,"password":"integration fixture password","device_id":uid(),"device_name":"Fixture B"})).send().unwrap().json().unwrap();
        let token_b = session_b["token"].as_str().expect("fixture B login");
        let epoch = wire(&service.url, &token_a, "GET", "/v1/sync/status", None)["epoch"]
            .as_str()
            .unwrap()
            .to_owned();
        let mut symbols = HashMap::<String, String>::new();
        for initial in case["initial"].as_array().unwrap() {
            let note = symbols
                .entry(initial["note"].as_str().unwrap().into())
                .or_insert_with(uid)
                .clone();
            assert_eq!(
                initial["rev"], "1",
                "integration seeder expects initial revision one"
            );
            let result = wire(
                &service.url,
                &token_a,
                "POST",
                "/v1/sync/push",
                Some(
                    json!({"epoch":epoch,"ops":[{"op_id":uid(),"note_id":note,"base_rev":"0","content":initial["content"],"deleted":initial["deleted"]}]}),
                ),
            );
            assert_eq!(result["results"][0]["status"], "accepted");
        }
        for operation in case["ops"].as_array().unwrap() {
            let op = symbols
                .entry(operation["op"].as_str().unwrap().into())
                .or_insert_with(uid)
                .clone();
            let note = symbols
                .entry(operation["note"].as_str().unwrap().into())
                .or_insert_with(uid)
                .clone();
            let token = if operation["device"] == "B" {
                token_b
            } else {
                &token_a
            };
            let response = wire(
                &service.url,
                token,
                "POST",
                "/v1/sync/push",
                Some(
                    json!({"epoch":epoch,"ops":[{"op_id":op,"note_id":note,"base_rev":operation["base_rev"],"content":operation["content"],"deleted":operation["deleted"]}]}),
                ),
            );
            let result = &response["results"][0];
            let expected = &operation["expect"];
            assert_eq!(
                result["status"], expected["status"],
                "case {}",
                case["case_id"]
            );
            for key in ["rev", "seq", "conflict_rev", "conflict_seq"] {
                if !expected[key].is_null() {
                    assert_eq!(
                        result[key], expected[key],
                        "{} field {key}",
                        case["case_id"]
                    );
                }
            }
            if !expected["code"].is_null() {
                assert_eq!(result["error"]["code"], expected["code"]);
            }
            if let Some(alias) = expected["conflict_note"].as_str() {
                symbols.insert(
                    alias.into(),
                    result["conflict_note_id"].as_str().unwrap().into(),
                );
            }
        }
        client.sync();
        let active = client.list(false);
        let deleted = client.list(true);
        assert_eq!(
            active.len() + deleted.len(),
            case["expect"]["notes"].as_array().unwrap().len()
        );
        for expected in case["expect"]["notes"].as_array().unwrap() {
            let id = &symbols[expected["note"].as_str().unwrap()];
            let actual = client.get(id);
            assert_eq!(
                actual["content"], expected["content"],
                "{} note content",
                case["case_id"]
            );
            assert_eq!(actual["deleted"], expected["deleted"]);
            assert_eq!(actual["sync_state"], "synced");
        }
        let head = wire(&service.url, &token_a, "GET", "/v1/sync/status", None);
        assert_eq!(head["head_seq"], case["expect"]["head_seq"]);
    }
}

#[test]
#[ignore = "requires DJHX_SERVER_BIN; starts the actual Go service"]
fn offline_conflicts_response_loss_and_epoch_recovery() {
    let mut service = Service::new();
    let a = Client::new();
    let b = Client::new();
    a.register(&service, "integration_user", &service.url);
    b.login("integration_user", &service.url);
    let note = a.create("初始");
    let id = note["id"].as_str().unwrap();
    a.sync();
    b.sync();
    a.save(id, "甲");
    b.save(id, "乙");
    a.sync();
    b.sync();
    a.sync();
    assert_eq!(a.get(id)["content"], "甲");
    assert!(
        a.list(false)
            .iter()
            .any(|n| n["content"] == "乙" && n["conflict"]["reason"] == "stale_edit")
    );
    let original = b.get(id);
    call(
        &a.app,
        json!({"action":"set_deleted","profile_id":a.profile(),"id":id,"expected_generation":a.get(id)["generation"],"deleted":true}),
    );
    a.sync();
    call(
        &b.app,
        json!({"action":"save","profile_id":b.profile(),"id":id,"expected_generation":original["generation"],"content":"删除后的离线修改"}),
    );
    b.sync();
    assert!(b.get(id)["deleted"].as_bool().unwrap());
    assert!(
        b.list(false)
            .iter()
            .any(|n| n["content"] == "删除后的离线修改"
                && n["conflict"]["reason"] == "edit_after_delete")
    );
    // A server-committed response is dropped; the frozen operation survives restart.
    let proxy = LossProxy::new(service.url.clone());
    let mut c = Client::new();
    c.login("integration_user", &proxy.url);
    c.sync();
    let pending = c.create("响应丢失的新建");
    let pending_id = pending["id"].as_str().unwrap().to_owned();
    proxy.drop_next_push();
    let lost = envelope(&c.app, json!({"action":"sync","wait":true}));
    assert!(sync_error(&lost)["retryable"].as_bool().unwrap());
    let captured = proxy.captured();
    assert_eq!(captured["results"][0]["status"], "accepted");
    let old_op = captured["results"][0]["op_id"].clone();
    let profile = c.profile();
    let db = rusqlite::Connection::open(c.space_database(&profile)).unwrap();
    let frozen: String = db
        .query_row(
            "SELECT op_id FROM outbox WHERE note_id=?",
            [&pending_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(old_op, frozen);
    drop(db);
    c = c.restart();
    c.sync();
    assert_eq!(c.get(&pending_id)["content"], "响应丢失的新建");
    assert_eq!(c.get(&pending_id)["sync_state"], "synced");
    a.sync();
    assert_eq!(
        a.list(false)
            .iter()
            .filter(|n| n["id"] == pending_id)
            .count(),
        1
    );
    // Recovery retains old outbox and content as a read-only profile, then pulls a new file.
    let snapshot = service.backup();
    let old_profile = c.profile();
    let recovery_note = c.create("备份后尚未上传内容");
    let recovery_id = recovery_note["id"].as_str().unwrap().to_owned();
    service.restore(&snapshot);
    let recovered = envelope(&c.app, json!({"action":"sync","wait":true}));
    assert_eq!(sync_error(&recovered)["code"], "RECOVERY_REQUIRED");
    let state = c.state();
    let fresh_profile = state["profile"]["id"].as_str().unwrap().to_owned();
    assert_ne!(old_profile, fresh_profile);
    let old = state["profiles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == old_profile)
        .unwrap();
    assert_eq!(old["kind"], "recovery");
    assert_eq!(old["read_only"], true);
    c.sync();
    assert!(!c.list(false).iter().any(|n| n["id"] == recovery_id));
    call(&c.app, json!({"action":"switch","profile_id":old_profile}));
    assert_eq!(c.get(&recovery_id)["content"], "备份后尚未上传内容");
    let rejected = envelope(
        &c.app,
        json!({"action":"save","profile_id":old_profile,"id":recovery_id,"expected_generation":recovery_note["generation"],"content":"不能覆盖"}),
    );
    assert_eq!(rejected["error"]["code"], "RECOVERY_REQUIRED");
    call(
        &c.app,
        json!({"action":"switch","profile_id":fresh_profile}),
    );
    let imported = call(
        &c.app,
        json!({"action":"import","profile_id":fresh_profile,"source_profile_id":old_profile,"ids":[recovery_id]}),
    );
    assert_eq!(imported["imported"], 1);
    c.sync();
    assert!(
        c.list(false)
            .iter()
            .any(|n| n["content"] == "备份后尚未上传内容" && n["id"] != recovery_id)
    );
    let repeated = call(
        &c.app,
        json!({"action":"import","profile_id":fresh_profile,"source_profile_id":old_profile,"ids":[recovery_id]}),
    );
    assert_eq!(repeated["imported"], 0);
}

#[test]
#[ignore = "requires DJHX_SERVER_BIN; regression for stale conflict acknowledgements"]
fn lost_conflict_acknowledgement_preserves_newer_remote_copy() {
    let service = Service::new();
    let a = Client::new();
    a.register(&service, "lost_conflict", &service.url);
    let note = a.create("原始");
    let id = note["id"].as_str().unwrap();
    a.sync();
    let proxy = LossProxy::new(service.url.clone());
    let mut b = Client::new();
    b.login("lost_conflict", &proxy.url);
    b.sync();
    b.save(id, "冲突传入正文");
    a.save(id, "权威更新");
    a.sync();
    proxy.drop_next_push();
    let lost = envelope(&b.app, json!({"action":"sync","wait":true}));
    assert!(sync_error(&lost)["retryable"].as_bool().unwrap());
    let captured = proxy.captured();
    assert_eq!(captured["results"][0]["status"], "conflict");
    let copy = captured["results"][0]["conflict_note_id"]
        .as_str()
        .unwrap()
        .to_owned();
    a.sync();
    a.save(&copy, "副本随后被远端修改");
    a.sync();
    b = b.restart();
    b.sync();
    assert_eq!(
        b.get(&copy)["content"],
        "副本随后被远端修改",
        "retrying the old conflict acknowledgement must not roll back a newer already-pulled snapshot"
    );
    assert_eq!(b.get(&copy)["sync_state"], "synced");
}

#[test]
#[ignore = "requires DJHX_SERVER_BIN; account isolation and revocation recovery"]
fn account_switch_revocation_and_failed_credential_removal() {
    let mut service = Service::new();
    let mut a = Client::new();
    let b = Client::new();
    let local = a.create("仅本机来源");
    let local_id = local["id"].as_str().unwrap();
    a.register(&service, "isolated_alice", &service.url);
    a.sync(); // Import confirmation is offered only after first activation.
    let alice_profile = a.profile();
    let alice_device = a.state()["profile"]["device_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let imported = call(
        &a.app,
        json!({"action":"import","profile_id":alice_profile,"ids":[local_id]}),
    );
    assert_eq!(imported["imported"], 1);
    let alice_note = a.create("Alice私有正文");
    let alice_id = alice_note["id"].as_str().unwrap().to_owned();
    a.sync();
    b.register(&service, "isolated_bob", &service.url);
    let bob_note = b.create("Bob私有正文");
    b.sync();
    a.login("isolated_bob", &service.url);
    let bob_profile = a.profile();
    a.sync();
    assert_eq!(a.list(false).len(), 1);
    assert_eq!(a.list(false)[0]["id"], bob_note["id"]);
    let old_task = envelope(
        &a.app,
        json!({"action":"save","profile_id":alice_profile,"id":alice_id,"expected_generation":alice_note["generation"],"content":"排队的Alice缓冲"}),
    );
    assert_eq!(old_task["error"]["code"], "PROFILE_CHANGED");
    assert!(
        a.list(false)
            .iter()
            .all(|n| n["content"] != "Alice私有正文")
    );
    call(
        &a.app,
        json!({"action":"switch","profile_id":alice_profile}),
    );
    assert_eq!(a.get(&alice_id)["content"], "Alice私有正文");
    let other = Client::new();
    other.login("isolated_alice", &service.url);
    other.sync();
    call(
        &other.app,
        json!({"action":"revoke_device","id":alice_device}),
    );
    a.save(&alice_id, "吊销后离线编辑");
    let rejected = envelope(&a.app, json!({"action":"sync","wait":true}));
    assert_eq!(sync_error(&rejected)["code"], "AUTH_REQUIRED");
    assert_eq!(a.get(&alice_id)["content"], "吊销后离线编辑");
    a.login("isolated_alice", &service.url);
    a.sync();
    other.sync();
    assert_eq!(other.get(&alice_id)["content"], "吊销后离线编辑");
    // A native credential service may silently fail removal. Persistent logout must win.
    a.credentials.ignore_remove.store(true, Ordering::SeqCst);
    service.stop();
    let logged_out = call(&a.app, json!({"action":"logout"}));
    assert_eq!(logged_out["remote_revoked"], false);
    a = a.restart();
    assert_eq!(a.state()["profile"]["kind"], "local");
    call(
        &a.app,
        json!({"action":"switch","profile_id":alice_profile}),
    );
    assert_eq!(a.state()["sync"]["state"], "auth_required");
    assert_eq!(a.get(&alice_id)["content"], "吊销后离线编辑");
    call(&a.app, json!({"action":"switch","profile_id":bob_profile}));
    assert_eq!(
        a.get(bob_note["id"].as_str().unwrap())["content"],
        "Bob私有正文"
    );
}

#[test]
#[ignore = "requires DJHX_SERVER_BIN; delayed old credential 401 cannot revoke new login"]
fn delayed_old_401_preserves_reauthenticated_session() {
    let service = Service::new();
    let proxy = LossProxy::new(service.url.clone());
    let client = Client::new();
    client.register(&service, "reauthentication_race", &proxy.url);
    client.sync();
    let original_token = client.token();
    proxy.hold_next_status();
    let app = client.app.clone();
    let waiting = thread::spawn(move || envelope(&app, json!({"action":"sync","wait":true})));
    proxy.wait_for_held_status();
    // Reauthorization replaces the same device token while an old request is in flight.
    // The gate only releases after the login bridge has installed its new credential.
    client.login("reauthentication_race", &proxy.url);
    let fresh_token = client.token();
    assert_ne!(original_token, fresh_token);
    proxy.release_status();
    let old_response = waiting.join().unwrap();
    assert_eq!(
        sync_error(&old_response)["code"],
        "SESSION_CHANGED",
        "the delayed old request must observe actual server rejection without invalidating its replacement"
    );
    assert_eq!(
        client.token(),
        fresh_token,
        "a late 401 for an obsolete token removed the newly authorized credential"
    );
    client.sync();
    assert_ne!(client.state()["sync"]["state"], "auth_required");
}

#[test]
#[ignore = "requires DJHX_SERVER_BIN; tray-style manual sync while the window is hidden"]
fn hidden_manual_sync_uploads_queued_content() {
    let service = Service::new();
    let client = Client::new(); // The real coordinator is running with foreground=false.
    client.register(&service, "hidden_manual_sync", &service.url);
    let note = client.create("隐藏窗口时显式同步");
    let token = client.token();
    call(&client.app, json!({"action":"sync","wait":false}));
    // Observe the committed server state, rather than guessing coordinator ordering.
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let status = wire(&service.url, &token, "GET", "/v1/sync/status", None);
        if status["head_seq"] == "1" {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "an explicit hidden-window sync was never executed"
        );
        thread::sleep(Duration::from_millis(20));
    }
    let server_status = wire(&service.url, &token, "GET", "/v1/sync/status", None);
    let epoch = server_status["epoch"].as_str().unwrap();
    let page = wire(
        &service.url,
        &token,
        "GET",
        &format!("/v1/sync/pull?epoch={epoch}&cursor=0"),
        None,
    );
    assert_eq!(page["changes"].as_array().unwrap().len(), 1);
    assert_eq!(page["changes"][0]["id"], note["id"]);
    assert_eq!(page["changes"][0]["content"], "隐藏窗口时显式同步");
}

#[test]
#[ignore = "requires DJHX_SERVER_BIN; measures foreground core coordinator and SSE latency"]
fn foreground_automatic_sse_converges_within_latency_target() {
    let service = Service::new();
    let a = Client::new();
    let b = Client::new();
    a.register(&service, "automatic_sse_latency", &service.url);
    b.login("automatic_sse_latency", &service.url);
    let initial = a.create("Automatic coordinator latency fixture");
    let id = initial["id"].as_str().unwrap();
    a.sync();
    b.sync();
    let b_profile = b.profile();
    call(&a.app, json!({"action":"foreground","active":true}));
    call(&b.app, json!({"action":"foreground","active":true}));
    let mut samples = Vec::with_capacity(30);
    for sample in 0..30 {
        let content = format!("fixture {sample}\n{}", "a".repeat(65_480));
        assert!(content.len() <= 65_536);
        a.save(id, &content); // Measures from a real acknowledged local transaction.
        let saved_at = Instant::now();
        loop {
            let visible = call(
                &b.app,
                json!({"action":"get","profile_id":b_profile,"id":id}),
            );
            if visible["content"].as_str() == Some(content.as_str()) {
                samples.push(saved_at.elapsed());
                break;
            }
            assert!(
                saved_at.elapsed() < Duration::from_secs(10),
                "automatic convergence timed out at numeric sample {sample}"
            );
            thread::sleep(Duration::from_millis(20));
        }
    }
    call(&a.app, json!({"action":"foreground","active":false}));
    call(&b.app, json!({"action":"foreground","active":false}));
    samples.sort_unstable();
    println!(
        "core_auto_sse_sorted_ms={:?}",
        samples
            .iter()
            .map(|duration| (duration.as_secs_f64() * 1_000_000.0).round() / 1000.0)
            .collect::<Vec<_>>()
    );
    let p95 = samples[28]; // nearest-rank ceil(30 * .95) = 29
    let maximum = samples[29];
    println!(
        "core_auto_sse_samples=30 p95_ms={:.3} max_ms={:.3}",
        p95.as_secs_f64() * 1000.0,
        maximum.as_secs_f64() * 1000.0
    );
    assert!(
        p95 <= Duration::from_secs(5),
        "core automatic SSE P95 exceeded 5000ms"
    );
}

/// PURGE-04/05: old processed_ops results cannot revive a deleted conflict target.
#[test]
#[ignore = "requires DJHX_SERVER_BIN; lost conflict result after permanent deletion"]
fn lost_conflict_acknowledgement_keeps_permanently_deleted_copy() {
    for continued in [false, true] {
        let service = Service::new();
        let a = Client::new();
        a.register(&service, "purged_conflict", &service.url);
        let note = a.create("original note");
        let id = note["id"].as_str().unwrap();
        a.sync();
        let proxy = LossProxy::new(service.url.clone());
        let mut b = Client::new();
        b.login("purged_conflict", &proxy.url);
        b.sync();
        b.save(id, "stale sent input");
        a.save(id, "authoritative source");
        a.sync();
        proxy.drop_next_push();
        let lost = envelope(&b.app, json!({"action":"sync","wait":true}));
        assert!(sync_error(&lost)["retryable"].as_bool().unwrap());
        let captured = proxy.captured();
        assert_eq!(captured["results"][0]["status"], "conflict");
        let copy = captured["results"][0]["conflict_note_id"]
            .as_str()
            .unwrap()
            .to_owned();
        if continued {
            b.save(id, "continued offline input");
        }
        a.sync();
        let current = a.get(&copy);
        let deleted = call(
            &a.app,
            json!({"action":"set_deleted","id":copy,"expected_generation":current["generation"],"deleted":true}),
        );
        call(
            &a.app,
            json!({"action":"purge","id":copy,"expected_generation":deleted["generation"]}),
        );
        a.sync();
        assert_eq!(a.get(&copy)["purge_state"], "purged");
        b = b.restart();
        b.sync();
        assert_eq!(b.get(&copy)["purge_state"], "purged");
        assert_eq!(b.get(&copy)["content"], "");
        assert_eq!(b.get(id)["content"], "authoritative source");
        assert_eq!(b.list(false).len(), 1);
        assert!(b.list(true).is_empty());
        b.sync();
        assert_eq!(b.state()["sync"]["state"], "synced");
        assert_eq!(b.get(&copy)["purge_state"], "purged");
    }
}
