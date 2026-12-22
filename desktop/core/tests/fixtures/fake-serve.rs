use poph_desktop_tauri_core::local::now_epoch_ms;
use serde_json::{Map, Value, json};
use std::env;
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;
use std::process;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

struct RuntimeState {
    trace_path: String,
    mode: String,
    crash_after_ms: u64,
    should_crash_once: bool,
    saw_health: AtomicBool,
    saw_config: AtomicBool,
    crash_scheduled: AtomicBool,
    stopped: AtomicBool,
}

fn trace(trace_path: &str, event: &str, detail: Option<Value>) {
    if trace_path.is_empty() {
        return;
    }
    if let Some(parent) = Path::new(trace_path).parent() {
        let mut builder = DirBuilder::new();
        builder.recursive(true);
        let _ = builder.create(parent);
    }
    let mut record = Map::new();
    record.insert("at".to_string(), json!(now_epoch_ms()));
    record.insert("pid".to_string(), json!(process::id()));
    record.insert("event".to_string(), json!(event));
    if let Some(Value::Object(extra)) = detail {
        for (key, value) in extra {
            record.insert(key, value);
        }
    }
    let text = serde_json::to_string(&Value::Object(record)).unwrap_or_else(|_| "{}".to_string());
    let mut options = OpenOptions::new();
    options.append(true).create(true);
    if let Ok(mut file) = options.open(trace_path) {
        let _ = file.write_all(format!("{text}\n").as_bytes());
    }
}

fn emit_stdout(text: &str) {
    let stdout = std::io::stdout();
    let mut lock = stdout.lock();
    let _ = lock.write_all(text.as_bytes());
    let _ = lock.flush();
}

fn read_config_port(args: &[String]) -> Option<u16> {
    let index = args.iter().position(|arg| arg == "--config")?;
    let config_path = args.get(index + 1)?;
    let text = fs::read_to_string(config_path).ok()?;
    let mut section = String::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            section = trimmed[1..trimmed.len() - 1].to_string();
            continue;
        }
        if section != "server" {
            continue;
        }
        let Some(rest) = trimmed.strip_prefix("port") else {
            continue;
        };
        let Some(value) = rest.trim_start().strip_prefix('=') else {
            continue;
        };
        let value = value.trim();
        if !value.is_empty() && value.chars().all(|ch| ch.is_ascii_digit()) {
            return value.parse::<u16>().ok();
        }
    }
    None
}

fn reason_phrase(status: u16) -> &'static str {
    match status {
        200 => "OK",
        404 => "Not Found",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "OK",
    }
}

fn shutdown(state: &Arc<RuntimeState>, code: i32) -> ! {
    if !state.stopped.swap(true, Ordering::SeqCst) {
        trace(&state.trace_path, "shutdown", Some(json!({"code": code})));
    }
    process::exit(code);
}

fn schedule_crash(state: &Arc<RuntimeState>) {
    if state.crash_scheduled.swap(true, Ordering::SeqCst) {
        return;
    }
    let delay = if state.should_crash_once {
        if state.crash_after_ms > 0 {
            state.crash_after_ms
        } else {
            25
        }
    } else if state.crash_after_ms > 0 {
        state.crash_after_ms
    } else {
        return;
    };
    let state = state.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(delay)).await;
        trace(&state.trace_path, "crash", None);
        eprintln!("simulated crash");
        process::exit(1);
    });
}

async fn handle_connection(mut stream: TcpStream, state: Arc<RuntimeState>) {
    let mut request: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        match stream.read(&mut chunk).await {
            Ok(0) => break,
            Ok(count) => {
                request.extend_from_slice(&chunk[..count]);
                if request.windows(4).any(|window| window == b"\r\n\r\n")
                    || request.len() > 16 * 1024
                {
                    break;
                }
            }
            Err(_) => return,
        }
    }
    let text = String::from_utf8_lossy(&request);
    let first_line = text.lines().next().unwrap_or("");
    let path = first_line.split_whitespace().nth(1).unwrap_or("");
    let (status, content_type, body) = if path == "/healthz" {
        if !state.saw_health.swap(true, Ordering::SeqCst) {
            trace(&state.trace_path, "health-request", None);
        }
        if state.mode == "health-fail" {
            (503u16, "text/plain", "unavailable\n".to_string())
        } else {
            (
                200u16,
                "application/json",
                "{\"status\":\"ok\"}".to_string(),
            )
        }
    } else if path == "/admin/v1/ui-config" {
        if !state.saw_config.swap(true, Ordering::SeqCst) {
            trace(&state.trace_path, "ui-config-request", None);
        }
        if state.mode == "ui-config-fail" {
            (500u16, "text/plain", "broken\n".to_string())
        } else {
            schedule_crash(&state);
            (
                200u16,
                "application/json",
                "{\"product_name\":\"POP Harness\",\"login_url\":\"\"}".to_string(),
            )
        }
    } else {
        (404u16, "text/plain", "not found\n".to_string())
    };
    let response = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        reason_phrase(status),
        body.len()
    );
    let _ = stream.write_all(response.as_bytes()).await;
    let _ = stream.shutdown().await;
}

async fn async_main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "--version") {
        if env::var("FAKE_SERVE_VERSION_FAIL").ok().as_deref() == Some("1") {
            eprintln!("version check failed");
            process::exit(1);
        }
        let text = env::var("FAKE_SERVE_VERSION_TEXT").unwrap_or_else(|_| "poph 9.9.9".to_string());
        emit_stdout(&format!("{text}\n"));
        process::exit(0);
    }
    let trace_path = env::var("FAKE_SERVE_TRACE").unwrap_or_default();
    trace(&trace_path, "start", Some(json!({"args": args})));
    let env_port = env::var("FAKE_SERVE_PORT").ok();
    let parsed_env_port = env_port
        .as_deref()
        .and_then(|value| value.parse::<u16>().ok());
    let config_port = read_config_port(&args);
    let port = parsed_env_port.or(config_port).unwrap_or(0);
    trace(
        &trace_path,
        "port",
        Some(json!({
            "env": env_port,
            "parsed_env": parsed_env_port,
            "config": config_port,
            "chosen": port,
        })),
    );
    let panic_trace_path = trace_path.clone();
    std::panic::set_hook(Box::new(move |info| {
        trace(
            &panic_trace_path,
            "panic",
            Some(json!({"message": info.to_string()})),
        );
        eprintln!("{info}");
    }));
    let mode = env::var("FAKE_SERVE_MODE").unwrap_or_else(|_| "normal".to_string());
    if mode == "port-busy" || env::var("FAKE_SERVE_PORT_BUSY").ok().as_deref() == Some("1") {
        trace(&trace_path, "port-busy", None);
        eprintln!("could not open 127.0.0.1:{port}: Address already in use (os error 98)");
        process::exit(1);
    }
    let crash_once_file = env::var("FAKE_SERVE_CRASH_ONCE_FILE").unwrap_or_default();
    let mut should_crash_once = false;
    if !crash_once_file.is_empty() && !Path::new(&crash_once_file).exists() {
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        if let Ok(mut file) = options.open(&crash_once_file) {
            let _ = file.write_all(b"crashed\n");
        }
        should_crash_once = true;
    }
    let crash_after_ms = env::var("FAKE_SERVE_CRASH_AFTER_MS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(0);
    let state = Arc::new(RuntimeState {
        trace_path,
        mode,
        crash_after_ms,
        should_crash_once,
        saw_health: AtomicBool::new(false),
        saw_config: AtomicBool::new(false),
        crash_scheduled: AtomicBool::new(false),
        stopped: AtomicBool::new(false),
    });
    let listener = match TcpListener::bind(("127.0.0.1", port)).await {
        Ok(listener) => listener,
        Err(error) => {
            trace(
                &state.trace_path,
                "listen-error",
                Some(json!({"port": port, "message": error.to_string()})),
            );
            eprintln!("listen error: {error}");
            process::exit(1);
        }
    };
    let actual_port = listener
        .local_addr()
        .map(|address| address.port())
        .unwrap_or(port);
    trace(
        &state.trace_path,
        "listen",
        Some(json!({"port": actual_port})),
    );
    emit_stdout(&format!("listening on http://127.0.0.1:{actual_port}\n"));
    let repeat_lines = env::var("FAKE_SERVE_LOG_LINES")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    let pad = "p".repeat(
        env::var("FAKE_SERVE_PAD")
            .ok()
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(0),
    );
    for index in 0..repeat_lines {
        emit_stdout(&format!("log line {index} {pad}\n"));
    }
    emit_stdout("Authorization: Bearer fake-token-abcdef0123456789\n");
    emit_stdout("api_key=fake-api-key-112233445566\n");
    emit_stdout(&format!(
        "token={}\n",
        env::var("POPH_DESKTOP_LLM_KEY").unwrap_or_else(|_| "missing-llm-key".to_string())
    ));
    emit_stdout(&format!(
        "secret={}\n",
        env::var("FAKE_SERVE_SECRET").unwrap_or_else(|_| "missing-shared-secret".to_string())
    ));
    let stdin_state = state.clone();
    std::thread::spawn(move || {
        trace(&stdin_state.trace_path, "stdin-start", None);
        let stdin = std::io::stdin();
        let mut handle = stdin.lock();
        let mut buffer = [0u8; 64];
        loop {
            match handle.read(&mut buffer) {
                Ok(0) => {
                    trace(
                        &stdin_state.trace_path,
                        "stdin-eof",
                        Some(json!({"kind": "closed"})),
                    );
                    if env::var("FAKE_SERVE_IGNORE_STDIN_EOF").ok().as_deref() == Some("1") {
                        return;
                    }
                    shutdown(&stdin_state, 0);
                }
                Ok(_) => {}
                Err(error) => {
                    trace(
                        &stdin_state.trace_path,
                        "stdin-eof",
                        Some(json!({"kind": "error", "message": error.to_string()})),
                    );
                    if env::var("FAKE_SERVE_IGNORE_STDIN_EOF").ok().as_deref() == Some("1") {
                        return;
                    }
                    shutdown(&stdin_state, 0);
                }
            }
        }
    });
    #[cfg(unix)]
    {
        let interrupt_state = state.clone();
        tokio::spawn(async move {
            let Ok(mut signal) =
                tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt())
            else {
                return;
            };
            while signal.recv().await.is_some() {
                trace(&interrupt_state.trace_path, "SIGINT", None);
                if env::var("FAKE_SERVE_IGNORE_SIGINT").ok().as_deref() == Some("1") {
                    continue;
                }
                shutdown(&interrupt_state, 0);
            }
        });
        let terminate_state = state.clone();
        tokio::spawn(async move {
            let Ok(mut signal) =
                tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            else {
                return;
            };
            while signal.recv().await.is_some() {
                trace(&terminate_state.trace_path, "SIGTERM", None);
                if env::var("FAKE_SERVE_IGNORE_SIGTERM").ok().as_deref() == Some("1") {
                    continue;
                }
                shutdown(&terminate_state, 0);
            }
        });
    }
    while let Ok((stream, _)) = listener.accept().await {
        let connection_state = state.clone();
        tokio::spawn(async move {
            handle_connection(stream, connection_state).await;
        });
    }
}

fn main() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    runtime.block_on(async_main());
}
