//! WebKitGTK can deliver local files as plain text. Claim URI drops at the GTK
//! boundary and give the editor only the location and a one-use file grant.
use crate::Backend;
use gtk::{gdk, glib, prelude::*};
use std::{
    cell::RefCell,
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Mutex,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};
use uuid::Uuid;

const TTL: Duration = Duration::from_secs(15);
const FAILED: &str = "ATTACHMENT_READ_FAILED";
const MAX_URI_BYTES: usize = 16 * 1024;
const MAX_IMAGE_BYTES: u64 = 64 << 20;

fn local_uri(bytes: &[u8]) -> Option<PathBuf> {
    if bytes.len() > MAX_URI_BYTES {
        return None;
    }
    let raw = std::str::from_utf8(bytes).ok()?;
    let uri = raw
        .strip_suffix("\r\n")
        .or_else(|| raw.strip_suffix('\n'))
        .unwrap_or(raw);
    // One local file, no authority, query, fragment, additional lines or NUL.
    if !uri.starts_with("file:///")
        || uri.contains(['?', '#'])
        || uri.bytes().any(|b| b.is_ascii_control() || b == b' ')
    {
        return None;
    }
    let (path, host) = glib::filename_from_uri(uri).ok()?;
    let decoded = path.to_str()?.strip_prefix('/')?;
    if host.is_some()
        || decoded.chars().any(char::is_control)
        || decoded.split('/').any(|s| matches!(s, "" | "." | ".."))
    {
        return None;
    }
    Some(path)
}

#[derive(PartialEq)]
struct Identity(u64, u64, u64, i64, i64);

fn identity(path: &Path) -> Option<Identity> {
    require_canonical(path)?;
    file_identity(&fs::symlink_metadata(path).ok()?)
}

fn require_canonical(path: &Path) -> Option<()> {
    (path.is_absolute() && fs::canonicalize(path).ok()?.as_os_str() == path.as_os_str())
        .then_some(())
}

fn file_identity(m: &fs::Metadata) -> Option<Identity> {
    (m.is_file() && (1..=MAX_IMAGE_BYTES).contains(&m.len()))
        .then(|| Identity(m.dev(), m.ino(), m.len(), m.ctime(), m.ctime_nsec()))
}

struct Grant {
    token: String,
    path: PathBuf,
    identity: Identity,
    issued: Instant,
}

impl Grant {
    fn open_verified(self) -> Option<fs::File> {
        // Reject symlinks in parents too. The leaf is opened with O_NOFOLLOW
        // and O_NONBLOCK. Verify that very handle and never reopen the path.
        require_canonical(&self.path)?;
        let file = djhx_memo_core::attachments::open_local_image_input(&self.path).ok()?;
        (file_identity(&file.metadata().ok()?)? == self.identity).then_some(file)
    }
}

#[derive(Default)]
pub(super) struct Drops(Mutex<Option<Grant>>);

impl Drops {
    fn revoke(&self) {
        if let Ok(mut slot) = self.0.lock() {
            *slot = None;
        }
    }

    fn issue(&self, path: Option<PathBuf>, now: Instant) -> Option<String> {
        let mut slot = self.0.lock().ok()?;
        *slot = None;
        let path = path?;
        let identity = identity(&path)?;
        let token = Uuid::new_v4().to_string();
        *slot = Some(Grant {
            token: token.clone(),
            path,
            identity,
            issued: now,
        });
        Some(token)
    }

    fn consume(&self, token: &str, now: Instant) -> Option<Grant> {
        let mut slot = self.0.lock().ok()?;
        let grant = slot.as_ref()?;
        if now.saturating_duration_since(grant.issued) >= TTL {
            *slot = None;
            return None;
        }
        if grant.token != token {
            return None;
        }
        slot.take()
    }
}

#[tauri::command]
pub(super) async fn insert_dropped_image(
    window: WebviewWindow,
    drops: State<'_, Drops>,
    backend: State<'_, Backend>,
    token: String,
    request_json: String,
) -> Result<String, &'static str> {
    if window.label() != "main"
        || !window.is_visible().unwrap_or(false)
        || window.is_minimized().unwrap_or(true)
    {
        return Err(FAILED);
    }
    let grant = drops.consume(&token, Instant::now()).ok_or(FAILED)?;
    let core = backend.core.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let file = grant.open_verified().ok_or(FAILED)?;
        Ok(core.insert_local_image_from(&request_json, file))
    })
    .await
    .map_err(|_| FAILED)?
}

fn notify(app: &AppHandle, kind: &str, x: i32, y: i32, id: Option<Uuid>, token: Option<String>) {
    let _ = app.emit_to(
        "main", "memo-image-drop",
        serde_json::json!({ "kind": kind, "x": x, "y": y, "id": id.map(|v| v.to_string()), "token": token }),
    );
}

struct Pending<C> {
    context: C,
    stamp: u32,
    id: Uuid,
    started: Instant,
    x: i32,
    y: i32,
}

impl<C: PartialEq> Pending<C> {
    fn matches(&self, context: &C, stamp: u32) -> bool {
        &self.context == context && self.stamp == stamp
    }
}

fn file_target(name: &str) -> bool {
    matches!(
        name.split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase()
            .as_str(),
        "text/uri-list"
            | "application/vnd.portal.filetransfer"
            | "application/vnd.portal.files"
            | "x-special/gnome-copied-files"
            | "x-special/gnome-icon-list"
            | "text/x-moz-url"
    )
}

fn file_offer(ctx: &gdk::DragContext, uri: gdk::Atom) -> bool {
    let targets = ctx.list_targets();
    targets.contains(&uri) || targets.iter().any(|atom| file_target(atom.name().as_str()))
}

/// Request the native selection only after release. GTK sends drag-leave
/// immediately before drag-drop, even when the pointer is still in the editor.
pub(super) fn install(window: &WebviewWindow) -> tauri::Result<()> {
    let app = window.app_handle().clone();
    app.manage(Drops::default());
    window.with_webview(move |platform| {
        let web = platform.inner();
        let uri = gdk::Atom::intern("text/uri-list");
        let motion = app.clone();
        web.connect_drag_motion(move |_, ctx, x, y, stamp| {
            if !file_offer(ctx, uri) {
                return false;
            }
            ctx.drag_status(ctx.actions() & gdk::DragAction::COPY, stamp);
            notify(&motion, "over", x, y, None, None);
            true
        });
        let leave = app.clone();
        web.connect_drag_leave(move |_, ctx, _| {
            if file_offer(ctx, uri) {
                notify(&leave, "leave", 0, 0, None, None);
            }
        });
        let pending = Rc::new(RefCell::new(None::<Pending<gdk::DragContext>>));
        let shared = pending.clone();
        let release = app.clone();
        web.connect_drag_drop(move |widget, ctx, x, y, stamp| {
            if !file_offer(ctx, uri) {
                return false;
            }
            if let Some(old) = shared.take() {
                old.context.drag_finish(false, false, old.stamp);
            }
            let started = Instant::now();
            let id = Uuid::new_v4();
            release.state::<Drops>().revoke();
            notify(&release, "release", x, y, Some(id), None);
            if !ctx.list_targets().contains(&uri)
                || ctx.drag_get_source_widget().is_some()
                || !ctx.actions().contains(gdk::DragAction::COPY)
            {
                ctx.drag_finish(false, false, stamp);
                notify(&release, "drop", x, y, Some(id), None);
                return true;
            }
            *shared.borrow_mut() = Some(Pending {
                context: ctx.clone(),
                stamp,
                id,
                started,
                x,
                y,
            });
            let waiting = shared.clone();
            let timeout = release.clone();
            glib::timeout_add_local_once(TTL, move || {
                let old = waiting.borrow_mut().take_if(|p| p.id == id);
                if let Some(old) = old {
                    old.context.drag_finish(false, false, old.stamp);
                    notify(&timeout, "drop", old.x, old.y, Some(id), None);
                }
            });
            widget.drag_get_data(ctx, &uri, stamp);
            true
        });
        web.connect_drag_data_received(move |widget, ctx, _, _, data, _, stamp| {
            if data.target() != uri {
                return;
            }
            widget.stop_signal_emission_by_name("drag-data-received");
            let Some(drop) = pending.borrow_mut().take_if(|p| p.matches(ctx, stamp)) else {
                return;
            };
            let path = if drop.started.elapsed() < TTL
                && data.format() == 8
                && (1..=MAX_URI_BYTES as i32).contains(&data.length())
            {
                local_uri(&data.data())
            } else {
                None
            };
            let token = app.state::<Drops>().issue(path, Instant::now());
            ctx.drag_finish(token.is_some(), false, stamp);
            notify(&app, "drop", drop.x, drop.y, Some(drop.id), token);
        });
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn only_one_local_uri_is_accepted_and_plain_text_is_left_alone() {
        assert!(file_target("text/uri-list;charset=utf-8"));
        assert!(file_target("application/vnd.portal.filetransfer"));
        assert!(!file_target("text/plain;charset=utf-8"));
        assert_eq!(
            local_uri(b"file:///tmp/a%20b%23c.png\r\n"),
            Some(PathBuf::from("/tmp/a b#c.png"))
        );
        for bad in [
            "",
            "/tmp/a",
            "file:/tmp/a",
            "https://example.com/a.png",
            "file://server/a.png",
            "file:////server/a.png",
            "file:///tmp/../a.png",
            "file:///tmp/%2e%2e/a",
            "file:///tmp/%00",
            "file:///tmp/%0D",
            "file:///tmp/%GG",
            "file:///tmp/a?x=1",
            "file:///tmp/a#fragment",
            "file:///tmp/a\0",
            "file:///tmp/a\r\nfile:///tmp/b\r\n",
            "file:///tmp/a\nfile:///tmp/b",
        ] {
            assert!(local_uri(bad.as_bytes()).is_none());
        }
        assert!(local_uri(&[b'x'; MAX_URI_BYTES + 1]).is_none());
    }

    #[test]
    fn reject_empty_oversized_non_regular_inputs_and_symlinks_in_any_component() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        let image = base.join("photo.png");
        let link = base.join("linked");
        assert!(identity(&base).is_none());
        assert!(identity(&image).is_none());
        let file = fs::File::create(&image).unwrap();
        assert!(identity(&image).is_none());
        file.set_len(MAX_IMAGE_BYTES + 1).unwrap();
        assert!(identity(&image).is_none());
        file.set_len(8).unwrap();
        assert!(identity(&image).is_some());
        symlink(&image, base.join("alias.png")).unwrap();
        symlink(&base, &link).unwrap();
        assert!(identity(&base.join("alias.png")).is_none());
        assert!(identity(&link.join("photo.png")).is_none());
    }

    #[test]
    fn grant_is_single_use_expires_and_does_not_follow_a_replaced_file() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().canonicalize().unwrap().join("image.png");
        fs::write(&path, b"first").unwrap();
        let grants = Drops::default();
        let now = Instant::now();
        let issue = || grants.issue(Some(path.clone()), now).unwrap();
        let old = issue();
        grants.revoke();
        assert!(grants.consume(&old, now).is_none());
        let new = issue();
        assert!(grants.consume(&old, now).is_none());
        let grant = grants.consume(&new, now).unwrap();
        assert!(grants.consume(&new, now).is_none());
        assert!(grants.consume(&issue(), now + TTL).is_none());
        fs::rename(&path, path.with_extension("old")).unwrap();
        fs::write(&path, b"other").unwrap();
        assert!(grant.open_verified().is_none());
    }

    #[test]
    fn validated_input_keeps_the_original_file_after_a_path_swap() {
        use std::io::Read;
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().canonicalize().unwrap().join("image.png");
        fs::write(&path, b"first").unwrap();
        let grants = Drops::default();
        let now = Instant::now();
        let token = grants.issue(Some(path.clone()), now).unwrap();
        let grant = grants.consume(&token, now).unwrap();
        let mut input = grant.open_verified().unwrap();
        fs::rename(&path, path.with_extension("old")).unwrap();
        fs::write(&path, b"other").unwrap();
        let mut bytes = Vec::new();
        input.read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, b"first");
    }

    #[test]
    fn late_data_cannot_consume_the_next_release() {
        let mut pending = Some(Pending {
            context: 10,
            stamp: 42,
            id: Uuid::new_v4(),
            started: Instant::now(),
            x: 50,
            y: 60,
        });
        assert!(pending.take_if(|p| p.matches(&9, 42)).is_none());
        assert!(pending.take_if(|p| p.matches(&10, 41)).is_none());
        assert!(pending.take_if(|p| p.matches(&10, 42)).is_some());
        assert!(pending.take_if(|p| p.matches(&10, 42)).is_none());
    }
}
