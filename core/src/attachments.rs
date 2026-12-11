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
