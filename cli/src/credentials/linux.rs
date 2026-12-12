use super::*;
use std::{
    io::Write,
    process::{Command, Stdio},
};

pub(super) fn hidden(label: &str) -> Result<String> {
    let out = Command::new("systemd-ask-password")
        .args(["--echo=no", label])
        .stdin(std::fs::File::open("/dev/tty").map_err(|_| "TERMINAL_REQUIRED")?)
        .stderr(Stdio::inherit())
        .output()
        .map_err(|_| "TERMINAL_REQUIRED")?;
    if !out.status.success() {
        return Err("TERMINAL_REQUIRED".into());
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
