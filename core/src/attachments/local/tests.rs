use super::*;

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
    let db = db::open(&root.join("local.sqlite")).unwrap();
    assert_eq!(db::list(&db, "", false).unwrap().len(), 2);
    assert_eq!(
        std::fs::read_dir(root.join("local.blobs")).unwrap().count(),
        1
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

    let db = db::open(&root.join("local.sqlite")).unwrap();
    db.execute_batch("CREATE TRIGGER reject_receipt BEFORE INSERT ON attachment_insert_receipts BEGIN SELECT RAISE(ABORT,'QA'); END;").unwrap();
    assert_eq!(
        insert(&app, &edit, &bytes).unwrap_err().code,
        "LOCAL_STORAGE_FAILED"
    );
    assert!(db::list(&db, "", false).unwrap().is_empty());
    assert_eq!(
        std::fs::read_dir(root.join("local.blobs")).unwrap().count(),
        0
    );
    db.execute_batch("DROP TRIGGER reject_receipt;").unwrap();
    let saved = insert(&app, &edit, &bytes).unwrap();
    let mut lookup = image_lookup(&saved["note"]);
    lookup["selection_revision"] = json!("1");
    let digest = lookup["digest"].as_str().unwrap();
    let old = object(&db, digest).unwrap().unwrap();
    let file = root
        .join("local.blobs")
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
fn generation_publication_never_replaces_an_existing_name() {
    let (root, app, _) = fixture();
    let generation = id();
    let mut first = Staged::prepare(&root, &generation, b"old").unwrap();
    first.keep_on_commit_attempt();
    drop(first);
    assert!(Staged::prepare(&root, &generation, b"new").is_err());
    let final_path = root.join("local.blobs").join(format!("blob-{generation}"));
    assert_eq!(std::fs::read(final_path).unwrap(), b"old");
    assert_eq!(
        std::fs::read_dir(root.join("local.blobs")).unwrap().count(),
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
    std::os::unix::fs::symlink(&target, root.join("local.blobs")).unwrap();
    assert_eq!(
        insert(&app, &draft("", 0, 0), &bytes).unwrap_err().code,
        "LOCAL_STORAGE_FAILED"
    );
    assert_eq!(std::fs::read_dir(&target).unwrap().count(), 0);
    std::fs::remove_file(root.join("local.blobs")).unwrap();
    let saved = insert(&app, &draft("", 0, 0), &bytes).unwrap();
    let lookup = image_lookup(&saved["note"]);
    let file = std::fs::read_dir(root.join("local.blobs"))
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
    let db = db::open(&root.join("local.sqlite")).unwrap();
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
