use rustpal_auth::UserId;
use rustpal_core::EntityId;

use sha2::{Digest, Sha256};

use crate::{image::widths, style::ImageStyle};

/// A file in the library.
#[derive(Debug, Clone, PartialEq)]
pub struct Media {
    pub id: EntityId,
    pub name: String,
    pub owner: Option<UserId>,
    pub file: MediaFile,
    pub bytes: i64,
    /// Where the important part of an image is, as fractions of its width and
    /// height from the top left. Crops keep it in view.
    pub focal_point: (f32, f32),
    pub(crate) key: String,
    pub(crate) extension: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MediaFile {
    Image {
        /// Describes the image to people who cannot see it.
        alt: String,
        width: u32,
        height: u32,
    },
    Document,
}

impl Media {
    /// The tag to invalidate when this changes.
    pub fn cache_tag(&self) -> String {
        format!("media:{}", self.id)
    }

    /// Link to the document, or to the largest copy of the image.
    pub fn url(&self) -> String {
        match self.file {
            MediaFile::Image { width, .. } => {
                self.copy_url(widths(width).last().copied().unwrap_or(width))
            }
            MediaFile::Document => format!("/files/{}.{}", self.key, self.extension),
        }
    }

    /// Link to the smallest copy of an image.
    pub fn thumbnail(&self) -> Option<String> {
        match self.file {
            MediaFile::Image { width, .. } => {
                widths(width).first().map(|width| self.copy_url(*width))
            }
            MediaFile::Document => None,
        }
    }

    /// Every copy of an image, for the browser to choose from.
    pub fn srcset(&self) -> String {
        let MediaFile::Image { width, .. } = self.file else {
            return String::new();
        };
        let copies = widths(width)
            .into_iter()
            .map(|w| format!("{} {w}w", self.copy_url(w)));
        copies.collect::<Vec<_>>().join(", ")
    }

    /// The image as HTML, for use in formatted text.
    pub fn html(&self) -> Option<String> {
        let MediaFile::Image { alt, width, height } = &self.file else {
            return None;
        };
        let alt = alt
            .replace('&', "&amp;")
            .replace('"', "&quot;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        Some(format!(
            r#"<img src="{}" srcset="{}" sizes="(max-width: 42rem) 100vw, 42rem" alt="{alt}" width="{width}" height="{height}" loading="lazy">"#,
            self.url(),
            self.srcset(),
        ))
    }

    /// Link to the image in a style. It changes when the style or the focal
    /// point does, so that browsers never keep an outdated image.
    pub fn style_url(&self, style: &ImageStyle) -> Option<String> {
        matches!(self.file, MediaFile::Image { .. })
            .then(|| format!("/files/styles/{}/{}", style.id, self.style_name(style)))
    }

    /// The width and height of the image in a style.
    pub fn style_size(&self, style: &ImageStyle) -> Option<(u32, u32)> {
        match self.file {
            MediaFile::Image { width, height, .. } => Some(style.output_size(width, height)),
            MediaFile::Document => None,
        }
    }

    pub(crate) fn style_name(&self, style: &ImageStyle) -> String {
        format!(
            "{}-{}.{}",
            self.key,
            self.style_version(style),
            self.extension
        )
    }

    /// The first 8 hexadecimal characters of a hash of what the styled image
    /// is made from.
    pub(crate) fn style_version(&self, style: &ImageStyle) -> String {
        let mut hash = Sha256::new();
        // The name does not matter to the image, so renaming keeps the links.
        hash.update(format!("{}x{:?}:{}", style.width, style.height, style.crop));
        hash.update(self.focal_point.0.to_bits().to_be_bytes());
        hash.update(self.focal_point.1.to_bits().to_be_bytes());
        hash.finalize()
            .iter()
            .take(4)
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    fn copy_url(&self, width: u32) -> String {
        format!("/files/{}", self.copy_name(width))
    }

    pub(crate) fn copy_name(&self, width: u32) -> String {
        format!("{}-{width}.{}", self.key, self.extension)
    }

    /// Names of all the files that anyone with the link can open.
    pub(crate) fn file_names(&self) -> Vec<String> {
        match self.file {
            MediaFile::Image { width, .. } => widths(width)
                .into_iter()
                .map(|width| self.copy_name(width))
                .collect(),
            MediaFile::Document => vec![format!("{}.{}", self.key, self.extension)],
        }
    }
}
