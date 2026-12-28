use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use poph_files::document::{
    DocumentReason, FILL_SUBCOMMAND, INSPECT_SUBCOMMAND, fill_document, inspect_document,
    parse_fill_request,
};
use poph_files::extraction::MAX_EXTRACTION_INPUT_BYTES;
use poph_files::isolation::limit_memory;
use poph_files::readers::{Failure, Reason, extract};
use poph_files::thumbnail::{ThumbnailError, thumbnail, thumbnail_video};
use poph_files::video_frame::first_frame_png;
use poph_files::vision_image::{VisionImageError, prepare, prepare_gif_frame, prepare_on_white};
use serde_json::{Value, json};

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
    if arguments.first().map(String::as_str) == Some(INSPECT_SUBCOMMAND) {
        return Ok(run_document_inspect(&arguments[1..]));
    }
    if arguments.first().map(String::as_str) == Some(FILL_SUBCOMMAND) {
        return Ok(run_document_fill(&arguments[1..]));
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

fn run_document_inspect(arguments: &[String]) -> Value {
    let [memory_cap, input_path] = arguments else {
        return document_failure(
            DocumentReason::Damaged,
            format!("usage: {}", poph_files::document::INSPECT_USAGE),
            &[],
        );
    };
    let memory_cap = match memory_cap.parse::<u64>() {
        Ok(value) => value,
        Err(_) => {
            return document_failure(DocumentReason::Damaged, "invalid memory cap", &[]);
        }
    };
    if let Err(message) = limit_memory(memory_cap) {
        return document_failure(DocumentReason::Damaged, message, &[]);
    }
    let bytes = match read_limited_file(input_path) {
        Ok(bytes) => bytes,
        Err(message) => return document_failure(DocumentReason::Damaged, message, &[]),
    };
    let start = Instant::now();
    let inspection = inspect_document(&bytes);
    let elapsed_ms = start.elapsed().as_millis() as u64;
    json!({
        "ok": true,
        "status": inspection.status.as_str(),
        "reason": inspection.reason.map(DocumentReason::as_str),
        "signed": inspection.signed,
        "pages": inspection.pages.iter().map(|page| json!({
            "number": page.number,
            "width": page.width,
            "height": page.height,
        })).collect::<Vec<_>>(),
        "elapsed_ms": elapsed_ms,
        "peak_memory_kb": peak_memory_kb(),
    })
}

fn run_document_fill(arguments: &[String]) -> Value {
    let [memory_cap, input_path, output_path, request_path] = arguments else {
        return document_failure(
            DocumentReason::Damaged,
            format!("usage: {}", poph_files::document::FILL_USAGE),
            &[],
        );
    };
    let memory_cap = match memory_cap.parse::<u64>() {
        Ok(value) => value,
        Err(_) => {
            return document_failure(DocumentReason::Damaged, "invalid memory cap", &[]);
        }
    };
    if let Err(message) = limit_memory(memory_cap) {
        return document_failure(DocumentReason::Damaged, message, &[]);
    }
    if same_file(input_path, output_path) {
        return document_failure(
            DocumentReason::Damaged,
            "the output path must differ from the input path",
            &[],
        );
    }
    let input = match read_limited_file(input_path) {
        Ok(bytes) => bytes,
        Err(message) => return document_failure(DocumentReason::Damaged, message, &[]),
    };
    let request_bytes = match read_limited_file(request_path) {
        Ok(bytes) => bytes,
        Err(message) => return document_failure(DocumentReason::Damaged, message, &[]),
    };
    let request = match parse_fill_request(&request_bytes) {
        Ok(request) => request,
        Err(error) => return document_failure(error.reason, &error.message, &error.fields),
    };
    let start = Instant::now();
    match fill_document(&input, &request) {
        Ok(output) => {
            if let Err(error) = std::fs::write(output_path, &output) {
                return document_failure(
                    DocumentReason::Damaged,
                    format!("could not write the filled PDF ({})", error.kind()),
                    &[],
                );
            }
            let elapsed_ms = start.elapsed().as_millis() as u64;
            json!({
                "ok": true,
                "bytes": output.len(),
                "fields": request.fields.len(),
                "elapsed_ms": elapsed_ms,
                "peak_memory_kb": peak_memory_kb(),
            })
        }
        Err(error) => document_failure(error.reason, &error.message, &error.fields),
    }
}

fn document_failure(
    reason: DocumentReason,
    message: impl Into<String>,
    fields: &[String],
) -> Value {
    let mut response = serde_json::Map::new();
    response.insert("ok".to_owned(), Value::Bool(false));
    response.insert("error".to_owned(), Value::String(message.into()));
    response.insert(
        "reason".to_owned(),
        Value::String(reason.as_str().to_owned()),
    );
    response.insert(
        "extraction_reason".to_owned(),
        Value::String(reason.as_str().to_owned()),
    );
    if !fields.is_empty() {
        response.insert("fields".to_owned(), json!(fields));
    }
    Value::Object(response)
}

fn read_limited_file(path: &str) -> Result<Vec<u8>, String> {
    let metadata =
        std::fs::metadata(path).map_err(|_| "could not open the input file".to_owned())?;
    if !metadata.is_file() {
        return Err("the input is not a file".to_owned());
    }
    if metadata.len() > MAX_EXTRACTION_INPUT_BYTES {
        return Err("the file exceeds the intake limit".to_owned());
    }
    let file = std::fs::File::open(path).map_err(|_| "could not open the input file".to_owned())?;
    let mut bytes = Vec::new();
    file.take(MAX_EXTRACTION_INPUT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "could not read the input file".to_owned())?;
    if bytes.len() as u64 > MAX_EXTRACTION_INPUT_BYTES {
        return Err("the file exceeds the intake limit".to_owned());
    }
    Ok(bytes)
}

fn same_file(left: &str, right: &str) -> bool {
    if left == right {
        return true;
    }
    if let (Some(a), Some(b)) = (
        normalized_path(Path::new(left)),
        normalized_path(Path::new(right)),
    ) && a == b
    {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let (Ok(a), Ok(b)) = (std::fs::metadata(left), std::fs::metadata(right)) {
            return a.dev() == b.dev() && a.ino() == b.ino();
        }
    }
    false
}

fn normalized_path(path: &Path) -> Option<PathBuf> {
    if let Ok(canonical) = path.canonicalize() {
        return Some(canonical);
    }
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let name = path.file_name()?;
    Some(parent.canonicalize().ok()?.join(name))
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
