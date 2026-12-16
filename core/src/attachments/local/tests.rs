use super::*;

mod batches;

struct Credentials;
impl CredentialStore for Credentials {
    fn load(&self, _: String) -> Option<String> {
        None
    }
    fn save(&self, _: String, _: String) -> bool {
        false
    }
    fn remove(&self, _: String) {}
}

fn fixture() -> (PathBuf, Engine, Vec<u8>) {
    let root = std::env::temp_dir().join(format!("djhx-attachments-test-{}", id()));
    let app = Engine::open(root.clone(), Arc::new(Credentials), true).unwrap();
    let fixtures: Value = serde_json::from_str(include_str!(
        "../../../../spec/conformance/attachment-images.json"
    ))
    .unwrap();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(fixtures["cases"][0]["bytes_base64"].as_str().unwrap())
        .unwrap();
    (root, app, bytes)
}

fn draft(source: &str, start: usize, end: usize) -> Value {
    json!({"profile_id":"local","selection_revision":"0","source":source,"start":start,"end":end,"request_id":id()})
}

fn insert(app: &Engine, request: &Value, bytes: &[u8]) -> Result<Value> {
    app.insert_image(&request.to_string(), bytes)
}

fn image_lookup(note: &Value) -> Value {
    let refs = image_references(note["content"].as_str().unwrap()).unwrap();
    json!({"action":"read_local_image","profile_id":"local","selection_revision":"0","id":note["id"],"expected_generation":note["generation"],"digest":refs[0].digest})
}

#[test]
fn image_usage_reads_only_the_selected_session_and_reports_offline_as_unknown() {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    let (root, engine, bytes) = fixture();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let profile = Profile {
        id: id(),
        kind: "account".into(),
        label: "fixture".into(),
        server_url: Some(format!("http://{}", listener.local_addr().unwrap())),
        user_id: Some(id()),
        username: Some("fixture".into()),
        device_id: Some(id()),
        read_only: false,
    };
    let local = insert(&engine, &draft("", 0, 0), &bytes).unwrap();
    let digest = image_lookup(&local["note"])["digest"]
        .as_str()
        .unwrap()
        .to_owned();
    let size = object(
        &db::open(&engine.path(&engine.local_profile())).unwrap(),
        &digest,
    )
    .unwrap()
    .unwrap()
    .size;
    {
        let mut registry = engine.registry.lock().unwrap();
        registry.selected = profile.id.clone();
        engine.dataset.add_fixture(&mut registry, profile.clone());
    }
    engine
        .tokens
        .lock()
        .unwrap()
        .insert(profile.id.clone(), "fixture".into());
    let epoch = id();
    let db = db::open(&engine.path(&profile)).unwrap();
    for (key, value) in [
        ("epoch", epoch.as_str()),
        ("attachment_epoch", &epoch),
        ("attachment_enabled", "1"),
    ] {
        db::set_state(&db, key, value).unwrap();
    }
    engine
        .dispatch(&json!({"action":"import","profile_id":profile.id,"source_profile_id":"local"}))
        .unwrap();
    let generation = engine.selection_revision.load(Ordering::Acquire);
    engine
        .dispatch(&json!({"action":"switch","profile_id":"local"}))
        .unwrap();
    engine
        .dispatch(&json!({"action":"switch","profile_id":profile.id}))
        .unwrap();
    assert_eq!(
        engine
            .attachment_usage(profile.clone(), generation)
            .unwrap_err()
            .code,
        "SESSION_CHANGED"
    );
    listener.set_nonblocking(true).unwrap();
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    listener.set_nonblocking(false).unwrap();
    let worker = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut lines = BufReader::new(&stream).lines().map(|l| l.unwrap());
        assert!(
            lines
                .next()
                .unwrap()
                .starts_with("GET /v1/attachments/limits ")
        );
        assert!(
            lines
                .take_while(|l| !l.is_empty())
                .any(|l| l.eq_ignore_ascii_case("authorization: Bearer fixture"))
        );
        let body = r#"{"stored_bytes":123,"quota_bytes":31457280,"uploads_enabled":false}"#;
        write!(stream,"HTTP/1.1 200 OK\r\nX-Memo-Epoch: {epoch}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
    });
    let q = json!({"action":"attachment_usage","profile_id":profile.id});
    let v = engine.dispatch(&q).unwrap();
    worker.join().unwrap();
    assert_eq!(v["cloud"]["stored_bytes"], 123);
    assert_eq!(v["pending_bytes"], size);
    assert_eq!(v["pending_limit_bytes"], 100 << 20);
    let offline = engine.dispatch(&q).unwrap();
    assert!(offline["cloud"].is_null());
    assert_eq!(offline["pending_bytes"], size);
    drop(db);
    drop(engine);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn cross_space_copy_and_trash_export_keep_private_generations() {
    let (root, engine, bytes) = fixture();
    let source = insert(&engine, &draft("local image", 11, 11), &bytes).unwrap();
    let source = &source["note"];
    let digest = image_lookup(source)["digest"].as_str().unwrap().to_owned();
    let missing = "1".repeat(64);
    let missing_note = engine
        .dispatch(&json!({"action":"create","request_id":id(),
        "content":format!("![missing]({PREFIX}{missing})")}))
        .unwrap();
    let profile = Profile {
        id: id(),
        kind: "account".into(),
        label: "Fixture".into(),
        server_url: Some("http://127.0.0.1".into()),
        user_id: Some(id()),
        username: Some("fixture".into()),
        device_id: Some(id()),
        read_only: false,
    };
    {
        let mut registry = engine.registry.lock().unwrap();
        registry.selected = profile.id.clone();
        engine.dataset.add_fixture(&mut registry, profile.clone());
    }
    let target_db = db::open(&engine.path(&profile)).unwrap();
    let epoch = id();
    db::set_state(&target_db, "epoch", &epoch).unwrap();
    db::set_state(&target_db, "attachment_epoch", &epoch).unwrap();
    db::set_state(&target_db, "attachment_enabled", "1").unwrap();
    let request = json!({"action":"import","profile_id":profile.id,"source_profile_id":"local"});
    let first = engine.dispatch(&request).unwrap();
    assert_eq!(first["imported"], 1);
    assert_eq!(first["blocked"][0]["id"], missing_note["id"]);
    assert_eq!(first["blocked"][0]["digests"], json!([missing]));
    assert_eq!(engine.dispatch(&request).unwrap()["imported"], 0);
    let copy = db::list(&target_db, "", false).unwrap().remove(0);
    assert_ne!(copy.id, source["id"]);
    let local_db = db::open(&engine.path(&engine.local_profile())).unwrap();
    let local_object = object(&local_db, &digest).unwrap().unwrap();
    let target_object = object(&target_db, &digest).unwrap().unwrap();
    assert_ne!(local_object.generation, target_object.generation);
    assert_eq!(
        target_object
            .read(&engine.dataset.space_dir(&profile), &digest)
            .unwrap(),
        local_object
            .read(&engine.dataset.space_dir(&engine.local_profile()), &digest)
            .unwrap()
    );
    assert_eq!(engine.attachment_state(&profile).unwrap()["uploads"], 1);
    engine
        .dispatch(
            &json!({"action":"set_deleted","profile_id":profile.id,"id":copy.id,
        "deleted":true,"expected_generation":copy.generation.to_string()}),
        )
        .unwrap();
    let app = MemoApp {
        inner: Arc::new(engine),
    };
    let result = app
        .prepare_note_set_export(
            json!({"profile_id":profile.id,"selection_revision":"0",
        "include_deleted":true,"deleted_only":true,"text_only":false})
            .to_string(),
        )
        .unwrap();
    let job = result.job.unwrap();
    let mut raw = Vec::new();
    loop {
        let chunk = job.read_chunk().unwrap();
        if chunk.is_empty() {
            break;
        }
        raw.extend(chunk);
    }
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(raw)).unwrap();
    let manifest: Value =
        serde_json::from_reader(archive.by_name("manifest.json").unwrap()).unwrap();
    assert_eq!(manifest["format_version"], 2);
    assert_eq!(manifest["source_kind"], "account");
    assert_eq!(manifest["notes"][0]["deleted"], true);
    assert_eq!(manifest["notes"][0]["id"], copy.id);
    assert_eq!(archive.len(), 3);
    let text = app
        .inner
        .dispatch(&json!({"action":"import","profile_id":profile.id,
        "source_profile_id":"local","attachments":"text","ids":[missing_note["id"]]}))
        .unwrap();
    assert_eq!(text["omitted_attachments"], json!([missing]));
    assert_eq!(text["imported"], 1);
    drop(target_db);
    drop(local_db);
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn export_verified_local_snapshot_rewrites_images_and_reports_missing_separately() {
    let (root, app, bytes) = fixture();
    let saved = insert(&app, &draft("", 0, 0), &bytes).unwrap();
    let note = &saved["note"];
    let lookup = image_lookup(note);
    let digest = lookup["digest"].as_str().unwrap();
    let source = format!(
        "![**图像**][p]\n\n[p]: {PREFIX}{digest} \"sample\"\n\n[not an image][p]\n\n![another]({PREFIX}{digest})"
    );
    let absent = "1".repeat(64);
    let app = MemoApp {
        inner: Arc::new(app),
    };
    let mut payload = json!({"profile_id":"local","selection_revision":"0","id":note["id"],"expected_generation":note["generation"],"content":source,"text_only":false});
    let complete = app.prepare_local_note_export(payload.to_string()).unwrap();
    assert!(complete.zip && complete.missing.is_empty());
    assert!(matches!(
        app.prepare_local_note_export(payload.to_string()),
        Err(LocalExportError::Busy)
    ));
    let read_zip = |job: Arc<LocalExportJob>| {
        let mut bytes = Vec::new();
        loop {
            let part = job.read_chunk().unwrap();
            assert!(part.len() <= 65536);
            if part.is_empty() {
                break;
            }
            bytes.extend(part);
        }
        zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap()
    };
    let mut archive = read_zip(complete.job.unwrap());
    assert_eq!(archive.len(), 3);
    let relative = format!("attachments/{digest}.png");
    let mut verified = Vec::new();
    archive
        .by_name(&relative)
        .unwrap()
        .read_to_end(&mut verified)
        .unwrap();
    assert_eq!(verified, app.inner.read_local_image(&lookup).unwrap().bytes);
    let mut markdown = String::new();
    archive
        .by_name("note.md")
        .unwrap()
        .read_to_string(&mut markdown)
        .unwrap();
    assert!(markdown.starts_with(&format!("![**图像**]({relative} \"sample\")")));
    assert!(
        markdown.contains(&format!("[p]: {PREFIX}{digest}"))
            && markdown.contains("[not an image][p]")
    );
    assert!(markdown.ends_with(&format!("![another]({relative})")));
    let with_missing = format!("{source}\n\n![missing]({PREFIX}{absent})");
    payload["content"] = json!(with_missing);
    let failed = app.prepare_local_note_export(payload.to_string()).unwrap();
    assert!(failed.job.is_none());
    assert_eq!(failed.missing, vec![format!("sha256:{absent}")]);
    payload["text_only"] = json!(true);
    let partial = app.prepare_local_note_export(payload.to_string()).unwrap();
    assert_eq!(partial.omitted, vec![format!("sha256:{digest}")]);
    let mut archive = read_zip(partial.job.unwrap());
    assert_eq!(archive.len(), 2);
    let manifest: Value =
        serde_json::from_reader(archive.by_name("manifest.json").unwrap()).unwrap();
    assert_eq!(
        manifest["missing_attachments"][0]["note_files"],
        json!(["note.md"])
    );
    assert_eq!(
        manifest["omitted_attachments"][0]["digest"],
        format!("sha256:{digest}")
    );
    let mut markdown = String::new();
    archive
        .by_name("note.md")
        .unwrap()
        .read_to_string(&mut markdown)
        .unwrap();
    assert_eq!(markdown, with_missing);
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn local_image_restarts_deduplicates_and_replays_insert_receipt() {
    let (root, app, bytes) = fixture();
    let text = "中文😀选区尾部";
    let edit = draft(text, "中文😀".len(), "中文😀选区".len());
    let saved = insert(&app, &edit, &bytes).unwrap();
    assert!(
        saved["note"]["content"]
            .as_str()
            .unwrap()
            .starts_with("中文😀\n\n![]")
    );
    assert!(
        saved["note"]["content"]
            .as_str()
            .unwrap()
            .ends_with("\n\n尾部")
    );
    let lookup = image_lookup(&saved["note"]);
    let preview = app.read_local_image(&lookup).unwrap();
    assert_eq!(preview.width, 2);
    assert_eq!(preview.height, 3);
    assert_eq!(preview.mime, "image/png");
    drop(app);

    let app = Engine::open(root.clone(), Arc::new(Credentials), true).unwrap();
    assert_eq!(app.read_local_image(&lookup).unwrap(), preview);
    let receipt_request = json!({"action":"local_image_receipt","profile_id":"local","selection_revision":"0","request_id":edit["request_id"]});
    let receipt = app.dispatch(&receipt_request).unwrap();
    assert_eq!(receipt["committed"], true);
    assert_eq!(receipt["note"], saved["note"]);
    assert_eq!(insert(&app, &edit, &bytes).unwrap(), saved);
    let mut collision = edit.clone();
    collision["source"] = json!("中文😀改动尾部");
    assert_eq!(
        insert(&app, &collision, &bytes).unwrap_err().code,
        "ATTACHMENT_REQUEST_CONFLICT"
    );
    insert(&app, &draft("", 0, 0), &bytes).unwrap();
    let db = db::open(&app.path(&app.local_profile())).unwrap();
    assert_eq!(db::list(&db, "", false).unwrap().len(), 2);
    assert_eq!(
        std::fs::read_dir(
            app.dataset
                .space_dir(&app.local_profile())
                .join("attachments")
        )
        .unwrap()
        .count(),
        1
    );
    let usage = json!({"action":"local_image_usage","profile_id":"local"});
    assert_eq!(
        app.dispatch(&usage).unwrap()["local_bytes"],
        preview.bytes.len()
    );
    assert!(
        app.dispatch(&json!({"action":"local_image_usage","profile_id":id()}))
            .is_err()
    );
    // An unrelated file in the controlled directory is not a published object.
    std::fs::write(
        app.dataset
            .space_dir(&app.local_profile())
            .join("attachments")
            .join("unpublished-test"),
        [12; 200],
    )
    .unwrap();
    assert_eq!(
        app.dispatch(&usage).unwrap()["local_bytes"],
        preview.bytes.len()
    );
    let mut other = lookup.clone();
    other["digest"] = json!("0".repeat(64));
    assert_eq!(
        app.read_local_image(&other).unwrap_err().code,
        "ATTACHMENT_UNAVAILABLE"
    );
    other["profile_id"] = json!(id());
    assert_eq!(
        app.read_local_image(&other).unwrap_err().code,
        "PROFILE_CHANGED"
    );
    drop(db);
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn local_image_fences_and_files_fail_closed() {
    let (root, app, bytes) = fixture();
    let mut edit = draft("", 0, 0);
    assert_eq!(
        insert(&app, &edit, b"GIF89a").unwrap_err().code,
        "ATTACHMENT_UNSUPPORTED_FORMAT"
    );
    assert_eq!(
        insert(&app, &draft("🙂", 1, 1), &bytes).unwrap_err().code,
        "INVALID_REQUEST"
    );
    assert_eq!(
        insert(&app, &draft("```\ncode\n```", 4, 4), &bytes)
            .unwrap_err()
            .code,
        "ATTACHMENT_INVALID_POSITION"
    );
    app.selection_revision.fetch_add(1, Ordering::SeqCst);
    assert_eq!(
        insert(&app, &edit, &bytes).unwrap_err().code,
        "PROFILE_CHANGED"
    );
    edit["selection_revision"] = json!("1");
    let hold = app.attachment_work.lock().unwrap();
    assert_eq!(
        insert(&app, &edit, &bytes).unwrap_err().code,
        "ATTACHMENT_BUSY"
    );
    drop(hold);

    let db = db::open(&app.path(&app.local_profile())).unwrap();
    db.execute_batch("CREATE TRIGGER reject_receipt BEFORE INSERT ON attachment_insert_receipts BEGIN SELECT RAISE(ABORT,'QA'); END;").unwrap();
    assert_eq!(
        insert(&app, &edit, &bytes).unwrap_err().code,
        "LOCAL_STORAGE_FAILED"
    );
    assert!(db::list(&db, "", false).unwrap().is_empty());
    assert_eq!(
        std::fs::read_dir(
            app.dataset
                .space_dir(&app.local_profile())
                .join("attachments")
        )
        .unwrap()
        .count(),
        0
    );
    db.execute_batch("DROP TRIGGER reject_receipt;").unwrap();
    let saved = insert(&app, &edit, &bytes).unwrap();
    let mut lookup = image_lookup(&saved["note"]);
    lookup["selection_revision"] = json!("1");
    let digest = lookup["digest"].as_str().unwrap();
    let old = object(&db, digest).unwrap().unwrap();
    let file = app
        .dataset
        .space_dir(&app.local_profile())
        .join("attachments")
        .join(format!("blob-{}", old.generation));
    std::fs::write(&file, "truncated").unwrap();
    assert_eq!(
        app.read_local_image(&lookup).unwrap_err().code,
        "ATTACHMENT_UNAVAILABLE"
    );
    let mut repair = draft("", 0, 0);
    repair["selection_revision"] = json!("1");
    insert(&app, &repair, &bytes).unwrap();
    assert_ne!(
        object(&db, digest).unwrap().unwrap().generation,
        old.generation
    );
    assert_eq!(app.read_local_image(&lookup).unwrap().mime, "image/png");

    let previous = saved["note"]["generation"].clone();
    let saved = app.dispatch(&json!({"action":"save","id":saved["note"]["id"],"expected_generation":previous,"content":"newer"})).unwrap();
    let mut stale = draft("older", 0, 0);
    stale["selection_revision"] = json!("1");
    stale["id"] = saved["id"].clone();
    stale["expected_generation"] = previous;
    assert_eq!(
        insert(&app, &stale, &bytes).unwrap_err().code,
        "LOCAL_GENERATION_CONFLICT"
    );
    assert_eq!(
        app.read_local_image(&lookup).unwrap_err().code,
        "ATTACHMENT_UNAVAILABLE"
    );
    let receipt = app.dispatch(&json!({"action":"local_image_receipt","profile_id":"local","selection_revision":"1","request_id":edit["request_id"]})).unwrap();
    assert_eq!(receipt["committed"], true);
    assert_eq!(receipt["generation"], lookup["expected_generation"]);
    assert!(receipt["note"].is_null());
    drop(db);
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn native_attachment_callback_is_chunked_and_rejects_invalid_reader_results() {
    struct Partial(Mutex<Cursor<Vec<u8>>>);
    impl AttachmentInput for Partial {
        fn read_chunk(&self, maximum: u32) -> Option<Vec<u8>> {
            assert!((1..=65536).contains(&maximum));
            let mut out = [0; 11];
            let length = out.len().min(maximum as usize);
            let n = self.0.lock().ok()?.read(&mut out[..length]).ok()?;
            Some(out[..n].to_vec())
        }
    }
    struct Invalid;
    impl AttachmentInput for Invalid {
        fn read_chunk(&self, maximum: u32) -> Option<Vec<u8>> {
            Some(vec![0; maximum as usize + 1])
        }
    }
    let (root, app, bytes) = fixture();
    let handle = MemoApp {
        inner: Arc::new(app),
    };
    let request = draft("", 0, 0).to_string();
    let invalid: Value =
        serde_json::from_str(&handle.insert_local_image(request.clone(), Box::new(Invalid)))
            .unwrap();
    assert_eq!(invalid["error"]["code"], "ATTACHMENT_READ_FAILED");
    let saved: Value = serde_json::from_str(
        &handle.insert_local_image(request, Box::new(Partial(Mutex::new(Cursor::new(bytes))))),
    )
    .unwrap();
    assert_eq!(saved["ok"], true);
    let image = handle
        .read_local_image(image_lookup(&saved["data"]["note"]).to_string())
        .unwrap();
    assert_eq!(image.mime, "image/png");
    assert!(!image.bytes.is_empty());
    drop(handle);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn native_preview_grants_use_utf16_occurrences_and_exact_file_generation() {
    let (root, app, raw) = fixture();
    let prefix = "中文😀";
    let saved = insert(&app, &draft(prefix, prefix.len(), prefix.len()), &raw).unwrap();
    let request = image_lookup(&saved["note"]);
    let nodes = app.prepare_local_preview(&request).unwrap();
    assert_eq!(nodes.len(), 1);
    assert_eq!(nodes[0].start as usize, prefix.encode_utf16().count() + 2);
    let reference = saved["note"]["content"].as_str().unwrap();
    assert_eq!(nodes[0].end as usize, reference.encode_utf16().count());
    let grant = nodes.into_iter().next().unwrap().object.unwrap();
    let handle = MemoApp {
        inner: Arc::new(app),
    };
    assert_eq!(
        handle.read_preview_object(&grant).unwrap().mime,
        "image/png"
    );
    let db = db::open(&handle.inner.path(&handle.inner.local_profile())).unwrap();
    let digest = request["digest"].as_str().unwrap();
    let previous = object(&db, digest).unwrap().unwrap();
    let path = handle
        .inner
        .dataset
        .space_dir(&handle.inner.local_profile())
        .join("attachments")
        .join(format!("blob-{}", previous.generation));
    std::fs::write(path, "corrupt fixture").unwrap();
    insert(&handle.inner, &draft("", 0, 0), &raw).unwrap();
    assert!(matches!(
        handle.read_preview_object(&grant),
        Err(AttachmentPreviewError::Unavailable)
    ));
    let fresh = handle
        .prepare_local_preview(&request.to_string())
        .unwrap()
        .pop()
        .unwrap()
        .object
        .unwrap();
    assert_eq!(
        handle.read_preview_object(&fresh).unwrap().mime,
        "image/png"
    );
    handle
        .inner
        .selection_revision
        .fetch_add(1, Ordering::SeqCst);
    assert!(matches!(
        handle.read_preview_object(&fresh),
        Err(AttachmentPreviewError::Unavailable)
    ));
    drop(db);
    drop(handle);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn generation_publication_never_replaces_an_existing_name() {
    let (root, app, _) = fixture();
    let generation = id();
    let mut first = Staged::prepare(
        &app.dataset.space_dir(&app.local_profile()),
        &generation,
        b"old",
    )
    .unwrap();
    first.keep_on_commit_attempt();
    drop(first);
    assert!(
        Staged::prepare(
            &app.dataset.space_dir(&app.local_profile()),
            &generation,
            b"new"
        )
        .is_err()
    );
    let final_path = app
        .dataset
        .space_dir(&app.local_profile())
        .join("attachments")
        .join(format!("blob-{generation}"));
    assert_eq!(std::fs::read(final_path).unwrap(), b"old");
    assert_eq!(
        std::fs::read_dir(
            app.dataset
                .space_dir(&app.local_profile())
                .join("attachments")
        )
        .unwrap()
        .count(),
        1
    );
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}

#[cfg(unix)]
#[test]
fn local_blobs_never_follow_symlinks() {
    let (root, app, bytes) = fixture();
    let target = root.join("other");
    std::fs::create_dir(&target).unwrap();
    let attachments = app
        .dataset
        .space_dir(&app.local_profile())
        .join("attachments");
    std::fs::remove_dir(&attachments).unwrap();
    std::os::unix::fs::symlink(&target, &attachments).unwrap();
    assert_eq!(
        insert(&app, &draft("", 0, 0), &bytes).unwrap_err().code,
        "LOCAL_STORAGE_FAILED"
    );
    assert_eq!(std::fs::read_dir(&target).unwrap().count(), 0);
    std::fs::remove_file(&attachments).unwrap();
    crate::private_directory(&attachments).unwrap();
    let saved = insert(&app, &draft("", 0, 0), &bytes).unwrap();
    let lookup = image_lookup(&saved["note"]);
    let file = std::fs::read_dir(
        app.dataset
            .space_dir(&app.local_profile())
            .join("attachments"),
    )
    .unwrap()
    .next()
    .unwrap()
    .unwrap()
    .path();
    let moved = target.join("identical");
    std::fs::rename(&file, &moved).unwrap();
    std::os::unix::fs::symlink(&moved, &file).unwrap();
    assert_eq!(
        app.read_local_image(&lookup).unwrap_err().code,
        "ATTACHMENT_UNAVAILABLE"
    );
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn schema_six_projects_reference_style_search_and_preserves_formal_state() {
    let (root, app, _) = fixture();
    let path = root.join("old.sqlite");
    let mut old = db::open_at_version(&path, 5).unwrap();
    let digest = "0123456789abcdef".repeat(4);
    let text = format!("![旅行照][PHOTO]\n\n原始正文\n\n[photo]: <{PREFIX}{digest}>\n");
    let tx = old.transaction().unwrap();
    let n = db::create(&tx, text.clone(), &id(), true).unwrap();
    db::set_state(&tx, "cursor", "17").unwrap();
    tx.commit().unwrap();
    let frozen = db::freeze(&mut old).unwrap().unwrap().0;
    drop(old);
    let mut upgraded = db::open(&path).unwrap();
    assert!(!bootstrap::pending(&upgraded).unwrap());
    assert_eq!(db::get_state(&upgraded, "cursor").unwrap().unwrap(), "17");
    assert_eq!(db::note(&upgraded, &n.id).unwrap().content, text);
    assert_eq!(
        db::freeze(&mut upgraded).unwrap().unwrap().0.op_id,
        frozen.op_id
    );
    assert!(path.with_extension("before-v6.sqlite").is_file());
    assert_eq!(
        db::list(&upgraded, "旅行照", false).unwrap_err().code,
        "SEARCH_INDEX_NOT_READY"
    );
    assert_eq!(
        db::backfill::step(&mut upgraded).unwrap(),
        db::backfill::Step::Done
    );
    assert_eq!(db::list(&upgraded, "旅行照", false).unwrap().len(), 1);
    let hit = db::search_notes(&upgraded, "旅行", false)
        .unwrap()
        .pop()
        .unwrap();
    assert_eq!(hit.title, "旅行照");
    assert!(!hit.snippet.contains(&digest));
    for query in [&digest[..2], &digest[..10], "sha256/"] {
        assert!(db::search_notes(&upgraded, query, true).unwrap().is_empty());
        assert!(db::list(&upgraded, query, false).unwrap().is_empty());
    }
    let refs = || {
        upgraded
            .query_row(
                "SELECT count(*) FROM note_attachment_refs WHERE digest=?",
                [&digest],
                |r| r.get::<_, i64>(0),
            )
            .unwrap()
    };
    assert_eq!(refs(), 1);
    let mut note = db::note(&upgraded, &n.id).unwrap();
    note.deleted = true;
    db::put(&upgraded, &note).unwrap();
    assert_eq!(refs(), 1);
    assert!(
        db::search_notes(&upgraded, "旅行", false)
            .unwrap()
            .is_empty()
    );
    assert_eq!(db::search_notes(&upgraded, "旅行", true).unwrap().len(), 1);
    note.content = format!("`{PREFIX}{digest}`");
    db::put(&upgraded, &note).unwrap();
    assert_eq!(refs(), 0);
    assert_eq!(db::search_notes(&upgraded, &digest, true).unwrap().len(), 1);
    assert!(
        db::search_notes(&upgraded, "旅行", true)
            .unwrap()
            .is_empty()
    );
    drop(upgraded);
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn incomplete_search_does_not_hide_note_or_fall_back_to_raw_markdown() {
    let (root, app, _) = fixture();
    let digest = "1".repeat(64);
    let body = format!("![a]({PREFIX}{digest})\n\n").repeat(2050);
    let n = app
        .dispatch(&json!({"action":"create","request_id":id(),"content":body}))
        .unwrap();
    let db = db::open(&app.path(&app.local_profile())).unwrap();
    assert_eq!(db::list(&db, "", false).unwrap().len(), 1);
    assert_eq!(
        db::search_notes(&db, &digest, true).unwrap_err().code,
        "SEARCH_INDEX_NOT_READY"
    );
    app.dispatch(&json!({"action":"save","id":n["id"],"expected_generation":n["generation"],"content":"edited again"})).unwrap();
    assert!(db::search_notes(&db, &digest, true).unwrap().is_empty());
    assert_eq!(db::search_notes(&db, "edited", true).unwrap().len(), 1);
    drop(db);
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}
