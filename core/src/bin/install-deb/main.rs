//! PolicyKit entry point installed exclusively in the Linux DEB.
#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(target_os = "linux", test))]
mod protocol;

#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    use std::io::Write;
    let (message, code) = match linux::run() {
        Ok(message) => (message.to_owned(), std::process::ExitCode::SUCCESS),
        Err(code) => (code, std::process::ExitCode::FAILURE),
    };
    // The calling GUI can disappear while APT is running.
    let _ = writeln!(std::io::stdout().lock(), "{message}");
    code
}

#[cfg(not(target_os = "linux"))]
fn main() {
    std::process::exit(1);
}
