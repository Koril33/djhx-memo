use super::*;
use std::{ptr, slice};
use windows_sys::Win32::{
    Foundation::{ERROR_NOT_FOUND, GetLastError},
    Security::Credentials::*,
    System::Console::*,
};

pub(super) fn perform(name: &str, op: Op<'_>) -> Result<Option<String>> {
    let mut target: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // The target is NUL-terminated and remains alive throughout each API call.
    unsafe {
        match op {
            Op::Load => {
                let mut p = ptr::null_mut();
                if CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut p) == 0 {
                    return if GetLastError() == ERROR_NOT_FOUND {
                        Ok(None)
                    } else {
                        Err("KEYRING_READ_FAILED".into())
                    };
                }
                let token = if (*p).CredentialBlobSize == 0 {
                    None
                } else {
                    std::str::from_utf8(slice::from_raw_parts(
                        (*p).CredentialBlob,
                        (*p).CredentialBlobSize as usize,
                    ))
                    .ok()
                    .map(str::to_owned)
                };
                CredFree(p.cast());
                token.map(Some).ok_or("KEYRING_INVALID".into())
            }
            Op::Save(value) => {
                let record = CREDENTIALW {
                    Type: CRED_TYPE_GENERIC,
                    TargetName: target.as_mut_ptr(),
                    CredentialBlob: value.as_ptr().cast_mut(),
                    CredentialBlobSize: value.len() as u32,
                    Persist: CRED_PERSIST_LOCAL_MACHINE,
                    ..Default::default()
                };
                if CredWriteW(&record, 0) == 0 {
                    Err("KEYRING_WRITE_FAILED".into())
                } else {
                    Ok(Some(String::new()))
                }
            }
            Op::Remove => {
                if CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) == 0
                    && GetLastError() != ERROR_NOT_FOUND
                {
                    return Err("KEYRING_DELETE_FAILED".into());
                }
                Ok(None)
            }
        }
    }
}
pub(super) fn prompt_available() -> bool {
    console().is_ok()
}
fn console() -> Result<(std::fs::File, u32)> {
    use std::os::windows::io::AsRawHandle;
    // CONIN$ is independent of redirected stdin. SetConsoleMode needs a read/write handle.
    let tty = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("CONIN$")
        .map_err(|_| {
            if unsafe { GetConsoleCP() } == 0 {
                "TERMINAL_REQUIRED"
            } else {
                "TERMINAL_MODE_FAILED"
            }
        })?;
    let mut mode = 0;
    if unsafe { GetConsoleMode(tty.as_raw_handle(), &mut mode) } == 0 {
        return Err("TERMINAL_MODE_FAILED".into());
    }
    Ok((tty, mode))
}

struct HiddenConsole {
    tty: std::fs::File,
    original: u32,
    restored: bool,
}

impl HiddenConsole {
    fn restore(&mut self) -> bool {
        use std::os::windows::io::AsRawHandle;
        self.restored = unsafe { SetConsoleMode(self.tty.as_raw_handle(), self.original) != 0 };
        self.restored
    }

    fn read(&self) -> Result<String> {
        use std::os::windows::io::AsRawHandle;
        let mut line = Vec::new();
        let mut overflow = false;
        loop {
            let mut unit = 0u16;
            let mut len = 0;
            // Raw character mode makes Ctrl+C cancellable without a process-wide signal handler.
            // Read one UTF-16 code unit at a time so a second secret cannot be read ahead.
            let ok = unsafe {
                ReadConsoleW(
                    self.tty.as_raw_handle(),
                    (&mut unit as *mut u16).cast(),
                    1,
                    &mut len,
                    ptr::null(),
                )
            };
            if ok == 0 || len != 1 {
                return Err("SECRET_INPUT_FAILED".into());
            }
            match unit {
                3 | 27 => return Err("INPUT_CANCELLED".into()),
                10 | 13 => break,
                8 => {
                    if line.pop().is_some_and(|v| (0xdc00..=0xdfff).contains(&v))
                        && line.last().is_some_and(|v| (0xd800..=0xdbff).contains(v))
                    {
                        line.pop();
                    }
                }
                _ if line.len() < 4095 => line.push(unit),
                _ => overflow = true, // Drain through the delimiter even after crossing the limit.
            }
        }
        if overflow || line.is_empty() {
            return Err("INVALID_SECRET_INPUT".into());
        }
        String::from_utf16(&line).map_err(|_| "INVALID_SECRET_INPUT".into())
    }
}

impl Drop for HiddenConsole {
    fn drop(&mut self) {
        if !self.restored {
            self.restore();
        }
    }
}

pub(super) fn hidden(label: &str) -> Result<String> {
    use std::os::windows::io::AsRawHandle;
    let (tty, original) = console()?;
    let mode = original & !(ENABLE_ECHO_INPUT | ENABLE_LINE_INPUT | ENABLE_PROCESSED_INPUT);
    if unsafe { SetConsoleMode(tty.as_raw_handle(), mode) } == 0 {
        return Err("TERMINAL_MODE_FAILED".into());
    }
    let mut guard = HiddenConsole {
        tty,
        original,
        restored: false,
    };
    eprint!("{label} ");
    let result = guard.read();
    if result.is_err() {
        // A pasted registration can contain the invitation after a malformed first
        // line. Discard its queued suffix before rendering subsequent input visible.
        unsafe {
            FlushConsoleInputBuffer(guard.tty.as_raw_handle());
        }
    }
    let restored = guard.restore();
    eprintln!();
    if !restored {
        eprintln!("无法恢复控制台模式，请检查终端回显后再输入。");
        return Err("TERMINAL_MODE_FAILED".into());
    }
    result
}
