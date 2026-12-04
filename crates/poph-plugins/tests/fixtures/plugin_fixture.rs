use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

const PROTOCOL: u32 = 1;

fn main() {
    let mut input = std::io::stdin().lock();
    let mut line = String::new();
    if input.read_line(&mut line).unwrap_or(0) == 0 {
        std::process::exit(2);
    }
    let handshake: Value = match serde_json::from_str(&line) {
        Ok(value) => value,
        Err(_) => std::process::exit(2),
    };
    let config = handshake.get("config").cloned().unwrap_or(Value::Null);
    let mode = config
        .get("mode")
        .and_then(Value::as_str)
        .unwrap_or("normal")
        .to_owned();
    let dump = config
        .get("dump_dir")
        .and_then(Value::as_str)
        .map(PathBuf::from);

    if let Some(dir) = &dump {
        record_environment(dir, &handshake);
    }

    if mode == "hang_on_handshake" {
        hang();
    }

    let protocol = if mode == "wrong_protocol" {
        PROTOCOL + 998
    } else {
        PROTOCOL
    };
    respond(json!({
        "type": "handshake_ok",
        "protocol": protocol,
        "manifest": manifest(&mode),
    }));

    if mode == "crashes_after_handshake" {
        std::process::exit(3);
    }

    if mode == "junk" {
        println!("this is not json");
        println!("{}", "x".repeat(2 * 1024 * 1024));
        flush();
    }

    if config
        .get("emit_event")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        let integration = handshake.get("integration").cloned().unwrap_or(Value::Null);
        respond(json!({
            "type": "event",
            "event": {
                "integration": integration,
                "external_id": text_or(&config, "external_id", "msg-fixture-1"),
                "peer": text_or(&config, "peer", "5511900000000"),
                "text": text_or(&config, "text", "hello from the fixture plugin"),
                "attachments": [],
                "occurred_at": 1_795_140_000_000i64,
            }
        }));
    }
    if let Some(state) = config.get("emit_state").and_then(Value::as_str) {
        respond(json!({"type": "state", "state": {"state": state}}));
    }

    for line in input.lines() {
        let Ok(message) = line else { break };
        let Ok(request) = serde_json::from_str::<Value>(&message) else {
            continue;
        };
        match request.get("type").and_then(Value::as_str) {
            Some("command") => {
                if let Some(dir) = &dump {
                    append_line(dir.join("commands.jsonl"), &message);
                }
                if mode == "hang_on_command" {
                    continue;
                }
                if mode == "hang_on_first_command" {
                    let Some(dir) = &dump else {
                        continue;
                    };
                    let marker = dir.join("stuck-once");
                    if !marker.exists() {
                        let _ = std::fs::write(&marker, b"1");
                        continue;
                    }
                }
                if mode == "crashes_on_every_command" {
                    std::process::exit(5);
                }
                if mode == "crashes_on_first_command" {
                    let Some(dir) = &dump else {
                        std::process::exit(4);
                    };
                    let marker = dir.join("crashed-once");
                    if !marker.exists() {
                        let _ = std::fs::write(&marker, b"1");
                        std::process::exit(4);
                    }
                }
                respond(json!({
                    "type": "result",
                    "id": request.get("id").cloned().unwrap_or(Value::Null),
                    "ok": true,
                }));
            }
            Some("health") => {
                respond(json!({
                    "type": "health",
                    "id": request.get("id").cloned().unwrap_or(Value::Null),
                    "health": {"ok": true, "detail": "fixture"},
                }));
            }
            Some("shutdown") => {
                if let Some(dir) = &dump {
                    let _ = std::fs::write(dir.join("exit.txt"), b"yes");
                }
                flush();
                std::process::exit(0);
            }
            _ => {}
        }
    }
}

fn manifest(mode: &str) -> Value {
    let configuration = if mode == "invalid_manifest" {
        json!({"type": "array"})
    } else {
        json!({
            "type": "object",
            "properties": {
                "mode": {"type": "string"},
                "dump_dir": {"type": "string"},
                "emit_event": {"type": "boolean"},
                "peer": {"type": "string"},
                "text": {"type": "string"},
            }
        })
    };
    json!({
        "name": "Fixture plugin",
        "kind": "fixture",
        "version": "1.0.0",
        "protocol": PROTOCOL,
        "capabilities": {
            "text": true,
            "image_in": true,
            "file_in": true,
            "file_out": true,
            "typing": true,
            "read_receipt": false,
        },
        "limits": {
            "max_attachment_bytes": 16_777_216u64,
            "max_text_bytes": 65_536u64,
            "accepted_types": ["image/png", "application/pdf"],
        },
        "configuration": configuration,
        "secrets": {"type": "object", "properties": {"token": {"type": "string"}}},
    })
}

fn text_or(config: &Value, key: &str, fallback: &str) -> String {
    config
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or(fallback)
        .to_owned()
}

fn hang() -> ! {
    loop {
        std::thread::sleep(Duration::from_secs(3600));
    }
}

fn respond(value: Value) {
    println!("{value}");
    flush();
}

fn flush() {
    let _ = std::io::stdout().flush();
}

fn record_environment(dir: &Path, handshake: &Value) {
    let _ = std::fs::create_dir_all(dir);
    let arguments: Vec<String> = std::env::args().collect();
    let _ = std::fs::write(dir.join("args.txt"), arguments.join("\n"));
    let environment: Vec<String> = std::env::vars()
        .map(|(name, value)| format!("{name}={value}"))
        .collect();
    let _ = std::fs::write(dir.join("env.txt"), environment.join("\n"));
    let mut lines = Vec::new();
    if let Some(secrets) = handshake.get("secrets").and_then(Value::as_object) {
        for (name, value) in secrets {
            let size = value.as_str().map(str::len).unwrap_or(0);
            lines.push(format!("{name}={size}"));
        }
    }
    let _ = std::fs::write(dir.join("secrets.txt"), lines.join("\n"));
}

fn append_line(path: PathBuf, content: &str) {
    use std::io::Write as _;
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(file, "{content}");
    }
}
