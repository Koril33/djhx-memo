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
pub(super) fn hidden(label: &str) -> Result<String> {
    use std::os::windows::io::AsRawHandle;
    let tty = std::fs::File::open("CONIN$").map_err(|_| "TERMINAL_REQUIRED")?;
    let handle = tty.as_raw_handle();
    let mut mode = 0;
    let mut buffer = [0u16; 4096];
    let mut len = 0;
    eprint!("{label} ");
    // Disable echo only while reading the console and restore its previous mode on return.
    unsafe {
        if GetConsoleMode(handle, &mut mode) == 0
            || SetConsoleMode(handle, mode & !ENABLE_ECHO_INPUT) == 0
        {
            return Err("TERMINAL_REQUIRED".into());
        }
        let ok = ReadConsoleW(
            handle,
            buffer.as_mut_ptr().cast(),
            buffer.len() as u32,
            &mut len,
            ptr::null(),
        );
        SetConsoleMode(handle, mode);
        eprintln!();
        if ok == 0 {
            return Err("SECRET_INPUT_FAILED".into());
        }
    }
    let value = String::from_utf16(&buffer[..len as usize]).map_err(|_| "INVALID_SECRET_INPUT")?;
    let value = value.trim_end_matches(['\r', '\n']);
    if value.is_empty() || len as usize == buffer.len() {
        return Err("INVALID_SECRET_INPUT".into());
    }
    Ok(value.into())
}
