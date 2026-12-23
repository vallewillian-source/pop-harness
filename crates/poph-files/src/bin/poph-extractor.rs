use std::io::{Read, Write};
use std::time::Instant;

use poph_files::extraction::MAX_EXTRACTION_INPUT_BYTES;
use poph_files::isolation::limit_memory;
use poph_files::readers::{Failure, Reason, extract};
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

fn peak_memory_kb() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    status
        .lines()
        .find_map(|line| line.strip_prefix("VmHWM:"))
        .and_then(|value| value.split_whitespace().next())
        .and_then(|number| number.parse().ok())
}
