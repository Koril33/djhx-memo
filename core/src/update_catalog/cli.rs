//! Anonymous static catalog for the standalone CLI.
use super::*;

/// Signed CLI product, deliberately distinct from the graphical clients.
pub const APP: &str = "site.djhx.memo.cli";
/// Windows x64 standalone archive.
pub const WINDOWS: &str = "windows-x86_64-zip";
/// Linux x64 standalone archive.
pub const LINUX: &str = "linux-x86_64-tar-gz";
const FEED: &str = "https://github.com/Koril33/djhx-memo/releases/latest/download/mxm-current.json";

pub(super) fn asset_name(target: &str, version: &str) -> String {
    let suffix = if target == WINDOWS {
        "windows-x64.zip"
    } else {
        "linux-x64.tar.gz"
    };
    format!("mxm-{version}-{suffix}")
}

/// A verified catalog and its selected, non-withdrawn platform release.
pub struct VerifiedCatalog {
    /// Strictly monotonic within the CLI stable channel.
    pub sequence: u64,
    /// Digest of the signed payload, used to detect same-sequence substitution.
    pub digest: String,
    release: Option<Release>,
    target: String,
}

impl VerifiedCatalog {
    /// Returns the signed release, or None for an absent or withdrawn target.
    pub fn release(&self) -> Option<&Release> {
        self.release.as_ref()
    }

    /// Verify size, digest and detached signature before the caller opens the archive.
    pub fn verify_asset(&self, path: &Path) -> Result<()> {
        let release = self.release.as_ref().ok_or("UPDATE_UNAVAILABLE")?;
        let mut input = File::open(path).map_err(|_| "UPDATE_STORAGE")?;
        copy_verified(
            &mut input,
            &mut std::io::sink(),
            release,
            &AtomicBool::new(false),
            |_| Ok(()),
        )?;
        let trust = serde_json::from_str(TRUST).map_err(|_| "UPDATE_CATALOG")?;
        verify_package_signature(path, release, &self.target, &trust)
    }

    /// Download the bound release to a caller-owned staging file with a streaming size limit.
    pub fn download(&self, file: &mut File) -> Result<()> {
        let release = self.release.as_ref().ok_or("UPDATE_UNAVAILABLE")?;
        let mut response = update_client(false, env!("CARGO_PKG_VERSION"))?
            .get(&release.url)
            .send()
            .and_then(|r| r.error_for_status())
            .map_err(|_| "UPDATE_NETWORK")?;
        copy_verified(
            &mut response,
            file,
            release,
            &AtomicBool::new(false),
            |_| Ok(()),
        )
    }
}

/// Verify the pinned catalog signature, timestamps, product and target identities.
pub fn verify_catalog(bytes: &[u8], target: &str) -> Result<VerifiedCatalog> {
    if !matches!(target, WINDOWS | LINUX) {
        return Err("UPDATE_UNSUPPORTED");
    }
    let trust = serde_json::from_str(TRUST).map_err(|_| "UPDATE_CATALOG")?;
    let (catalog, digest, sequence) = decode(bytes, &trust, Utc::now().timestamp(), APP)?;
    for (name, release) in &catalog.targets {
        if !matches!(name.as_str(), WINDOWS | LINUX) {
            return Err("UPDATE_UNSUPPORTED");
        }
        validate_release(release, name, APP, &trust)?;
    }
    let release = catalog
        .targets
        .get(target)
        .filter(|r| {
            !catalog
                .withdrawn
                .contains(&format!("{target}@{}", r.version))
        })
        .cloned();
    Ok(VerifiedCatalog {
        sequence,
        digest,
        release,
        target: target.to_owned(),
    })
}

/// Fetch the public feed anonymously, bounding its size before decoding.
pub fn fetch(target: &str) -> Result<VerifiedCatalog> {
    let response = update_client(false, env!("CARGO_PKG_VERSION"))?
        .get(FEED)
        .timeout(Duration::from_secs(30))
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|_| "UPDATE_NETWORK")?;
    let mut bytes = Vec::new();
    response
        .take(MAX_CATALOG_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "UPDATE_NETWORK")?;
    verify_catalog(&bytes, target)
}
