use std::io::{Cursor, Read};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use poph_types::OrgId;

use crate::config::FileConfig;
use crate::error::FileError;
use crate::extraction::{ExtractionFailure, MAX_EXTRACTION_INPUT_BYTES};
use crate::file_type::MediaKind;
use crate::readers::Reason;
use crate::receiving::{StoredFile, display_name, store_path_with_kind, store_with_kind};
use crate::vision_image::PreparedImage;

const CHECK_INTERVAL: Duration = Duration::from_millis(5);

static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

pub fn store_gif_video(
    config: &FileConfig,
    org: OrgId,
    name: &str,
    path: &Path,
) -> Result<StoredFile, FileError> {
    config.validate()?;
    if let Ok(prepared) = extract_first_frame_gif(config, path) {
        let gif_name = gif_name(name);
        return store_with_kind(
            config,
            org,
            &gif_name,
            Some(MediaKind::Image),
            Cursor::new(prepared.bytes),
        );
    }
    store_path_with_kind(config, org, name, Some(MediaKind::Video), path)
}

pub fn extract_first_frame_gif(
    config: &FileConfig,
    input: &Path,
) -> Result<PreparedImage, ExtractionFailure> {
    let metadata = std::fs::metadata(input).map_err(|error| {
        ExtractionFailure::new(
            Reason::Damaged,
            format!("could not read the video input ({})", error.kind()),
        )
    })?;
    if !metadata.is_file() {
        return Err(ExtractionFailure::new(
            Reason::Damaged,
            "the video input is not a file",
        ));
    }
    if metadata.len() > MAX_EXTRACTION_INPUT_BYTES {
        return Err(ExtractionFailure::new(
            Reason::TooLarge,
            "the file exceeds the intake limit",
        ));
    }
    let program = config.effective_extractor_path().map_err(|error| {
        ExtractionFailure::new(
            Reason::Unsupported,
            format!("file reading program unavailable: {error}"),
        )
    })?;
    if !program.is_file() {
        return Err(ExtractionFailure::new(
            Reason::Unsupported,
            "the poph-extractor program is not next to poph; run the build of the poph-files crate",
        ));
    }
    let stamp = format!(
        "{}-{:?}-{}",
        std::process::id(),
        std::thread::current().id(),
        TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed)
    );
    let output = std::env::temp_dir().join(format!("poph-gif-frame-{stamp}"));
    let _ = std::fs::remove_file(&output);
    let mut child = match Command::new(&program)
        .arg("prepare-image")
        .arg("gif")
        .arg(config.extraction_memory_bytes.to_string())
        .arg(input)
        .arg(&output)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(child) => child,
        Err(error) => {
            return Err(ExtractionFailure::new(
                Reason::Unsupported,
                format!("could not start the reader ({})", error.kind()),
            ));
        }
    };
    let start = Instant::now();
    let mut finished = false;
    while start.elapsed() < config.extraction_time {
        match child.try_wait() {
            Ok(Some(_)) => {
                finished = true;
                break;
            }
            Ok(None) => std::thread::sleep(CHECK_INTERVAL),
            Err(_) => break,
        }
    }
    if !finished {
        let _ = child.kill();
        let _ = child.wait();
        let _ = std::fs::remove_file(&output);
        return Err(ExtractionFailure::new(
            Reason::Timeout,
            format!(
                "reading the file took longer than {} s and was interrupted",
                config.extraction_time.as_secs_f64()
            ),
        ));
    }
    let mut stdout = Vec::new();
    if let Some(pipe) = child.stdout.take() {
        let _ = pipe.take(64 * 1024).read_to_end(&mut stdout);
    }
    let value: serde_json::Value =
        serde_json::from_slice(&stdout).unwrap_or(serde_json::Value::Null);
    if value.get("ok").and_then(serde_json::Value::as_bool) != Some(true) {
        let reason = value
            .get("extraction_reason")
            .and_then(serde_json::Value::as_str)
            .and_then(Reason::parse)
            .unwrap_or(Reason::Damaged);
        let message = value
            .get("error")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("the reader returned an invalid response")
            .to_owned();
        let _ = std::fs::remove_file(&output);
        return Err(ExtractionFailure::new(reason, message));
    }
    let bytes = match std::fs::read(&output) {
        Ok(bytes) if !bytes.is_empty() => bytes,
        _ => {
            let _ = std::fs::remove_file(&output);
            return Err(ExtractionFailure::new(
                Reason::Damaged,
                "the reader returned no image",
            ));
        }
    };
    let _ = std::fs::remove_file(&output);
    Ok(PreparedImage {
        bytes,
        width: value
            .get("width")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0) as u32,
        height: value
            .get("height")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0) as u32,
        mime_type: "image/gif",
    })
}

fn gif_name(name: &str) -> String {
    let clean = display_name(name);
    match clean.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => format!("{stem}.gif"),
        _ => format!("{clean}.gif"),
    }
}
