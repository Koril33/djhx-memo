use super::*;
use serde_json::Value;

const WINDOWS: &str = "windows-x86_64-nsis";
const ANDROID: &str = "android-universal-apk";
const FOUR_HOURS: u64 = 14_400_000;

#[test]
fn a_busy_source_receipt_does_not_block_the_existing_package_or_future_transfers() {
    let root = tempfile::tempdir().unwrap();
    let service = open(root.path(), WINDOWS);
    let release = offer(&service);
    write_cache(&service, &release);
    service.restore_package().unwrap();
    service.state.lock().unwrap().schedule.changing = true;
    let busy = value(service.set_download_source("github".into()));
    assert_eq!(busy["outcome"], "busy");
    service.state.lock().unwrap().schedule.changing = false;
    let again = observe(&service, "unmetered", 0);
    assert!(again["source_error"].is_null());
    assert_eq!(again["download_source"], "memo");
    assert_eq!(again["can_install"], true);
    fs::remove_file(service.package_path()).unwrap();
    fs::remove_file(service.root.join("package-receipt.json")).unwrap();
    service.restore_package().unwrap();
    assert_eq!(value(service.snapshot())["automatic_action"], "download");
}

#[test]
fn failed_writes_never_publish_a_candidate_or_lower_the_fixed_anchor() {
    let fixture: Value =
        serde_json::from_str(include_str!("../../tests/fixtures/update/linux.json")).unwrap();
    for missing_anchor in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let paths = crate::storage_paths::fixture_paths(root.path());
        crate::prepare_storage(paths.clone(), APPLICATION_ID.into()).unwrap();
        let context = paths.read_context(APPLICATION_ID).unwrap();
        let bootstrap = paths.bootstrap();
        let anchor = bootstrap.join("replay-anchor.json");
        let state = Path::new(&paths.state).join("update-state.json");
        let service = UpdateService::open_paths(
            Path::new(&paths.cache).join("updates"),
            paths.config.clone().into(),
            paths.state.clone().into(),
            Some((bootstrap, context)),
            true,
            LINUX_DEB.into(),
            "0.3.1".into(),
            0,
            APPLICATION_ID.into(),
            serde_json::from_value(fixture["trust"].clone()).unwrap(),
        );
        if missing_anchor {
            fs::remove_file(&anchor).unwrap();
        } else {
            fs::create_dir(&state).unwrap();
        }
        service.start(Some((Action::Check, true))).unwrap();
        let result = service.accept_catalog(
            &serde_json::to_vec(&fixture["available"]).unwrap(),
            tests::now(),
        );
        assert_eq!(result, Err("UPDATE_STORAGE"));
        service.end(Action::Check, result);
        let snapshot = value(service.snapshot());
        assert!(snapshot["candidate"].is_null());
        assert_eq!(snapshot["last_checked"], 0);
        assert_eq!(snapshot["catalog_verified"], false);
        if missing_anchor {
            assert!(!anchor.exists());
        } else {
            fs::remove_dir(&state).unwrap();
            let next = UpdateService::new(
                paths,
                LINUX_DEB.into(),
                "0.3.1".into(),
                0,
                APPLICATION_ID.into(),
            );
            assert_eq!(next.state.lock().unwrap().saved.sequence, 1);
        }
    }
}

#[test]
fn explicit_clear_handles_an_orphan_but_never_unknown_names_or_a_foreign_target() {
    let root = tempfile::tempdir().unwrap();
    let service = open(root.path(), WINDOWS);
    let keep = service.root.join("user-copy.exe");
    let path = service.root.join("package-receipt.json");
    fs::write(&keep, b"user file").unwrap();
    for malformed in [false, true] {
        fs::write(service.package_path(), b"orphan").unwrap();
        if malformed {
            fs::write(&path, b"broken").unwrap();
        }
        assert_eq!(service.clear_package_cache(), "OK");
        assert!(!service.package_path().exists());
        assert!(!path.exists());
    }
    let mut metadata = receipt(&offer(&service));
    metadata.target = ANDROID.to_string();
    write_json(&path, &metadata).unwrap();
    fs::write(service.package_path(), b"other").unwrap();
    assert_eq!(service.clear_package_cache(), "UPDATE_STORAGE");
    assert!(service.package_path().exists());
    assert!(path.exists());
    assert_eq!(fs::read(&keep).unwrap(), b"user file");
}

fn open(root: &Path, target: &str) -> Arc<UpdateService> {
    let path = root.join("updates");
    private_directory(&path).unwrap();
    Arc::new(UpdateService::open(
        path,
        target.into(),
        "0.1.5".into(),
        1,
        APPLICATION_ID.into(),
        tests::fixture().0,
    ))
}

fn value(json: String) -> Value {
    serde_json::from_str(&json).unwrap()
}

fn observe(service: &UpdateService, network: &str, elapsed: u64) -> Value {
    value(service.observe_environment(true, network.into(), elapsed))
}

// Use a previously signed fixture's real package signature. Only the canonical
// asset location is adapted here. Identity and feed signature have separate
// negative tests; no fixture key is added to a production trust root.
fn offer(service: &UpdateService) -> Release {
    let (trust, envelope, _) = tests::fixture();
    let (catalog, _, _) = decode(&envelope, &trust, tests::now(), "app.djhx.memo").unwrap();
    let mut release = catalog.targets[WINDOWS].clone();
    release.url = format!(
        "https://github.com/Koril33/djhx-memo/releases/download/{}/djhx-memo-{}-windows-x64-setup.exe",
        release.tag, release.version
    );
    let mut state = service.state.lock().unwrap();
    state.candidate = Some(release.clone());
    state.catalog_verified = true;
    state.catalog_expires_at = Utc::now().timestamp() + 3600;
    state.phase = "available";
    release
}

fn receipt(release: &Release) -> PackageReceipt {
    PackageReceipt {
        application_id: APPLICATION_ID.into(),
        target: WINDOWS.into(),
        version: release.version.clone(),
        sha256: release.sha256.clone(),
        source: DownloadSource::Memo,
        selected_url: download_url(release, WINDOWS, DownloadSource::Memo).unwrap(),
        redirect_url: None,
    }
}

fn write_cache(service: &UpdateService, release: &Release) {
    fs::write(service.package_path(), tests::fixture().2).unwrap();
    write_json(
        &service.root.join("package-receipt.json"),
        &receipt(release),
    )
    .unwrap();
}

fn begin_transfer(service: &UpdateService, manual: bool) -> Release {
    observe(service, "unmetered", 0);
    let release = offer(service);
    service.start(Some((Action::Download, manual))).unwrap();
    release
}

fn pending_deb(service: &UpdateService, bytes: &[u8]) -> Release {
    let mut release = offer(service);
    release.version = "0.3.6".into();
    release.tag = "v0.3.6".into();
    release.url="https://github.com/Koril33/djhx-memo/releases/download/v0.3.6/djhx-memo-0.3.6-linux-amd64.deb".into();
    release.size = bytes.len() as u64;
    release.sha256 = format!("{:x}", Sha256::digest(bytes));
    let receipt = PackageReceipt {
        application_id: APPLICATION_ID.into(),
        target: LINUX_DEB.into(),
        version: release.version.clone(),
        sha256: release.sha256.clone(),
        source: DownloadSource::Memo,
        selected_url: download_url(&release, LINUX_DEB, DownloadSource::Memo).unwrap(),
        redirect_url: None,
    };
    service.state.lock().unwrap().candidate = Some(release.clone());
    service.start(Some((Action::Download, true))).unwrap();
    let partial = service.root.join("part-deb");
    fs::write(&partial, bytes).unwrap();
    service
        .commit_received(&partial, &release, receipt, true)
        .unwrap();
    // Cancellation after publication cannot convert the cached bytes into
    // a network retry, even when package identity is not yet available.
    service.cancel();
    service.end(Action::Download, Ok(()));
    release
}

#[test]
fn pending_identity_is_neither_installable_nor_a_new_download() {
    let root = tempfile::tempdir().unwrap();
    let service = open(root.path(), LINUX_DEB);
    let release = pending_deb(&service, b"deferred");
    service.linux_install_limit(Some("tools"));
    let snapshot = observe(&service, "unmetered", 1);
    assert_eq!(snapshot["phase"], "pending_verification");
    assert_eq!(snapshot["wait_reason"], "package_identity");
    for key in [
        "can_install",
        "can_download",
        "can_export",
        "package_verified",
    ] {
        assert_eq!(snapshot[key], false);
    }
    assert!(service.start(Some((Action::Download, true))).is_err());
    assert!(service.pending_paths().0.is_file());
    assert!(!service.package_path().exists());
    assert!(!service.root.join("package-receipt.json").exists());
    fs::write(service.package_path(), b"obsolete").unwrap();
    service.set_download_source("github".into());
    assert!(!service.pending_paths().0.exists());
    let current = value(service.snapshot());
    assert_eq!(current["phase"], "available");
    assert_eq!(current["candidate"]["version"], release.version);
    assert_eq!(current["downloaded"], 0);
    assert_eq!(current["can_download"], true);
}

#[test]
fn probe_and_chooser_results_are_bound_to_the_candidate_and_source_generation() {
    let root = tempfile::tempdir().unwrap();
    let service = open(root.path(), LINUX_DEB);
    let stale = service.begin_linux_probe().unwrap();
    let before = service.begin_linux_probe().unwrap();
    assert!(!service.finish_linux_probe(&stale, None));
    offer(&service);
    assert!(!service.finish_linux_probe(&before, None));
    let available = service.begin_linux_probe().unwrap();
    service.state.lock().unwrap().phase = "ready";
    assert!(!service.finish_linux_probe(&available, None));
    assert_eq!(value(service.snapshot())["can_install"], false);
    for (block, method, install, export) in [
        (Some("held"), "manual", false, true),
        (Some("tools"), "manual", false, true),
        (Some("transaction"), "blocked", false, false),
        (None, "system", true, true),
    ] {
        let probe = service.begin_linux_probe().unwrap();
        assert!(service.finish_linux_probe(&probe, block));
        assert!(!service.finish_linux_probe(&probe, None));
        let s = value(service.snapshot());
        assert_eq!(s["install_method"], method);
        assert_eq!(s["can_install"], install);
        assert_eq!(s["can_export"], export);
        assert_eq!(s["package_verified"], true);
    }
    for reason in ["authorization", "apt_plan"] {
        let late = service.begin_linux_probe().unwrap();
        service.state.lock().unwrap().phase = "preparing";
        service.linux_install_limit(Some(reason));
        service.state.lock().unwrap().phase = "ready";
        assert!(!service.finish_linux_probe(&late, None));
        let restored = value(service.snapshot());
        assert_eq!(restored["install_method"], "manual");
        assert_eq!(restored["install_block_reason"], reason);
        assert_eq!(restored["can_export"], true);
    }
    let stamp = service.state.lock().unwrap().export_stamp().unwrap();
    {
        let mut state = service.state.lock().unwrap();
        state.set_transport(DownloadSource::Github, None);
        state.set_transport(DownloadSource::Memo, None);
    }
    assert_eq!(
        service.check_export(&service.state.lock().unwrap(), Some(&stamp)),
        Err("UPDATE_CHANGED")
    );
}

#[test]
fn corrupt_pending_bytes_never_become_verified_or_bypass_clear() {
    let root = tempfile::tempdir().unwrap();
    let service = open(root.path(), LINUX_DEB);
    pending_deb(&service, b"unverified");
    let (bytes, meta) = service.pending_paths();
    fs::write(&bytes, b"unexpected").unwrap();
    assert_eq!(service.recheck_deb(), "UPDATE_PACKAGE");
    assert!(!bytes.exists() && !meta.exists());
    assert_eq!(value(service.snapshot())["can_export"], false);
    pending_deb(&service, b"another");
    service.clear_package_cache();
    assert!(!bytes.exists() && !meta.exists());
    assert_eq!(service.recheck_deb(), "OK");
    assert_eq!(value(service.snapshot())["package_verified"], false);
}

#[cfg(target_os = "linux")]
#[test]
fn local_deb_recheck_and_manual_export_require_no_installed_package() {
    let tmp = tempfile::tempdir().unwrap();
    let service = open(tmp.path(), LINUX_DEB);
    let src = tmp.path().join("package");
    fs::create_dir_all(src.join("DEBIAN")).unwrap();
    fs::write(src.join("DEBIAN/control"),"Package: djhx-memo\nVersion: 0.3.6\nArchitecture: amd64\nMaintainer: QA <test@example.invalid>\nDescription: test\n").unwrap();
    let fixture = tmp.path().join("fixture.deb");
    assert!(
        std::process::Command::new("/usr/bin/dpkg-deb")
            .arg("--build")
            .arg(src)
            .arg(&fixture)
            .status()
            .unwrap()
            .success()
    );
    let bytes = fs::read(fixture).unwrap();
    pending_deb(&service, &bytes);
    fs::write(service.package_path(), b"damaged").unwrap();
    fs::copy(
        service.pending_paths().1,
        service.root.join("package-receipt.json"),
    )
    .unwrap();
    assert_eq!(service.recheck_deb(), "OK");
    assert!(!service.pending_paths().0.exists());
    service.linux_install_limit(Some("held"));
    let snapshot = value(service.snapshot());
    assert_eq!(snapshot["phase"], "ready");
    assert_eq!(snapshot["can_install"], false);
    assert_eq!(snapshot["can_export"], true);
    let stamp = snapshot["export_stamp"].as_str().unwrap();
    let output = tmp.path().join("new.deb");
    assert_eq!(
        service.export_verified_deb(&output, stamp, |_| Err::<(), _>("UPDATE_CHANGED")),
        Err("UPDATE_CHANGED")
    );
    assert!(!output.exists());
    assert_eq!(
        service.export_verified_deb(&service.root.join("forbidden.deb"), stamp, |_| Ok(())),
        Err("UPDATE_STORAGE")
    );
    service
        .export_verified_deb(&output, stamp, |_| Ok(()))
        .unwrap();
    assert_eq!(fs::read(&output).unwrap(), bytes);
    assert!(
        service
            .export_verified_deb(&output, stamp, |_| Ok(()))
            .is_err()
    );
    service.set_download_source("github".into());
    service.set_download_source("memo".into());
    assert_eq!(value(service.snapshot())["can_export"], true);
    assert_eq!(
        service.export_verified_deb(&tmp.path().join("stale.deb"), stamp, |_| Ok(())),
        Err("UPDATE_CHANGED")
    );
    let latest = value(service.snapshot());
    let stamp = latest["export_stamp"].as_str().unwrap();
    service.linux_install_limit(Some("transaction"));
    assert!(
        service
            .export_verified_deb(&tmp.path().join("blocked.deb"), stamp, |_| Ok(()))
            .is_err()
    );
}

#[test]
fn each_process_starts_once_and_sleep_or_repeated_observation_coalesces() {
    let root = tempfile::tempdir().unwrap();
    let service = open(root.path(), WINDOWS);
    {
        let mut state = service.state.lock().unwrap();
        state.saved.last_checked = i64::MAX;
        service.persist(&state.saved).unwrap();
    }
    let a = observe(&service, "unknown", 17);
    let b = observe(&service, "unknown", 18);
    assert_eq!(a["revision"], b["revision"]);
    assert!((2900..=10_000).contains(&a["next_check_ms"].as_u64().unwrap()));
    assert!(a["automatic_action"].is_null());
    assert_eq!(
        observe(&service, "unknown", 11_000)["automatic_action"],
        "check"
    );
    assert_eq!(service.start(None), Ok(Action::Check));
    assert_eq!(value(service.snapshot())["operation_pending"], true);
    service.end(Action::Check, Ok(()));
    assert!(observe(&service, "unknown", FOUR_HOURS)["automatic_action"].is_null());
    assert_eq!(
        observe(&service, "unknown", 3 * FOUR_HOURS)["automatic_action"],
        "check"
    );
    service.start(None).unwrap();
    service.end(Action::Check, Ok(()));
    assert!(observe(&service, "unknown", 3 * FOUR_HOURS)["automatic_action"].is_null());
    let again = open(root.path(), WINDOWS);
    let restart = observe(&again, "unknown", 3 * FOUR_HOURS);
    assert_ne!(restart["instance_id"], a["instance_id"]);
    assert!(restart["next_check_ms"].as_u64().unwrap() <= 10_000);
    assert_eq!(
        observe(&again, "unknown", 3 * FOUR_HOURS + 11_000)["automatic_action"],
        "check"
    );
}

#[test]
fn manual_check_merges_and_fences_automatic_download_until_next_independent_check() {
    let root = tempfile::tempdir().unwrap();
    let service = open(root.path(), WINDOWS);
    observe(&service, "unmetered", 0);
    observe(&service, "unmetered", 12_000);
    let op = service.operation.lock().unwrap();
    service.start(None).unwrap();
    assert_eq!(value(service.check(true))["outcome"], "merged");
    offer(&service);
    service.end(Action::Check, Ok(()));
    drop(op);
    assert_eq!(
        observe(&service, "unmetered", 14_000)["wait_reason"],
        "manual"
    );
    observe(&service, "offline", 15_000);
    assert!(observe(&service, "estimated", 16_000)["automatic_action"].is_null());
    assert_eq!(
        observe(&service, "unmetered", FOUR_HOURS + 17_000)["automatic_action"],
        "check"
    );
    service.start(None).unwrap();
    offer(&service);
    service.end(Action::Check, Ok(()));
    assert_eq!(value(service.snapshot())["automatic_action"], "download");
}

#[test]
fn automatic_network_retry_has_bounded_backoff_and_manual_and_trust_errors_do_not_loop() {
    let root = tempfile::tempdir().unwrap();
    let service = open(root.path(), WINDOWS);
    observe(&service, "unknown", 0);
    let mut now = 12_000;
    for delay in [60_000, 300_000, 1_800_000, FOUR_HOURS, FOUR_HOURS] {
        assert_eq!(
            observe(&service, "unknown", now)["automatic_action"],
            "check"
        );
        service.start(None).unwrap();
        service.end(Action::Check, Err("UPDATE_NETWORK"));
        let failed = value(service.snapshot());
        assert_eq!(failed["wait_reason"], "retry");
        assert!((delay - 1000..=delay).contains(&failed["next_check_ms"].as_u64().unwrap()));
        now += delay + 2000;
    }
    observe(&service, "offline", now - 100_000);
    assert_eq!(
        observe(&service, "unknown", now - 99_000)["automatic_action"],
        "check"
    );
    for (manual, code) in [(false, "UPDATE_SIGNATURE"), (true, "UPDATE_NETWORK")] {
        offer(&service);
        service.start(Some((Action::Check, manual))).unwrap();
        service.end(Action::Check, Err(code));
        let failed = value(service.snapshot());
        assert!(failed["candidate"].is_null());
        assert_eq!(failed["catalog_verified"], false);
        assert!(failed["next_check_ms"].as_u64().unwrap() > FOUR_HOURS - 1000);
        assert_eq!(value(service.download(true, true))["outcome"], "failed");
    }
}

#[test]
fn automatic_eligibility_requires_live_network_intent_no_deferral_and_an_active_target() {
    let root = tempfile::tempdir().unwrap();
    let service = open(root.path(), WINDOWS);
    let release = offer(&service);
    for (network, expected) in [
        ("offline", false),
        ("unrecognized", false),
        ("metered", false),
        ("estimated", true),
        ("unmetered", true),
    ] {
        let view = observe(&service, network, 0);
        assert_eq!(view["automatic_action"] == "download", expected);
    }
    service.preferences(true, "notify".into());
    assert_eq!(value(service.snapshot())["wait_reason"], "notify");
    service.preferences(true, "any".into());
    assert_eq!(
        observe(&service, "unknown", 0)["automatic_action"],
        "download"
    );
    assert_eq!(
        observe(&service, "metered", 0)["automatic_action"],
        "download"
    );
    assert_eq!(value(service.defer())["deferred"], release.version);
    assert_eq!(value(service.snapshot())["wait_reason"], "deferred");
    service.preferences(false, "any".into());
    assert!(observe(&service, "unmetered", FOUR_HOURS)["automatic_action"].is_null());
    assert_eq!(
        value(service.preferences(true, "unmetered".into()))["automatic_action"],
        "check"
    );
    let again = open(root.path(), WINDOWS);
    assert_eq!(value(again.snapshot())["deferred"], release.version);
    for target in ["system-managed", "linux-browser-deb", "development"] {
        let disabled = open(root.path(), target);
        observe(&disabled, "unmetered", 0);
        assert_eq!(
            observe(&disabled, "unmetered", FOUR_HOURS)["wait_reason"],
            "unsupported"
        );
    }
}

#[test]
fn check_cannot_reuse_old_candidate_and_expiry_revokes_ready_on_every_target() {
    let root = tempfile::tempdir().unwrap();
    for target in [WINDOWS, LINUX_DEB, ANDROID] {
        let service = open(root.path(), target);
        observe(&service, "unmetered", 0);
        let release = offer(&service);
        {
            let mut state = service.state.lock().unwrap();
            state.phase = "ready";
            state.catalog_expires_at = Utc::now().timestamp();
        }
        let view = value(service.snapshot());
        assert_eq!(view["error"], "UPDATE_EXPIRED");
        assert!(view["candidate"].is_null());
        assert_eq!(view["package_verified"], false);
        assert_eq!(
            value(service.prepare_install_for(release.version, release.sha256))["ok"],
            false
        );
        offer(&service);
        service.start(Some((Action::Check, true))).unwrap();
        assert!(value(service.snapshot())["candidate"].is_null());
        service.end(Action::Check, Err("UPDATE_REPLAY"));
        assert_eq!(value(service.snapshot())["last_checked"], 0);
        assert_eq!(value(service.download(true, true))["outcome"], "failed");
    }
}

#[test]
fn user_cancel_is_not_a_network_interrupt_and_can_only_be_released_by_a_manual_retry() {
    let root = tempfile::tempdir().unwrap();
    let service = open(root.path(), WINDOWS);
    let release = begin_transfer(&service, false);
    let stage = service.root.join("payload.part");
    fs::write(&stage, tests::fixture().2).unwrap();
    service.cancel();
    assert_eq!(
        service.commit_package(&stage, &release, receipt(&release)),
        Err("UPDATE_CANCELED")
    );
    service.end(Action::Download, Err("UPDATE_CANCELED"));
    assert!(!service.package_path().exists());
    assert_eq!(
        observe(&service, "unmetered", 100)["wait_reason"],
        "canceled"
    );
    assert_eq!(
        service.start(Some((Action::Download, true))),
        Ok(Action::Download)
    );
    service
        .commit_package(&stage, &release, receipt(&release))
        .unwrap();
    service.end(Action::Download, Ok(()));
    assert_eq!(value(service.snapshot())["can_install"], true);
    assert_eq!(service.clear_package_cache(), "OK");
    assert!(!service.package_path().exists());
    assert_eq!(
        observe(&service, "unmetered", 200)["wait_reason"],
        "canceled"
    );
}

#[test]
fn disabling_while_bytes_are_complete_beats_publication_and_waits_for_the_actual_worker() {
    let root = tempfile::tempdir().unwrap();
    let service = open(root.path(), WINDOWS);
    let worker = service.operation.lock().unwrap();
    let release = begin_transfer(&service, false);
    let stage = service.root.join("download.part");
    fs::write(&stage, tests::fixture().2).unwrap();
    let requesting = service.clone();
    let thread = std::thread::spawn(move || requesting.preferences(true, "notify".into()));
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while !service.canceled.load(Ordering::Acquire) {
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert!(!thread.is_finished());
    assert_eq!(
        service.commit_package(&stage, &release, receipt(&release)),
        Err("UPDATE_CANCELED")
    );
    assert!(!service.package_path().exists());
    assert!(!service.root.join("package-receipt.json").exists());
    service.end(Action::Download, Err("UPDATE_CANCELED"));
    drop(worker);
    let result = value(thread.join().unwrap());
    assert_eq!(result["outcome"], "completed");
    assert_eq!(result["download_policy"], "notify");
    assert_eq!(result["operation_finished"], true);
    let reopened = open(root.path(), WINDOWS);
    assert_eq!(value(reopened.snapshot())["download_policy"], "notify");
}

#[test]
fn metering_and_background_changes_invalidate_only_the_right_worker() {
    let root = tempfile::tempdir().unwrap();
    let service = open(root.path(), ANDROID);
    begin_transfer(&service, false);
    observe(&service, "metered", 1);
    assert!(service.canceled.load(Ordering::Acquire));
    service.end(Action::Download, Err("UPDATE_CANCELED"));
    assert_eq!(
        observe(&service, "unmetered", 2)["automatic_action"],
        "download"
    );
    service.start(Some((Action::Download, true))).unwrap();
    observe(&service, "metered", 3);
    assert!(!service.canceled.load(Ordering::Acquire));
    service.observe_environment(false, "unknown".into(), 4);
    assert!(service.canceled.load(Ordering::Acquire));
    service.end(Action::Download, Err("UPDATE_CANCELED"));
    assert_eq!(value(service.download(true, false))["outcome"], "busy");
    assert_eq!(observe(&service, "unmetered", 3)["wait_reason"], "inactive");
    observe(&service, "unmetered", 11_000);
    service.start(None).unwrap();
    service.observe_environment(false, "unknown".into(), 12_000);
    offer(&service);
    service.end(Action::Check, Ok(()));
    assert!(value(service.snapshot())["candidate"].is_null());
    assert_eq!(
        observe(&service, "unmetered", 13_000)["automatic_action"],
        "check"
    );
}

#[test]
fn verified_builtin_origin_survives_switch_and_restart_but_never_supplies_offline_authority() {
    let root = tempfile::tempdir().unwrap();
    let service = open(root.path(), WINDOWS);
    let release = offer(&service);
    write_cache(&service, &release);
    service.restore_package().unwrap();
    let before = fs::read(service.root.join("package-receipt.json")).unwrap();
    let view = value(service.set_download_source("github".into()));
    assert_eq!(view["download_source"], "github");
    assert_eq!(view["downloaded_from"], "memo");
    assert_eq!(view["package_verified"], true);
    assert_eq!(view["observed_package_url"], receipt(&release).selected_url);
    assert_eq!(view["selected_package_url"], release.url);
    assert_eq!(
        fs::read(service.root.join("package-receipt.json")).unwrap(),
        before
    );
    let again = open(root.path(), WINDOWS);
    let waiting = observe(&again, "offline", 0);
    assert_eq!(waiting["phase"], "pending_verification");
    assert_eq!(waiting["package_verified"], false);
    assert!(waiting["candidate"].is_null());
    offer(&again);
    again.restore_package().unwrap();
    let verified = observe(&again, "unmetered", 1);
    assert_eq!(verified["downloaded_from"], "memo");
    assert_eq!(verified["can_install"], true);
    assert!(verified["automatic_action"].is_null());
    assert_eq!(value(again.download(true, false))["outcome"], "merged");
    let wrong = value(again.prepare_install_for(release.version, "0".repeat(64)));
    assert_eq!(wrong["error"], "UPDATE_CHANGED");
    assert_eq!(value(again.snapshot())["can_install"], true);
}

#[test]
fn wrong_origin_mixed_receipts_and_malformed_packages_never_reach_ready_or_loop() {
    let root = tempfile::tempdir().unwrap();
    let service = open(root.path(), WINDOWS);
    let release = offer(&service);
    let path = service.root.join("package-receipt.json");
    for kind in 0..6 {
        write_cache(&service, &release);
        let mut record = receipt(&release);
        match kind {
            0 => record.source = DownloadSource::Custom,
            1 => record.redirect_url = Some("https://example.org/?secret=redacted".into()),
            2 => record.target = ANDROID.into(),
            3 => record.sha256 = "0".repeat(64),
            4 => fs::write(service.package_path(), b"mixed replacement").unwrap(),
            _ => (),
        }
        write_json(&path, &record).unwrap();
        if kind == 5 {
            fs::remove_file(&path).unwrap();
        }
        service.restore_package().unwrap();
        let snapshot = observe(&service, "unmetered", 0);
        assert_eq!(snapshot["phase"], "available");
        assert_eq!(snapshot["package_verified"], false);
        assert!(snapshot["automatic_action"].is_null());
        assert_eq!(snapshot["wait_reason"], "verification");
        assert!(!snapshot.to_string().contains("secret="));
    }
}

#[test]
fn a_package_finishing_after_expiry_is_discarded_before_any_file_is_replaced() {
    let root = tempfile::tempdir().unwrap();
    let service = open(root.path(), WINDOWS);
    let release = begin_transfer(&service, false);
    let stage = service.root.join("download.part");
    fs::write(&stage, tests::fixture().2).unwrap();
    service.state.lock().unwrap().catalog_expires_at = 0;
    let result = service.commit_package(&stage, &release, receipt(&release));
    assert_eq!(result, Err("UPDATE_EXPIRED"));
    service.end(Action::Download, result);
    assert!(!service.package_path().exists());
    assert!(!service.root.join("package-receipt.json").exists());
    assert!(value(service.snapshot())["candidate"].is_null());
}

#[test]
fn a_corrupt_export_source_revokes_ready_and_does_not_trigger_a_replacement_fetch() {
    let root = tempfile::tempdir().unwrap();
    let service = open(root.path(), WINDOWS);
    let release = offer(&service);
    write_cache(&service, &release);
    service.restore_package().unwrap();
    fs::write(service.package_path(), b"changed").unwrap();
    let destination = root.path().join("saved.exe");
    assert_eq!(service.export_package(&destination), Err("UPDATE_PACKAGE"));
    assert!(!destination.exists());
    let view = observe(&service, "unmetered", 0);
    assert_eq!(view["can_install"], false);
    assert!(view["automatic_action"].is_null());
}
