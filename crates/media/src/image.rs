use std::io::Cursor;

use crate::style::ImageStyle;

use image::{
    DynamicImage, ImageBuffer, ImageDecoder, ImageEncoder, ImageFormat, ImageReader, ImageResult,
    Limits, PixelWithColorType,
    codecs::{jpeg::JpegEncoder, png::PngEncoder},
    imageops::FilterType,
};

/// Widths that every image is offered in, unless it is smaller.
const WIDTHS: [u32; 3] = [400, 800, 1600];
const MAX_SIDE: u32 = 12_000;
const MAX_MEMORY: u64 = 400 * 1024 * 1024;
const JPEG_QUALITY: u8 = 82;

/// The widths of the copies of an image, smallest first.
pub(crate) fn widths(original: u32) -> Vec<u32> {
    let [.., largest] = WIDTHS;
    let last = original.min(largest);
    WIDTHS
        .into_iter()
        .filter(|width| *width < last)
        .chain([last])
        .collect()
}

pub(crate) fn is_supported(bytes: &[u8]) -> bool {
    matches!(
        image::guess_format(bytes),
        Ok(ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::WebP)
    )
}

pub(crate) struct Copies {
    pub width: u32,
    pub height: u32,
    pub extension: &'static str,
    /// Encoded images by width.
    pub files: Vec<(u32, Vec<u8>)>,
}

/// An image as it should be shown: turned upright, with its color profile.
struct Decoded {
    image: DynamicImage,
    profile: Option<Vec<u8>>,
}

/// Reads an image, within limits on its size and memory use.
fn decode(bytes: &[u8]) -> ImageResult<Decoded> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_MEMORY);
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    let orientation = decoder.orientation()?;
    // Without its color profile, a photo can look dull.
    let profile = decoder.icc_profile().unwrap_or_default();
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    Ok(Decoded { image, profile })
}

fn has_transparency(image: &DynamicImage) -> bool {
    image.color().has_alpha() && image.to_rgba8().pixels().any(|pixel| pixel.0[3] < u8::MAX)
}

/// Makes the image in a style, as PNG if `png` and as JPEG otherwise. Like the
/// copies, it contains nothing but the picture.
pub(crate) fn make_styled(
    bytes: &[u8],
    style: &ImageStyle,
    focal: (f32, f32),
    png: bool,
) -> ImageResult<Vec<u8>> {
    let Decoded { image, profile } = decode(bytes)?;
    let (width, height) = (image.width(), image.height());
    let image = match style.crop_rectangle(width, height, focal) {
        Some((x, y, crop_width, crop_height)) => image.crop_imm(x, y, crop_width, crop_height),
        None => image,
    };
    let (out_width, out_height) = style.output_size(width, height);
    let image = if (image.width(), image.height()) == (out_width, out_height) {
        image
    } else {
        image.resize_exact(out_width, out_height, FilterType::CatmullRom)
    };
    encode(&image, png, profile)
}

/// Makes copies to show on the site. They contain nothing but the picture, so
/// details such as where a photo was taken are gone.
pub(crate) fn make_copies(bytes: &[u8]) -> ImageResult<Copies> {
    let Decoded {
        image: original,
        profile,
    } = decode(bytes)?;

    let (width, height) = (original.width(), original.height());
    let transparent = has_transparency(&original);
    let files = widths(width)
        .into_iter()
        .map(|copy_width| {
            let copy_height = u64::from(height) * u64::from(copy_width) / u64::from(width);
            let copy_height = u32::try_from(copy_height).unwrap_or(height).max(1);
            let copy = original.resize_exact(copy_width, copy_height, FilterType::CatmullRom);
            Ok((copy_width, encode(&copy, transparent, profile.clone())?))
        })
        .collect::<ImageResult<_>>()?;
    Ok(Copies {
        width,
        height,
        extension: if transparent { "png" } else { "jpg" },
        files,
    })
}

fn encode(
    image: &DynamicImage,
    transparent: bool,
    profile: Option<Vec<u8>>,
) -> ImageResult<Vec<u8>> {
    let mut bytes = Vec::new();
    if transparent {
        write(&image.to_rgba8(), PngEncoder::new(&mut bytes), profile)?;
    } else {
        let encoder = JpegEncoder::new_with_quality(&mut bytes, JPEG_QUALITY);
        write(&image.to_rgb8(), encoder, profile)?;
    }
    Ok(bytes)
}

fn write<P>(
    image: &ImageBuffer<P, Vec<u8>>,
    mut encoder: impl ImageEncoder,
    profile: Option<Vec<u8>>,
) -> ImageResult<()>
where
    P: PixelWithColorType<Subpixel = u8>,
{
    if let Some(profile) = profile {
        // The picture still works without it.
        encoder.set_icc_profile(profile).ok();
    }
    image.write_with_encoder(encoder)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage, Rgba, RgbaImage};

    fn bytes(image: impl Into<DynamicImage>, format: ImageFormat) -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        image.into().write_to(&mut bytes, format).unwrap();
        bytes.into_inner()
    }

    #[test]
    fn copies_are_never_larger_than_the_original() {
        assert_eq!(widths(300), [300]);
        assert_eq!(widths(400), [400]);
        assert_eq!(widths(1000), [400, 800, 1000]);
        assert_eq!(widths(4000), [400, 800, 1600]);
    }

    #[test]
    fn copies_keep_their_shape_and_transparency() {
        let photo = make_copies(&bytes(RgbImage::new(1000, 500), ImageFormat::Png)).unwrap();
        assert_eq!(
            (photo.width, photo.height, photo.extension),
            (1000, 500, "jpg")
        );
        let smallest = image::load_from_memory(&photo.files[0].1).unwrap();
        assert_eq!((smallest.width(), smallest.height()), (400, 200));

        let logo = RgbaImage::from_pixel(10, 10, Rgba([255, 0, 0, 100]));
        let logo = make_copies(&bytes(logo, ImageFormat::Png)).unwrap();
        assert_eq!(logo.extension, "png");
        let copy = image::load_from_memory(&logo.files[0].1)
            .unwrap()
            .to_rgba8();
        assert_eq!(copy.get_pixel(5, 5).0[3], 100);
    }

    /// Adds the part of a JPEG where cameras store details: here, that the
    /// picture has to be turned a quarter.
    fn with_exif(jpeg: &[u8]) -> Vec<u8> {
        let exif = b"Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
        let length = u16::try_from(exif.len() + 2).unwrap().to_be_bytes();
        [&jpeg[..2], &[0xff, 0xe1], &length, exif, &jpeg[2..]].concat()
    }

    #[test]
    fn photos_are_turned_upright_and_lose_hidden_details() {
        let photo = RgbImage::from_pixel(40, 20, Rgb([200, 10, 10]));
        let photo = with_exif(&bytes(photo, ImageFormat::Jpeg));
        let copies = make_copies(&photo).unwrap();
        assert_eq!((copies.width, copies.height), (20, 40));
        let has_exif = |bytes: &[u8]| bytes.windows(4).any(|part| part == b"Exif");
        assert!(has_exif(&photo) && !has_exif(&copies.files[0].1));
    }

    #[test]
    fn broken_and_oversized_images_are_refused() {
        let png = bytes(RgbImage::new(MAX_SIDE + 1, 1), ImageFormat::Png);
        assert!(make_copies(&png).is_err());
        assert!(make_copies(&png[..40]).is_err());
        assert!(!is_supported(b"<svg onload='alert(1)'></svg>"));
        assert!(!is_supported(b"GIF89a"));
    }
}
