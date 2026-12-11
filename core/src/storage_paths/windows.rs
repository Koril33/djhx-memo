use std::{ffi::c_void, io, os::windows::ffi::OsStrExt, path::Path, ptr};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, LocalFree},
    Security::{
        ACCESS_ALLOWED_ACE, ACE_HEADER,
        Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
            GetNamedSecurityInfoW, SE_FILE_OBJECT,
        },
        DACL_SECURITY_INFORMATION, EqualSid, GetAce, GetTokenInformation, IsWellKnownSid,
        OWNER_SECURITY_INFORMATION, PSID, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser,
        WinBuiltinAdministratorsSid, WinCreatorOwnerRightsSid, WinLocalSystemSid,
    },
    Storage::FileSystem::CreateDirectoryW,
    System::Threading::{GetCurrentProcess, OpenProcessToken},
};

struct Local(*mut c_void);
impl Drop for Local {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the Windows security descriptor APIs allocate with LocalAlloc.
            unsafe { LocalFree(self.0) };
        }
    }
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

fn with_user_sid<T>(read: impl FnOnce(PSID) -> io::Result<T>) -> io::Result<T> {
    struct Token(HANDLE);
    impl Drop for Token {
        fn drop(&mut self) {
            // SAFETY: a successful OpenProcessToken returns an owned handle.
            unsafe { CloseHandle(self.0) };
        }
    }

    // SAFETY: all output buffers live until the calls return. Aligned words hold TOKEN_USER
    // and its SID, which the callback only borrows until the buffer goes out of scope.
    unsafe {
        let mut handle = ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut handle) == 0 {
            return Err(io::Error::last_os_error());
        }
        let token = Token(handle);
        let mut size = 0;
        GetTokenInformation(token.0, TokenUser, ptr::null_mut(), 0, &mut size);
        if size < size_of::<TOKEN_USER>() as u32 {
            return Err(io::Error::last_os_error());
        }
        let mut buffer = vec![0usize; (size as usize).div_ceil(size_of::<usize>())];
        if GetTokenInformation(
            token.0,
            TokenUser,
            buffer.as_mut_ptr().cast(),
            size,
            &mut size,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        read((*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid)
    }
}

pub(crate) fn create(path: &Path) -> io::Result<()> {
    with_user_sid(|sid| {
        // SAFETY: the SID is valid during the callback; returned strings and descriptors
        // are LocalAlloc-owned and retained through CreateDirectoryW.
        unsafe {
            let mut text = ptr::null_mut();
            if ConvertSidToStringSidW(sid, &mut text) == 0 {
                return Err(io::Error::last_os_error());
            }
            let _text = Local(text.cast());
            let len = (0..).take_while(|&i| *text.add(i) != 0).count();
            let user = String::from_utf16(std::slice::from_raw_parts(text, len))
                .map_err(io::Error::other)?;
            let sddl = format!("O:{user}D:P(A;OICI;FA;;;{user})(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)")
                .encode_utf16()
                .chain([0])
                .collect::<Vec<_>>();
            let mut descriptor = Local(ptr::null_mut());
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                1,
                &mut descriptor.0,
                ptr::null_mut(),
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            let attributes = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor.0,
                bInheritHandle: 0,
            };
            if CreateDirectoryW(wide(path).as_ptr(), &attributes) == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }
    })
}

pub(super) fn check(path: &Path) -> io::Result<()> {
    with_user_sid(|sid| {
        // SAFETY: DACL and owner are borrowed from the returned security descriptor for
        // this scope. GetAce yields entries from the OS-validated DACL.
        unsafe {
            let mut owner = ptr::null_mut();
            let mut acl = ptr::null_mut();
            let mut descriptor = Local(ptr::null_mut());
            let code = GetNamedSecurityInfoW(
                wide(path).as_ptr(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &mut owner,
                ptr::null_mut(),
                &mut acl,
                ptr::null_mut(),
                &mut descriptor.0,
            );
            if code != 0 {
                return Err(io::Error::from_raw_os_error(code as i32));
            }
            if owner.is_null() || acl.is_null() || EqualSid(owner, sid) == 0 {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            for index in 0..u32::from((*acl).AceCount) {
                let mut entry = ptr::null_mut();
                if GetAce(acl, index, &mut entry) == 0 {
                    return Err(io::Error::last_os_error());
                }
                let ace_type = (*entry.cast::<ACE_HEADER>()).AceType;
                if ace_type == 1 {
                    continue; // ACCESS_DENIED_ACE_TYPE grants no access.
                }
                if ace_type != 0 {
                    return Err(io::ErrorKind::PermissionDenied.into());
                }
                let trustee =
                    ptr::addr_of_mut!((*entry.cast::<ACCESS_ALLOWED_ACE>()).SidStart).cast();
                if EqualSid(sid, trustee) == 0
                    && [
                        WinLocalSystemSid,
                        WinBuiltinAdministratorsSid,
                        WinCreatorOwnerRightsSid,
                    ]
                    .into_iter()
                    .all(|kind| IsWellKnownSid(trustee, kind) == 0)
                {
                    return Err(io::ErrorKind::PermissionDenied.into());
                }
            }
            Ok(())
        }
    })
}

pub(super) fn atomic_replace(staging: tempfile::TempPath, path: &Path) -> io::Result<()> {
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_NORMAL, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
        SetFileAttributesW,
    };
    let source = wide(&staging);
    let destination = wide(path);
    // Both paths are NUL terminated. Staging was synced and created in the destination directory.
    unsafe {
        if SetFileAttributesW(source.as_ptr(), FILE_ATTRIBUTE_NORMAL) == 0
            || MoveFileExW(
                source.as_ptr(),
                destination.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            ) == 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}
