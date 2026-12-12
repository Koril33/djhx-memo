use crate::{
    Result,
    install_layout::{self as layout, LAUNCHER, POINTER},
};
use djhx_memo_core::{StoragePaths, cli_update, private_directory};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::NamedTempFile;

const CURRENT: &str = env!("CARGO_PKG_VERSION");
const MAX_ENTRY: u64 = 256 * 1024 * 1024;
const TARGET: &str = if cfg!(windows) {
    cli_update::WINDOWS
} else {
    cli_update::LINUX
};
fn storage(_: io::Error) -> String {
    "UPDATE_STORAGE".into()
}
fn package<T>(_: T) -> String {
    "UPDATE_PACKAGE".into()
}

fn sync_dir(dir: &Path) -> Result<()> {
    #[cfg(unix)]
    File::open(dir)
        .and_then(|f| f.sync_all())
        .map_err(storage)?;
    #[cfg(windows)]
    let _ = dir;
    Ok(())
}

fn atomic(dir: &Path, name: &str, bytes: &[u8]) -> Result<()> {
    let mut f = NamedTempFile::new_in(dir).map_err(storage)?;
    f.write_all(bytes)
        .and_then(|_| f.as_file().sync_all())
        .map_err(storage)?;
    f.persist(dir.join(name)).map_err(|e| storage(e.error))?;
    sync_dir(dir)
}

fn lock(dir: &Path, name: &str) -> Result<File> {
    let path = dir.join(name);
    if path.try_exists().map_err(storage)? {
        layout::regular(&path).map_err(storage)?;
    }
    let f = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)
        .map_err(storage)?;
    f.try_lock().map_err(|_| "UPDATE_BUSY")?;
    Ok(f)
}

fn replay(paths: &StoragePaths, catalog: &cli_update::VerifiedCatalog) -> Result<()> {
    let dir = Path::new(&paths.state).join("cli-update");
    let state = Path::new(&paths.state);
    crate::storage::ensure_parent(state)?;
    private_directory(state).map_err(storage)?;
    private_directory(&dir).map_err(storage)?;
    let _lock = lock(&dir, "catalog.lock")?;
    let p = dir.join("accepted.json");
    if p.try_exists().map_err(storage)? {
        layout::regular(&p).map_err(storage)?;
        let (sequence, digest): (u64, String) =
            serde_json::from_slice(&fs::read(p).map_err(storage)?).map_err(|_| "UPDATE_STORAGE")?;
        if catalog.sequence < sequence || (catalog.sequence == sequence && catalog.digest != digest)
        {
            return Err("UPDATE_REPLAY".into());
        }
        if catalog.sequence == sequence {
            return Ok(());
        }
    }
    atomic(
        &dir,
        "accepted.json",
        &serde_json::to_vec(&(catalog.sequence, &catalog.digest)).map_err(|_| "UPDATE_STORAGE")?,
    )
}

pub fn channel(exe: &Path) -> &'static str {
    match option_env!("MXM_INSTALL_CHANNEL") {
        Some("apt") => return "apt",
        Some("winget") => return "winget",
        _ => (),
    }
    if let Some(dir) = exe.parent()
        && layout::regular(&dir.join(LAUNCHER)).is_ok()
        && layout::active(dir).is_ok_and(|active| active == exe)
    {
        "standalone"
    } else {
        "unmanaged"
    }
}

struct Members<'a> {
    names: HashSet<String>,
    pointer: String,
    digest: String,
    out: &'a mut File,
}
impl Members<'_> {
    fn entry(&mut self, name: &str, size: u64, mut reader: impl Read) -> Result<()> {
        if size > MAX_ENTRY || !self.names.insert(name.into()) {
            return Err("UPDATE_PACKAGE".into());
        }
        if name == POINTER {
            if size != 65 {
                return Err("UPDATE_PACKAGE".into());
            }
            reader
                .take(66)
                .read_to_string(&mut self.pointer)
                .map_err(package)?;
        } else if name.starts_with("mxm-bin-") {
            if !self.digest.is_empty() {
                return Err("UPDATE_PACKAGE".into());
            }
            let n = io::copy(&mut reader.by_ref().take(size + 1), self.out).map_err(package)?;
            if n != size {
                return Err("UPDATE_PACKAGE".into());
            }
            self.out.rewind().map_err(storage)?;
            let mut hash = Sha256::new();
            io::copy(self.out, &mut hash).map_err(storage)?;
            self.digest = format!("{:x}", hash.finalize());
            if name != layout::payload_name(&self.digest) {
                return Err("UPDATE_PACKAGE".into());
            }
        } else if ![LAUNCHER, "LICENSE", "THIRD_PARTY_NOTICES.txt"].contains(&name) {
            return Err("UPDATE_PACKAGE".into());
        }
        Ok(())
    }
}

fn unpack(archive: &Path, out: &mut File) -> Result<String> {
    let f = File::open(archive).map_err(storage)?;
    let mut m = Members {
        names: HashSet::new(),
        pointer: String::new(),
        digest: String::new(),
        out,
    };
    if cfg!(windows) {
        let mut zip = zip::ZipArchive::new(f).map_err(package)?;
        if zip.len() != 5 {
            return Err("UPDATE_PACKAGE".into());
        }
        for i in 0..zip.len() {
            let e = zip.by_index(i).map_err(package)?;
            if !e.is_file() || e.is_symlink() {
                return Err("UPDATE_PACKAGE".into());
            }
            let name = e.name().map_err(package)?.into_owned();
            m.entry(&name, e.size(), e)?;
        }
    } else {
        let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(f));
        for e in tar.entries().map_err(package)? {
            let e = e.map_err(package)?;
            if !e.header().entry_type().is_file() {
                return Err("UPDATE_PACKAGE".into());
            }
            let name = std::str::from_utf8(&e.path_bytes())
                .map_err(package)?
                .to_string();
            m.entry(&name, e.size(), e)?;
        }
    }
    if m.names.len() != 5 || m.digest.is_empty() || m.pointer != format!("{}\n", m.digest) {
        return Err("UPDATE_PACKAGE".into());
    }
    Ok(m.digest)
}

fn verify_machine(path: &Path) -> Result<()> {
    let mut f = File::open(path).map_err(storage)?;
    let mut header = [0; 64];
    f.read_exact(&mut header).map_err(package)?;
    let ok = if cfg!(windows) && &header[..2] == b"MZ" {
        let offset = u32::from_le_bytes(header[60..64].try_into().unwrap());
        f.seek(std::io::SeekFrom::Start(offset.into()))
            .map_err(package)?;
        let mut pe = [0; 6];
        f.read_exact(&mut pe).map_err(package)?;
        pe == *b"PE\0\0\x64\x86"
    } else {
        cfg!(target_os = "linux")
            && header.starts_with(b"\x7fELF\x02\x01")
            && header[18..20] == [62, 0]
    };
    if ok {
        Ok(())
    } else {
        Err("UPDATE_INCOMPATIBLE".into())
    }
}

fn installed(
    dir: &Path,
    exe: &Path,
    archive: &Path,
    version: &str,
    paths: &StoragePaths,
    catalog: &cli_update::VerifiedCatalog,
) -> Result<()> {
    let _guard = lock(dir, "mxm-update.lock")?;
    if layout::active(dir).map_err(storage)? != exe {
        return Err("UPDATE_INSTALLATION_CHANGED".into());
    }
    let mut payload = NamedTempFile::new_in(dir).map_err(storage)?;
    let digest = unpack(archive, payload.as_file_mut())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        payload
            .as_file()
            .set_permissions(fs::Permissions::from_mode(0o755))
            .map_err(storage)?;
    }
    payload.as_file().sync_all().map_err(storage)?;
    let dest = dir.join(layout::payload_name(&digest));
    match payload.persist_noclobber(&dest) {
        Ok(file) => drop(file),
        Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => {
            layout::regular(&dest).map_err(storage)?;
            let mut hash = Sha256::new();
            io::copy(&mut File::open(&dest).map_err(storage)?, &mut hash).map_err(storage)?;
            if format!("{:x}", hash.finalize()) != digest {
                return Err("UPDATE_PACKAGE".into());
            }
        }
        Err(e) => return Err(storage(e.error)),
    }
    sync_dir(dir)?;
    verify_machine(&dest)?;
    let probe = Command::new(&dest)
        .arg("--version")
        .output()
        .map_err(|_| "UPDATE_INCOMPATIBLE")?;
    if !probe.status.success()
        || String::from_utf8_lossy(&probe.stdout).trim() != format!("mxm {version}")
    {
        return Err("UPDATE_INCOMPATIBLE".into());
    }
    // A concurrent --check may have accepted a newer catalog during the download.
    let state = Path::new(&paths.state).join("cli-update");
    let _sequence = lock(&state, "catalog.lock")?;
    let accepted: (u64, String) =
        serde_json::from_slice(&fs::read(state.join("accepted.json")).map_err(storage)?)
            .map_err(|_| "UPDATE_STORAGE")?;
    if accepted != (catalog.sequence, catalog.digest.clone()) {
        return Err("UPDATE_REPLAY".into());
    }
    atomic(dir, POINTER, format!("{digest}\n").as_bytes())
}

pub fn run(paths: &StoragePaths, check: bool) -> Result<Value> {
    if !cfg!(all(
        target_arch = "x86_64",
        any(windows, target_os = "linux")
    )) {
        return Err("UPDATE_UNSUPPORTED".into());
    }
    let exe = std::env::current_exe()
        .and_then(|p| p.canonicalize())
        .map_err(storage)?;
    let dir = exe.parent().ok_or("UPDATE_STORAGE")?;
    let channel = channel(&exe);
    let mut result = json!({"current":CURRENT,"candidate":null,"channel":channel,"target":TARGET});
    if matches!(channel, "apt" | "winget") {
        result["status"] = json!("package_manager");
        result["manager"] = json!(channel);
        result["command"] = json!(if channel == "apt" {
            "apt install --only-upgrade mxm"
        } else {
            "winget upgrade"
        });
        return Ok(result);
    }
    if !check && channel != "standalone" {
        return Err("UPDATE_UNMANAGED".into());
    }
    // Only developer binaries accept a local transport fixture. Signatures and all validation still apply.
    let fixture: Option<PathBuf> = if cfg!(debug_assertions) {
        std::env::var_os("MXM_TEST_MIRROR").map(PathBuf::from)
    } else {
        None
    };
    let catalog = if let Some(f) = &fixture {
        let mut bytes = Vec::new();
        File::open(f.join("mxm-current.json"))
            .map_err(storage)?
            .take(1048577)
            .read_to_end(&mut bytes)
            .map_err(storage)?;
        cli_update::verify_catalog(&bytes, TARGET)?
    } else {
        cli_update::fetch(TARGET)?
    };
    // An alternate notebook root must not reset the real installation's replay floor.
    let defaults;
    let paths = if fixture.is_some() {
        paths
    } else {
        defaults = crate::storage::paths(None)?;
        &defaults
    };
    replay(paths, &catalog)?;
    let Some(r) = catalog.release() else {
        result["status"] = json!("unavailable");
        return Ok(result);
    };
    result["candidate"] = json!(r.version);
    if semver::Version::parse(&r.version).map_err(package)?
        <= semver::Version::parse(CURRENT).map_err(package)?
    {
        result["status"] = json!("up_to_date");
        return Ok(result);
    }
    if check {
        result["status"] = json!("available");
        return Ok(result);
    }
    let mut archive = NamedTempFile::new_in(dir).map_err(storage)?;
    if let Some(f) = fixture {
        let file = File::open(f.join(r.url.rsplit('/').next().ok_or("UPDATE_CATALOG")?))
            .map_err(storage)?;
        io::copy(&mut file.take(r.size + 1), archive.as_file_mut()).map_err(storage)?;
    } else {
        catalog.download(archive.as_file_mut())?
    }
    catalog.verify_asset(archive.path())?;
    installed(dir, &exe, archive.path(), &r.version, paths, &catalog)?;
    result["status"] = json!("updated");
    Ok(result)
}
