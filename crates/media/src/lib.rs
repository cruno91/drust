//! Images and documents that content can use.

mod access;
mod image;
mod library;
mod media;
mod style;

pub use access::{ADMINISTER_IMAGE_STYLES, CREATE_MEDIA, can_browse, permissions};
pub use library::{Error, MediaLibrary, OpenFile, PAGE_SIZE, Result, Upload};
pub use media::{Media, MediaFile};
pub use style::{ImageStyle, PREFIX as IMAGE_STYLE_PREFIX};
