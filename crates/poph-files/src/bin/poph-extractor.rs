use std::io::{Read, Write};
use std::time::Instant;

use poph_files::extraction::MAX_EXTRACTION_INPUT_BYTES;
use poph_files::isolation::limit_memory;
use poph_files::readers::{Failure, Reason, extract};
use poph_files::thumbnail::{ThumbnailError, thumbnail, thumbnail_video};
use poph_files::video_frame::first_frame_png;
use poph_files::vision_image::{VisionImageError, prepare, prepare_gif_frame, prepare_on_white};
use serde_json::json;

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let response = match run(&arguments) {
        Ok(value) => value,
        Err(failure) => json!({
            "ok": false,
            "error": failure.message,
            "extraction_reason": failure.reason_code(),
        }),
    };
    let mut output = std::io::stdout().lock();
    let _ = writeln!(output, "{response}");
    let _ = output.flush();
}

fn run(arguments: &[String]) -> Result<serde_json::Value, Failure> {
    if arguments.first().map(String::as_str) == Some("prepare-image") {
        return run_prepare(&arguments[1..]);
    }
    if arguments.first().map(String::as_str) == Some("thumbnail") {
        return run_thumbnail(&arguments[1..]);
    }
    let [format, character_limit, memory_cap] = arguments else {
        return Err(Failure::new(
            Reason::Damaged,
            "usage: poph-extractor <format> <character_limit> <memory_cap>",
        ));
    };
    let character_limit: usize = character_limit
        .parse()
        .map_err(|_| Failure::new(Reason::Damaged, "invalid character limit"))?;
    let memory_cap: u64 = memory_cap
        .parse()
        .map_err(|_| Failure::new(Reason::Damaged, "invalid memory cap"))?;

    limit_memory(memory_cap).map_err(|message| Failure::new(Reason::Damaged, message))?;

    let mut bytes = Vec::new();
    std::io::stdin()
        .take(MAX_EXTRACTION_INPUT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Failure::new(Reason::Damaged, "could not read the file from the input"))?;
    if bytes.len() as u64 > MAX_EXTRACTION_INPUT_BYTES {
        return Err(Failure::new(
            Reason::TooLarge,
            "the file exceeds the intake limit",
        ));
    }

    let start = Instant::now();
    let loaded = extract(format, &bytes, character_limit)?;
    let elapsed_ms = start.elapsed().as_millis() as u64;

    Ok(json!({
        "ok": true,
        "text": loaded.text,
        "characters": loaded.characters,
        "extraction_reason": loaded.extraction_reason.map(Reason::as_str),
        "extraction_truncated": loaded.truncated,
        "duration_ms": loaded.duration_ms,
        "elapsed_ms": elapsed_ms,
        "peak_memory_kb": peak_memory_kb(),
    }))
}

fn run_prepare(arguments: &[String]) -> Result<serde_json::Value, Failure> {
    let [mode, memory_cap, input_path, output_path] = arguments else {
        return Err(Failure::new(
            Reason::Damaged,
            "usage: poph-extractor prepare-image <vision|white|gif> <memory_cap> <input_path> <output_path>",
        ));
    };
    if mode != "vision" && mode != "white" && mode != "gif" {
        return Err(Failure::new(
            Reason::Damaged,
            "invalid image preparation mode",
        ));
    }
    let memory_cap: u64 = memory_cap
        .parse()
        .map_err(|_| Failure::new(Reason::Damaged, "invalid memory cap"))?;
    limit_memory(memory_cap).map_err(|message| Failure::new(Reason::Damaged, message))?;

    let input_bytes;
    let start = Instant::now();
    let prepared = if mode == "gif" {
        let metadata = std::fs::metadata(input_path)
            .map_err(|_| Failure::new(Reason::Damaged, "could not open the input video"))?;
        if !metadata.is_file() {
            return Err(Failure::new(
                Reason::Damaged,
                "the input video is not a file",
            ));
        }
        if metadata.len() > MAX_EXTRACTION_INPUT_BYTES {
            return Err(Failure::new(
                Reason::TooLarge,
                "the file exceeds the intake limit",
            ));
        }
        input_bytes = metadata.len();
        let frame = first_frame_png(std::path::Path::new(input_path)).map_err(image_failure)?;
        prepare_gif_frame(&frame).map_err(image_failure)?
    } else {
        let input = std::fs::File::open(input_path)
            .map_err(|_| Failure::new(Reason::Damaged, "could not open the input image"))?;
        let mut bytes = Vec::new();
        input
            .take(MAX_EXTRACTION_INPUT_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| Failure::new(Reason::Damaged, "could not read the input image"))?;
        if bytes.len() as u64 > MAX_EXTRACTION_INPUT_BYTES {
            return Err(Failure::new(
                Reason::TooLarge,
                "the file exceeds the intake limit",
            ));
        }
        input_bytes = bytes.len() as u64;
        if mode == "white" {
            prepare_on_white(&bytes).map_err(image_failure)?
        } else {
            prepare(&bytes).map_err(image_failure)?
        }
    };
    let elapsed_ms = start.elapsed().as_millis() as u64;

    std::fs::write(output_path, &prepared.bytes)
        .map_err(|_| Failure::new(Reason::Damaged, "could not write the prepared image"))?;

    Ok(json!({
        "ok": true,
        "mode": mode,
        "mime_type": prepared.mime_type,
        "width": prepared.width,
        "height": prepared.height,
        "input_bytes": input_bytes,
        "output_bytes": prepared.bytes.len(),
        "elapsed_ms": elapsed_ms,
        "peak_memory_kb": peak_memory_kb(),
    }))
}

fn run_thumbnail(arguments: &[String]) -> Result<serde_json::Value, Failure> {
    let [mode, memory_cap, input_path, output_path] = arguments else {
        return Err(Failure::new(
            Reason::Damaged,
            "usage: poph-extractor thumbnail <image|video> <memory_cap> <input_path> <output_path>",
        ));
    };
    if mode != "image" && mode != "video" {
        return Err(Failure::new(Reason::Damaged, "invalid thumbnail mode"));
    }
    let memory_cap: u64 = memory_cap
        .parse()
        .map_err(|_| Failure::new(Reason::Damaged, "invalid memory cap"))?;
    limit_memory(memory_cap).map_err(|message| Failure::new(Reason::Damaged, message))?;

    let metadata = std::fs::metadata(input_path)
        .map_err(|_| Failure::new(Reason::Damaged, "could not open the input"))?;
    if !metadata.is_file() {
        return Err(Failure::new(Reason::Damaged, "the input is not a file"));
    }
    if metadata.len() > MAX_EXTRACTION_INPUT_BYTES {
        return Err(Failure::new(
            Reason::TooLarge,
            "the file exceeds the intake limit",
        ));
    }
    let input_bytes = metadata.len();
    let start = Instant::now();
    let thumb = if mode == "video" {
        thumbnail_video(std::path::Path::new(input_path)).map_err(thumbnail_failure)?
    } else {
        let input = std::fs::File::open(input_path)
            .map_err(|_| Failure::new(Reason::Damaged, "could not open the input image"))?;
        let mut bytes = Vec::new();
        input
            .take(MAX_EXTRACTION_INPUT_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| Failure::new(Reason::Damaged, "could not read the input image"))?;
        if bytes.len() as u64 > MAX_EXTRACTION_INPUT_BYTES {
            return Err(Failure::new(
                Reason::TooLarge,
                "the file exceeds the intake limit",
            ));
        }
        thumbnail(&bytes).map_err(thumbnail_failure)?
    };
    let elapsed_ms = start.elapsed().as_millis() as u64;

    std::fs::write(output_path, &thumb.bytes)
        .map_err(|_| Failure::new(Reason::Damaged, "could not write the thumbnail"))?;

    Ok(json!({
        "ok": true,
        "mode": mode,
        "mime_type": thumb.mime_type,
        "width": thumb.width,
        "height": thumb.height,
        "input_bytes": input_bytes,
        "output_bytes": thumb.bytes.len(),
        "elapsed_ms": elapsed_ms,
        "peak_memory_kb": peak_memory_kb(),
    }))
}

fn thumbnail_failure(error: ThumbnailError) -> Failure {
    let reason = match &error {
        ThumbnailError::TooLarge => Reason::TooLarge,
        ThumbnailError::Image(VisionImageError::TooManyPixels { .. }) => Reason::TooLarge,
        ThumbnailError::Image(VisionImageError::Unsupported(_)) => Reason::Unsupported,
        _ => Reason::Damaged,
    };
    Failure::new(reason, error.to_string())
}

fn image_failure(error: VisionImageError) -> Failure {
    let reason = match error {
        VisionImageError::TooManyPixels { .. } => Reason::TooLarge,
        VisionImageError::Unsupported(_) => Reason::Unsupported,
        _ => Reason::Damaged,
    };
    Failure::new(reason, error.to_string())
}

fn peak_memory_kb() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    status
        .lines()
        .find_map(|line| line.strip_prefix("VmHWM:"))
        .and_then(|value| value.split_whitespace().next())
        .and_then(|number| number.parse().ok())
}
