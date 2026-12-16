//! Image preparation, Markdown recognition and application-private attachment storage.

mod codec;
mod files;
mod local;
mod references;
mod transfer;

pub(crate) use codec::archive_image_header;
pub(crate) use files::open_input;
pub(crate) use local::preserve_space_files;
pub(crate) use references::{derive_note, first_image_title};
pub(crate) use transfer::{
    TransferWorker, observe_authoritative_refs, resume_attachment_downloads, worker,
};

pub use codec::{ImageError, ImageMime, PreparedImage, prepare_image};
pub use local::{
    AttachmentInput, AttachmentPreviewError, LocalExport, LocalExportError, LocalExportJob,
    LocalImage, LocalPreviewNode, LocalPreviewObject,
};
pub use references::{ImageReference, ReferenceError, image_references};

/// Open a file granted by a native Linux drop, never a path supplied by a WebView.
/// The caller must verify the returned handle against the grant and pass that
/// same handle to `MemoApp::insert_local_image_from`. Reject non-regular files
/// and final symlinks without blocking on a FIFO.
#[cfg(target_os = "linux")]
pub fn open_local_image_input(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    files::open_input(path)
}
