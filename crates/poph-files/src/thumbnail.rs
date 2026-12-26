use std::io::Cursor;
use std::path::Path;

use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::{DynamicImage, ImageEncoder};
use thiserror::Error;

use crate::video_frame::first_frame_png;
use crate::vision_image::{PreparedImage, VisionImageError, VisionOptions, prepare_with};

pub const THUMBNAIL_MAX_DIMENSION: u32 = 96;
pub const THUMBNAIL_MAX_BYTES: usize = 16 * 1024;

const JPEG_QUALITIES: [u8; 6] = [85, 60, 40, 25, 15, 5];
const PNG_DIMENSIONS: [u32; 7] = [96, 80, 64, 48, 32, 16, 8];

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum ThumbnailError {
    #[error("{0}")]
    Image(#[from] VisionImageError),

    #[error("the thumbnail could not be reduced to {THUMBNAIL_MAX_BYTES} bytes")]
    TooLarge,
}

pub fn thumbnail(bytes: &[u8]) -> Result<PreparedImage, ThumbnailError> {
    let prepared = prepare_with(
        bytes,
        VisionOptions {
            max_dimension: THUMBNAIL_MAX_DIMENSION,
            flatten_on_white: false,
        },
    )?;
    let image = image::load_from_memory(&prepared.bytes)
        .map_err(|error| ThumbnailError::Image(VisionImageError::Damaged(error.to_string())))?;
    if has_transparency(&image) {
        png_thumbnail(&image)
    } else {
        jpeg_thumbnail(&image)
    }
}

pub fn thumbnail_video(input: &Path) -> Result<PreparedImage, ThumbnailError> {
    let frame = first_frame_png(input)?;
    thumbnail(&frame)
}

fn has_transparency(image: &DynamicImage) -> bool {
    image.color().has_alpha() && image.to_rgba8().pixels().any(|pixel| pixel.0[3] < 255)
}

fn jpeg_thumbnail(image: &DynamicImage) -> Result<PreparedImage, ThumbnailError> {
    let rgb = DynamicImage::ImageRgb8(image.to_rgb8());
    let width = rgb.width();
    let height = rgb.height();
    for quality in JPEG_QUALITIES {
        let mut output = Vec::new();
        let mut cursor = Cursor::new(&mut output);
        JpegEncoder::new_with_quality(&mut cursor, quality)
            .encode_image(&rgb)
            .map_err(|error| ThumbnailError::Image(VisionImageError::Damaged(error.to_string())))?;
        if output.len() <= THUMBNAIL_MAX_BYTES {
            return Ok(PreparedImage {
                bytes: output,
                width,
                height,
                mime_type: "image/jpeg",
            });
        }
    }
    Err(ThumbnailError::TooLarge)
}

fn png_thumbnail(image: &DynamicImage) -> Result<PreparedImage, ThumbnailError> {
    for dimension in PNG_DIMENSIONS {
        let resized = resize_to(image.clone(), dimension);
        let width = resized.width();
        let height = resized.height();
        let mut output = Vec::new();
        let mut cursor = Cursor::new(&mut output);
        PngEncoder::new(&mut cursor)
            .write_image(resized.as_bytes(), width, height, resized.color().into())
            .map_err(|error| ThumbnailError::Image(VisionImageError::Damaged(error.to_string())))?;
        if output.len() <= THUMBNAIL_MAX_BYTES {
            return Ok(PreparedImage {
                bytes: output,
                width,
                height,
                mime_type: "image/png",
            });
        }
    }
    Err(ThumbnailError::TooLarge)
}

fn resize_to(image: DynamicImage, max_dimension: u32) -> DynamicImage {
    let width = image.width();
    let height = image.height();
    let longest = width.max(height);
    if longest == 0 || max_dimension == 0 || longest <= max_dimension {
        return image;
    }
    let scale = f64::from(max_dimension) / f64::from(longest);
    let new_width = ((f64::from(width) * scale).round() as u32).max(1);
    let new_height = ((f64::from(height) * scale).round() as u32).max(1);
    image.resize(new_width, new_height, image::imageops::FilterType::Lanczos3)
}
