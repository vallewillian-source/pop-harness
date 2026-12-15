use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::config::FileConfig;
use crate::error::FileError;

const MAX_OUTPUT_BYTES: u64 = 4 * 1024 * 1024;
const CHECK_INTERVAL: Duration = Duration::from_millis(5);

pub const MAX_EXTRACTION_INPUT_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Extracted {
    pub text: String,
    pub characters: usize,
    pub peak_memory_kb: Option<u64>,
    pub duration_ms: Option<u64>,
}

pub fn extrair(config: &FileConfig, format: &str, bytes: &[u8]) -> Result<Extracted, FileError> {
    let program = config.effective_extractor_path()?;
    if !program.is_file() {
        return Err(FileError::Extractor(
            "the poph-extractor program is not next to poph; run the build of the poph-files crate"
                .to_owned(),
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
            FileError::Extractor(format!("could not start the reader ({})", error.kind()))
        })?;

    let mut input = child.stdin.take();
    let input_copy = bytes.to_vec();
    let writing = thread::spawn(move || {
        if let Some(mut pipe) = input.take() {
            let _ = pipe.write_all(&input_copy);
        }
    });
    let mut pipe_output = child.stdout.take();
    let reading = thread::spawn(move || {
        let mut buffer = Vec::new();
        if let Some(pipe) = pipe_output.as_mut() {
            let _ = pipe.take(MAX_OUTPUT_BYTES + 1).read_to_end(&mut buffer);
        }
        buffer
    });

    let start = Instant::now();
    let deadline = config.extraction_time;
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

    let Some(state) = state else {
        return Err(FileError::Time {
            limit_seconds: deadline.as_secs_f64(),
        });
    };
    if !state.success() {
        return Err(FileError::Reading(
            "the reader stopped before finishing (file too heavy, corrupted or protected)"
                .to_owned(),
        ));
    }
    if output.len() as u64 > MAX_OUTPUT_BYTES {
        return Err(FileError::Reading(
            "the reading result exceeded the output limit".to_owned(),
        ));
    }
    parse_output(&output)
}

fn parse_output(output: &[u8]) -> Result<Extracted, FileError> {
    let value: Value = serde_json::from_slice(output)
        .map_err(|_| FileError::Reading("the reader returned an invalid response".to_owned()))?;
    if value.get("ok").and_then(Value::as_bool) != Some(true) {
        let reason = value
            .get("erro")
            .and_then(Value::as_str)
            .unwrap_or("error not reported by the reader");
        return Err(FileError::Reading(reason.to_owned()));
    }
    let text = value
        .get("text")
        .and_then(Value::as_str)
        .ok_or_else(|| FileError::Reading("the reader returned no text".to_owned()))?
        .to_owned();
    let characters = value.get("caracteres").and_then(Value::as_u64).unwrap_or(0) as usize;
    Ok(Extracted {
        text,
        characters,
        peak_memory_kb: value.get("pico_memoria_kb").and_then(Value::as_u64),
        duration_ms: value.get("duration_ms").and_then(Value::as_u64),
    })
}
