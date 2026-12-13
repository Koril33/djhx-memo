//! Device-only installation receipts. Navigation is optional and never authorizes an install.
use crate::{
    StoragePaths,
    storage_paths::{file_exists, write_json},
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Read},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

const ATTEMPT: &str = "desktop-update-attempt.json";
const RETURN: &str = "update-return.json";

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Attempt {
    format_version: u32,
    application_id: String,
    context_id: Uuid,
    attempt_id: Uuid,
    version: String,
    sha256: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Navigation {
    attempt: Attempt,
    dataset_id: Uuid,
    profile_id: Uuid,
    note_id: Uuid,
    created_at: u64,
}

/// Startup information for a verified running version. No paths or content cross the bridge.
pub struct Recovery {
    /// Original release requested by the user.
    pub version: String,
    /// Only set for a matching automatic restart, never a later manual launch.
    pub navigation: Option<(String, String)>,
}

fn now() -> io::Result<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|n| n.as_secs())
        .map_err(io::Error::other)
}
fn remove(path: &Path) -> io::Result<()> {
    if file_exists(path)? {
        fs::remove_file(path)?;
        #[cfg(unix)]
        fs::File::open(path.parent().ok_or_else(crate::storage_paths::invalid)?)?.sync_all()?;
    }
    Ok(())
}
fn read<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    if !file_exists(path).ok()? {
        return None;
    }
    let mut buf = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(4097)
        .read_to_end(&mut buf)
        .ok()?;
    if buf.len() > 4096 {
        return None;
    }
    serde_json::from_slice(&buf).ok()
}

/// Record the exact release before handing control to the installer. A failed
/// optional navigation write only forfeits navigation, not the verified install.
pub fn record(
    paths: &StoragePaths,
    application_id: &str,
    attempt_id: Uuid,
    version: &str,
    sha256: &str,
    note: Option<(&str, &str)>,
) -> io::Result<()> {
    let context = paths.read_context(application_id)?;
    let dir = paths.bootstrap();
    let attempt = Attempt {
        format_version: 1,
        application_id: application_id.into(),
        context_id: context.context_id,
        attempt_id,
        version: version.into(),
        sha256: sha256.into(),
    };
    write_json(&dir.join(ATTEMPT), &attempt)?;
    let path = dir.join(RETURN);
    let _ = remove(&path);
    let _ = (|| -> Option<()> {
        let (profile, note) = note?;
        let navigation = Navigation {
            attempt,
            dataset_id: paths.read_locations(&context).ok()?.active_dataset_id?,
            profile_id: profile.parse().ok()?,
            note_id: note.parse().ok()?,
            created_at: now().ok()?,
        };
        write_json(&path, &navigation).ok()
    })();
    Ok(())
}

/// Invalidate the optional return data after a failed handoff.
pub fn discard(paths: &StoragePaths) {
    let _ = remove(&paths.bootstrap().join(ATTEMPT));
    let _ = remove(&paths.bootstrap().join(RETURN));
}

/// Consume receipts before the first webview can navigate. A version match
/// alone cannot restore a private note on an ordinary launch.
pub fn recover(
    paths: &StoragePaths,
    app: &str,
    running: &str,
    launch: Option<Uuid>,
) -> Option<Recovery> {
    let dir = paths.bootstrap();
    let path = dir.join(ATTEMPT);
    let optional = dir.join(RETURN);
    // Windows permits multiple delete requests while an old open handle
    // retains the file. Only one caller can move the directory entry away.
    if !file_exists(&path).ok()? {
        return None;
    }
    // Serialize the actual rename too. Concurrent Windows renames can
    // operate on already opened handles to the same directory entry.
    let claim = fs::File::open(&path).ok()?;
    claim.try_lock().ok()?;
    let claimed = dir.join(format!(".desktop-update-{}.claim", Uuid::new_v4()));
    fs::rename(&path, &claimed).ok()?;
    drop(claim);
    let attempt = read::<Attempt>(&claimed);
    let nav = read::<Navigation>(&optional);
    let consumed = remove(&claimed).is_ok() && remove(&optional).is_ok();
    let attempt = attempt?;
    let context = paths.read_context(app).ok()?;
    if attempt.format_version != 1
        || attempt.application_id != app
        || attempt.context_id != context.context_id
        || attempt.sha256.len() != 64
        || !attempt.sha256.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    let navigation = nav
        .filter(|n| {
            consumed
                && launch == Some(attempt.attempt_id)
                && running == attempt.version
                && n.attempt == attempt
                && paths
                    .read_locations(&context)
                    .ok()
                    .and_then(|l| l.active_dataset_id)
                    == Some(n.dataset_id)
                && now()
                    .ok()
                    .and_then(|t| t.checked_sub(n.created_at))
                    .is_some_and(|age| age <= 15 * 60)
        })
        .map(|n| (n.profile_id.to_string(), n.note_id.to_string()));
    Some(Recovery {
        version: attempt.version,
        navigation,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{APPLICATION_ID, storage_paths::fixture_paths};
    #[test]
    fn successful_return_needs_launch_identity_and_is_consumed_once() {
        let temp = tempfile::tempdir().unwrap();
        let paths = fixture_paths(temp.path());
        let _open = crate::dataset::Dataset::open(&paths, APPLICATION_ID, false).unwrap();
        let profile = Uuid::new_v4().to_string();
        let note = Uuid::new_v4().to_string();
        let id = Uuid::new_v4();
        let arm = || {
            record(
                &paths,
                APPLICATION_ID,
                id,
                "0.3.5",
                &"a".repeat(64),
                Some((&profile, &note)),
            )
            .unwrap()
        };
        for (launch, version) in [
            (None, "0.3.5"),
            (Some(Uuid::new_v4()), "0.3.5"),
            (Some(id), "0.3.4"),
        ] {
            arm();
            assert!(
                recover(&paths, APPLICATION_ID, version, launch)
                    .unwrap()
                    .navigation
                    .is_none()
            );
        }
        for creation in [0, u64::MAX] {
            arm();
            let path = paths.bootstrap().join(RETURN);
            let mut nav: Navigation = read(&path).unwrap();
            nav.created_at = creation;
            write_json(&path, &nav).unwrap();
            assert!(
                recover(&paths, APPLICATION_ID, "0.3.5", Some(id))
                    .unwrap()
                    .navigation
                    .is_none()
            );
        }
        arm();
        assert_eq!(
            recover(&paths, APPLICATION_ID, "0.3.5", Some(id))
                .unwrap()
                .navigation,
            Some((profile.clone(), note.clone()))
        );
        assert!(recover(&paths, APPLICATION_ID, "0.3.5", Some(id)).is_none());
        arm();
        // Hold old handles across a simultaneous claim. On Windows a
        // delete-pending entry can otherwise appear to have several winners.
        let _attempt = fs::File::open(paths.bootstrap().join(ATTEMPT)).unwrap();
        let _navigation = fs::File::open(paths.bootstrap().join(RETURN)).unwrap();
        let barrier = std::sync::Barrier::new(6);
        let winners = std::thread::scope(|scope| {
            let readers: Vec<_> = (0..6)
                .map(|_| {
                    scope.spawn(|| {
                        barrier.wait();
                        recover(&paths, APPLICATION_ID, "0.3.5", Some(id))
                            .and_then(|result| result.navigation)
                            .is_some()
                    })
                })
                .collect();
            readers
                .into_iter()
                .map(|r| usize::from(r.join().unwrap()))
                .sum::<usize>()
        });
        assert_eq!(winners, 1);
    }

    #[test]
    fn manual_or_replayed_launch_cannot_navigate() {
        let root = tempfile::tempdir().unwrap();
        let paths = fixture_paths(root.path());
        paths.initialize(APPLICATION_ID).unwrap();
        let id = Uuid::new_v4();
        let data = Uuid::new_v4();
        let profile = Uuid::new_v4();
        let note = Uuid::new_v4();
        let arm = || {
            record(
                &paths,
                APPLICATION_ID,
                id,
                "0.3.5",
                &"a".repeat(64),
                Some((&profile.to_string(), &note.to_string())),
            )
            .unwrap();
            let attempt: Attempt = read(&paths.bootstrap().join(ATTEMPT)).unwrap();
            write_json(
                &paths.bootstrap().join(RETURN),
                &Navigation {
                    attempt,
                    dataset_id: data,
                    profile_id: profile,
                    note_id: note,
                    created_at: now().unwrap(),
                },
            )
            .unwrap();
        };
        for launch in [None, Some(Uuid::new_v4()), Some(id)] {
            arm();
            // This context has no active dataset. Even a genuine id cannot select one.
            assert!(
                recover(&paths, APPLICATION_ID, "0.3.5", launch)
                    .unwrap()
                    .navigation
                    .is_none()
            );
            assert!(recover(&paths, APPLICATION_ID, "0.3.5", Some(id)).is_none());
        }
    }
}
