//! Exercise the public CLI in fresh, unrelated profiles. No account or network required.
use std::{
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

use serde_json::Value;
use tempfile::tempdir;

fn invoke(root: &Path, args: &[&str], input: &[u8], expected: i32) -> Vec<u8> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_mxm"))
        .arg("--root")
        .arg(root)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(expected), "command {}", args[0]);
    output.stdout
}

fn rejected(root: &Path, args: &[&str], input: &[u8], expected: &str) {
    let args = [&["--json"][..], args].concat();
    let row: Value = serde_json::from_slice(&invoke(root, &args, input, 1)).unwrap();
    let code = row["error"]["code"]
        .as_str()
        .or_else(|| row["results"][0]["error"]["code"].as_str());
    assert_eq!(code, Some(expected));
}

fn create(root: &Path, input: &[u8]) -> String {
    let receipt: Value =
        serde_json::from_slice(&invoke(root, &["new", "--json"], input, 0)).unwrap();
    receipt["note_id"].as_str().unwrap().to_owned()
}

#[test]
fn byte_limit_uses_normalized_utf8_and_failed_writes_are_atomic() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path().join("带 空格 📝");
    let root = dir.as_path();
    const LIMIT: usize = 1_048_576;
    let mut exact = "字".repeat(LIMIT / 3).into_bytes();
    exact.push(b'\n');
    assert_eq!(exact.len(), LIMIT);
    let id = create(root, &exact);
    rejected(root, &["append", &id], b"X", "NOTE_TOO_LARGE");
    rejected(root, &["edit", &id], &[0xed, 0xa0, 0x80], "INVALID_UTF8");
    rejected(
        root,
        &["edit", &id],
        &b"\r\n".repeat(LIMIT + 1),
        "NOTE_TOO_LARGE",
    );
    assert!(invoke(root, &["show", &id], b"", 0) == exact);
    invoke(root, &["edit", &id], &b"\r\n".repeat(LIMIT), 0);
    assert!(invoke(root, &["show", &id], b"", 0) == vec![b'\n'; LIMIT]);
}

#[test]
fn task_range_stale_generation_and_purge_guards() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let data = "🧑🏽‍💻\n- [ ] 待办\n~~~\n- [ ] code\n~~~\n";
    let id = create(root, data.as_bytes());
    invoke(root, &["task", "toggle", &id, "--line", "0"], b"", 2);
    for line in ["18446744073709551615", "4"] {
        rejected(
            root,
            &["task", "toggle", &id, "--line", line],
            b"",
            "INVALID_REQUEST",
        );
    }
    assert!(invoke(root, &["show", &id], b"", 0) == data.as_bytes());
    invoke(root, &["task", "toggle", &id, "--line", "2"], b"", 0);
    rejected(
        root,
        &[
            "task",
            "toggle",
            &id,
            "--line",
            "2",
            "--expected-generation",
            "1",
        ],
        b"",
        "LOCAL_GENERATION_CONFLICT",
    );
    rejected(&root.join("other"), &["show", &id], b"", "NOT_FOUND");
    rejected(root, &["purge", &id, "--yes"], b"", "PURGE_CONFLICT");
    invoke(root, &["delete", &id], b"", 0);
    rejected(root, &["purge", &id], b"yes\n", "CONFIRMATION_REQUIRED");
    invoke(root, &["restore", &id], b"", 0);
    assert!(invoke(root, &["show", &id], b"", 0) == data.replacen("[ ]", "[x]", 1).as_bytes());
    invoke(root, &["delete", &id], b"", 0);
    invoke(root, &["purge", &id, "--yes"], b"", 0);
    rejected(root, &["restore", &id], b"", "NOTE_PURGED");
    rejected(root, &["append", &id], b"X", "NOTE_PURGED");
}
