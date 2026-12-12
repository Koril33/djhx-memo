use std::process::Command;

#[test]
fn offline_workflow_across_real_processes() {
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/local_workflow.py");
    let python = if cfg!(windows) { "python" } else { "python3" };
    let status = Command::new(python)
        .arg(script)
        .arg(env!("CARGO_BIN_EXE_mxm"))
        .status()
        .expect("start Python 3 smoke test");
    assert!(status.success());
}

#[test]
fn image_export_reports_missing_bytes_without_delivering_a_partial_zip() {
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/image_workflow.py");
    let python = if cfg!(windows) { "python" } else { "python3" };
    let status = Command::new(python)
        .arg(script)
        .arg(env!("CARGO_BIN_EXE_mxm"))
        .status()
        .expect("start Python 3 image workflow");
    assert!(status.success());
}

#[test]
fn installer_pipeline_and_collision_diagnostics() {
    let script =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/installer_workflow.py");
    let python = if cfg!(windows) { "python" } else { "python3" };
    let status = Command::new(python)
        .arg(script)
        .arg(env!("CARGO_BIN_EXE_mxm"))
        .arg(env!("CARGO_BIN_EXE_mxm-launcher"))
        .status()
        .expect("start installer workflow");
    assert!(status.success());
}
