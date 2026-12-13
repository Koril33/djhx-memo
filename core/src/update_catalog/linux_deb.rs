//! Native Debian adapter. Package tools only see fixed arguments and bounded output.
use super::*;

pub(super) const LINUX_DEB: &str = "linux-x86_64-deb";

/// Validates the current pinned stable catalog and returns the signed Linux candidate.
/// The caller must compare the sequence and payload digest against its own durable
/// replay anchor before accepting the candidate. Missing and withdrawn targets are unavailable.
pub fn verify_linux_deb_catalog(
    envelope: &[u8],
) -> std::result::Result<(u64, String, Release), String> {
    let trust = serde_json::from_str(TRUST).map_err(|_| "UPDATE_CATALOG")?;
    verified_candidate(envelope, &trust, Utc::now().timestamp()).map_err(str::to_owned)
}

fn verified_candidate(envelope: &[u8], trust: &Trust, now: i64) -> Result<(u64, String, Release)> {
    let (catalog, digest, sequence) = decode(envelope, trust, now, APPLICATION_ID)?;
    let release = catalog
        .active_release(LINUX_DEB)
        .ok_or("UPDATE_UNAVAILABLE")?;
    validate_release(release, LINUX_DEB, APPLICATION_ID, trust)?;
    Ok((sequence, digest, release.clone()))
}

impl UpdateService {
    /// Releases a pre-APT handoff after cancellation or denial. The caller must have
    /// confirmed no installation took place. Never re-enables a stale or changed target.
    pub fn cancel_linux_install(&self, approved: &Release) -> std::result::Result<(), String> {
        let _op = self.operation.try_lock().map_err(|_| "UPDATE_BUSY")?;
        {
            let state = self.state.lock().map_err(|_| "UPDATE_STORAGE")?;
            if self.target != LINUX_DEB
                || state.phase != "preparing"
                || state.candidate.as_ref() != Some(approved)
                || !state.catalog_verified
            {
                return Err("UPDATE_CHANGED".into());
            }
        }
        let result = (|| {
            self.verify_cached_package(approved)?;
            let mut state = self.state.lock().map_err(|_| "UPDATE_STORAGE")?;
            let mut saved = state.saved.clone();
            saved.attempted = None;
            self.persist(&saved)?;
            state.saved = saved;
            state.phase = "ready";
            state.error = None;
            Ok(())
        })();
        if let Err(code) = result {
            self.fail(code);
        }
        result.map_err(str::to_owned)
    }

    /// Refreshes the online feed after system authorization and binds the freshly
    /// signed bytes to the unchanged approved candidate and rechecked local cache.
    /// The caller must discard the handoff on any error.
    pub fn refresh_linux_install(
        &self,
        approved: &Release,
    ) -> std::result::Result<Vec<u8>, String> {
        if self.target != LINUX_DEB {
            return Err("UPDATE_UNSUPPORTED".into());
        }
        let _op = self.operation.try_lock().map_err(|_| "UPDATE_BUSY")?;
        {
            let state = self.state.lock().map_err(|_| "UPDATE_STORAGE")?;
            if state.phase != "preparing" || state.candidate.as_ref() != Some(approved) {
                return Err("UPDATE_CHANGED".into());
            }
        }
        let result = (|| {
            let bytes = self.fetch_catalog()?;
            let mut state = self.state.lock().map_err(|_| "UPDATE_STORAGE")?;
            if state.candidate.as_ref() != Some(approved) {
                return Err("UPDATE_CHANGED");
            }
            // accept_catalog only marks ready after checking the current cache,
            // DEB fields, installed version and source receipt.
            if state.phase != "ready" {
                return Err("UPDATE_PACKAGE");
            }
            state.phase = "preparing";
            Ok(bytes)
        })();
        if let Err(code) = result {
            self.fail(code);
        }
        result.map_err(str::to_owned)
    }
}

/// Checks the control metadata of already digest-verified bytes through the system
/// dpkg-deb. Publishing can perform this check without installing the application.
pub fn verify_linux_deb_identity(path: &Path, version: &str) -> std::result::Result<(), String> {
    package_identity(path, version).map_err(str::to_owned)
}

#[cfg(target_os = "linux")]
fn dpkg_command(program: &str) -> std::process::Command {
    use std::process::{Command, Stdio};
    let mut command = Command::new(program);
    command
        .env_clear()
        .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    command
}

#[cfg(target_os = "linux")]
fn fields(command: &mut std::process::Command) -> Result<String> {
    use std::process::Stdio;
    let mut child = command
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| "UPDATE_UNSUPPORTED")?;
    // A stalled package utility must not pin the update operation lock.
    // Non-blocking reads also handle a descendant keeping the pipe open.
    use rustix::fs::{OFlags, fcntl_setfl};
    let mut bytes = Vec::new();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    let read = (|| {
        let mut pipe = child.stdout.take().ok_or("UPDATE_UNSUPPORTED")?;
        fcntl_setfl(&pipe, OFlags::NONBLOCK).map_err(|_| "UPDATE_UNSUPPORTED")?;
        while std::time::Instant::now() < deadline {
            let mut buf = [0u8; 1025];
            match pipe.read(&mut buf) {
                Ok(0) => match child.try_wait().map_err(|_| "UPDATE_UNSUPPORTED")? {
                    Some(status) if status.success() => return Ok(()),
                    Some(_) => return Err("UPDATE_PACKAGE"),
                    None => {}
                },
                Ok(n) if bytes.len() + n <= 1024 => {
                    bytes.extend_from_slice(&buf[..n]);
                    continue;
                }
                Ok(_) => return Err("UPDATE_PACKAGE"),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(_) => return Err("UPDATE_UNSUPPORTED"),
            }
            std::thread::sleep(std::time::Duration::from_millis(8));
        }
        Err("UPDATE_UNSUPPORTED")
    })();
    if let Err(code) = read {
        let _ = child.kill();
        let _ = child.wait();
        return Err(code);
    }
    String::from_utf8(bytes).map_err(|_| "UPDATE_PACKAGE")
}

#[cfg(target_os = "linux")]
pub(super) fn package_identity(path: &Path, version: &str) -> Result<()> {
    let path = std::path::absolute(path).map_err(|_| "UPDATE_STORAGE")?;
    let control = fields(
        dpkg_command("/usr/bin/dpkg-deb")
            .arg("--field")
            .arg(path)
            .args(["Package", "Version", "Architecture"]),
    )?;
    if matching_fields(&control, version) {
        Ok(())
    } else {
        Err("UPDATE_PACKAGE")
    }
}

#[cfg(any(target_os = "linux", test))]
fn matching_fields(control: &str, version: &str) -> bool {
    let mut lines: Vec<_> = control.lines().collect();
    lines.sort_unstable();
    lines
        == [
            "Architecture: amd64",
            "Package: djhx-memo",
            &format!("Version: {version}"),
        ]
}

#[cfg(target_os = "linux")]
pub(super) fn check_upgrade(running: &str, candidate: &str) -> Result<()> {
    let installed = fields(dpkg_command("/usr/bin/dpkg-query").args([
        "-W",
        "-f=${Status}\n${Architecture}\n${Version}\n",
        "djhx-memo",
    ]))
    .map_err(|_| "tools")?;
    if installed == format!("hold ok installed\namd64\n{running}\n") {
        return Err("held");
    }
    if installed != format!("install ok installed\namd64\n{running}\n")
        || fields(dpkg_command("/usr/bin/dpkg").args([
            "--compare-versions",
            candidate,
            "gt",
            running,
        ]))
        .is_err()
    {
        return Err("version");
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub(super) fn package_identity(_: &Path, _: &str) -> Result<()> {
    Err("UPDATE_UNSUPPORTED")
}

#[cfg(not(target_os = "linux"))]
pub(super) fn check_upgrade(_: &str, _: &str) -> Result<()> {
    Err("UPDATE_UNSUPPORTED")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (Trust, serde_json::Value) {
        let values: serde_json::Value =
            serde_json::from_str(include_str!("../../tests/fixtures/update/linux.json")).unwrap();
        (
            serde_json::from_value(values["trust"].clone()).unwrap(),
            values,
        )
    }

    #[test]
    fn pinned_payload_is_bound_to_the_linux_target_and_the_signed_replay_sequence() {
        let (trust, fixture) = fixture();
        let now = super::super::tests::now();
        let envelope = serde_json::to_vec(&fixture["available"]).unwrap();
        let (seq, digest, release) = verified_candidate(&envelope, &trust, now).unwrap();
        let (decoded, payload_digest, _) = decode(&envelope, &trust, now, APPLICATION_ID).unwrap();
        assert_eq!(seq, 1);
        assert_eq!(digest, payload_digest);
        assert_eq!(&release, decoded.active_release(LINUX_DEB).unwrap());
        assert_eq!(
            verified_candidate(&envelope, &trust, now + 8 * 86400),
            Err("UPDATE_EXPIRED")
        );
        assert!(verify_linux_deb_catalog(&envelope).is_err());
        for key in ["withdrawn", "absent"] {
            assert_eq!(
                verified_candidate(&serde_json::to_vec(&fixture[key]).unwrap(), &trust, now),
                Err("UPDATE_UNAVAILABLE")
            );
        }
        for invalid in [
            Release {
                signature: Some("unexpected".into()),
                ..release.clone()
            },
            Release {
                package_key_id: Some("unexpected".into()),
                ..release.clone()
            },
            Release {
                url: release.url.replace("amd64", "arm64"),
                ..release.clone()
            },
            Release {
                size: MAX_PACKAGE + 1,
                ..release.clone()
            },
            Release {
                sha256: release.sha256.to_uppercase(),
                ..release.clone()
            },
        ] {
            assert_eq!(
                validate_release(&invalid, LINUX_DEB, APPLICATION_ID, &trust),
                Err("UPDATE_CATALOG")
            );
        }
        assert_eq!(
            download_url(&release, LINUX_DEB, DownloadSource::Memo).unwrap(),
            "https://memo.djhx.site/downloads/releases/v0.3.2/djhx-memo-0.3.2-linux-amd64.deb"
        );
    }

    #[test]
    fn accepted_withdrawal_blocks_download_export_and_post_authorization_handoff() {
        let (trust, fixture) = fixture();
        let root = tempfile::tempdir().unwrap();
        let cache = root.path().join("updates");
        private_directory(&cache).unwrap();
        let service = UpdateService::open(
            cache.clone(),
            LINUX_DEB.into(),
            "0.3.1".into(),
            0,
            APPLICATION_ID.into(),
            trust,
        );
        let now = super::super::tests::now();
        let initial = serde_json::to_vec(&fixture["available"]).unwrap();
        service.accept_catalog(&initial, now).unwrap();
        let approved = service.candidate().unwrap();
        let receipt = PackageReceipt {
            application_id: APPLICATION_ID.into(),
            target: LINUX_DEB.into(),
            version: approved.version.clone(),
            sha256: approved.sha256.clone(),
            source: DownloadSource::Github,
            selected_url: approved.url.clone(),
            redirect_url: None,
        };
        fs::write(service.package_path(), b"fixture").unwrap();
        write_json(&cache.join("package-receipt.json"), &receipt).unwrap();
        for (key, seq) in [("withdrawn", 2), ("absent", 3)] {
            service
                .accept_catalog(&serde_json::to_vec(&fixture[key]).unwrap(), now)
                .unwrap();
            assert_eq!(service.candidate(), Err("UPDATE_UNAVAILABLE"));
            assert!(!service.package_path().exists());
            assert!(!cache.join("package-receipt.json").exists());
            let state = service.state.lock().unwrap();
            assert_eq!(state.phase, "unavailable");
            assert_eq!(state.saved.sequence, seq);
            drop(state);
            assert_eq!(
                service.refresh_linux_install(&approved),
                Err("UPDATE_CHANGED".into())
            );
            assert_eq!(
                service.cancel_linux_install(&approved),
                Err("UPDATE_CHANGED".into())
            );
            assert_eq!(
                service.export_package(&root.path().join("saved.deb")),
                Err("UPDATE_UNAVAILABLE")
            );
            assert_eq!(service.accept_catalog(&initial, now), Err("UPDATE_REPLAY"));
        }
    }

    #[test]
    fn control_fields_bind_name_architecture_and_exact_version() {
        let valid = "Package: djhx-memo\nVersion: 0.3.2\nArchitecture: amd64\n";
        assert!(matching_fields(valid, "0.3.2"));
        for bad in [
            valid.replace("djhx-memo", "unrelated"),
            valid.replace("amd64", "all"),
            valid.replace("0.3.2", "0.3.2-1"),
            format!("{valid}Package: djhx-memo\n"),
        ] {
            assert!(!matching_fields(&bad, "0.3.2"));
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn system_dpkg_inspects_a_real_uninstalled_deb() {
        let temp = tempfile::tempdir().unwrap();
        let src = temp.path().join("src");
        std::fs::create_dir_all(src.join("DEBIAN")).unwrap();
        std::fs::write(src.join("DEBIAN/control"), "Package: djhx-memo\nArchitecture: amd64\nVersion: 0.3.2\nMaintainer: Test <test@example.invalid>\nDescription: synthetic fixture\n").unwrap();
        let package = temp.path().join("test.deb");
        assert!(
            dpkg_command("/usr/bin/dpkg-deb")
                .arg("--build")
                .arg(src)
                .arg(&package)
                .status()
                .unwrap()
                .success()
        );
        assert!(verify_linux_deb_identity(&package, "0.3.2").is_ok());
        assert_eq!(
            verify_linux_deb_identity(&package, "0.3.1"),
            Err("UPDATE_PACKAGE".into())
        );
    }
}
