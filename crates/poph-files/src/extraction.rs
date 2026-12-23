use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::config::FileConfig;
use crate::error::FileError;
pub use crate::readers::DEFAULT_CHARACTER_LIMIT;
use crate::readers::Reason;

const MAX_OUTPUT_BYTES: u64 = 4 * 1024 * 1024;
const CHECK_INTERVAL: Duration = Duration::from_millis(5);

pub const MAX_EXTRACTION_INPUT_BYTES: u64 = 50 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Extracted {
    pub text: String,
    pub characters: usize,
    pub peak_memory_kb: Option<u64>,
    pub duration_ms: Option<u64>,
    pub extraction_reason: Option<String>,
    pub extraction_truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractionFailure {
    pub reason: Reason,
    pub message: String,
}

impl ExtractionFailure {
    pub fn new(reason: Reason, message: impl Into<String>) -> Self {
        Self {
            reason,
            message: message.into(),
        }
    }

    pub fn reason_code(&self) -> &'static str {
        self.reason.as_str()
    }

    pub fn into_file_error(self, limit_seconds: f64) -> FileError {
        match self.reason {
            Reason::Timeout => FileError::Time { limit_seconds },
            _ => FileError::Reading(self.message),
        }
    }
}

impl std::fmt::Display for ExtractionFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for ExtractionFailure {}

pub fn extrair(config: &FileConfig, format: &str, bytes: &[u8]) -> Result<Extracted, FileError> {
    let program = config.effective_extractor_path()?;
    if !program.is_file() {
        return Err(FileError::Extractor(
            "the poph-extractor program is not next to poph; run the build of the poph-files crate"
                .to_owned(),
        ));
    }
    let limit_seconds = config.extraction_time.as_secs_f64();
    extract_with_reason(config, format, bytes)
        .map_err(|failure| failure.into_file_error(limit_seconds))
}

pub fn extract_with_reason(
    config: &FileConfig,
    format: &str,
    bytes: &[u8],
) -> Result<Extracted, ExtractionFailure> {
    if bytes.len() as u64 > MAX_EXTRACTION_INPUT_BYTES {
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

    let mut child = Command::new(&program)
        .arg(format)
        .arg(config.character_limit.to_string())
        .arg(config.extraction_memory_bytes.to_string())
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| {
            ExtractionFailure::new(
                Reason::Unsupported,
                format!("could not start the reader ({})", error.kind()),
            )
        })?;

    let mut input = child.stdin.take();
    let mut pipe_output = child.stdout.take();
    let deadline = config.extraction_time;
    let (output, state) = thread::scope(|scope| {
        let writing = scope.spawn(move || {
            if let Some(mut pipe) = input.take() {
                let _ = pipe.write_all(bytes);
            }
        });
        let reading = scope.spawn(move || {
            let mut buffer = Vec::new();
            if let Some(pipe) = pipe_output.as_mut() {
                let _ = pipe.take(MAX_OUTPUT_BYTES + 1).read_to_end(&mut buffer);
            }
            buffer
        });

        let start = Instant::now();
        let state = loop {
            match child.try_wait() {
                Ok(Some(state)) => break Some(state),
                Ok(None) => {
                    if start.elapsed() >= deadline {
                        let _ = child.kill();
                        let _ = child.wait();
                        break None;
                    }
                    thread::sleep(CHECK_INTERVAL);
                }
                Err(_) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
            }
        };

        let _ = writing.join();
        let output = reading.join().unwrap_or_default();
        (output, state)
    });

    let Some(state) = state else {
        return Err(ExtractionFailure::new(
            Reason::Timeout,
            format!(
                "reading the file took longer than {} s and was interrupted",
                deadline.as_secs_f64()
            ),
        ));
    };
    if !state.success() {
        return Err(ExtractionFailure::new(
            Reason::Damaged,
            "the reader stopped before finishing (file too heavy, corrupted or protected)",
        ));
    }
    if output.len() as u64 > MAX_OUTPUT_BYTES {
        return Err(ExtractionFailure::new(
            Reason::TooLarge,
            "the reading result exceeded the output limit",
        ));
    }
    parse_output(&output)
}

fn parse_output(output: &[u8]) -> Result<Extracted, ExtractionFailure> {
    let value: Value = serde_json::from_slice(output).map_err(|_| {
        ExtractionFailure::new(Reason::Damaged, "the reader returned an invalid response")
    })?;
    if value.get("ok").and_then(Value::as_bool) != Some(true) {
        let reason = value
            .get("extraction_reason")
            .and_then(Value::as_str)
            .and_then(Reason::parse)
            .unwrap_or(Reason::Damaged);
        let message = value
            .get("error")
            .or_else(|| value.get("erro"))
            .and_then(Value::as_str)
            .unwrap_or("error not reported by the reader");
        return Err(ExtractionFailure::new(reason, message.to_owned()));
    }
    let text = value
        .get("text")
        .and_then(Value::as_str)
        .ok_or_else(|| ExtractionFailure::new(Reason::Damaged, "the reader returned no text"))?
        .to_owned();
    let characters = value
        .get("characters")
        .or_else(|| value.get("caracteres"))
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;
    let extraction_truncated = value
        .get("extraction_truncated")
        .or_else(|| value.get("truncated"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let extraction_reason = value
        .get("extraction_reason")
        .and_then(Value::as_str)
        .and_then(Reason::parse)
        .map(|reason| reason.as_str().to_owned());
    let peak_memory_kb = value
        .get("peak_memory_kb")
        .or_else(|| value.get("pico_memoria_kb"))
        .and_then(Value::as_u64);
    let duration_ms = value.get("duration_ms").and_then(Value::as_u64);
    Ok(Extracted {
        text,
        characters,
        peak_memory_kb,
        duration_ms,
        extraction_reason,
        extraction_truncated,
    })
}
