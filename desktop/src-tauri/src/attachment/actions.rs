//! Image output uses the same live preview capabilities as the custom scheme.
use super::{Backend, ORIGIN, Preview, clipboard};
use djhx_memo_core::attachments::{AttachmentPreviewError, LocalImage};
use std::path::Path;
use tauri::{Manager, WebviewWindow};
use uuid::Uuid;

pub(super) const UNAVAILABLE: &str = "ATTACHMENT_UNAVAILABLE";
const BUSY: &str = "ATTACHMENT_BUSY";
const SAVE_FAILED: &str = "ATTACHMENT_SAVE_FAILED";

#[derive(serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Action {
    Info,
    Save,
    Copy,
}

#[derive(serde::Serialize)]
pub(crate) struct Receipt {
    width: u32,
    height: u32,
    mime: String,
    size: usize,
    cancelled: bool,
}

fn key(url: &str) -> Result<&str, &'static str> {
    url.strip_prefix(ORIGIN)
        .filter(|s| s.len() == 36 && Uuid::try_parse(s).is_ok())
        .ok_or(UNAVAILABLE)
}

pub(super) fn check(preview: &Preview, serial: u64) -> Result<(), &'static str> {
    if preview.0.lock().map_err(|_| UNAVAILABLE)?.serial == serial {
        Ok(())
    } else {
        Err(UNAVAILABLE)
    }
}

fn store(path: &Path, image: &LocalImage, ext: &str) -> Result<(), &'static str> {
    let mut target = path.to_owned();
    if let Some(chosen) = target.extension() {
        if !chosen.eq_ignore_ascii_case(ext)
            && !(ext == "jpg" && chosen.eq_ignore_ascii_case("jpeg"))
        {
            return Err(SAVE_FAILED);
        }
    } else {
        target.set_extension(ext);
    }
    crate::publish_new_file(&target, &image.bytes).map_err(|_| {
        if target.exists() {
            "ATTACHMENT_ALREADY_EXISTS"
        } else {
            SAVE_FAILED
        }
    })
}

pub(super) fn run(
    window: WebviewWindow,
    url: &str,
    action: Action,
) -> Result<Receipt, &'static str> {
    let key = key(url)?;
    let app = window.app_handle();
    let preview = app.state::<Preview>();
    let _output = match action {
        Action::Info => None,
        _ => Some(preview.1.try_lock().map_err(|_| BUSY)?),
    };
    let (serial, grant) = {
        let frame = preview.0.lock().map_err(|_| UNAVAILABLE)?;
        (
            frame.serial,
            frame.objects.get(key).cloned().ok_or(UNAVAILABLE)?,
        )
    };
    let core = &app.state::<Backend>().core;
    let read = || {
        check(&preview, serial)?;
        let image = core
            .read_preview_object(&grant)
            .map_err(|error| match error {
                AttachmentPreviewError::Busy => BUSY,
                _ => UNAVAILABLE,
            })?;
        check(&preview, serial)?;
        Ok::<_, &'static str>(image)
    };
    let image = read()?;
    let mut receipt = Receipt {
        width: image.width,
        height: image.height,
        size: image.bytes.len(),
        mime: image.mime.clone(),
        cancelled: false,
    };
    match action {
        Action::Info => (),
        Action::Copy => clipboard::copy(&window, serial, image)?,
        Action::Save => {
            drop(image);
            let ext = match receipt.mime.as_str() {
                "image/png" => "png",
                "image/jpeg" => "jpg",
                _ => return Err(UNAVAILABLE),
            };
            let target = crate::choose_export_path(app, &format!("image.{ext}"), ext)
                .map_err(|_| SAVE_FAILED)?;
            if let Some(path) = target {
                // The picker may outlive the note, profile or file generation.
                // Never write the bytes from before the user chose a file.
                let fresh = read()?;
                store(&path, &fresh, ext)?;
            } else {
                receipt.cancelled = true;
            }
        }
    }
    Ok(receipt)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_current_preview_namespace_is_accepted() {
        let id = Uuid::new_v4().to_string();
        assert_eq!(key(&format!("{ORIGIN}{id}")), Ok(id.as_str()));
        for url in [
            id.clone(),
            format!("https://other/{id}"),
            format!("{ORIGIN}{id}?x"),
            format!("{ORIGIN}../{id}"),
        ] {
            assert_eq!(key(&url), Err(UNAVAILABLE));
        }
        let preview = Preview::default();
        check(&preview, 0).unwrap();
        preview.0.lock().unwrap().serial = 1;
        assert_eq!(check(&preview, 0), Err(UNAVAILABLE));
    }

    #[test]
    fn original_bytes_are_published_only_to_new_files() {
        let image = LocalImage {
            bytes: vec![0, 255, 17, 33],
            width: 1,
            height: 1,
            mime: "image/png".into(),
        };
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("original");
        store(&target, &image, "png").unwrap();
        assert_eq!(
            std::fs::read(target.with_extension("png")).unwrap(),
            image.bytes
        );
        assert_eq!(
            store(&target, &image, "png"),
            Err("ATTACHMENT_ALREADY_EXISTS")
        );
        assert_eq!(
            store(&target.with_extension("jpg"), &image, "png"),
            Err(SAVE_FAILED)
        );
        assert!(!target.with_extension("jpg").exists());
    }
}
