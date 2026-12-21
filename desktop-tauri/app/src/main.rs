use std::{
    env,
    fs::OpenOptions,
    io::Write,
    path::PathBuf,
    sync::OnceLock,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde_json::{Value, json};
use tauri::Url;
use tauri::{Manager, Webview, WebviewUrl, WebviewWindowBuilder, ipc::CapabilityBuilder};

const INIT_SCRIPT: &str = r#"
(() => {
  const invoke = (command) => {
    const internals = window.__TAURI_INTERNALS__;
    if (!internals || typeof internals.invoke !== "function") {
      return Promise.reject(new Error("tauri internals unavailable"));
    }
    return internals.invoke(command);
  };
  const host = Object.freeze({
    version: 2,
    isSupported: () => invoke("console_host_is_supported"),
    ping: () => invoke("console_host_ping"),
  });
  Object.defineProperty(window, "consoleHost", {
    value: host,
    enumerable: true,
    configurable: false,
    writable: false,
  });
})();
"#;

const TRACE_SCRIPT: &str = r#"
(() => {
  const state = { streamsOpened: 0, streamsClosed: 0, streams: [] };
  window.__spikeTrace = state;
  const originalFetch = window.fetch.bind(window);
  window.fetch = function (...args) {
    const responsePromise = originalFetch(...args);
    try {
      const input = args[0];
      const init = args[1] || {};
      const url = typeof input === "string" ? input : (input && input.url) || "";
      let accept = "";
      if (init.headers instanceof Headers) {
        accept = init.headers.get("accept") || "";
      } else if (init.headers && typeof init.headers === "object") {
        accept = init.headers.accept || init.headers.Accept || "";
      }
      if (String(accept).toLowerCase().includes("text/event-stream")) {
        const entry = { url, startedAt: Date.now(), closedAt: null, status: null, bytes: 0, chunks: 0 };
        state.streams.push(entry);
        state.streamsOpened += 1;
        responsePromise.then((response) => {
          entry.status = response.status;
          try {
            const clone = response.clone();
            if (clone.body && typeof clone.body.getReader === "function") {
              const reader = clone.body.getReader();
              const pump = () => {
                reader.read().then((chunk) => {
                  if (chunk.done) {
                    entry.closedAt = Date.now();
                    state.streamsClosed += 1;
                    return;
                  }
                  entry.chunks += 1;
                  if (chunk.value && typeof chunk.value.length === "number") {
                    entry.bytes += chunk.value.length;
                  }
                  pump();
                }, (error) => {
                  entry.closedAt = Date.now();
                  entry.error = String(error);
                  state.streamsClosed += 1;
                });
              };
              pump();
            }
          } catch (error) {
            entry.error = String(error);
          }
        }, (error) => {
          entry.closedAt = Date.now();
          entry.error = String(error);
        });
      }
    } catch (error) {
      state.wrapError = String(error);
    }
    return responsePromise;
  };
})();
"#;

static LOG_PATH: OnceLock<PathBuf> = OnceLock::new();

#[derive(Clone, Copy)]
enum TitleMode {
    Direct,
    Deferred,
}

impl TitleMode {
    fn as_str(self) -> &'static str {
        match self {
            Self::Direct => "direct",
            Self::Deferred => "deferred",
        }
    }
}

struct Options {
    url: String,
    cap_origin: Option<String>,
    log: Option<PathBuf>,
    title_mode: TitleMode,
    notify_tag: Option<String>,
    notify_exit_on_action: bool,
    exit_after_ms: Option<u64>,
    trace_fetch: bool,
}

fn parse_args() -> Options {
    let mut options = Options {
        url: "http://127.0.0.1:18491/".to_string(),
        cap_origin: None,
        log: None,
        title_mode: TitleMode::Deferred,
        notify_tag: None,
        notify_exit_on_action: false,
        exit_after_ms: None,
        trace_fetch: false,
    };
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--url" => {
                if let Some(value) = args.next() {
                    options.url = value;
                }
            }
            "--cap-origin" => options.cap_origin = args.next(),
            "--log" => options.log = args.next().map(PathBuf::from),
            "--title-mode" => {
                options.title_mode = match args.next().as_deref() {
                    Some("direct") => TitleMode::Direct,
                    _ => TitleMode::Deferred,
                };
            }
            "--notify-probe" => {
                options.notify_tag = Some(args.next().unwrap_or_else(|| "spike".to_string()))
            }
            "--notify-exit-on-action" => options.notify_exit_on_action = true,
            "--exit-after-ms" => {
                options.exit_after_ms = args.next().and_then(|value| value.parse().ok())
            }
            "--trace-fetch" => options.trace_fetch = true,
            _ => {}
        }
    }
    options
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn log_event(event: &str, fields: Value) {
    let Some(path) = LOG_PATH.get() else {
        return;
    };
    let mut map = serde_json::Map::new();
    map.insert("ts_ms".to_string(), json!(now_ms()));
    map.insert("event".to_string(), json!(event));
    if let Value::Object(extra) = fields {
        for (key, value) in extra {
            map.insert(key, value);
        }
    }
    let line = Value::Object(map).to_string();
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{line}");
    }
}

#[tauri::command]
fn console_host_is_supported() -> bool {
    log_event("is_supported_called", json!({}));
    true
}

#[tauri::command]
fn console_host_ping(webview: Webview) -> Result<Value, String> {
    let url = webview.url().map(|url| url.to_string()).unwrap_or_default();
    let origin = webview
        .url()
        .map(|url| url.origin().ascii_serialization())
        .unwrap_or_default();
    log_event(
        "ping_called",
        json!({"url": url, "origin": origin, "label": webview.label()}),
    );
    Ok(json!({
        "ok": true,
        "kind": "object",
        "origin": origin,
        "url": url,
        "values": [1, 2, 3],
        "nested": {"answer": "pong", "version": 2},
    }))
}

fn spawn_notify_probe(tag: String, app_handle: tauri::AppHandle, exit_on_action: bool) {
    thread::spawn(move || {
        let mut notification = notify_rust::Notification::new();
        notification
            .summary("POP Harness (Tauri) spike")
            .body(&format!("TAU-02 notification probe {tag}"))
            .appname("POP Harness (Tauri)")
            .icon("dialog-information")
            .action("default", "Open")
            .timeout(notify_rust::Timeout::Milliseconds(30000));
        match notification.show() {
            Ok(handle) => {
                log_event("notify_shown", json!({"tag": tag, "id": handle.id()}));
                let tag_for_wait = tag.clone();
                handle.wait_for_action(move |action| {
                    log_event(
                        "notify_action",
                        json!({"tag": tag_for_wait, "action": action}),
                    );
                });
                log_event("notify_wait_done", json!({"tag": tag}));
                if exit_on_action {
                    app_handle.exit(0);
                }
            }
            Err(error) => {
                log_event(
                    "notify_error",
                    json!({"tag": tag, "error": error.to_string()}),
                );
            }
        }
    });
}

fn main() {
    let options = parse_args();
    if let Some(path) = &options.log {
        let _ = LOG_PATH.set(path.clone());
    }
    let page_url = Url::parse(&options.url).expect("invalid --url");
    let allowed_origin = options
        .cap_origin
        .clone()
        .unwrap_or_else(|| page_url.origin().ascii_serialization());
    let capability_url = format!("{}/*", allowed_origin.trim_end_matches('/'));
    let title_mode = options.title_mode;
    let notify_tag = options.notify_tag.clone();
    let notify_exit = options.notify_exit_on_action;
    let exit_after_ms = options.exit_after_ms;
    let trace_fetch = options.trace_fetch;
    let binary = env::current_exe()
        .map(|path| path.display().to_string())
        .unwrap_or_default();

    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            console_host_is_supported,
            console_host_ping
        ])
        .setup(move |app| {
            log_event(
                "app_started",
                json!({
                    "url": options.url,
                    "cap_origin": allowed_origin,
                    "cap_pattern": capability_url,
                    "title_mode": title_mode.as_str(),
                    "binary": binary,
                    "pid": std::process::id(),
                }),
            );
            let capability = CapabilityBuilder::new("spike-remote")
                .local(false)
                .window("main")
                .webview("main")
                .remote(capability_url.clone())
                .permission("allow-console-host-is-supported")
                .permission("allow-console-host-ping");
            match app.add_capability(capability) {
                Ok(()) => log_event(
                    "capability_added",
                    json!({"identifier": "spike-remote", "remote": capability_url}),
                ),
                Err(error) => log_event("capability_error", json!({"error": error.to_string()})),
            }

            let app_handle = app.handle().clone();
            let mut builder = WebviewWindowBuilder::new(
                app.handle(),
                "main",
                WebviewUrl::External(page_url.clone()),
            )
            .title("POP Harness (Tauri)")
            .inner_size(1440.0, 900.0)
            .min_inner_size(960.0, 640.0)
            .initialization_script(INIT_SCRIPT)
            .on_document_title_changed(move |window, title| {
                log_event(
                    "title_changed",
                    json!({"title": title, "mode": title_mode.as_str()}),
                );
                match title_mode {
                    TitleMode::Direct => {
                        let result = window.set_title(&title);
                        log_event(
                            "title_set",
                            json!({
                                "title": title,
                                "mode": "direct",
                                "ok": result.is_ok(),
                                "error": result.err().map(|error| error.to_string()),
                            }),
                        );
                    }
                    TitleMode::Deferred => {
                        let handle = app_handle.clone();
                        let title_for_set = title.clone();
                        let scheduled = handle.run_on_main_thread(move || {
                            let result = window.set_title(&title_for_set);
                            log_event(
                                "title_set",
                                json!({
                                    "title": title_for_set,
                                    "mode": "deferred",
                                    "ok": result.is_ok(),
                                    "error": result.err().map(|error| error.to_string()),
                                }),
                            );
                        });
                        log_event(
                            "title_scheduled",
                            json!({
                                "title": title,
                                "ok": scheduled.is_ok(),
                                "error": scheduled.err().map(|error| error.to_string()),
                            }),
                        );
                    }
                }
            });
            if trace_fetch {
                builder = builder.initialization_script(TRACE_SCRIPT);
            }
            let window = builder.build()?;
            log_event("window_built", json!({"label": window.label()}));

            if let Some(tag) = notify_tag {
                spawn_notify_probe(tag, app.handle().clone(), notify_exit);
            }
            if let Some(ms) = exit_after_ms {
                let handle = app.handle().clone();
                thread::spawn(move || {
                    thread::sleep(Duration::from_millis(ms));
                    log_event("exit_timer", json!({"ms": ms}));
                    handle.exit(0);
                });
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
