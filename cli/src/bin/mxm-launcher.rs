#[path = "../install_layout.rs"]
mod install_layout;
use std::{
    io,
    process::{Command, ExitCode},
};

fn launch() -> io::Result<ExitCode> {
    let exe = std::env::current_exe()?.canonicalize()?;
    if exe.file_name().and_then(|s| s.to_str()) != Some(install_layout::LAUNCHER) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let program = install_layout::active(exe.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    let mut command = Command::new(program);
    command.args(std::env::args_os().skip(1));
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        Err(command.exec())
    }
    #[cfg(windows)]
    {
        let status = command.status()?;
        std::process::exit(status.code().unwrap_or(1));
    }
}
fn main() -> ExitCode {
    launch().unwrap_or_else(|_| {
        eprintln!("mxm: INSTALLATION_UNAVAILABLE");
        ExitCode::FAILURE
    })
}
