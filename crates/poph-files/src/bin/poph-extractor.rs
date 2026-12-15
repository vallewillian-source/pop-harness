use std::io::{Read, Write};
use std::time::Instant;

use poph_files::extraction::MAX_EXTRACTION_INPUT_BYTES;
use poph_files::isolation::limit_memory;
use poph_files::readers::read;
use serde_json::json;

const MAX_INPUT_SIZE: u64 = MAX_EXTRACTION_INPUT_BYTES + 1;

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let response = match run(&arguments) {
        Ok(value) => value,
        Err(reason) => json!({ "ok": false, "erro": reason }),
    };
    let mut output = std::io::stdout().lock();
    let _ = writeln!(output, "{response}");
    let _ = output.flush();
}

fn run(arguments: &[String]) -> Result<serde_json::Value, String> {
    let [format, character_limit, memory_cap] = arguments else {
        return Err("usage: poph-extractor <format> <character_limit> <memory_cap>".to_owned());
    };
    let character_limit: usize = character_limit
        .parse()
        .map_err(|_| "invalid character limit".to_owned())?;
    let memory_cap: u64 = memory_cap
        .parse()
        .map_err(|_| "invalid memory cap".to_owned())?;

    limit_memory(memory_cap)?;

    let mut bytes = Vec::new();
    std::io::stdin()
        .take(MAX_INPUT_SIZE)
        .read_to_end(&mut bytes)
        .map_err(|_| "could not read the file from the input".to_owned())?;
    if bytes.len() as u64 >= MAX_INPUT_SIZE {
        return Err("the file exceeds the intake limit".to_owned());
    }

    let start = Instant::now();
    let loaded = read(format, &bytes, character_limit)?;
    let duration_ms = start.elapsed().as_millis() as u64;

    Ok(json!({
        "ok": true,
        "text": loaded.text,
        "caracteres": loaded.characters,
        "pico_memoria_kb": peak_memory_kb(),
        "duration_ms": duration_ms,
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
