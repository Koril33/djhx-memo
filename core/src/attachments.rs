//! Image preparation, Markdown recognition and application-private attachment storage.

mod codec;
mod files;
mod local;
mod references;

pub(crate) use references::{derive_note, first_image_title};

pub use codec::{ImageError, ImageMime, PreparedImage, prepare_image};
pub use local::{
    AttachmentInput, AttachmentPreviewError, LocalExport, LocalExportError, LocalExportJob,
    LocalImage, LocalPreviewNode, LocalPreviewObject,
};
pub use references::{ImageReference, ReferenceError, image_references};
