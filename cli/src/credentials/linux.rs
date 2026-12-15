use super::*;
use std::{
    io::Write,
    process::{Command, Stdio},
};

fn desktop() -> bool {
    ["DISPLAY", "WAYLAND_DISPLAY"]
        .iter()
        .any(|v| std::env::var_os(v).is_some_and(|s| !s.is_empty()))
}

fn executable(name: &str) -> bool {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    std::env::var_os("PATH").is_some_and(|paths| {
        std::env::split_paths(&paths).any(|base| {
            let path = base.join(name);
            path.is_file()
                && CString::new(path.as_os_str().as_bytes())
                    .is_ok_and(|p| unsafe { libc::access(p.as_ptr(), libc::X_OK) == 0 })
        })
    })
}

fn terminal() -> Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/tty")
        .map_err(|_| "TERMINAL_REQUIRED".into())
}

// A provider lookup can wake a wallet or open a prompt. These D-Bus calls
// inspect only a running service and its default collection, never an item.
fn service_problem() -> Option<&'static str> {
    if !executable("secret-tool") {
        return Some("tool_missing");
    }
    if !executable("busctl") {
        return Some("unknown");
    }
    let call = |args: &[&str]| {
        Command::new("busctl")
            .args(["--user", "--auto-start=no", "--no-pager", "--timeout=3s"])
            .args(args)
            .stdin(Stdio::null())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .and_then(|o| String::from_utf8(o.stdout).ok())
    };
    let owner = call(&[
        "call",
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "NameHasOwner",
        "s",
        "org.freedesktop.secrets",
    ]);
    match owner.as_deref().map(str::trim) {
        None => return Some("bus_unavailable"),
        Some("b false") => return Some("service_unavailable"),
        Some("b true") => (),
        _ => return Some("unknown"),
    }
    let locked = call(&[
        "get-property",
        "org.freedesktop.secrets",
        "/org/freedesktop/secrets/aliases/default",
        "org.freedesktop.Secret.Collection",
        "Locked",
    ]);
    match locked.as_deref().map(str::trim) {
        Some("b false") => None,
        Some("b true") => Some("locked"),
        _ => Some("unknown"),
    }
}

fn explain(reason: &str) {
    let instruction = match reason {
        "tool_missing" => "请安装提供 secret-tool 的 libsecret 工具。",
        "bus_unavailable" => "请检查当前用户的 D-Bus 会话。",
        "service_unavailable" => "请启动当前用户的 Secret Service。",
        "locked" => "请先解锁默认密钥环。",
        _ => "请检查 busctl 和默认密钥环状态。",
    };
    eprintln!("SECRET_SERVICE_UNAVAILABLE ({reason}) {instruction}");
}

pub(super) fn require_service() -> Result<()> {
    if let Some(reason) = service_problem() {
        explain(reason);
        return Err(if reason == "locked" {
            "CREDENTIAL_LOCKED"
        } else {
            "SECRET_SERVICE_UNAVAILABLE"
        }
        .into());
    }
    Ok(())
}

pub(super) fn first_store(store: Option<Store>, fd: Option<u32>, piped: bool) -> Result<Store> {
    if let Some(store) = store {
        return Ok(store);
    }
    if !desktop() {
        return Ok(Store::Encrypted);
    }
    let Some(reason) = service_problem() else {
        return Ok(if fd.is_some() {
            Store::Encrypted
        } else {
            Store::System
        });
    };
    explain(reason);
    eprintln!(
        "可显式选择 --credential-store encrypted，使用独立的 --unlock-fd N (N ≥ 3)、systemd 凭据或终端解锁。"
    );
    if !piped && let Ok(mut tty) = terminal() {
        write!(
            tty,
            "加密文件仅保存在本机，须自行保管解锁口令。改用加密文件？[y/N] "
        )
        .map_err(|_| "SECRET_INPUT_FAILED")?;
        let mut response = String::new();
        std::io::BufReader::new(tty)
            .take(32)
            .read_line(&mut response)
            .map_err(|_| "SECRET_INPUT_FAILED")?;
        if matches!(response.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
            return Ok(Store::Encrypted);
        }
        return Err("INPUT_CANCELLED".into());
    }
    Err("SECRET_SERVICE_UNAVAILABLE".into())
}

pub(super) fn legacy(file: &encrypted::Vault, name: &str, store: Option<Store>) -> Result<Store> {
    if let Some(store) = store {
        // An explicit hint never permits creating a missing legacy item.
        if store == Store::Encrypted && !file.contains(name)? {
            return Err("CREDENTIAL_STORE_AMBIGUOUS".into());
        }
        return Ok(store);
    }
    let conflict = || {
        eprintln!("请用 --credential-store system 或 --credential-store encrypted 指定原有凭据。");
        "CREDENTIAL_STORE_AMBIGUOUS".to_string()
    };
    let encrypted = file.contains(name).map_err(|_| conflict())?;
    if service_problem().is_some() {
        return Err(conflict());
    }
    let system = perform(name, Op::Load).map_err(|_| conflict())?.is_some();
    match (encrypted, system) {
        (true, true) => Err(conflict()),
        (false, false) => Err("CREDENTIAL_MISSING".into()),
        (true, false) => Ok(Store::Encrypted),
        (false, true) => Ok(Store::System),
    }
}

pub(super) fn protect_fd(fd: u32) -> Result<()> {
    let raw = i32::try_from(fd).map_err(|_| "INVALID_UNLOCK_FD")?;
    if raw < 3 {
        return Err("INVALID_UNLOCK_FD".into());
    }
    // Descriptor flags are separate from open-file flags. Preserve both and the read position.
    unsafe {
        let flags = libc::fcntl(raw, libc::F_GETFD);
        if flags < 0 || libc::fcntl(raw, libc::F_SETFD, flags | libc::FD_CLOEXEC) < 0 {
            return Err("INVALID_UNLOCK_FD".into());
        }
    }
    Ok(())
}

fn unlock_source(fd: Option<u32>, prompt: bool) -> (&'static str, Option<&'static str>) {
    if let Some(fd) = fd {
        let flags = i32::try_from(fd)
            .ok()
            .map(|fd| unsafe { libc::fcntl(fd, libc::F_GETFL) })
            .unwrap_or(-1);
        let invalid = fd < 3
            || flags < 0
            || flags & libc::O_ACCMODE == libc::O_WRONLY
            || flags & libc::O_PATH != 0;
        return ("fd", invalid.then_some("INVALID_UNLOCK_FD"));
    }
    if let Some(dir) = std::env::var_os("CREDENTIALS_DIRECTORY") {
        let path = Path::new(&dir).join("mxm-unlock");
        let ok = path.is_absolute() && path.is_file() && std::fs::File::open(path).is_ok();
        return ("systemd", (!ok).then_some("SYSTEMD_CREDENTIAL_UNAVAILABLE"));
    }
    if terminal().is_err() {
        ("locked", None)
    } else if !prompt {
        ("locked", Some("SECRET_PROMPT_UNAVAILABLE"))
    } else {
        ("prompt", None)
    }
}

pub(super) fn diagnose(
    binding: &CliBinding,
    pinned: Option<Store>,
    fd: Option<u32>,
) -> Result<serde_json::Value> {
    let tty = terminal().is_ok();
    let prompt = tty && executable("systemd-ask-password");
    if binding.reference.is_some() && pinned.is_none() {
        return Ok(
            serde_json::json!({"backend":"unknown","available":false,"unlock_source":null,
            "error":"CREDENTIAL_STORE_AMBIGUOUS","reason":"unverified_binding","prompt_available":prompt}),
        );
    }
    let system = pinned == Some(Store::System) || (pinned.is_none() && desktop());
    let problem = system.then(service_problem).flatten();
    if system && (pinned.is_some() || fd.is_none() || problem.is_some()) {
        let prompt_issue = tty && !prompt;
        return Ok(
            serde_json::json!({"backend":"system","available":problem.is_none(),"unlock_source":null,
            "reason":problem.or(prompt_issue.then_some("prompt_unavailable")),"prompt_available":prompt,
            "error":problem.map(|_|"SECRET_SERVICE_UNAVAILABLE").or(prompt_issue.then_some("SECRET_PROMPT_UNAVAILABLE"))}),
        );
    }
    let (source, mut error) = unlock_source(fd, prompt);
    if source == "locked" && error.is_none() && binding.reference.is_some() {
        error = Some("CREDENTIAL_LOCKED");
    }
    Ok(
        serde_json::json!({"backend":"encrypted","available":error.is_none(),"unlock_source":source,
        "error":error,"reason":error.map(str::to_ascii_lowercase).or_else(|| (!tty && source=="locked").then(||"terminal_required".into())),
        "prompt_available":prompt}),
    )
}

pub(super) fn hidden(label: &str) -> Result<String> {
    let tty = terminal()?;
    let out = Command::new("systemd-ask-password")
        .args(["--echo=no", label])
        .stdin(tty.try_clone().map_err(|_| "SECRET_INPUT_FAILED")?)
        .stderr(tty)
        .output()
        .map_err(|_| "SECRET_PROMPT_UNAVAILABLE")?;
    if !out.status.success() {
        use std::os::unix::process::ExitStatusExt;
        return Err(
            if out.status.signal() == Some(libc::SIGINT) || out.status.code() == Some(130) {
                "INPUT_CANCELLED"
            } else {
                "SECRET_INPUT_FAILED"
            }
            .into(),
        );
    }
    secret_line(&mut out.stdout.as_slice())
}
pub(super) fn perform(name: &str, op: Op<'_>) -> Result<Option<String>> {
    let mut cmd = Command::new("secret-tool");
    match op {
        Op::Load => cmd.arg("lookup"),
        Op::Save(_) => cmd.args(["store", "--label", "mxm device"]),
        Op::Remove => cmd.arg("clear"),
    };
    let mut child = cmd
        .args(["application", APP_ID, "binding", name])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| "SECRET_SERVICE_UNAVAILABLE")?;
    if let Op::Save(token) = op {
        child
            .stdin
            .take()
            .ok_or("KEYRING_WRITE_FAILED")?
            .write_all(token.as_bytes())
            .map_err(|_| "KEYRING_WRITE_FAILED")?;
    }
    let output = child
        .wait_with_output()
        .map_err(|_| "SECRET_SERVICE_UNAVAILABLE")?;
    if !output.status.success() {
        if matches!(op, Op::Load | Op::Remove)
            && output.status.code() == Some(1)
            && output.stderr.is_empty()
        {
            return Ok(None);
        }
        return Err("SECRET_SERVICE_UNAVAILABLE".into());
    }
    match op {
        Op::Load => Ok(Some(secret_line(&mut output.stdout.as_slice())?)),
        _ => Ok(Some(String::new())),
    }
}
