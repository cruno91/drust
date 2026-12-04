use rustpal_auth::UserId;
use rustpal_core::EntityId;

use crate::image::widths;

/// A file in the library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Media {
    pub id: EntityId,
    pub name: String,
    pub owner: Option<UserId>,
    pub file: MediaFile,
    pub bytes: i64,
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
