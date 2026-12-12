use std::{path::Path, process::Command};

#[test]
fn backup_workflow_across_processes() {
    let work = tempfile::tempdir().unwrap();
    let exe = env!("CARGO_BIN_EXE_mxm");
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/backup_workflow.py");
    let python = if cfg!(windows) { "python" } else { "python3" };
    let status = Command::new(python)
        .arg(script)
        .arg(exe)
        .arg(work.path())
        .status()
        .unwrap();
    assert!(status.success());
    #[cfg(target_os = "linux")]
    verify_encrypted_damaged_attachment(exe, work.path());
}

#[cfg(target_os = "linux")]
fn verify_encrypted_damaged_attachment(exe: &str, work: &Path) {
    use std::{
        fs::File,
        io::{self, Write},
        process::Stdio,
    };
    let secret = uuid::Uuid::new_v4().to_string();
    let mut recipient = age::scrypt::Recipient::new(secret.clone().into());
    recipient.set_work_factor(16);
    let mut file = File::create(work.join("damaged.age")).unwrap();
    let enc = age::Encryptor::with_recipients(std::iter::once(&recipient as &dyn age::Recipient))
        .unwrap();
    let mut writer = enc.wrap_output(&mut file).unwrap();
    io::copy(
        &mut File::open(work.join("damaged.zip")).unwrap(),
        &mut writer,
    )
    .unwrap();
    writer.finish().unwrap();
    drop(file);
    // The age envelope authenticates successfully. Only the inner attachment checksum fails.
    for action in ["verify", "restore"] {
        let mut cmd = Command::new(exe);
        cmd.current_dir(work)
            .arg("--root")
            .arg(work.join("corruption-destination"))
            .args([
                "--json",
                "backup",
                action,
                "damaged.age",
                "--passphrase-stdin",
            ]);
        if action == "restore" {
            cmd.args(["--target", ".", "--confirm", "unused"]);
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        writeln!(child.stdin.take().unwrap(), "{secret}").unwrap();
        let out = child.wait_with_output().unwrap();
        assert_eq!(out.status.code(), Some(1));
        let value: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(value["error"]["code"], "STORAGE_CORRUPT_ARCHIVE");
        assert!(!work.join("corruption-destination").exists());
    }
    println!(
        "PASS authenticated age container with damaged attachment rejected by verify and restore"
    );
}
