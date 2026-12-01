//! Platform-independent preparation and Markdown recognition of image attachments.
//!
//! These helpers do not publish objects, grant read access, or mutate notes.

mod codec;
mod references;

pub use codec::{ImageError, ImageMime, PreparedImage, prepare_image};
pub use references::{ImageReference, ReferenceError, image_references};
