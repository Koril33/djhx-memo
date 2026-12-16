use super::*;
use crate::attachments::transfer::PENDING_LIMIT;

fn jpeg() -> Vec<u8> {
    let fixtures: Value = serde_json::from_str(include_str!(
        "../../../../../spec/conformance/attachment-images.json"
    ))
    .unwrap();
    base64::engine::general_purpose::STANDARD
        .decode(fixtures["cases"][1]["bytes_base64"].as_str().unwrap())
        .unwrap()
}

fn files(engine: &Engine, profile: &Profile) -> usize {
    std::fs::read_dir(engine.dataset.space_dir(profile).join("attachments"))
        .unwrap()
        .count()
}

#[test]
fn batch_preserves_order_and_repetition_as_one_edit_and_one_receipt() {
    let (root, engine, png) = fixture();
    let app = MemoApp {
        inner: Arc::new(engine),
    };
    let jpg = jpeg();
    let note = app
        .inner
        .dispatch(&json!({
            "action":"create","request_id":id(),"content":"中文😀选区尾"
        }))
        .unwrap();
    let mut edit = draft("中文😀选区尾", "中文😀".len(), "中文😀选区".len());
    edit["id"] = note["id"].clone();
    edit["expected_generation"] = note["generation"].clone();
    let request = edit.to_string();
    let sequence = vec![jpg.as_slice(), png.as_slice(), jpg.as_slice()];
    let saved: Value =
        serde_json::from_str(&app.insert_local_images_from(&request, sequence.clone())).unwrap();
    assert_eq!(saved["ok"], true);
    let response = &saved["data"];
    let first = prepare_image(&jpg, MAX_OUTPUT, DECODER_BUDGET).unwrap();
    let second = prepare_image(&png, MAX_OUTPUT, DECODER_BUDGET).unwrap();
    assert_eq!(
        response["digests"],
        json!([first.digest, second.digest, first.digest])
    );
    assert_eq!(response["digest"], first.digest);
    assert_eq!(
        response["may_shift_color"],
        first.may_shift_color || second.may_shift_color
    );
    let node = |image: &PreparedImage| {
        format!(
            "![]({PREFIX}{}?h={}&w={})",
            image.digest, image.height, image.width
        )
    };
    assert_eq!(
        response["note"]["content"],
        format!(
            "中文😀\n\n{0}\n\n{1}\n\n{0}\n\n尾",
            node(&first),
            node(&second)
        )
    );
    assert_eq!(response["note"]["generation"], "2");
    assert_eq!(files(&app.inner, &app.inner.local_profile()), 2);
    drop(app);
    let engine = Engine::open(root.clone(), Arc::new(Credentials), true).unwrap();
    assert_eq!(engine.insert_images(&request, sequence).unwrap(), *response);
    let receipt = engine
        .dispatch(&json!({
            "action":"local_image_receipt","profile_id":"local","selection_revision":"0",
            "request_id":edit["request_id"]
        }))
        .unwrap();
    assert_eq!(receipt["note"], response["note"]);
    assert_eq!(
        engine
            .insert_images(&request, vec![&png[..], &jpg[..], &jpg[..]])
            .unwrap_err()
            .code,
        "ATTACHMENT_REQUEST_CONFLICT"
    );
    let mut stale = edit;
    stale["request_id"] = json!(id());
    assert_eq!(
        engine
            .insert_images(&stale.to_string(), vec![&jpg[..], &png[..]])
            .unwrap_err()
            .code,
        "LOCAL_GENERATION_CONFLICT"
    );
    let db = db::open(&engine.path(&engine.local_profile())).unwrap();
    assert_eq!(db::list(&db, "", false).unwrap().len(), 1);
    assert_eq!(
        db.query_row("SELECT count(*) FROM attachment_insert_receipts", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert_eq!(files(&engine, &engine.local_profile()), 2);
    drop(db);
    drop(engine);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn repeated_batches_add_only_missing_paragraph_breaks() {
    let (root, engine, png) = fixture();
    for (left, right) in [(0, 1), (1, 2), (2, 1), (3, 3)] {
        let before = format!("前{}", "\n".repeat(left));
        let after = format!("{}后", "\n".repeat(right));
        let source = format!("{before}选区{after}");
        let edit = draft(&source, before.len(), before.len() + "选区".len());
        let first = engine
            .insert_images(&edit.to_string(), vec![&png[..]; 2])
            .unwrap();
        let body = first["note"]["content"].as_str().unwrap();
        let refs = image_references(body).unwrap();
        let node = &body[refs[0].source.clone()];
        let prefix = format!("前{}", "\n".repeat(left.max(2)));
        let suffix = format!("{}后", "\n".repeat(right.max(2)));
        assert_eq!(body, format!("{prefix}{node}\n\n{node}{suffix}"));

        let cursor = body.len() - after.len();
        let mut next = draft(body, cursor, cursor);
        next["id"] = first["note"]["id"].clone();
        next["expected_generation"] = first["note"]["generation"].clone();
        let saved = engine
            .insert_images(&next.to_string(), vec![&png[..]; 2])
            .unwrap();
        assert_eq!(
            saved["note"]["content"],
            format!("{prefix}{node}\n\n{node}\n\n{node}\n\n{node}{suffix}")
        );
    }
    drop(engine);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn batch_enforces_input_count_and_combined_editor_limits() {
    struct Unexpected;
    impl Read for Unexpected {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            panic!("must reject invalid count before any reads");
        }
    }
    let (root, engine, png) = fixture();
    let request = draft("", 0, 0).to_string();
    for n in [0, 10] {
        let inputs = (0..n).map(|_| Unexpected).collect();
        assert_eq!(
            engine.insert_images(&request, inputs).unwrap_err().code,
            "ATTACHMENT_BATCH_LIMIT"
        );
    }
    let nine = || vec![&png[..]; 9];
    let existing = format!("![]({PREFIX}{})\n\n", "1".repeat(64));
    let too_many = draft(&existing.repeat(92), 0, 0);
    assert_eq!(
        engine
            .insert_images(&too_many.to_string(), nine())
            .unwrap_err()
            .code,
        "ATTACHMENT_REFERENCE_LIMIT"
    );
    let too_large = draft(&"X".repeat(MAX_CONTENT - 300), 0, 0);
    assert_eq!(
        engine
            .insert_images(&too_large.to_string(), nine())
            .unwrap_err()
            .code,
        "NOTE_TOO_LARGE"
    );
    let code = draft("~~~\ncode\n~~~", 4, 4);
    assert_eq!(
        engine
            .insert_images(&code.to_string(), nine())
            .unwrap_err()
            .code,
        "ATTACHMENT_INVALID_POSITION"
    );
    assert_eq!(files(&engine, &engine.local_profile()), 0);
    let exactly = draft(&existing.repeat(91), 0, 0);
    let saved = engine.insert_images(&exactly.to_string(), nine()).unwrap();
    assert_eq!(
        image_references(saved["note"]["content"].as_str().unwrap())
            .unwrap()
            .len(),
        100
    );
    assert_eq!(files(&engine, &engine.local_profile()), 1);
    drop(engine);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn batch_discards_uncommitted_files_after_late_failures() {
    let (root, engine, png) = fixture();
    let jpg = jpeg();
    let local = engine.local_profile();
    let db = db::open(&engine.path(&local)).unwrap();
    let request = draft("untouched", 0, 0).to_string();
    assert_eq!(
        engine
            .insert_images(&request, vec![&png[..], &jpg[..], b"GIF89a"])
            .unwrap_err()
            .code,
        "ATTACHMENT_UNSUPPORTED_FORMAT"
    );
    assert_eq!(files(&engine, &local), 0);
    db.execute_batch("CREATE TRIGGER no_receipt BEFORE INSERT ON attachment_insert_receipts BEGIN SELECT RAISE(ABORT,'QA'); END;").unwrap();
    assert_eq!(
        engine
            .insert_images(&request, vec![&png[..], &jpg[..]])
            .unwrap_err()
            .code,
        "LOCAL_STORAGE_FAILED"
    );
    assert_eq!(files(&engine, &local), 0);
    assert!(db::list(&db, "", false).unwrap().is_empty());
    assert_eq!(
        db.query_row("SELECT count(*) FROM attachment_objects", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    db.execute_batch("DROP TRIGGER no_receipt").unwrap();
    struct Reselect<'a>(&'a Engine, &'a [u8]);
    impl Read for Reselect<'_> {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            self.0.selection_revision.store(1, Ordering::SeqCst);
            self.1.read(out)
        }
    }
    let inputs: Vec<Box<dyn Read + '_>> =
        vec![Box::new(&png[..]), Box::new(Reselect(&engine, &jpg))];
    assert_eq!(
        engine.insert_images(&request, inputs).unwrap_err().code,
        "PROFILE_CHANGED"
    );
    assert_eq!(files(&engine, &local), 0);
    assert!(db::list(&db, "", false).unwrap().is_empty());
    drop(db);
    drop(engine);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn native_callback_batch_reads_one_image_at_a_time_and_fails_closed() {
    struct Input(Mutex<Cursor<Vec<u8>>>, Arc<AtomicU64>, u64);
    impl AttachmentInput for Input {
        fn read_chunk(&self, maximum: u32) -> Option<Vec<u8>> {
            assert_eq!(self.1.load(Ordering::SeqCst), self.2);
            assert!((1..=65536).contains(&maximum));
            let mut out = vec![0; maximum.min(17) as usize];
            let count = self.0.lock().unwrap().read(&mut out).unwrap();
            out.truncate(count);
            if count == 0 {
                self.1.fetch_add(1, Ordering::SeqCst);
            }
            Some(out)
        }
    }
    struct Broken;
    impl AttachmentInput for Broken {
        fn read_chunk(&self, _: u32) -> Option<Vec<u8>> {
            None
        }
    }
    let (root, engine, png) = fixture();
    let app = MemoApp {
        inner: Arc::new(engine),
    };
    let order = Arc::new(AtomicU64::new(0));
    let input = |i| {
        Box::new(Input(
            Mutex::new(Cursor::new(png.clone())),
            order.clone(),
            i,
        ))
    };
    let request = draft("", 0, 0).to_string();
    let bad: Value = serde_json::from_str(
        &app.insert_local_images(request.clone(), vec![input(0), Box::new(Broken)]),
    )
    .unwrap();
    assert_eq!(bad["error"]["code"], "ATTACHMENT_READ_FAILED");
    assert_eq!(files(&app.inner, &app.inner.local_profile()), 0);
    let saved: Value =
        serde_json::from_str(&app.insert_local_images(request, vec![input(1), input(2)])).unwrap();
    assert_eq!(order.load(Ordering::SeqCst), 3);
    assert_eq!(saved["data"]["digests"].as_array().unwrap().len(), 2);
    assert_eq!(files(&app.inner, &app.inner.local_profile()), 1);
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn account_budget_and_queue_are_atomic_and_count_only_unique_digests() {
    let (root, engine, png) = fixture();
    let jpg = jpeg();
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
    let mut db = db::open(&engine.path(&profile)).unwrap();
    let epoch = id();
    db::set_state(&db, "epoch", &epoch).unwrap();
    db::set_state(&db, "attachment_epoch", &epoch).unwrap();
    db::set_state(&db, "attachment_enabled", "1").unwrap();

    // Simulate active pending uploads leaving exactly enough room for one PNG.
    // Keep the fixture small by seeding metadata only for the existing uploads.
    let prepared = prepare_image(&png, MAX_OUTPUT, DECODER_BUDGET).unwrap();
    let mut remaining = PENDING_LIMIT as usize - prepared.bytes.len();
    let tx = db.transaction().unwrap();
    let mut content = String::new();
    let mut count = 0;
    while remaining > 0 {
        let size = remaining.min(MAX_OUTPUT);
        let digest = format!("{count:064x}");
        Object {
            generation: id(),
            mime: "image/png".into(),
            size: size as u32,
            width: 1,
            height: 1,
        }
        .publish(&tx, &digest)
        .unwrap();
        enqueue_upload(&tx, &digest).unwrap();
        content.push_str(&format!("![]({PREFIX}{digest})\n\n"));
        count += 1;
        remaining -= size;
    }
    db::create(&tx, content, &id(), true).unwrap();
    tx.commit().unwrap();
    let mut edit = draft("", 0, 0);
    edit["profile_id"] = json!(profile.id);
    let request = edit.to_string();
    let upload_count = || {
        db.query_row("SELECT count(*) FROM active_attachment_uploads", [], |r| {
            r.get::<_, i64>(0)
        })
        .unwrap()
    };
    assert_eq!(upload_count(), count);
    assert_eq!(
        engine
            .insert_images(&request, vec![&png[..], &jpg[..]])
            .unwrap_err()
            .code,
        "ATTACHMENT_PENDING_LIMIT"
    );
    assert_eq!(upload_count(), count);
    assert_eq!(files(&engine, &profile), 0);
    assert_eq!(db::list(&db, "", false).unwrap().len(), 1);
    assert!(object(&db, &prepared.digest).unwrap().is_none());
    let response = engine.insert_images(&request, vec![&png[..]; 9]).unwrap();
    assert_eq!(response["note"]["generation"], "1");
    assert_eq!(upload_count(), count + 1);
    assert_eq!(files(&engine, &profile), 1);
    assert_eq!(
        db.query_row(
            "SELECT demand FROM attachment_transfers WHERE digest=? AND direction='upload'",
            [prepared.digest],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        1
    );
    drop(db);
    drop(engine);
    std::fs::remove_dir_all(root).unwrap();
}
