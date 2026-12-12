use super::protocol::{self, Anchor, MAX_ENVELOPE, Result};
use djhx_memo_core::{verify_linux_deb_catalog, verify_linux_deb_identity};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use semver::Version;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::AsFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use tempfile::NamedTempFile;

const STATE: &str = "/var/lib/djhx-memo-updater";
const HELPER: &str = "/usr/libexec/djhx-memo/install-deb";
const BUSY: &str = "UPDATE_LINUX_BUSY";
const STATE_ERROR: &str = "UPDATE_LINUX_STATE";
const APT: &str = "UPDATE_LINUX_APT";
const STORAGE: &str = "UPDATE_STORAGE";

pub(super) fn run() -> Result<&'static str> {
    let args: Vec<_> = std::env::args_os().skip(1).take(2).collect();
    match args.as_slice() {
        [arg] if arg == "--status" => status(),
        [arg] if arg == "--check-apt-plan" && rustix::process::geteuid().is_root() => {
            check_apt_plan()
        }
        [] if rustix::process::geteuid().is_root()
            && std::env::var("PKEXEC_UID")
                .ok()
                .and_then(|uid| uid.parse::<u32>().ok())
                .is_some_and(|uid| uid > 0)
            && std::env::current_exe().ok().as_deref() == Some(Path::new(HELPER)) =>
        {
            install()
        }
        _ => Err("UPDATE_LINUX_AUTH".into()),
    }
}

fn command(exe: &str) -> Command {
    let mut cmd = Command::new(exe);
    cmd.env_clear()
        .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
        .env("LC_ALL", "C")
        .env("DEBIAN_FRONTEND", "noninteractive")
        .env("HOME", "/root")
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd
}

fn installed() -> Result<String> {
    let result = command("/usr/bin/dpkg-query")
        .args([
            "--show",
            "--showformat=${Status}\t${Version}\t${Architecture}",
            "djhx-memo:amd64",
        ])
        .stdout(Stdio::piped())
        .output()
        .map_err(|_| STATE_ERROR)?;
    let text = std::str::from_utf8(&result.stdout).map_err(|_| STATE_ERROR)?;
    let parts: Vec<_> = text.split('\t').collect();
    if !result.status.success()
        || parts.len() != 3
        || parts[0] != "install ok installed"
        || parts[2] != "amd64"
        || Version::parse(parts[1]).is_err()
    {
        return Err(STATE_ERROR.into());
    }
    Ok(parts[1].to_owned())
}

fn check_system() -> Result<()> {
    let release = fs::read_to_string("/etc/os-release").map_err(|_| STATE_ERROR)?;
    if !cfg!(target_arch = "x86_64")
        || !release
            .lines()
            .any(|s| s == "ID=ubuntu" || s == "ID=\"ubuntu\"")
        || !release
            .lines()
            .any(|s| s == "VERSION_ID=24.04" || s == "VERSION_ID=\"24.04\"")
    {
        return Err(STATE_ERROR.into());
    }
    for path in [
        HELPER,
        "/usr/bin/djhx-memo",
        "/usr/libexec/djhx-memo/check-apt-plan",
    ] {
        let output = command("/usr/bin/dpkg-query")
            .args(["--search", path])
            .stdout(Stdio::piped())
            .output()
            .map_err(|_| STATE_ERROR)?;
        let owner = std::str::from_utf8(&output.stdout).map_err(|_| STATE_ERROR)?;
        if !output.status.success()
            || !(owner.trim_end() == format!("djhx-memo: {path}")
                || owner.trim_end() == format!("djhx-memo:amd64: {path}"))
        {
            return Err(STATE_ERROR.into());
        }
    }
    Ok(())
}

fn newer_than_installed(wanted: &str) -> Result<String> {
    let current = installed()?;
    if Version::parse(wanted).map_err(|_| STATE_ERROR)?
        <= Version::parse(&current).map_err(|_| STATE_ERROR)?
        || !command("/usr/bin/dpkg")
            .args(["--compare-versions", wanted, "gt", &current])
            .status()
            .is_ok_and(|s| s.success())
    {
        return Err(STATE_ERROR.into());
    }
    Ok(current)
}

fn initialize(root: &Path) -> Result<()> {
    if !root.try_exists().map_err(|_| STORAGE)? {
        // Publish a complete root on first use. A concurrent authorization or
        // power loss must never leave an existing root with a resettable anchor.
        let parent = root.parent().ok_or(STORAGE)?;
        let temp = tempfile::Builder::new()
            .prefix(".djhx-update-")
            .tempdir_in(parent)
            .map_err(|_| STORAGE)?;
        let dir = temp.path();
        atomic_file(&dir.join("install.lock"), b"")?;
        atomic_file(
            &dir.join("anchor.json"),
            &serde_json::to_vec(&Anchor::default()).map_err(|_| STORAGE)?,
        )?;
        fs::create_dir(dir.join("staging")).map_err(|_| STORAGE)?;
        fs::set_permissions(dir.join("staging"), fs::Permissions::from_mode(0o700))
            .map_err(|_| STORAGE)?;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o755)).map_err(|_| STORAGE)?;
        File::open(dir)
            .and_then(|f| f.sync_all())
            .map_err(|_| STORAGE)?;
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        match renameat_with(CWD, dir, CWD, root, RenameFlags::NOREPLACE) {
            Ok(()) => {
                File::open(parent)
                    .and_then(|f| f.sync_all())
                    .map_err(|_| STORAGE)?;
            }
            Err(rustix::io::Errno::EXIST) => {}
            Err(_) => return Err(STORAGE.into()),
        }
    }
    for name in [root.to_owned(), root.join("staging")] {
        let meta = fs::symlink_metadata(name).map_err(|_| STORAGE)?;
        // The staging ACL may give the _apt user traversal via its group mask.
        if !meta.is_dir() || meta.uid() != 0 || meta.mode() & 0o022 != 0 {
            return Err(STORAGE.into());
        }
    }
    Ok(())
}

struct Transaction {
    root: PathBuf,
    stage: PathBuf,
    lock: File,
}

impl Transaction {
    fn acquire() -> Result<Self> {
        let root = PathBuf::from(STATE);
        initialize(&root)?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .open(root.join("install.lock"))
            .map_err(|_| STORAGE)?;
        lock.try_lock().map_err(|e| match e {
            std::fs::TryLockError::WouldBlock => BUSY,
            std::fs::TryLockError::Error(_) => STORAGE,
        })?;
        if orphaned_apt_busy(&root, &kernel_locks()?)? {
            return Err(BUSY.into());
        }
        let stage = root.join("staging");
        let tx = Self { root, stage, lock };
        // A power loss may leave the two fixed files behind. Only this task can
        // change them once the exclusive lock has been acquired.
        tx.clean()?;
        Ok(tx)
    }

    fn clean(&self) -> Result<()> {
        for file in [
            self.stage.join("candidate.deb"),
            self.stage.join("catalog.json"),
            self.root.join("submitted"),
        ] {
            match fs::remove_file(file) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(_) => return Err(STORAGE.into()),
            }
        }
        Ok(())
    }

    fn accept(&self, sequence: u64, digest: String) -> Result<()> {
        let path = self.root.join("anchor.json");
        let saved: Anchor =
            serde_json::from_slice(&read_bounded(&path, 1024)?).map_err(|_| STORAGE)?;
        saved.check(sequence, &digest)?;
        if sequence != saved.sequence {
            atomic_file(
                &path,
                &serde_json::to_vec(&Anchor { sequence, digest }).map_err(|_| STORAGE)?,
            )?;
        }
        Ok(())
    }
}

impl Drop for Transaction {
    fn drop(&mut self) {
        let _ = self.clean();
    }
}

fn read_bounded(path: &Path, max: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(|_| STORAGE)?
        .take(max as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| STORAGE)?;
    if bytes.len() > max {
        return Err(STORAGE.into());
    }
    Ok(bytes)
}

fn atomic_file(path: &Path, data: &[u8]) -> Result<()> {
    let dir = path.parent().ok_or(STORAGE)?;
    let mut pending = NamedTempFile::new_in(dir).map_err(|_| STORAGE)?;
    pending
        .write_all(data)
        .and_then(|()| pending.as_file().sync_all())
        .map_err(|_| STORAGE)?;
    pending.persist(path).map_err(|_| STORAGE)?;
    File::open(dir)
        .and_then(|f| f.sync_all())
        .map_err(|_| STORAGE.into())
}

fn kernel_locks() -> Result<String> {
    fs::read_to_string("/proc/locks").map_err(|_| STATE_ERROR.into())
}

fn locked(path: &Path, locks: &str) -> Result<bool> {
    let lock = fs::symlink_metadata(path).map_err(|_| STATE_ERROR)?;
    if !lock.is_file() || lock.uid() != 0 {
        return Err(STATE_ERROR.into());
    }
    let id = format!(
        "{:02x}:{:02x}:{}",
        rustix::fs::major(lock.dev()),
        rustix::fs::minor(lock.dev()),
        lock.ino()
    );
    Ok(locks
        .lines()
        .any(|line| line.split_ascii_whitespace().any(|f| f == id)))
}

fn orphaned_apt_busy(root: &Path, locks: &str) -> Result<bool> {
    if !root
        .join("submitted")
        .try_exists()
        .map_err(|_| STATE_ERROR)?
    {
        return Ok(false);
    }
    for path in ["/var/lib/dpkg/lock-frontend", "/var/lib/dpkg/lock"] {
        if locked(Path::new(path), locks)? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn status() -> Result<&'static str> {
    let root = Path::new(STATE);
    if !root.try_exists().map_err(|_| STATE_ERROR)? {
        return Ok("IDLE");
    }
    let locks = kernel_locks()?;
    Ok(
        if locked(&root.join("install.lock"), &locks)? || orphaned_apt_busy(root, &locks)? {
            "BUSY"
        } else {
            "IDLE"
        },
    )
}

/// A client which disappears or never finishes its frame cannot hold a root
/// process indefinitely. No timeout applies after the complete frame and EOF.
struct Input {
    pipe: File,
    deadline: Instant,
}

impl Read for Input {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let left = self
            .deadline
            .checked_duration_since(Instant::now())
            .ok_or(io::ErrorKind::TimedOut)?;
        let timeout = Timespec {
            tv_sec: left.as_secs() as i64,
            tv_nsec: left.subsec_nanos().into(),
        };
        let mut fds = [PollFd::new(&self.pipe, PollFlags::IN)];
        if poll(&mut fds, Some(&timeout))? == 0 {
            return Err(io::ErrorKind::TimedOut.into());
        }
        self.pipe.read(buf)
    }
}

// Noble normally passes --no-triggers to explicit dpkg calls and relies on a
// final --configure --pending. Process triggers during this plan instead:
// neither global pending pass belongs in an application update.
const PLAN_OPTIONS: [&str; 8] = [
    "-o",
    "PackageManager::Configure=all",
    "-o",
    "DPkg::ConfigurePending=false",
    "-o",
    "DPkg::TriggersPending=false",
    "-o",
    "DPkg::NoTriggers=false",
];

fn install() -> Result<&'static str> {
    check_system()?;
    if installed()? != env!("CARGO_PKG_VERSION") {
        return Err(STATE_ERROR.into());
    }
    let tx = Transaction::acquire()?;
    let pipe = io::stdin()
        .as_fd()
        .try_clone_to_owned()
        .map_err(|_| STORAGE)?;
    let mut input = Input {
        pipe: File::from(pipe),
        deadline: Instant::now() + Duration::from_secs(180),
    };
    let mut output = io::stdout().lock();
    writeln!(output, "READY")
        .and_then(|()| output.flush())
        .map_err(|_| "UPDATE_CANCELED")?;
    let envelope = protocol::envelope(&mut input)?;
    let (seq, digest, release) = verify_linux_deb_catalog(&envelope)?;
    tx.accept(seq, digest)?;
    newer_than_installed(&release.version)?;
    let path = tx.stage.join("candidate.deb");
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&path)
        .map_err(|_| STORAGE)?;
    protocol::receive_package(input, &mut file, release.size, &release.sha256)?;
    file.sync_all().map_err(|_| STORAGE)?;
    drop(file);
    verify_linux_deb_identity(&path, &release.version)?;
    atomic_file(&tx.stage.join("catalog.json"), &envelope)?;
    for (acl, subject) in [
        ("u:_apt:--x", tx.stage.as_path()),
        ("u:_apt:r--", path.as_path()),
    ] {
        if !command("/usr/bin/setfacl")
            .args(["-m", acl, "--"])
            .arg(subject)
            .status()
            .is_ok_and(|s| s.success())
        {
            return Err(STORAGE.into());
        }
    }
    verify_linux_deb_catalog(&envelope)?;
    newer_than_installed(&release.version)?;
    // An orphaned apt/dpkg can outlive both GUI and helper. Pass the same
    // flock via the empty (EOF) stdin and retain a crash marker for recovery
    // if a system tool closes or replaces fd 0 before its children finish.
    atomic_file(&tx.root.join("submitted"), b"")?;
    let apt = command("/usr/bin/apt-get")
        .args([
            "--assume-yes",
            "--no-remove",
            "--no-install-recommends",
            "-o",
            "APT::Install-Suggests=false",
            "-o",
            "APT::Get::AutomaticRemove=false",
            "-o",
            "APT::Get::allow-Downgrades=false",
            "-o",
            "APT::Get::allow-change-held-packages=false",
            "-o",
            "APT::Get::AllowUnauthenticated=false",
            "-o",
            "APT::Get::Fix-Broken=false",
            "-o",
            "DPkg::Lock::Timeout=0",
        ])
        .args(PLAN_OPTIONS)
        .args([
            "-o",
            "DPkg::Pre-Install-Pkgs::=/usr/libexec/djhx-memo/check-apt-plan",
            "-o",
            "DPkg::Tools::options::/usr/libexec/djhx-memo/check-apt-plan::Version=2",
            "install",
            "--",
        ])
        .arg(&path)
        .stdin(Stdio::from(tx.lock.try_clone().map_err(|_| STORAGE)?))
        .status()
        .map_err(|_| APT)?;
    installation_result(apt.success(), &installed()?, &release.version)
}

// A failed post-install hook can leave the new version configured. Only
// report a clean handoff when both checks succeed, or the UI may relaunch.
fn installation_result(success: bool, configured: &str, target: &str) -> Result<&'static str> {
    if !success {
        Err(APT.into())
    } else if configured == target {
        Ok("INSTALLED")
    } else {
        Err(STATE_ERROR.into())
    }
}

fn audit_clean(output: &std::process::Output) -> bool {
    // dpkg --audit exits successfully even for pending triggers.
    output.status.success() && output.stdout.is_empty() && output.stderr.is_empty()
}

fn check_apt_plan() -> Result<&'static str> {
    if std::env::var("APT_HOOK_INFO_FD").as_deref() != Ok("0") {
        return Err(APT.into());
    }
    let mut plan = String::new();
    io::stdin()
        .lock()
        .take(1_048_577)
        .read_to_string(&mut plan)
        .map_err(|_| APT)?;
    if plan.len() > 1_048_576 {
        return Err(APT.into());
    }
    let envelope = read_bounded(&Path::new(STATE).join("staging/catalog.json"), MAX_ENVELOPE)?;
    let (_, _, release) = verify_linux_deb_catalog(&envelope)?;
    let current = newer_than_installed(&release.version)?;
    let archive = protocol::approved_plan(&plan, &current, &release.version)?;
    // Reject any alternate download, including a same-version repository
    // candidate. Only the root-owned file that was copied and authenticated
    // for this transaction may be supplied to dpkg.
    let staged = Path::new(STATE).join("staging/candidate.deb");
    if archive != staged {
        return Err(APT.into());
    }
    // Even an explicit configure can process triggers left by other packages.
    // Check under APT's lock, before unpack, and never expose the report.
    let audit = command("/usr/bin/dpkg")
        .arg("--audit")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|_| APT)?;
    if !audit_clean(&audit) {
        return Err(APT.into());
    }
    let file = File::open(archive).map_err(|_| APT)?;
    protocol::receive_package(file, io::sink(), release.size, &release.sha256)?;
    Ok("VERIFIED")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;
    use std::process::{ExitStatus, Output};

    #[test]
    fn configured_target_does_not_mask_a_failed_apt_transaction() {
        assert_eq!(installation_result(true, "2", "2").unwrap(), "INSTALLED");
        assert_eq!(installation_result(false, "2", "2").unwrap_err(), APT);
        assert_eq!(installation_result(false, "1", "2").unwrap_err(), APT);
        assert_eq!(
            installation_result(true, "1", "2").unwrap_err(),
            STATE_ERROR
        );
    }

    #[test]
    fn plan_allows_normal_triggers_without_global_pending_actions() {
        let settings = PLAN_OPTIONS.chunks_exact(2).map(|pair| {
            assert_eq!(pair[0], "-o");
            pair[1]
        });
        let values: Vec<_> = settings.collect();
        assert!(values.contains(&"PackageManager::Configure=all"));
        assert!(values.contains(&"DPkg::NoTriggers=false"));
        assert!(values.contains(&"DPkg::TriggersPending=false"));
        assert!(values.contains(&"DPkg::ConfigurePending=false"));
    }

    #[test]
    fn audit_rejects_pending_work_even_with_a_zero_exit_status() {
        let mut report = Output {
            status: ExitStatus::from_raw(0),
            stdout: Vec::new(),
            stderr: Vec::new(),
        };
        assert!(audit_clean(&report));
        report.stdout = b"triggers-pending: unrelated".to_vec();
        assert!(!audit_clean(&report));
        report.stdout.clear();
        report.stderr = b"dpkg: warning".to_vec();
        assert!(!audit_clean(&report));
        report.stderr.clear();
        report.status = ExitStatus::from_raw(1 << 8);
        assert!(!audit_clean(&report));
    }
}
