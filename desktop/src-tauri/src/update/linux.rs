//! The ordinary desktop process owns the save barrier. Only the fixed system helper opens APT.
use djhx_memo_core::{Release, UpdateService};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Write},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::{ChildStdout, Command, Stdio},
};
use tauri::Manager;
use tauri_plugin_dialog::DialogExt;

const PROGRAM: &str = "/usr/bin/djhx-memo";
const HELPER: &str = "/usr/libexec/djhx-memo/install-deb";
const POLICY: &str = "/usr/share/polkit-1/actions/site.djhx.memo.install-deb.policy";
const PKEXEC: &str = "/usr/bin/pkexec";
const STATE: &str = "UPDATE_LINUX_STATE";
const OLD: &str = env!("CARGO_PKG_VERSION");

fn fixed_command(path: &str) -> Command {
    let mut cmd = Command::new(path);
    cmd.env_clear()
        .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
        .env("LC_ALL", "C");
    cmd
}

fn system_output(path: &str, args: &[&str]) -> Option<String> {
    let mut child = fixed_command(path)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    // Never hang on a session name service or an unexpected package tool.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(8))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut bytes = Vec::new();
    child
        .stdout
        .take()?
        .take(4097)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > 4096 {
        return None;
    }
    Some(String::from_utf8(bytes).ok()?.trim_end().to_owned())
}

fn installed_status() -> Option<String> {
    system_output(
        "/usr/bin/dpkg-query",
        &[
            "-W",
            "-f=${Status}\t${Architecture}\t${Version}",
            "djhx-memo",
        ],
    )
}

fn configured_version() -> Option<String> {
    let state = installed_status()?;
    parse_version(&state)
}

fn parse_version(state: &str) -> Option<String> {
    let (status, version) = state.rsplit_once('\t')?;
    (status == "install ok installed\tamd64" || status == "hold ok installed\tamd64")
        .then(|| version.to_owned())
}

fn official_program(id: &str) -> bool {
    cfg!(feature = "official-deb")
        && !cfg!(debug_assertions)
        && cfg!(target_arch = "x86_64")
        && id == djhx_memo_core::APPLICATION_ID
        && std::env::current_exe().ok().as_deref() == Some(Path::new(PROGRAM))
}

fn package_owns(path: &str) -> bool {
    system_output("/usr/bin/dpkg-query", &["-S", path]).is_some_and(|owner| {
        owner == format!("djhx-memo: {path}") || owner == format!("djhx-memo:amd64: {path}")
    })
}

fn protected_file(path: &str) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && m.uid() == 0 && m.mode() & 0o022 == 0)
}

fn matches_channel(official: bool, owner: Option<&str>) -> bool {
    official
        && matches!(
            owner,
            None | Some("djhx-memo: /usr/bin/djhx-memo" | "djhx-memo:amd64: /usr/bin/djhx-memo")
        )
}

fn channel(official: bool, owner: Option<&str>) -> &'static str {
    if matches_channel(official, owner) {
        "linux-x86_64-deb"
    } else if !official && cfg!(target_arch = "x86_64") {
        "linux-browser-deb"
    } else {
        "system-managed"
    }
}

pub(super) fn target(id: &str) -> &'static str {
    let marked = official_program(id);
    let owner = if marked {
        system_output("/usr/bin/dpkg-query", &["-S", PROGRAM])
    } else {
        None
    };
    channel(marked, owner.as_deref())
}

pub(super) fn installation_limit() -> Option<&'static str> {
    let checker = "/usr/libexec/djhx-memo/check-apt-plan";
    let helper = protected_file(HELPER) && package_owns(HELPER);
    let status = if helper && executable(HELPER) {
        system_output(HELPER, &["--status"])
    } else {
        None
    };
    if transaction_in_progress(status.as_deref(), submitted()) {
        return Some("transaction");
    }
    if !helper
        || [PROGRAM, POLICY, checker]
            .iter()
            .any(|p| !protected_file(p) || !package_owns(p))
    {
        return Some("ownership");
    }
    let Some(raw) = installed_status() else {
        return Some("tools");
    };
    if parse_version(&raw).as_deref() != Some(OLD) {
        return Some("version");
    }
    if raw.starts_with("hold ") {
        return Some("held");
    }
    if [PROGRAM, HELPER, checker].iter().any(|p| !executable(p)) {
        return Some("tools");
    }
    if [
        PKEXEC,
        "/usr/bin/apt-get",
        "/usr/bin/dpkg",
        "/usr/bin/dpkg-query",
        "/usr/bin/dpkg-deb",
        "/usr/bin/setfacl",
    ]
    .into_iter()
    .any(|p| !protected_file(p) || !executable(p))
        || system_output("/usr/bin/getent", &["passwd", "_apt"]).is_none()
    {
        return Some("tools");
    }
    if !matches!(
        system_output("/usr/bin/dpkg-query", &["-S", "/usr/bin/apt-get"]).as_deref(),
        Some("apt: /usr/bin/apt-get" | "apt:amd64: /usr/bin/apt-get")
    ) {
        return Some("apt_plan");
    }
    (status.as_deref() != Some("IDLE")).then_some("unknown")
}

fn submitted() -> bool {
    Path::new("/var/lib/djhx-memo-updater/submitted")
        .try_exists()
        .unwrap_or(true)
}

fn transaction_in_progress(status: Option<&str>, submitted: bool) -> bool {
    status == Some("BUSY") || (submitted && status != Some("IDLE"))
}

fn executable(path: &str) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.mode() & 0o111 != 0)
}

fn current_install_safe() -> bool {
    protected_file(HELPER)
        && package_owns(HELPER)
        && system_output(HELPER, &["--status"]).as_deref() == Some("IDLE")
        && configured_version().as_deref() == Some(OLD)
}

pub(super) fn guard_recovery(app: &tauri::AppHandle) -> bool {
    // Only a DEB service can hold an installation intent on Linux.
    // A replaced executable can acquire the "(deleted)" suffix mid-flight.
    if current_install_safe() {
        return true;
    }
    app.state::<crate::Backend>().core.suspend_for_recovery();
    stop(app, false);
    false
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Attempt {
    id: uuid::Uuid,
    previous: String,
    target: String,
    sha256: String,
}

fn receipt_path(paths: &djhx_memo_core::StoragePaths) -> PathBuf {
    Path::new(&paths.state).join("bootstrap/linux-deb-attempt.json")
}

fn persist(path: &Path, attempt: &Attempt) -> Result<(), &'static str> {
    let dir = path.parent().ok_or(STATE)?;
    let mut temp = tempfile::NamedTempFile::new_in(dir).map_err(|_| STATE)?;
    serde_json::to_writer(&mut temp, attempt).map_err(|_| STATE)?;
    temp.as_file().sync_all().map_err(|_| STATE)?;
    temp.persist_noclobber(path).map_err(|_| STATE)?;
    File::open(dir)
        .and_then(|f| f.sync_all())
        .map_err(|_| STATE)
}

#[derive(PartialEq, Debug)]
enum Outcome {
    Old,
    Installed,
    Reopened,
    Uncertain,
}

fn outcome(attempt: &Attempt, running: &str, idle: bool, configured: Option<&str>) -> Outcome {
    if idle {
        if configured == Some(&attempt.target) {
            return if running == attempt.target {
                Outcome::Reopened
            } else {
                Outcome::Installed
            };
        }
        if configured == Some(&attempt.previous) && running == attempt.previous {
            return Outcome::Old;
        }
    }
    Outcome::Uncertain
}

fn classify(attempt: &Attempt) -> Outcome {
    let idle =
        protected_file(HELPER) && system_output(HELPER, &["--status"]).as_deref() == Some("IDLE");
    let version = configured_version();
    let observed = outcome(attempt, OLD, idle, version.as_deref());
    // A later, manually installed repair release can also clear an interrupted attempt.
    if observed == Outcome::Uncertain
        && idle
        && version.as_deref() == Some(OLD)
        && fixed_command("/usr/bin/dpkg")
            .args(["--compare-versions", OLD, "gt", &attempt.target])
            .status()
            .is_ok_and(|s| s.success())
    {
        Outcome::Reopened
    } else {
        observed
    }
}

fn forget(path: &Path) -> io::Result<()> {
    fs::remove_file(path)?;
    File::open(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?.sync_all()
}

fn stop(app: &tauri::AppHandle, installed: bool) {
    // The process stays behind the save barrier through dismissal of the native dialog.
    let msg = if installed {
        "已安装更新。关闭后重新打开阳墨随记以使用新版本。\nUpdate installed. Close and reopen DJHX MEMO to use the new version."
    } else {
        "安装状态待确认。请等待系统安装结束，或通过系统包管理器检查并修复后重开。\nInstallation status is uncertain. Check your system package manager before reopening."
    };
    let exiting = app.clone();
    app.dialog().message(msg).show(move |_| exiting.exit(0));
}

/// Consult package state before opening any workspace following an interrupted handoff.
pub(crate) fn may_open(
    app: &tauri::AppHandle,
    paths: &djhx_memo_core::StoragePaths,
    id: &str,
) -> bool {
    if !official_program(id) {
        return true;
    }
    let path = receipt_path(paths);
    let result = match path.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            // Another desktop user may own the transaction and its private receipt.
            // A missing optional installer cannot block ordinary launches. A
            // submitted transaction, version change or active helper must.
            let status = if protected_file(HELPER) && executable(HELPER) && package_owns(HELPER) {
                system_output(HELPER, &["--status"])
            } else {
                None
            };
            let changed = package_owns(PROGRAM)
                && installed_status().is_some_and(|s| parse_version(&s).as_deref() != Some(OLD));
            let marker = submitted();
            if transaction_in_progress(status.as_deref(), marker)
                || changed
                || (marker && !current_install_safe())
            {
                Outcome::Uncertain
            } else {
                return true;
            }
        }
        Ok(meta) if meta.is_file() && meta.len() <= 2048 => fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .map_or(Outcome::Uncertain, |a| classify(&a)),
        _ => Outcome::Uncertain,
    };
    if matches!(result, Outcome::Old | Outcome::Reopened) && forget(&path).is_ok() {
        return true;
    }
    stop(app, result == Outcome::Installed);
    false
}

fn response(reader: &mut BufReader<ChildStdout>) -> Result<String, &'static str> {
    let mut line = String::new();
    reader.take(65).read_line(&mut line).map_err(|_| STATE)?;
    if line.len() > 64 || !line.ends_with('\n') {
        return Err(STATE);
    }
    Ok(line.trim_end_matches('\n').to_string())
}

fn helper_error(line: &str) -> &str {
    match line {
        "UPDATE_UNAVAILABLE"
        | "UPDATE_UNSUPPORTED"
        | "UPDATE_CANCELED"
        | "UPDATE_LINUX_AUTH"
        | "UPDATE_LINUX_BUSY"
        | "UPDATE_LINUX_APT"
        | "UPDATE_LINUX_STATE"
        | "UPDATE_PACKAGE"
        | "UPDATE_STORAGE"
        | "UPDATE_REPLAY"
        | "UPDATE_SIGNATURE"
        | "UPDATE_CHANGED"
        | "UPDATE_EXPIRED"
        | "UPDATE_INCOMPATIBLE"
        | "UPDATE_CATALOG" => line,
        _ => STATE,
    }
}

fn authorization_error(status: Option<i32>) -> Option<&'static str> {
    match status {
        Some(126) => Some("UPDATE_CANCELED"),
        Some(127) => Some("UPDATE_LINUX_AUTH"),
        _ => None,
    }
}

fn handoff(service: &UpdateService, release: &Release, path: &Path) -> Result<(), String> {
    // pkexec identifies the requesting session itself. Passwords never pass through app pipes.
    let mut child = Command::new(PKEXEC)
        .args(["--disable-internal-agent", HELPER])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "UPDATE_LINUX_AUTH")?;
    let mut input = child.stdin.take().ok_or(STATE)?;
    let mut output = BufReader::new(child.stdout.take().ok_or(STATE)?);
    let mut authorized = false;
    let transfer = (|| -> Result<(), String> {
        let ready = response(&mut output)?;
        if ready != "READY" {
            return Err(helper_error(&ready).to_owned());
        }
        authorized = true;
        if configured_version().as_deref() != Some(OLD) {
            return Err(STATE.into());
        }
        let envelope = service.refresh_linux_install(release)?;
        let mut deb = File::open(path).map_err(|_| "UPDATE_PACKAGE")?;
        if deb.metadata().map_err(|_| "UPDATE_PACKAGE")?.len() != release.size
            || envelope.len() > 1_048_576
        {
            return Err("UPDATE_PACKAGE".into());
        }
        input
            .write_all(&(envelope.len() as u32).to_be_bytes())
            .and_then(|_| input.write_all(&envelope))
            .map_err(|_| STATE)?;
        let copied = io::copy(&mut (&mut deb).take(release.size), &mut input).map_err(|_| STATE)?;
        if copied != release.size {
            return Err("UPDATE_PACKAGE".into());
        }
        Ok(())
    })();
    drop(input); // EOF aborts incomplete frames. Never kill an APT transaction.
    let verdict = if transfer.is_ok() {
        response(&mut output).ok()
    } else {
        None
    };
    let status = child.wait().map_err(|_| STATE)?;
    if !authorized && let Some(code) = authorization_error(status.code()) {
        return Err(code.into());
    }
    transfer?;
    if status.success() && verdict.as_deref() == Some("INSTALLED") {
        Ok(())
    } else {
        Err(helper_error(verdict.as_deref().unwrap_or("")).to_owned())
    }
}

pub(super) fn restore_ready(service: &UpdateService, prepared: &serde_json::Value) {
    if let Ok(release) = serde_json::from_value(prepared["release"].clone()) {
        let _ = service.cancel_linux_install(&release);
    }
}

// Only the fixed, root-owned binary is started. An inherited private socket
// ties its wait to this process even if a PID is recycled. The parent's endpoint
// is retained until OS process teardown; no GUI is ever started as root.
fn relaunch(id: uuid::Uuid) -> io::Result<()> {
    use std::os::{fd::OwnedFd, unix::net::UnixStream};
    let (mut parent, child) = UnixStream::pair()?;
    parent.write_all(id.as_bytes())?;
    let mut command = Command::new(PROGRAM);
    command
        .arg(format!("--memo-update={id}"))
        .stdin(Stdio::from(OwnedFd::from(child)))
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    for key in [
        "LD_PRELOAD",
        "LD_LIBRARY_PATH",
        "GTK_MODULES",
        "GTK_PATH",
        "GIO_EXTRA_MODULES",
    ] {
        command.env_remove(key);
    }
    parent.set_read_timeout(Some(std::time::Duration::from_secs(10)))?;
    let mut child = command.spawn()?;
    // Prove that the new executable understood the handoff before exiting the
    // only usable UI. A failed spawn or incompatible child takes the manual path.
    let mut ack = [0; 1];
    if parent.read_exact(&mut ack).is_err() || ack != [1] {
        let _ = parent.shutdown(std::net::Shutdown::Both);
        let _ = child.try_wait();
        return Err(io::Error::other("UPDATE_LINUX_HANDOFF"));
    }
    parent.write_all(&[2])?;
    // This endpoint must outlive all Tauri-managed single-instance and storage locks.
    std::mem::forget(parent);
    Ok(())
}

pub(crate) fn wait_for_exit(id: uuid::Uuid) -> bool {
    use std::os::{fd::AsFd, unix::net::UnixStream};
    let Ok(fd) = io::stdin().as_fd().try_clone_to_owned() else {
        return false;
    };
    wait_for_parent(UnixStream::from(fd), id)
}

fn wait_for_parent(mut parent: std::os::unix::net::UnixStream, id: uuid::Uuid) -> bool {
    if parent
        .set_read_timeout(Some(std::time::Duration::from_secs(30)))
        .is_err()
    {
        return false;
    }
    let mut bytes = [0; 16];
    parent.read_exact(&mut bytes).is_ok()
        && &bytes == id.as_bytes()
        && parent.write_all(&[1]).is_ok()
        && parent.read_exact(&mut bytes[..1]).is_ok()
        && bytes[0] == 2
        && matches!(parent.read(&mut [0]), Ok(0))
}

pub(super) fn install(
    app: &tauri::AppHandle,
    prepared: &serde_json::Value,
    id: uuid::Uuid,
) -> Result<(), String> {
    let release: Release =
        serde_json::from_value(prepared["release"].clone()).map_err(|_| "UPDATE_PACKAGE")?;
    let cached = Path::new(prepared["path"].as_str().ok_or("UPDATE_PACKAGE")?);
    let updates = app.state::<std::sync::Arc<super::Updates>>();
    let service = &updates.service;
    let paths = app.state::<crate::storage::BootstrapPaths>();
    let receipt = receipt_path(&paths.0);
    let attempt = Attempt {
        id,
        previous: OLD.into(),
        target: release.version.clone(),
        sha256: release.sha256.clone(),
    };
    let limit = installation_limit();
    if target(app.config().identifier.as_str()) != "linux-x86_64-deb" || limit.is_some() {
        service.linux_install_limit(limit.or(Some("unknown")));
        if classify(&attempt) == Outcome::Old {
            return Err("UPDATE_UNSUPPORTED".into());
        }
        stop(
            app,
            configured_version().as_deref() == Some(&release.version),
        );
        return Ok(());
    }
    if let Err(code) = persist(&receipt, &attempt) {
        if !matches!(receipt.try_exists(), Ok(false)) || classify(&attempt) != Outcome::Old {
            stop(app, false);
            return Ok(());
        }
        return Err(code.into());
    }
    let result = handoff(service, &release, cached);
    match result.as_ref().map_err(String::as_str) {
        Err("UPDATE_LINUX_AUTH") => service.linux_install_limit(Some("authorization")),
        Err("UPDATE_LINUX_APT") => service.linux_install_limit(Some("apt_plan")),
        _ => {}
    }
    match classify(&attempt) {
        Outcome::Old if forget(&receipt).is_ok() => {
            // Another user may already have installed it. Only allow editing on the intact old version.
            result.and(Err("UPDATE_LINUX_APT".into()))
        }
        Outcome::Installed
            if result.is_ok()
                && protected_file(PROGRAM)
                && package_owns(PROGRAM)
                && protected_file(HELPER)
                && package_owns(HELPER)
                && classify(&attempt) == Outcome::Installed
                && relaunch(attempt.id).is_ok() =>
        {
            app.exit(0);
            Ok(())
        }
        outcome => {
            stop(app, outcome == Outcome::Installed);
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_optional_tools_only_block_startup_with_an_active_transaction() {
        assert!(!transaction_in_progress(None, false));
        assert!(transaction_in_progress(Some("BUSY"), false));
        assert!(transaction_in_progress(None, true));
        assert!(!transaction_in_progress(Some("IDLE"), true));
        assert_eq!(
            parse_version("hold ok installed\tamd64\t0.3.6").as_deref(),
            Some("0.3.6")
        );
        assert_eq!(parse_version("install ok unpacked\tamd64\t0.3.6"), None);
    }

    #[test]
    fn channel_is_independent_of_installation_tools_and_policy() {
        assert_eq!(channel(true, None), "linux-x86_64-deb");
        assert_eq!(
            channel(true, Some("downstream: /usr/bin/djhx-memo")),
            "system-managed"
        );
        assert!(matches_channel(true, None));
        assert!(matches_channel(
            true,
            Some("djhx-memo:amd64: /usr/bin/djhx-memo")
        ));
        assert!(!matches_channel(
            false,
            Some("djhx-memo: /usr/bin/djhx-memo")
        ));
        assert!(!matches_channel(
            true,
            Some("downstream: /usr/bin/djhx-memo")
        ));
        assert_eq!(authorization_error(Some(126)), Some("UPDATE_CANCELED"));
        assert_eq!(authorization_error(Some(127)), Some("UPDATE_LINUX_AUTH"));
        assert_eq!(authorization_error(Some(1)), None);
    }

    #[test]
    fn handoff_requires_matching_token_commit_and_eof() {
        use std::os::unix::net::UnixStream;
        for (matches, commit) in [(false, false), (true, false), (true, true)] {
            let id = uuid::Uuid::new_v4();
            let (mut parent, child) = UnixStream::pair().unwrap();
            parent
                .set_read_timeout(Some(std::time::Duration::from_secs(2)))
                .unwrap();
            let sent = if matches { id } else { uuid::Uuid::new_v4() };
            parent.write_all(sent.as_bytes()).unwrap();
            let worker = std::thread::spawn(move || wait_for_parent(child, id));
            let mut ack = [0];
            if matches {
                parent.read_exact(&mut ack).unwrap();
                assert_eq!(ack, [1]);
                if commit {
                    parent.write_all(&[2]).unwrap();
                }
                assert!(!worker.is_finished());
            }
            drop(parent);
            assert_eq!(worker.join().unwrap(), matches && commit);
        }
    }
    #[test]
    fn recovery_needs_idle_transaction_and_configured_version() {
        let a = Attempt {
            id: uuid::Uuid::new_v4(),
            previous: "0.3.2".into(),
            target: "0.3.3".into(),
            sha256: "a".repeat(64),
        };
        assert_eq!(outcome(&a, "0.3.2", true, Some("0.3.2")), Outcome::Old);
        assert_eq!(
            outcome(&a, "0.3.2", false, Some("0.3.2")),
            Outcome::Uncertain
        );
        assert_eq!(outcome(&a, "0.3.2", true, None), Outcome::Uncertain);
        assert_eq!(
            outcome(&a, "0.3.2", true, Some("0.3.3")),
            Outcome::Installed
        );
        assert_eq!(outcome(&a, "0.3.3", true, Some("0.3.3")), Outcome::Reopened);
    }
}
