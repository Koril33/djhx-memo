use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::path::Path;

pub(super) type Result<T> = std::result::Result<T, String>;
pub(super) const MAX_ENVELOPE: usize = 1_048_576;
pub(super) const MAX_PACKAGE: u64 = 512 * 1_048_576;

pub(super) fn envelope(input: &mut impl Read) -> Result<Vec<u8>> {
    let mut length = [0; 4];
    input
        .read_exact(&mut length)
        .map_err(|_| "UPDATE_PACKAGE")?;
    let length = u32::from_be_bytes(length) as usize;
    if !(1..=MAX_ENVELOPE).contains(&length) {
        return Err("UPDATE_CATALOG".into());
    }
    let mut data = vec![0; length];
    input.read_exact(&mut data).map_err(|_| "UPDATE_CATALOG")?;
    Ok(data)
}

pub(super) fn receive_package(
    mut input: impl Read,
    mut output: impl Write,
    size: u64,
    sha256: &str,
) -> Result<()> {
    if !(1..=MAX_PACKAGE).contains(&size) {
        return Err("UPDATE_PACKAGE".into());
    }
    let mut hash = Sha256::new();
    let mut buf = [0; 64 * 1024];
    let mut remaining = size;
    while remaining > 0 {
        let wanted = remaining.min(buf.len() as u64) as usize;
        let count = input
            .read(&mut buf[..wanted])
            .map_err(|_| "UPDATE_PACKAGE")?;
        if count == 0 {
            return Err("UPDATE_PACKAGE".into());
        }
        hash.update(&buf[..count]);
        output
            .write_all(&buf[..count])
            .map_err(|_| "UPDATE_STORAGE")?;
        remaining -= count as u64;
    }
    if input.read(&mut buf[..1]).map_err(|_| "UPDATE_PACKAGE")? != 0
        || format!("{:x}", hash.finalize()) != sha256
    {
        return Err("UPDATE_PACKAGE".into());
    }
    Ok(())
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Anchor {
    pub(super) sequence: u64,
    pub(super) digest: String,
}

impl Anchor {
    pub(super) fn check(&self, sequence: u64, digest: &str) -> Result<()> {
        let valid_digest = |value: &str| {
            value.len() == 64
                && value
                    .bytes()
                    .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        };
        if !((self.sequence == 0 && self.digest.is_empty())
            || (self.sequence > 0 && valid_digest(&self.digest)))
        {
            return Err("UPDATE_STORAGE".into());
        }
        if sequence == 0
            || !valid_digest(digest)
            || sequence < self.sequence
            || (sequence == self.sequence && digest != self.digest)
        {
            return Err("UPDATE_REPLAY".into());
        }
        Ok(())
    }
}

/// Check APT's actual pre-dpkg transaction under its own package locks. A
/// dependency which needs another already-installed package upgraded requires
/// a human-reviewed transaction in the system package manager.
pub(super) fn approved_plan<'a>(plan: &'a str, current: &str, wanted: &str) -> Result<&'a Path> {
    let denied = || "UPDATE_LINUX_APT".to_owned();
    let (config, actions) = plan.split_once("\n\n").ok_or_else(denied)?;
    if config.lines().next() != Some("VERSION 2") {
        return Err(denied());
    }
    let mut archives = BTreeSet::new();
    let mut configured = BTreeSet::new();
    let mut memo = None;
    for line in actions.lines() {
        let mut fields = line.split_ascii_whitespace();
        let (Some(name), Some(old), Some("<"), Some(new), Some(action), None) = (
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
        ) else {
            return Err(denied());
        };
        if new == "-"
            || (name == "djhx-memo" && (old != current || new != wanted))
            || (name != "djhx-memo" && old != "-")
        {
            return Err(denied());
        }
        if action == "**CONFIGURE**" {
            if !archives.contains(&(name, new)) || !configured.insert((name, new)) {
                return Err(denied());
            }
        } else if action.starts_with('/') && action.ends_with(".deb") {
            if !archives.insert((name, new)) {
                return Err(denied());
            }
            if name == "djhx-memo" {
                memo = Some(Path::new(action));
            }
        } else {
            return Err(denied());
        }
    }
    if configured != archives {
        return Err(denied());
    }
    memo.ok_or_else(denied)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_is_bounded_and_requires_complete_handoff() {
        let mut frame = b"\x00\x00\x00\x03abc".as_slice();
        assert_eq!(envelope(&mut frame).unwrap(), b"abc");
        assert!(envelope(&mut (MAX_ENVELOPE as u32 + 1).to_be_bytes().as_slice()).is_err());
        let digest = format!("{:x}", Sha256::digest(b"deb"));
        let check = |bytes: &[u8], size| receive_package(bytes, std::io::sink(), size, &digest);
        assert!(check(b"deb", 3).is_ok());
        assert!(check(b"no!", 3).is_err());
        assert!(check(b"de", 3).is_err());
        assert!(check(b"deb!", 3).is_err());
        assert!(check(b"", MAX_PACKAGE + 1).is_err());
    }

    #[test]
    fn root_accepts_same_signed_payload_or_strictly_newer_sequence() {
        let first = "a".repeat(64);
        let other = "b".repeat(64);
        let anchor = Anchor {
            sequence: 8,
            digest: first.clone(),
        };
        assert!(Anchor::default().check(1, &first).is_ok());
        assert!(anchor.check(8, &first).is_ok());
        assert!(anchor.check(9, &other).is_ok());
        assert!(anchor.check(8, &other).is_err());
        assert!(anchor.check(7, &first).is_err());
        assert!(
            Anchor {
                sequence: 8,
                digest: String::new()
            }
            .check(9, &other)
            .is_err()
        );
    }

    #[test]
    fn rejects_other_upgrades_removals_and_pending_repairs_under_the_apt_lock() {
        let plan = "VERSION 2\nAPT::x=y\n\nlib-new - < 1 /cache/lib-new.deb\ndjhx-memo 1 < 2 /stage/memo.deb\nlib-new - < 1 **CONFIGURE**\ndjhx-memo 1 < 2 **CONFIGURE**\n";
        assert_eq!(
            approved_plan(plan, "1", "2").unwrap(),
            Path::new("/stage/memo.deb")
        );
        for change in [
            "unrelated 1 < 2 /cache/pkg.deb",
            "lib-new 2 > 1 /cache/pkg.deb",
            "unrelated 1 > - **REMOVE**",
            "unrelated 1 = 1 **CONFIGURE**",
            "pending - < 1 **CONFIGURE**",
        ] {
            assert!(approved_plan(&format!("{plan}{change}\n"), "1", "2").is_err());
        }
        assert!(approved_plan(plan, "1", "3").is_err());
        for action in [
            "lib-new - < 1 **CONFIGURE**\n",
            "djhx-memo 1 < 2 **CONFIGURE**\n",
        ] {
            let missing = plan.replace(action, "");
            let reversed = missing.replace("\n\n", &format!("\n\n{action}"));
            for invalid in [missing, reversed, format!("{plan}{action}")] {
                assert!(approved_plan(&invalid, "1", "2").is_err());
            }
        }
    }
}
