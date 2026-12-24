use std::io::Cursor;

use image::codecs::gif::{GifDecoder, GifEncoder};
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::{AnimationDecoder, DynamicImage, ImageEncoder, ImageFormat, ImageReader, Limits};
use thiserror::Error;

pub const MAX_VISION_DIMENSION: u32 = 2048;
pub const MAX_VISION_PIXELS: u64 = 50_000_000;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum VisionImageError {
    #[error("the image is empty")]
    Empty,

    #[error(
        "the image is {width}x{height} ({pixels} pixels) and the limit is {MAX_VISION_PIXELS} pixels"
    )]
    TooManyPixels {
        width: u32,
        height: u32,
        pixels: u64,
    },

    #[error("the image could not be read: {0}")]
    Damaged(String),

    #[error("unsupported image format: {0}")]
    Unsupported(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedImage {
    pub bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub mime_type: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VisionOptions {
    pub max_dimension: u32,
    pub flatten_on_white: bool,
}

impl Default for VisionOptions {
    fn default() -> Self {
        Self {
            max_dimension: MAX_VISION_DIMENSION,
            flatten_on_white: false,
        }
    }
}

pub fn prepare(bytes: &[u8]) -> Result<PreparedImage, VisionImageError> {
    prepare_with(bytes, VisionOptions::default())
}

pub fn prepare_on_white(bytes: &[u8]) -> Result<PreparedImage, VisionImageError> {
    prepare_with(
        bytes,
        VisionOptions {
            flatten_on_white: true,
            ..VisionOptions::default()
        },
    )
}

pub fn prepare_gif_frame(bytes: &[u8]) -> Result<PreparedImage, VisionImageError> {
    prepare_gif_frame_with(bytes, VisionOptions::default())
}

pub fn prepare_gif_frame_with(
    bytes: &[u8],
    options: VisionOptions,
) -> Result<PreparedImage, VisionImageError> {
    if bytes.is_empty() {
        return Err(VisionImageError::Empty);
    }
    let format = detected_format(bytes)?;
    let (width, height) = header_dimensions(bytes)?;
    check_pixels(width, height)?;
    let decoded = decode(bytes, format)?;
    check_pixels(decoded.width(), decoded.height())?;
    let oriented = if format == ImageFormat::Jpeg {
        apply_orientation(decoded, jpeg_orientation(bytes))
    } else {
        decoded
    };
    let resized = resize_to(oriented, options.max_dimension);
    let flattened = if options.flatten_on_white {
        flatten_on_white(resized)
    } else {
        resized
    };
    encode_gif(flattened)
}

pub fn prepare_with(
    bytes: &[u8],
    options: VisionOptions,
) -> Result<PreparedImage, VisionImageError> {
    if bytes.is_empty() {
        return Err(VisionImageError::Empty);
    }
    let format = detected_format(bytes)?;
    let (width, height) = header_dimensions(bytes)?;
    check_pixels(width, height)?;
    let decoded = decode(bytes, format)?;
    check_pixels(decoded.width(), decoded.height())?;
    let oriented = if format == ImageFormat::Jpeg {
        apply_orientation(decoded, jpeg_orientation(bytes))
    } else {
        decoded
    };
    let resized = resize_to(oriented, options.max_dimension);
    let flattened = if options.flatten_on_white {
        flatten_on_white(resized)
    } else {
        resized
    };
    encode(flattened, options.flatten_on_white)
}

fn detected_format(bytes: &[u8]) -> Result<ImageFormat, VisionImageError> {
    let reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|error| VisionImageError::Damaged(error.to_string()))?;
    match reader.format() {
        Some(
            format @ (ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::Gif | ImageFormat::WebP),
        ) => Ok(format),
        Some(format) => Err(VisionImageError::Unsupported(format!("{:?}", format))),
        None => Err(VisionImageError::Unsupported("unknown".to_owned())),
    }
}

fn png_header_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let signature = bytes.get(0..8)?;
    if signature != [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A] {
        return None;
    }
    if bytes.get(12..16)? != b"IHDR" {
        return None;
    }
    let width_bytes = bytes.get(16..20)?;
    let height_bytes = bytes.get(20..24)?;
    Some((
        u32::from_be_bytes([
            width_bytes[0],
            width_bytes[1],
            width_bytes[2],
            width_bytes[3],
        ]),
        u32::from_be_bytes([
            height_bytes[0],
            height_bytes[1],
            height_bytes[2],
            height_bytes[3],
        ]),
    ))
}

fn header_dimensions(bytes: &[u8]) -> Result<(u32, u32), VisionImageError> {
    if let Some(dimensions) = png_header_dimensions(bytes) {
        return Ok(dimensions);
    }
    let reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|error| VisionImageError::Damaged(error.to_string()))?;
    reader
        .into_dimensions()
        .map_err(|error| VisionImageError::Damaged(error.to_string()))
}

fn check_pixels(width: u32, height: u32) -> Result<(), VisionImageError> {
    let pixels = u64::from(width) * u64::from(height);
    if pixels > MAX_VISION_PIXELS {
        return Err(VisionImageError::TooManyPixels {
            width,
            height,
            pixels,
        });
    }
    Ok(())
}

fn decode(bytes: &[u8], format: ImageFormat) -> Result<DynamicImage, VisionImageError> {
    if format == ImageFormat::Gif {
        return decode_first_frame(bytes);
    }
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|error| VisionImageError::Damaged(error.to_string()))?;
    let limit = u32::try_from(MAX_VISION_PIXELS).unwrap_or(u32::MAX);
    let mut limits = Limits::default();
    limits.max_image_width = Some(limit);
    limits.max_image_height = Some(limit);
    limits.max_alloc = Some(1024 * 1024 * 1024);
    reader.limits(limits);
    reader
        .decode()
        .map_err(|error| VisionImageError::Damaged(error.to_string()))
}

fn decode_first_frame(bytes: &[u8]) -> Result<DynamicImage, VisionImageError> {
    let decoder = GifDecoder::new(Cursor::new(bytes))
        .map_err(|error| VisionImageError::Damaged(error.to_string()))?;
    let mut frames = decoder.into_frames();
    let frame = frames
        .next()
        .ok_or_else(|| VisionImageError::Damaged("the gif has no frame".to_owned()))?
        .map_err(|error| VisionImageError::Damaged(error.to_string()))?;
    Ok(DynamicImage::ImageRgba8(frame.into_buffer()))
}

fn apply_orientation(image: DynamicImage, orientation: u32) -> DynamicImage {
    match orientation {
        2 => image.fliph(),
        3 => image.rotate180(),
        4 => image.flipv(),
        5 => image.rotate90().fliph(),
        6 => image.rotate90(),
        7 => image.rotate90().flipv(),
        8 => image.rotate270(),
        _ => image,
    }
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

fn flatten_on_white(image: DynamicImage) -> DynamicImage {
    let rgba = image.to_rgba8();
    let (width, height) = (rgba.width(), rgba.height());
    let mut rgb = image::RgbImage::new(width, height);
    for (x, y, pixel) in rgba.enumerate_pixels() {
        let alpha = f64::from(pixel[3]) / 255.0;
        let channel =
            |value: u8| -> u8 { (f64::from(value) * alpha + 255.0 * (1.0 - alpha)).round() as u8 };
        rgb.put_pixel(
            x,
            y,
            image::Rgb([channel(pixel[0]), channel(pixel[1]), channel(pixel[2])]),
        );
    }
    DynamicImage::ImageRgb8(rgb)
}

fn encode(image: DynamicImage, flattened: bool) -> Result<PreparedImage, VisionImageError> {
    let width = image.width();
    let height = image.height();
    let mut output = Vec::new();
    let mime_type = if flattened || !image.color().has_alpha() {
        let mut cursor = Cursor::new(&mut output);
        JpegEncoder::new_with_quality(&mut cursor, 85)
            .encode_image(&image)
            .map_err(|error| VisionImageError::Damaged(error.to_string()))?;
        "image/jpeg"
    } else {
        let mut cursor = Cursor::new(&mut output);
        PngEncoder::new(&mut cursor)
            .write_image(image.as_bytes(), width, height, image.color().into())
            .map_err(|error| VisionImageError::Damaged(error.to_string()))?;
        "image/png"
    };
    Ok(PreparedImage {
        bytes: output,
        width,
        height,
        mime_type,
    })
}

fn encode_gif(image: DynamicImage) -> Result<PreparedImage, VisionImageError> {
    let width = image.width();
    let height = image.height();
    let frame = image::Frame::new(image.to_rgba8());
    let mut output = Vec::new();
    let mut encoder = GifEncoder::new(&mut output);
    encoder
        .encode_frame(frame)
        .map_err(|error| VisionImageError::Damaged(error.to_string()))?;
    drop(encoder);
    Ok(PreparedImage {
        bytes: output,
        width,
        height,
        mime_type: "image/gif",
    })
}

fn jpeg_orientation(bytes: &[u8]) -> u32 {
    let mut position = 2usize;
    while position + 4 <= bytes.len() {
        if bytes[position] != 0xFF {
            break;
        }
        let marker = bytes[position + 1];
        if marker == 218 || marker == 217 {
            break;
        }
        if marker == 0x01 || (0xD0..=0xD8).contains(&marker) {
            position += 2;
            continue;
        }
        let segment_length = usize::from(u16::from_be_bytes([
            bytes[position + 2],
            bytes[position + 3],
        ]));
        if segment_length < 2 {
            break;
        }
        let segment_end = position + 2 + segment_length;
        if segment_end > bytes.len() {
            break;
        }
        let segment = &bytes[position + 4..segment_end];
        if marker == 0xE1 && segment.starts_with(b"Exif\0\0") {
            return tiff_orientation(&segment[6..]);
        }
        position = segment_end;
    }
    1
}

fn tiff_orientation(tiff: &[u8]) -> u32 {
    let little_endian = match tiff.get(0..2) {
        Some(b"II") => true,
        Some(b"MM") => false,
        _ => return 1,
    };
    let read_u16 = |offset: usize| -> Option<u16> {
        let bytes = tiff.get(offset..offset + 2)?;
        Some(if little_endian {
            u16::from_le_bytes([bytes[0], bytes[1]])
        } else {
            u16::from_be_bytes([bytes[0], bytes[1]])
        })
    };
    let read_u32 = |offset: usize| -> Option<u32> {
        let bytes = tiff.get(offset..offset + 4)?;
        Some(if little_endian {
            u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
        } else {
            u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
        })
    };
    let ifd_offset = read_u32(4).unwrap_or(0) as usize;
    let count = usize::from(read_u16(ifd_offset).unwrap_or(0));
    for index in 0..count {
        let entry = ifd_offset + 2 + index * 12;
        if read_u16(entry) == Some(0x0112) {
            return u32::from(read_u16(entry + 8).unwrap_or(1));
        }
    }
    1
}
