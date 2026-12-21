use std::collections::BTreeMap;

use rustpal_entity::{Error, Result, id_error};
use serde::{Deserialize, Serialize};

/// Smallest and largest width or height of a styled image.
const MIN_SIDE: u32 = 16;
const MAX_SIDE: u32 = 4000;

/// Configuration is stored under this prefix, followed by the style's ID.
pub const PREFIX: &str = "image_style.";

/// A size, and maybe a crop, that images can be shown in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageStyle {
    pub id: String,
    pub label: String,
    pub width: u32,
    /// Without a height, only the width is fixed.
    #[serde(default)]
    pub height: Option<u32>,
    /// Cuts the image to the shape of the style, around its focal point,
    /// instead of fitting all of it inside.
    #[serde(default)]
    pub crop: bool,
}

impl ImageStyle {
    /// The tag to invalidate when this changes.
    pub fn cache_tag(&self) -> String {
        format!("image_style:{}", self.id)
    }

    /// Checks the style, for a form or an import.
    pub fn check(&self) -> Result<()> {
        let mut errors = BTreeMap::new();
        if let Some(message) = id_error(&self.id) {
            errors.insert("id".to_owned(), message.to_owned());
        }
        if self.label.trim().is_empty() {
            errors.insert("label".to_owned(), "Enter a name.".to_owned());
        }
        let message = format!("Enter a size from {MIN_SIDE} to {MAX_SIDE} pixels.");
        let valid = |side: u32| (MIN_SIDE..=MAX_SIDE).contains(&side);
        if !valid(self.width) {
            errors.insert("width".to_owned(), message.clone());
        }
        match self.height {
            Some(height) if !valid(height) => {
                errors.insert("height".to_owned(), message);
            }
            None if self.crop => {
                errors.insert("height".to_owned(), "Enter a height to crop.".to_owned());
            }
            _ => {}
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(Error::Invalid(errors))
        }
    }

    /// The size of the result for an image of this size. Images are never made
    /// larger, and a crop smaller than the style stays as it is.
    pub(crate) fn output_size(&self, width: u32, height: u32) -> (u32, u32) {
        let scaled = |value: u32, numerator: u32, denominator: u32| {
            let value = u64::from(value) * u64::from(numerator) / u64::from(denominator.max(1));
            u32::try_from(value).unwrap_or(u32::MAX).max(1)
        };
        match self.height.filter(|_| self.crop) {
            Some(style_height) => {
                let (crop_width, crop_height) = self.crop_size(width, height, style_height);
                if crop_width >= self.width {
                    (self.width, style_height)
                } else {
                    (crop_width, crop_height)
                }
            }
            None => {
                // The largest scale, as a fraction, that fits every limit.
                let (mut numerator, mut denominator) = (self.width.min(width), width);
                if let Some(limit) = self.height
                    && u64::from(limit) * u64::from(denominator)
                        < u64::from(height) * u64::from(numerator)
                {
                    (numerator, denominator) = (limit.min(height), height);
                }
                (
                    scaled(width, numerator, denominator),
                    scaled(height, numerator, denominator),
                )
            }
        }
    }

    /// The size of the largest area of the image with the shape of the style.
    fn crop_size(&self, width: u32, height: u32, style_height: u32) -> (u32, u32) {
        let (style_width, style_height) = (u64::from(self.width), u64::from(style_height));
        let (width, height) = (u64::from(width), u64::from(height));
        let (crop_width, crop_height) = if width * style_height >= height * style_width {
            // The image is wider than the style.
            ((height * style_width / style_height).max(1), height)
        } else {
            (width, (width * style_height / style_width).max(1))
        };
        (
            u32::try_from(crop_width).unwrap_or(u32::MAX),
            u32::try_from(crop_height).unwrap_or(u32::MAX),
        )
    }

    /// The area to cut out of an image, as left, top, width and height. It has
    /// the shape of the style and keeps the focal point as near to its centre
    /// as the image allows. `None` if the style does not crop.
    pub(crate) fn crop_rectangle(
        &self,
        width: u32,
        height: u32,
        focal: (f32, f32),
    ) -> Option<(u32, u32, u32, u32)> {
        let style_height = self.height.filter(|_| self.crop)?;
        let (crop_width, crop_height) = self.crop_size(width, height, style_height);
        let place = |size: u32, crop: u32, focal: f32| {
            let centre = f64::from(focal.clamp(0.0, 1.0)) * f64::from(size);
            let start = (centre - f64::from(crop) / 2.0).round().max(0.0);
            // Truncating is fine: the value is between 0 and the image size.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let start = start as u32;
            start.min(size.saturating_sub(crop))
        };
        Some((
            place(width, crop_width, focal.0),
            place(height, crop_height, focal.1),
            crop_width,
            crop_height,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style(width: u32, height: Option<u32>, crop: bool) -> ImageStyle {
        ImageStyle {
            id: "test".into(),
            label: "Test".into(),
            width,
            height,
            crop,
        }
    }

    #[test]
    fn crops_are_centred_on_the_focal_point() {
        let square = style(100, Some(100), true);
        // A wide image: the full height, and a square around the point.
        assert_eq!(
            square.crop_rectangle(1000, 500, (0.5, 0.5)),
            Some((250, 0, 500, 500))
        );
        assert_eq!(
            square.crop_rectangle(1000, 500, (0.3, 0.5)),
            Some((50, 0, 500, 500))
        );
        // A tall image.
        assert_eq!(
            square.crop_rectangle(500, 1000, (0.5, 0.7)),
            Some((0, 450, 500, 500))
        );
    }

    #[test]
    fn crops_stay_inside_the_image_at_the_edges() {
        let square = style(100, Some(100), true);
        assert_eq!(
            square.crop_rectangle(1000, 500, (0.0, 0.0)),
            Some((0, 0, 500, 500))
        );
        assert_eq!(
            square.crop_rectangle(1000, 500, (1.0, 1.0)),
            Some((500, 0, 500, 500))
        );
        assert_eq!(
            square.crop_rectangle(500, 1000, (1.0, 1.0)),
            Some((0, 500, 500, 500))
        );
        // Values outside the image are held at its edge.
        assert_eq!(
            square.crop_rectangle(1000, 500, (7.0, -3.0)),
            Some((500, 0, 500, 500))
        );
    }

    #[test]
    fn crops_have_the_shape_of_the_style() {
        let wide = style(160, Some(90), true);
        assert_eq!(
            wide.crop_rectangle(1000, 1000, (0.5, 0.5)),
            Some((0, 219, 1000, 562))
        );
        let same = style(100, Some(50), true);
        assert_eq!(
            same.crop_rectangle(400, 200, (0.9, 0.9)),
            Some((0, 0, 400, 200))
        );
        assert_eq!(
            style(100, None, false).crop_rectangle(10, 10, (0.5, 0.5)),
            None
        );
    }

    #[test]
    fn crops_of_images_smaller_than_the_style_are_not_enlarged() {
        let square = style(150, Some(150), true);
        assert_eq!(
            square.crop_rectangle(100, 60, (0.5, 0.5)),
            Some((20, 0, 60, 60))
        );
        assert_eq!(square.output_size(100, 60), (60, 60));
        assert_eq!(square.output_size(1000, 500), (150, 150));
        assert_eq!(square.output_size(150, 150), (150, 150));
    }

    #[test]
    fn scaling_keeps_the_shape_and_never_enlarges() {
        let medium = style(400, None, false);
        assert_eq!(medium.output_size(1000, 500), (400, 200));
        assert_eq!(medium.output_size(300, 100), (300, 100));
        let boxed = style(400, Some(100), false);
        assert_eq!(boxed.output_size(1000, 500), (200, 100));
        assert_eq!(boxed.output_size(1000, 100), (400, 40));
        assert_eq!(boxed.output_size(100, 50), (100, 50));
    }

    #[test]
    fn styles_are_checked() {
        assert!(style(400, None, false).check().is_ok());
        assert!(style(16, Some(4000), true).check().is_ok());
        let errors = |style: ImageStyle| match style.check() {
            Err(Error::Invalid(errors)) => errors.into_keys().collect::<Vec<_>>(),
            _ => vec![],
        };
        assert_eq!(errors(style(15, None, false)), ["width"]);
        assert_eq!(errors(style(4001, None, false)), ["width"]);
        assert_eq!(errors(style(100, Some(5), false)), ["height"]);
        assert_eq!(errors(style(100, None, true)), ["height"]);
        let mut unnamed = style(100, None, false);
        unnamed.id = "Big Size".into();
        unnamed.label = " ".into();
        assert_eq!(errors(unnamed), ["id", "label"]);
    }
}
