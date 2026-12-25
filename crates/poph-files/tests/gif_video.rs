use std::io::Cursor;

use image::{DynamicImage, ImageBuffer, Rgba};
use poph_files::{FileConfig, MediaKind, store_gif_video};
use poph_types::OrgId;

fn png_bytes(image: &DynamicImage) -> Vec<u8> {
    let mut output = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut output), image::ImageFormat::Png)
        .expect("encode png");
    output
}

fn fixture(name: &str) -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|error| panic!("fixture {name}: {error}"))
}

#[cfg(unix)]
#[test]
fn store_gif_video_converts_with_the_default_cap_and_a_single_malloc_arena() {
    use std::os::unix::fs::PermissionsExt;

    let directory = tempfile::tempdir().expect("tempdir");
    let input_path = directory.path().join("clip.mp4");
    let frame_path = directory.path().join("frame.png");
    let environment_path = directory.path().join("environment.txt");
    let decoder_arguments_path = directory.path().join("decoder-arguments.txt");
    let extractor_arguments_path = directory.path().join("extractor-arguments.txt");
    let bin_directory = directory.path().join("bin");
    let blobs_directory = directory.path().join("blobs");
    std::fs::create_dir(&bin_directory).expect("bin directory");
    std::fs::write(&input_path, fixture("gif-playback.mp4")).expect("write video");
    let frame = ImageBuffer::from_pixel(32, 32, Rgba([230, 20, 20, 255]));
    std::fs::write(&frame_path, png_bytes(&DynamicImage::ImageRgba8(frame))).expect("write frame");

    let decoder = bin_directory.join("ffmpeg");
    let decoder_script = format!(
        "#!/bin/sh\n/usr/bin/env > '{}'\nprintf '%s\\n' \"$@\" > '{}'\n/bin/cat '{}'\n",
        environment_path.display(),
        decoder_arguments_path.display(),
        frame_path.display()
    );
    std::fs::write(&decoder, decoder_script).expect("write decoder");
    std::fs::set_permissions(&decoder, std::fs::Permissions::from_mode(0o755))
        .expect("make decoder executable");

    let extractor = directory.path().join("poph-extractor-wrapper");
    let extractor_script = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\nPATH='{}'\nexport PATH\nexec '{}' \"$@\"\n",
        extractor_arguments_path.display(),
        bin_directory.display(),
        env!("CARGO_BIN_EXE_poph-extractor")
    );
    std::fs::write(&extractor, extractor_script).expect("write extractor wrapper");
    std::fs::set_permissions(&extractor, std::fs::Permissions::from_mode(0o755))
        .expect("make extractor wrapper executable");

    let mut config = FileConfig::default(&blobs_directory);
    config.extractor_path = Some(extractor);
    assert_eq!(config.extraction_memory_bytes, 512 * 1024 * 1024);

    let stored = store_gif_video(&config, OrgId::generate(), "clip.mp4", &input_path)
        .expect("store the gif video");
    assert_eq!(stored.kind, MediaKind::Image);
    assert_eq!(stored.original_name, "clip.gif");
    assert_eq!(stored.mime_real, "image/gif");
    let blob = std::fs::read(&stored.blob_path).expect("read stored blob");
    assert!(blob.starts_with(b"GIF89a") || blob.starts_with(b"GIF87a"));
    let decoded = image::load_from_memory(&blob).expect("decode stored gif");
    assert_eq!((decoded.width(), decoded.height()), (32, 32));

    let extractor_arguments =
        std::fs::read_to_string(&extractor_arguments_path).expect("extractor arguments");
    let extractor_arguments: Vec<&str> = extractor_arguments.lines().collect();
    assert_eq!(
        &extractor_arguments[0..3],
        ["prepare-image", "gif", "536870912"],
        "extractor arguments: {extractor_arguments:?}"
    );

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
        "decoder must not inherit the extractor environment: {entries:?}"
    );

    let decoder_arguments =
        std::fs::read_to_string(&decoder_arguments_path).expect("decoder arguments");
    let decoder_arguments: Vec<&str> = decoder_arguments.lines().collect();
    for flag in ["-threads", "-filter_threads", "-filter_complex_threads"] {
        assert!(
            decoder_arguments
                .windows(2)
                .any(|pair| pair[0] == flag && pair[1] == "1"),
            "expected {flag} 1 in {decoder_arguments:?}"
        );
    }
    assert_eq!(
        decoder_arguments.last().copied(),
        Some("-"),
        "decoder arguments: {decoder_arguments:?}"
    );
}
