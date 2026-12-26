use std::io::Cursor;
use std::process::Command;

use image::codecs::gif::GifEncoder;
use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, Frame, ImageBuffer, Rgb, Rgba};
use poph_files::thumbnail::{
    THUMBNAIL_MAX_BYTES, THUMBNAIL_MAX_DIMENSION, ThumbnailError, thumbnail,
};

fn jpeg_bytes(image: &DynamicImage, quality: u8) -> Vec<u8> {
    let mut output = Vec::new();
    JpegEncoder::new_with_quality(Cursor::new(&mut output), quality)
        .encode_image(image)
        .expect("encode jpeg");
    output
}

fn png_bytes(image: &DynamicImage) -> Vec<u8> {
    let mut output = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut output), image::ImageFormat::Png)
        .expect("encode png");
    output
}

fn gif_bytes(first: Rgba<u8>, second: Rgba<u8>, width: u32, height: u32) -> Vec<u8> {
    let mut output = Vec::new();
    let mut encoder = GifEncoder::new(Cursor::new(&mut output));
    encoder
        .encode_frame(Frame::new(ImageBuffer::from_pixel(width, height, first)))
        .expect("first frame");
    encoder
        .encode_frame(Frame::new(ImageBuffer::from_pixel(width, height, second)))
        .expect("second frame");
    drop(encoder);
    output
}

fn decode(bytes: &[u8]) -> DynamicImage {
    image::load_from_memory(bytes).expect("decode thumbnail")
}

fn pixel_at(image: &DynamicImage, x: u32, y: u32) -> [u8; 3] {
    let pixel = image.to_rgb8();
    let value = pixel.get_pixel(x, y).0;
    [value[0], value[1], value[2]]
}

fn assert_close(actual: [u8; 3], expected: [u8; 3]) {
    for index in 0..3 {
        let diff = (i32::from(actual[index]) - i32::from(expected[index])).abs();
        assert!(diff <= 40, "expected {expected:?}, got {actual:?}");
    }
}

fn noisy_image(width: u32, height: u32) -> DynamicImage {
    let mut state = 0x2545_u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 32) as u8
    };
    let mut buffer = ImageBuffer::new(width, height);
    for pixel in buffer.pixels_mut() {
        *pixel = Rgb([next(), next(), next()]);
    }
    DynamicImage::ImageRgb8(buffer)
}

fn noisy_rgba_image(width: u32, height: u32) -> DynamicImage {
    let mut state = 0x9e37_79b9_u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 32) as u8
    };
    let mut buffer = ImageBuffer::new(width, height);
    for pixel in buffer.pixels_mut() {
        *pixel = Rgba([next(), next(), next(), next()]);
    }
    DynamicImage::ImageRgba8(buffer)
}

fn fixture(name: &str) -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|error| panic!("fixture {name}: {error}"))
}

fn assert_within_limits(thumb_bytes: &[u8], width: u32, height: u32) {
    assert_eq!(THUMBNAIL_MAX_DIMENSION, 96);
    assert_eq!(THUMBNAIL_MAX_BYTES, 16 * 1024);
    assert!(
        width.max(height) <= THUMBNAIL_MAX_DIMENSION,
        "{width}x{height} passes the dimension limit"
    );
    assert!(
        thumb_bytes.len() <= THUMBNAIL_MAX_BYTES,
        "thumbnail has {} bytes",
        thumb_bytes.len()
    );
}

#[test]
fn opaque_image_becomes_jpeg_within_96px_and_16kib() {
    let source = jpeg_bytes(&noisy_image(400, 300), 92);
    let thumb = thumbnail(&source).expect("thumbnail of an opaque image");
    assert_eq!(thumb.mime_type, "image/jpeg");
    assert_eq!((thumb.width, thumb.height), (96, 72));
    assert_within_limits(&thumb.bytes, thumb.width, thumb.height);
    let decoded = decode(&thumb.bytes);
    assert_eq!((decoded.width(), decoded.height()), (96, 72));
}

#[test]
fn small_image_is_not_upscaled() {
    let source = jpeg_bytes(&noisy_image(40, 24), 90);
    let thumb = thumbnail(&source).expect("thumbnail of a small image");
    assert_eq!((thumb.width, thumb.height), (40, 24));
    assert_within_limits(&thumb.bytes, thumb.width, thumb.height);
}

#[test]
fn gif_uses_the_first_frame_and_becomes_jpeg() {
    let source = gif_bytes(Rgba([255, 0, 0, 255]), Rgba([0, 200, 0, 255]), 48, 32);
    let thumb = thumbnail(&source).expect("thumbnail of a gif");
    assert_eq!(thumb.mime_type, "image/jpeg");
    assert_eq!((thumb.width, thumb.height), (48, 32));
    assert_within_limits(&thumb.bytes, thumb.width, thumb.height);
    let decoded = decode(&thumb.bytes);
    assert_close(pixel_at(&decoded, 24, 16), [255, 0, 0]);
}

#[test]
fn sticker_with_transparency_becomes_png_and_keeps_alpha() {
    let mut buffer = ImageBuffer::new(120, 80);
    for (x, _y, pixel) in buffer.enumerate_pixels_mut() {
        *pixel = if x < 60 {
            Rgba([255, 0, 0, 0])
        } else {
            Rgba([0, 0, 255, 255])
        };
    }
    let source = png_bytes(&DynamicImage::ImageRgba8(buffer));
    let thumb = thumbnail(&source).expect("thumbnail of a transparent sticker");
    assert_eq!(thumb.mime_type, "image/png");
    assert_eq!((thumb.width, thumb.height), (96, 64));
    assert_within_limits(&thumb.bytes, thumb.width, thumb.height);
    let decoded = decode(&thumb.bytes).to_rgba8();
    assert_eq!(decoded.get_pixel(10, 32).0[3], 0);
    assert_eq!(decoded.get_pixel(80, 32).0[3], 255);
}

#[test]
fn opaque_sticker_becomes_jpeg() {
    let mut buffer = ImageBuffer::new(120, 80);
    for pixel in buffer.pixels_mut() {
        *pixel = Rgba([10, 200, 30, 255]);
    }
    let source = png_bytes(&DynamicImage::ImageRgba8(buffer));
    let thumb = thumbnail(&source).expect("thumbnail of an opaque sticker");
    assert_eq!(thumb.mime_type, "image/jpeg");
    assert_eq!((thumb.width, thumb.height), (96, 64));
    assert_within_limits(&thumb.bytes, thumb.width, thumb.height);
    let decoded = decode(&thumb.bytes);
    assert_close(pixel_at(&decoded, 48, 32), [10, 200, 30]);
}

#[test]
fn webp_image_becomes_a_thumbnail_within_limits() {
    let source = fixture("avatar-clean.webp");
    let thumb = thumbnail(&source).expect("thumbnail of a webp image");
    assert!(thumb.width.max(thumb.height) <= THUMBNAIL_MAX_DIMENSION);
    assert_within_limits(&thumb.bytes, thumb.width, thumb.height);
    let decoded = decode(&thumb.bytes);
    assert_eq!(
        (decoded.width(), decoded.height()),
        (thumb.width, thumb.height)
    );
}

#[test]
fn corrupted_image_returns_a_clear_error() {
    let error = thumbnail(b"this is not an image").expect_err("unknown content must fail");
    let message = error.to_string();
    assert!(!message.is_empty(), "the error must say what failed");
    assert!(
        message.contains("image"),
        "the error must name the image: {message}"
    );

    let truncated = [0xFF, 0xD8, 0xFF, 0xC0, 0, 11, 8, 0, 10];
    assert!(thumbnail(&truncated).is_err());
    assert!(matches!(
        thumbnail(&[]),
        Err(ThumbnailError::Image(
            poph_files::vision_image::VisionImageError::Empty
        ))
    ));
}

#[test]
fn giant_noisy_image_is_reduced_until_it_fits() {
    let source = jpeg_bytes(&noisy_image(2000, 1500), 95);
    let thumb = thumbnail(&source).expect("thumbnail of a giant noisy image");
    assert_eq!(thumb.mime_type, "image/jpeg");
    assert_eq!((thumb.width, thumb.height), (96, 72));
    assert_within_limits(&thumb.bytes, thumb.width, thumb.height);
}

#[test]
fn noisy_transparent_sticker_fits_the_limit_by_shrinking() {
    let source = png_bytes(&noisy_rgba_image(96, 96));
    let thumb = thumbnail(&source).expect("thumbnail of a noisy transparent sticker");
    assert_eq!(thumb.mime_type, "image/png");
    assert_within_limits(&thumb.bytes, thumb.width, thumb.height);
}

#[test]
fn extractor_thumbnail_image_mode_runs_in_the_isolated_process() {
    let directory = tempfile::tempdir().expect("tempdir");
    let input_path = directory.path().join("input.jpg");
    let output_path = directory.path().join("output.jpg");
    let source = jpeg_bytes(&noisy_image(300, 200), 90);
    std::fs::write(&input_path, &source).expect("write input");

    let output = Command::new(env!("CARGO_BIN_EXE_poph-extractor"))
        .arg("thumbnail")
        .arg("image")
        .arg((512 * 1024 * 1024).to_string())
        .arg(&input_path)
        .arg(&output_path)
        .output()
        .expect("run extractor");
    assert!(
        output.status.success(),
        "extractor failed: {:?}",
        output.status
    );
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).expect("extractor json");
    assert_eq!(value["ok"], true, "extractor output: {value}");
    assert_eq!(value["mode"], "image");
    assert_eq!(value["mime_type"], "image/jpeg");
    assert_eq!(value["width"], 96);
    assert_eq!(value["height"], 64);
    assert!(
        value["peak_memory_kb"].is_number(),
        "peak memory reported: {value}"
    );
    let thumb = std::fs::read(&output_path).expect("read thumbnail");
    assert_eq!(
        value["output_bytes"].as_u64().expect("output bytes"),
        thumb.len() as u64
    );
    assert!(thumb.len() <= THUMBNAIL_MAX_BYTES);
    let decoded = decode(&thumb);
    assert_eq!((decoded.width(), decoded.height()), (96, 64));
}

#[test]
fn extractor_thumbnail_reports_corrupted_image() {
    let directory = tempfile::tempdir().expect("tempdir");
    let input_path = directory.path().join("input.bin");
    let output_path = directory.path().join("output.jpg");
    std::fs::write(&input_path, b"not an image").expect("write input");

    let output = Command::new(env!("CARGO_BIN_EXE_poph-extractor"))
        .arg("thumbnail")
        .arg("image")
        .arg((512 * 1024 * 1024).to_string())
        .arg(&input_path)
        .arg(&output_path)
        .output()
        .expect("run extractor");
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).expect("extractor json");
    assert_eq!(value["ok"], false, "extractor output: {value}");
    assert!(value["error"].as_str().is_some_and(|text| !text.is_empty()));
    assert!(!output_path.exists());
}

#[test]
fn extractor_thumbnail_video_mode_uses_the_first_frame() {
    let directory = tempfile::tempdir().expect("tempdir");
    let input_path = directory.path().join("clip.mp4");
    let output_path = directory.path().join("output.jpg");
    std::fs::write(&input_path, fixture("gif-playback.mp4")).expect("write video");

    let output = Command::new(env!("CARGO_BIN_EXE_poph-extractor"))
        .arg("thumbnail")
        .arg("video")
        .arg((512 * 1024 * 1024).to_string())
        .arg(&input_path)
        .arg(&output_path)
        .output()
        .expect("run extractor");
    assert!(
        output.status.success(),
        "extractor failed: {:?}",
        output.status
    );
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).expect("extractor json");
    assert_eq!(value["ok"], true, "extractor output: {value}");
    assert_eq!(value["mode"], "video");
    assert_eq!(value["mime_type"], "image/jpeg");
    let thumb = std::fs::read(&output_path).expect("read thumbnail");
    assert!(thumb.len() <= THUMBNAIL_MAX_BYTES);
    let decoded = decode(&thumb);
    assert_eq!((decoded.width(), decoded.height()), (32, 32));
    assert_close(pixel_at(&decoded, 16, 16), [230, 20, 20]);
}

#[test]
fn extractor_thumbnail_video_mode_reports_corrupted_video() {
    let directory = tempfile::tempdir().expect("tempdir");
    let input_path = directory.path().join("broken.mp4");
    let output_path = directory.path().join("output.jpg");
    std::fs::write(&input_path, b"not a video").expect("write input");

    let output = Command::new(env!("CARGO_BIN_EXE_poph-extractor"))
        .arg("thumbnail")
        .arg("video")
        .arg((512 * 1024 * 1024).to_string())
        .arg(&input_path)
        .arg(&output_path)
        .output()
        .expect("run extractor");
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).expect("extractor json");
    assert_eq!(value["ok"], false, "extractor output: {value}");
    assert!(
        matches!(
            value["extraction_reason"].as_str(),
            Some("damaged" | "unsupported")
        ),
        "extractor output: {value}"
    );
    assert!(!output_path.exists());
}
