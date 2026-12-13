//! A file chooser grants one save. Only this process can derive its folder,
//! and the grant expires when the originating settings page disappears.
use super::Updates;
use std::{
    fs::{self, File},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};
use tauri_plugin_opener::OpenerExt;
use uuid::Uuid;

const CHANGED: &str = "UPDATE_CHANGED";
const STORAGE: &str = "UPDATE_STORAGE";

struct Saved {
    path: PathBuf,
    file: File,
    folder: File,
}

fn same(path: &Path, handle: &File) -> bool {
    let Ok(metadata) = fs::symlink_metadata(path) else {
        return false;
    };
    handle
        .metadata()
        .is_ok_and(|m| m.dev() == metadata.dev() && m.ino() == metadata.ino())
}

impl Saved {
    fn directory(&self) -> Option<&Path> {
        let parent = self.path.parent()?;
        (same(parent, &self.folder)
            && same(&self.path, &self.file)
            && parent.canonicalize().ok()?.as_path() == parent)
            .then_some(parent)
    }
}

#[derive(Default)]
pub(super) struct Export {
    page: Option<Uuid>,
    stamp: String,
    saved: Option<Saved>,
    closed: std::collections::HashSet<Uuid>,
    destroyed: bool,
}

impl Export {
    fn select(&mut self, page: Uuid, stamp: &str) -> Result<(), &'static str> {
        // IPC requests can run out of order. A release received before
        // this worker starts must also invalidate the outstanding chooser.
        if self.destroyed || self.closed.contains(&page) {
            return Err(CHANGED);
        }
        self.page = Some(page);
        self.stamp = stamp.to_owned();
        self.saved = None;
        Ok(())
    }

    fn clear(&mut self) {
        self.page = None;
        self.stamp.clear();
        self.saved = None;
    }

    fn valid(&self, page: Uuid, stamp: &str) -> bool {
        self.page == Some(page) && self.stamp == stamp
    }

    pub(super) fn available(&mut self, stamp: Option<&str>) -> bool {
        if Some(self.stamp.as_str()) != stamp {
            self.clear();
            return false;
        }
        if self.saved.as_ref().and_then(Saved::directory).is_none() {
            self.saved = None;
            return false;
        }
        true
    }

    fn revoke(&mut self, page: Option<Uuid>) {
        if let Some(id) = page {
            self.closed.insert(id);
        } else {
            self.destroyed = true;
            self.closed.clear();
        }
        if page.is_none() || self.page == page {
            self.clear();
        }
    }
}

impl Updates {
    pub(crate) fn release_export(&self, page: Option<Uuid>) {
        if let Ok(mut grant) = self.export.lock() {
            grant.revoke(page);
        }
    }

    pub(super) fn select_export(&self, page: Uuid, stamp: &str) -> Result<(), String> {
        self.export
            .lock()
            .map_err(|_| STORAGE)?
            .select(page, stamp)?;
        Ok(())
    }

    pub(super) fn save_deb(&self, page: Uuid, stamp: &str, path: &Path) -> Result<bool, String> {
        if !self.export.lock().map_err(|_| STORAGE)?.valid(page, stamp) {
            return Err(CHANGED.into());
        }
        let parent = path
            .parent()
            .ok_or(STORAGE)?
            .canonicalize()
            .map_err(|_| STORAGE)?;
        let path = parent.join(path.file_name().ok_or(STORAGE)?);
        let folder = File::open(&parent).map_err(|_| STORAGE)?;
        // Core holds the candidate lock only at publication. Never take that
        // lock while holding the page lease or waiting on the file chooser.
        let (mut grant, file) = self.service.export_verified_deb(&path, stamp, |temp| {
            let grant = self.export.lock().map_err(|_| STORAGE)?;
            if !grant.valid(page, stamp)
                || !same(&parent, &folder)
                || parent.canonicalize().ok().as_ref() != Some(&parent)
            {
                return Err(CHANGED);
            }
            Ok((grant, temp.try_clone().map_err(|_| STORAGE)?))
        })?;
        grant.saved = Some(Saved { path, folder, file });
        Ok(true)
    }

    pub(super) fn reveal_export(&self, app: &tauri::AppHandle, page: Uuid) -> Result<(), String> {
        let _lease = self.operation.enter().ok_or("UPDATE_BUSY")?;
        let status: serde_json::Value =
            serde_json::from_str(&self.service.snapshot()).map_err(|_| STORAGE)?;
        let stamp = status["export_stamp"].as_str().ok_or(CHANGED)?;
        let mut grant = self.export.lock().map_err(|_| STORAGE)?;
        if status["can_export"] != true
            || !grant.valid(page, stamp)
            || !grant.available(Some(stamp))
        {
            return Err(CHANGED.into());
        }
        let dir = grant
            .saved
            .as_ref()
            .and_then(Saved::directory)
            .ok_or(CHANGED)?;
        app.opener()
            .open_path(dir.to_str().ok_or(STORAGE)?, None::<&str>)
            .map_err(|_| STORAGE.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn closed_chooser_cannot_publish_or_revoke_a_new_page() {
        let (old, next) = (Uuid::new_v4(), Uuid::new_v4());
        let mut grant = Export::default();
        let retired = Uuid::new_v4();
        grant.revoke(Some(retired));
        assert_eq!(grant.select(retired, "old"), Err(CHANGED));
        grant.select(old, "one").unwrap();
        grant.revoke(Some(old));
        assert!(!grant.valid(old, "one"));
        grant.select(next, "two").unwrap();
        grant.revoke(Some(old));
        assert!(grant.valid(next, "two"));
        assert_eq!(grant.select(old, "one"), Err(CHANGED));
        assert!(!grant.available(Some("three")));
        assert!(!grant.valid(next, "two"));
    }
    #[test]
    fn replacing_file_or_parent_revokes_reveal() {
        for replace_dir in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let parent = tmp.path().join("downloads");
            fs::create_dir(&parent).unwrap();
            let path = parent.join("export.deb");
            let mut grant = Export::default();
            grant.select(Uuid::new_v4(), "one").unwrap();
            grant.saved = Some(Saved {
                file: File::create(&path).unwrap(),
                path: path.clone(),
                folder: File::open(&parent).unwrap(),
            });
            assert!(grant.available(Some("one")));
            if replace_dir {
                let moved = tmp.path().join("moved");
                fs::rename(&parent, &moved).unwrap();
                fs::create_dir(&parent).unwrap();
                fs::hard_link(moved.join("export.deb"), &path).unwrap();
            } else {
                fs::remove_file(&path).unwrap();
                File::create(&path).unwrap();
            }
            assert!(!grant.available(Some("one")));
        }
    }
}
