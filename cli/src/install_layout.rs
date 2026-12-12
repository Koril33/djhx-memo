use std::{
    fs, io,
    path::{Path, PathBuf},
};
pub const POINTER: &str = "mxm-active";
pub const LAUNCHER: &str = if cfg!(windows) { "mxm.exe" } else { "mxm" };

pub fn payload_name(hash: &str) -> String {
    format!("mxm-bin-{hash}{}", std::env::consts::EXE_SUFFIX)
}

pub fn regular(path: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return Err(io::ErrorKind::InvalidData.into());
        }
    }
    if meta.is_file() {
        Ok(())
    } else {
        Err(io::ErrorKind::InvalidData.into())
    }
}

pub fn active(dir: &Path) -> io::Result<PathBuf> {
    let pointer = dir.join(POINTER);
    regular(&pointer)?;
    if fs::metadata(&pointer)?.len() != 65 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let raw = fs::read_to_string(&pointer)?;
    let hash = raw.strip_suffix('\n').ok_or(io::ErrorKind::InvalidData)?;
    if !hash
        .bytes()
        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let path = dir.join(payload_name(hash));
    regular(&path)?;
    Ok(path)
}
