use std::io::Cursor;
use std::process::Command;

use image::codecs::gif::GifEncoder;
use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, Frame, ImageBuffer, Rgb, Rgba};
use poph_files::vision_image::{VisionImageError, prepare, prepare_on_white};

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

fn decode(bytes: &[u8]) -> DynamicImage {
    image::load_from_memory(bytes).expect("decode prepared image")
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

fn with_exif_orientation(jpeg: &[u8], orientation: u16) -> Vec<u8> {
    let mut tiff = Vec::new();
    tiff.extend_from_slice(b"II");
    tiff.extend_from_slice(&42u16.to_le_bytes());
    tiff.extend_from_slice(&8u32.to_le_bytes());
    tiff.extend_from_slice(&1u16.to_le_bytes());
    tiff.extend_from_slice(&0x0112u16.to_le_bytes());
    tiff.extend_from_slice(&3u16.to_le_bytes());
    tiff.extend_from_slice(&1u32.to_le_bytes());
    tiff.extend_from_slice(&orientation.to_le_bytes());
    tiff.extend_from_slice(&0u16.to_le_bytes());
    tiff.extend_from_slice(&0u32.to_le_bytes());
    let segment_length = u16::try_from(tiff.len() + 6 + 2).expect("segment fits");
    let mut output = Vec::new();
    output.extend_from_slice(&jpeg[0..2]);
    output.extend_from_slice(&[0xFF, 0xE1]);
    output.extend_from_slice(&segment_length.to_be_bytes());
    output.extend_from_slice(b"Exif\0\0");
    output.extend_from_slice(&tiff);
    output.extend_from_slice(&jpeg[2..]);
    output
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (0u32.wrapping_sub(crc & 1)));
        }
    }
    crc ^ 0xFFFF_FFFF
}

fn png_header_with_dimensions(width: u32, height: u32) -> Vec<u8> {
    let mut chunk = Vec::new();
    chunk.extend_from_slice(b"IHDR");
    chunk.extend_from_slice(&width.to_be_bytes());
    chunk.extend_from_slice(&height.to_be_bytes());
    chunk.extend_from_slice(&[8, 2, 0, 0, 0]);
    let crc = crc32(&chunk);
    let mut output = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
    output.extend_from_slice(&13u32.to_be_bytes());
    output.extend_from_slice(&chunk);
    output.extend_from_slice(&crc.to_be_bytes());
    output
}

#[test]
fn large_photo_is_reduced_to_2048_on_the_longest_side() {
    let source = jpeg_bytes(&noisy_image(4200, 3150), 92);
    eprintln!("large photo input bytes: {}", source.len());
    assert!(
        source.len() >= 8 * 1024 * 1024,
        "input is {} bytes",
        source.len()
    );
    let prepared = prepare(&source).expect("prepare large photo");
    assert_eq!(prepared.width, 2048);
    assert_eq!(prepared.height, 1536);
    assert_eq!(prepared.mime_type, "image/jpeg");
    let decoded = decode(&prepared.bytes);
    assert_eq!(decoded.width(), 2048);
    assert_eq!(decoded.height(), 1536);
}

#[test]
fn small_image_is_not_upscaled() {
    let mut buffer = ImageBuffer::new(100, 50);
    for pixel in buffer.pixels_mut() {
        *pixel = Rgb([10, 20, 30]);
    }
    let source = jpeg_bytes(&DynamicImage::ImageRgb8(buffer), 90);
    let prepared = prepare(&source).expect("prepare small image");
    assert_eq!((prepared.width, prepared.height), (100, 50));
}

#[test]
fn transparent_png_flattened_on_white_keeps_original() {
    let mut buffer = ImageBuffer::new(80, 40);
    for (x, _y, pixel) in buffer.enumerate_pixels_mut() {
        *pixel = if x < 40 {
            Rgba([255, 0, 0, 0])
        } else {
            Rgba([255, 0, 0, 255])
        };
    }
    let source = png_bytes(&DynamicImage::ImageRgba8(buffer));
    let original_copy = source.clone();

    let prepared = prepare_on_white(&source).expect("flatten on white");
    assert_eq!(prepared.mime_type, "image/jpeg");
    let decoded = decode(&prepared.bytes);
    assert_close(pixel_at(&decoded, 10, 20), [255, 255, 255]);
    assert_close(pixel_at(&decoded, 70, 20), [255, 0, 0]);

    assert_eq!(source, original_copy);
    let vision = prepare(&source).expect("prepare without flattening");
    assert_eq!(vision.mime_type, "image/png");
    let vision_decoded = decode(&vision.bytes).to_rgba8();
    assert_eq!(vision_decoded.get_pixel(10, 20).0[3], 0);
}

#[test]
fn exif_orientation_is_applied_before_reduction() {
    let mut buffer = ImageBuffer::new(60, 40);
    for (x, y, pixel) in buffer.enumerate_pixels_mut() {
        *pixel = match (x < 30, y < 20) {
            (true, true) => Rgb([255, 0, 0]),
            (false, true) => Rgb([0, 200, 0]),
            (true, false) => Rgb([0, 0, 255]),
            (false, false) => Rgb([255, 255, 255]),
        };
    }
    let plain = jpeg_bytes(&DynamicImage::ImageRgb8(buffer), 95);

    let rotated = prepare(&with_exif_orientation(&plain, 6)).expect("prepare rotated");
    assert_eq!((rotated.width, rotated.height), (40, 60));
    let decoded = decode(&rotated.bytes);
    assert_close(pixel_at(&decoded, 5, 5), [0, 0, 255]);
    assert_close(pixel_at(&decoded, 34, 5), [255, 0, 0]);
    assert_close(pixel_at(&decoded, 5, 54), [255, 255, 255]);
    assert_close(pixel_at(&decoded, 34, 54), [0, 200, 0]);

    let upside_down = prepare(&with_exif_orientation(&plain, 3)).expect("prepare upside down");
    assert_eq!((upside_down.width, upside_down.height), (60, 40));
    let decoded = decode(&upside_down.bytes);
    assert_close(pixel_at(&decoded, 5, 5), [255, 255, 255]);
}

#[test]
fn corrupted_image_returns_error_without_panicking() {
    let unknown = prepare(b"this is not an image").expect_err("unknown content must fail");
    assert!(
        matches!(
            unknown,
            VisionImageError::Damaged(_) | VisionImageError::Unsupported(_)
        ),
        "{unknown:?}"
    );
    let truncated = [0xFF, 0xD8, 0xFF, 0xC0, 0, 11, 8, 0, 10];
    assert!(prepare(&truncated).is_err());
    assert!(matches!(prepare(&[]), Err(VisionImageError::Empty)));
}

#[test]
fn decompression_bomb_dimensions_are_rejected_from_the_header() {
    let bomb = png_header_with_dimensions(10000, 6000);
    let error = prepare(&bomb).expect_err("60 megapixel header must be rejected");
    assert!(
        matches!(error, VisionImageError::TooManyPixels { .. }),
        "{error:?}"
    );
}

#[test]
fn gif_uses_the_first_frame() {
    let first = ImageBuffer::from_pixel(24, 16, Rgba([255, 0, 0, 255]));
    let second = ImageBuffer::from_pixel(24, 16, Rgba([0, 200, 0, 255]));
    let mut output = Vec::new();
    let mut encoder = GifEncoder::new(Cursor::new(&mut output));
    encoder
        .encode_frame(Frame::new(first))
        .expect("first frame");
    encoder
        .encode_frame(Frame::new(second))
        .expect("second frame");
    drop(encoder);

    let prepared = prepare(&output).expect("prepare gif");
    let decoded = decode(&prepared.bytes);
    assert_close(pixel_at(&decoded, 12, 8), [255, 0, 0]);
}

#[test]
fn extractor_prepare_image_runs_in_the_isolated_process() {
    let directory = tempfile::tempdir().expect("tempdir");
    let input_path = directory.path().join("input.jpg");
    let output_path = directory.path().join("output.jpg");
    let source = jpeg_bytes(&noisy_image(3000, 1000), 90);
    std::fs::write(&input_path, &source).expect("write input");

    let output = Command::new(env!("CARGO_BIN_EXE_poph-extractor"))
        .arg("prepare-image")
        .arg("vision")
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
    assert_eq!(value["width"], 2048);
    assert_eq!(value["height"], 683);
    assert_eq!(value["mime_type"], "image/jpeg");
    assert!(
        value["peak_memory_kb"].is_number(),
        "peak memory reported: {value}"
    );
    let prepared = std::fs::read(&output_path).expect("read prepared");
    assert_eq!(
        value["output_bytes"].as_u64().expect("output bytes"),
        prepared.len() as u64
    );
    let decoded = decode(&prepared);
    assert_eq!((decoded.width(), decoded.height()), (2048, 683));
}

#[test]
fn extractor_prepare_image_reports_corrupted_input() {
    let directory = tempfile::tempdir().expect("tempdir");
    let input_path = directory.path().join("input.bin");
    let output_path = directory.path().join("output.jpg");
    std::fs::write(&input_path, b"not an image").expect("write input");

    let output = Command::new(env!("CARGO_BIN_EXE_poph-extractor"))
        .arg("prepare-image")
        .arg("white")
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

fn fixture(name: &str) -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|error| panic!("fixture {name}: {error}"))
}

#[test]
fn extractor_prepares_first_frame_gif_from_video() {
    let directory = tempfile::tempdir().expect("tempdir");
    let input_path = directory.path().join("gif.mp4");
    let output_path = directory.path().join("frame.gif");
    std::fs::write(&input_path, fixture("gif-playback.mp4")).expect("write video");

    let output = Command::new(env!("CARGO_BIN_EXE_poph-extractor"))
        .arg("prepare-image")
        .arg("gif")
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
    assert_eq!(value["mime_type"], "image/gif");
    let prepared = std::fs::read(&output_path).expect("prepared gif");
    assert!(
        prepared.starts_with(b"GIF89a") || prepared.starts_with(b"GIF87a"),
        "expected a GIF file"
    );
    let decoded = decode(&prepared);
    assert_eq!((decoded.width(), decoded.height()), (32, 32));
    assert_close(pixel_at(&decoded, 16, 16), [230, 20, 20]);
}

#[test]
fn extractor_gif_preparation_reports_corrupted_video() {
    let directory = tempfile::tempdir().expect("tempdir");
    let input_path = directory.path().join("broken.mp4");
    let output_path = directory.path().join("frame.gif");
    std::fs::write(&input_path, b"not a video").expect("write input");

    let output = Command::new(env!("CARGO_BIN_EXE_poph-extractor"))
        .arg("prepare-image")
        .arg("gif")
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

#[cfg(unix)]
#[test]
fn extractor_runs_the_gif_decoder_with_one_malloc_arena_and_no_inherited_environment() {
    use std::os::unix::fs::PermissionsExt;

    let directory = tempfile::tempdir().expect("tempdir");
    let input_path = directory.path().join("gif.mp4");
    let output_path = directory.path().join("frame.gif");
    let frame_path = directory.path().join("frame.png");
    let environment_path = directory.path().join("environment.txt");
    let arguments_path = directory.path().join("arguments.txt");
    let bin_directory = directory.path().join("bin");
    std::fs::create_dir(&bin_directory).expect("bin directory");
    std::fs::write(&input_path, fixture("gif-playback.mp4")).expect("write video");
    let frame = ImageBuffer::from_pixel(32, 32, Rgba([230, 20, 20, 255]));
    std::fs::write(&frame_path, png_bytes(&DynamicImage::ImageRgba8(frame))).expect("write frame");
    let script = format!(
        "#!/bin/sh\n/usr/bin/env > '{}'\nprintf '%s\\n' \"$@\" > '{}'\n/bin/cat '{}'\n",
        environment_path.display(),
        arguments_path.display(),
        frame_path.display()
    );
    let decoder = bin_directory.join("ffmpeg");
    std::fs::write(&decoder, script).expect("write decoder");
    std::fs::set_permissions(&decoder, std::fs::Permissions::from_mode(0o755))
        .expect("make decoder executable");
    let path = format!(
        "{}:{}",
        bin_directory.display(),
        std::env::var("PATH").unwrap_or_default()
    );

    let output = Command::new(env!("CARGO_BIN_EXE_poph-extractor"))
        .env("PATH", path)
        .arg("prepare-image")
        .arg("gif")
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
    let environment = std::fs::read_to_string(&environment_path).expect("decoder environment");
    let entries: Vec<&str> = environment.lines().collect();
    assert!(
        entries.contains(&"MALLOC_ARENA_MAX=1"),
        "decoder must use one malloc arena: {entries:?}"
    );
    assert!(
        !entries
            .iter()
            .any(|entry| entry.starts_with("PATH=") || entry.starts_with("HOME=")),
        "decoder must not inherit the test environment: {entries:?}"
    );
    let arguments = std::fs::read_to_string(&arguments_path).expect("decoder arguments");
    let arguments: Vec<&str> = arguments.lines().collect();
    assert!(
        arguments.windows(2).any(|pair| pair == ["-threads", "1"]),
        "decoder arguments: {arguments:?}"
    );
    assert_eq!(
        arguments.last().copied(),
        Some("-"),
        "decoder arguments: {arguments:?}"
    );
    let prepared = std::fs::read(&output_path).expect("prepared gif");
    assert!(prepared.starts_with(b"GIF89a") || prepared.starts_with(b"GIF87a"));
}
