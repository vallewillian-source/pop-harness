use poph_desktop_tauri_core::local::now_iso_timestamp;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::env;
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

const VALUE_FLAGS: [&str; 5] = ["--config", "--org", "--name", "--slug", "--label"];

fn parse_args(argv: &[String]) -> (BTreeMap<String, String>, Vec<String>) {
    let mut flags: BTreeMap<String, String> = BTreeMap::new();
    let mut positionals: Vec<String> = Vec::new();
    let mut index = 0;
    while index < argv.len() {
        let token = &argv[index];
        if VALUE_FLAGS.contains(&token.as_str()) {
            let value = argv.get(index + 1).cloned().unwrap_or_default();
            flags.insert(token.clone(), value);
            index += 2;
        } else if token.starts_with("--") {
            flags.insert(token.clone(), "true".to_string());
            index += 1;
        } else {
            positionals.push(token.clone());
            index += 1;
        }
    }
    (flags, positionals)
}

fn command_key(positionals: &[String], flags: &BTreeMap<String, String>) -> Option<&'static str> {
    if flags.contains_key("--version") {
        return Some("version");
    }
    let group = positionals.first().map(String::as_str);
    let action = positionals.get(1).map(String::as_str);
    match (group, action) {
        (Some("doctor"), _) => Some("doctor"),
        (Some("migrate"), _) => Some("migrate"),
        (Some("model"), Some("install")) => Some("model"),
        (Some("token"), Some("global")) => Some("token"),
        (Some("org"), Some("show")) => Some("org-show"),
        (Some("org"), Some("create")) => Some("org-create"),
        (Some("org"), Some("list")) => Some("org-list"),
        (Some("department"), Some("list")) => Some("department-list"),
        (Some("department"), Some("create")) => Some("department-create"),
        _ => None,
    }
}

fn read_json(path: &Path, fallback: Value) -> Value {
    fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(fallback)
}

fn write_json(path: &Path, value: &Value) {
    if let Some(parent) = path.parent() {
        let mut builder = DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        let _ = builder.create(parent);
    }
    let mut text = serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".to_string());
    text.push('\n');
    let _ = write_file_mode(path, &text, 0o600);
}

fn write_file_mode(path: &Path, content: &str, mode: u32) -> std::io::Result<()> {
    #[cfg(not(unix))]
    let _ = mode;
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(mode);
    }
    let mut file = options.open(path)?;
    file.write_all(content.as_bytes())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
    }
    Ok(())
}

fn append_line(path: &Path, line: &str) {
    let mut options = OpenOptions::new();
    options.append(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    if let Ok(mut file) = options.open(path) {
        let _ = file.write_all(format!("{line}\n").as_bytes());
    }
}

fn random_hex(bytes: usize) -> String {
    let mut buffer = vec![0u8; bytes];
    let _ = getrandom::fill(&mut buffer);
    let mut out = String::with_capacity(bytes * 2);
    for byte in buffer {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn fail(message: &str) -> ! {
    eprintln!("{message}");
    std::process::exit(1);
}

fn main() {
    let argv: Vec<String> = env::args().skip(1).collect();
    let (flags, positionals) = parse_args(&argv);
    let raw_config = flags.get("--config").cloned().unwrap_or_else(|| {
        env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join("poph.toml")
            .to_string_lossy()
            .into_owned()
    });
    let config_path = std::path::absolute(&raw_config)
        .unwrap_or_else(|_| PathBuf::from(&raw_config))
        .to_string_lossy()
        .into_owned();
    let server_dir = Path::new(&config_path)
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    let _ = builder.create(&server_dir);
    let control_path = server_dir.join(".fake-poph-control.json");
    let state_path = server_dir.join(".fake-poph-state.json");
    let calls_path = server_dir.join(".fake-poph-calls.jsonl");
    let control = read_json(&control_path, json!({}));
    let key = command_key(&positionals, &flags);
    let cwd = env::current_dir()
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_default();
    let call_record = json!({
        "command": key,
        "args": argv,
        "cwd": cwd,
    });
    append_line(
        &calls_path,
        &serde_json::to_string(&call_record).unwrap_or_else(|_| "{}".to_string()),
    );
    let Some(key) = key else {
        fail("fake-poph: unknown command");
    };
    if let Some(delay_ms) = control
        .get("delayMs")
        .and_then(|value| value.get(key))
        .and_then(Value::as_u64)
        && delay_ms > 0
    {
        thread::sleep(Duration::from_millis(delay_ms));
    }
    let failures = control
        .get("fail")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if failures.iter().any(|item| item.as_str() == Some(key)) {
        let leak_vars = control
            .get("leakVars")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let leaked: Vec<String> = leak_vars
            .iter()
            .filter_map(Value::as_str)
            .map(|name| format!("{name}={}", env::var(name).unwrap_or_default()))
            .collect();
        let suffix = if leaked.is_empty() {
            String::new()
        } else {
            format!(" {}", leaked.join(" "))
        };
        fail(&format!("fake-poph: forced failure at {key}{suffix}"));
    }
    match key {
        "version" => {
            println!("poph 0.3.0");
        }
        "doctor" => {
            print_json(&json!({
                "report_version": 1,
                "status": "ok",
                "binary": {"name": "poph", "version": "0.3.0", "rustc": "fake"},
                "checks": [],
            }));
        }
        "migrate" => {
            print_json(&json!({
                "report_version": 1,
                "harness": {"version_before": 0, "version_after": 1},
                "rag": {"version_before": 0, "version_after": 1},
                "up_to_date": false,
            }));
        }
        "model" => {
            print_json(&json!({
                "report_version": 1,
                "directory": server_dir.join("data").join("models").to_string_lossy(),
                "files": [{"name": "model.onnx", "bytes": 0, "sha256": "fake", "status": "already_installed"}],
            }));
        }
        "token" => {
            let label = flags
                .get("--label")
                .cloned()
                .unwrap_or_else(|| "desktop".to_string());
            let value = format!("poph_gt_{}", random_hex(24));
            let hash = format!("$argon2id$v=19$m=19456,t=2,p=1$fake${}", random_hex(16));
            let config_toml = format!(
                "[admin]\nglobal_tokens = [\n  {{ label = \"{label}\", hash = \"{hash}\" }},\n]\n"
            );
            print_json(&json!({
                "report_version": 1,
                "label": label,
                "hash": hash,
                "config_toml": config_toml,
                "token_value": value,
            }));
        }
        _ => {
            let mut state = read_json(&state_path, json!({"orgs": [], "departments": []}));
            if !state.get("orgs").is_some_and(Value::is_array) {
                state["orgs"] = json!([]);
            }
            if !state.get("departments").is_some_and(Value::is_array) {
                state["departments"] = json!([]);
            }
            match key {
                "org-list" => {
                    let orgs = state["orgs"].as_array().cloned().unwrap_or_default();
                    print_json(&json!({
                        "report_version": 1,
                        "total": orgs.len(),
                        "orgs": orgs,
                    }));
                }
                "org-show" => {
                    let slug = positionals.get(2).cloned().unwrap_or_default();
                    let found = find_org(&state, &slug);
                    let Some(org) = found else {
                        fail(&format!("no org with slug `{slug}`"));
                    };
                    print_json(&json!({"report_version": 1, "org": org}));
                }
                "org-create" => {
                    let name = flags.get("--name").cloned().unwrap_or_default();
                    let slug = flags.get("--slug").cloned().unwrap_or_default();
                    if find_org(&state, &slug).is_some() {
                        fail(&format!("an org with slug `{slug}` already exists"));
                    }
                    let timestamp = now_iso_timestamp();
                    let org = json!({
                        "id": format!("01890000-0000-7000-8000-{}", random_hex(8)),
                        "name": name,
                        "slug": slug,
                        "status": "active",
                        "config": {},
                        "external_tenant_id": null,
                        "version": 1,
                        "created_at": timestamp,
                        "updated_at": timestamp,
                    });
                    if let Some(orgs) = state["orgs"].as_array_mut() {
                        orgs.push(org.clone());
                    }
                    write_json(&state_path, &state);
                    print_json(&json!({"report_version": 1, "org": org}));
                }
                "department-list" => {
                    let slug = flags.get("--org").cloned().unwrap_or_default();
                    let Some(org) = find_org(&state, &slug) else {
                        fail(&format!("no org with slug `{slug}`"));
                    };
                    let org_id = org.get("id").and_then(Value::as_str).unwrap_or("");
                    let departments: Vec<Value> = state["departments"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|item| item.get("org_id").and_then(Value::as_str) == Some(org_id))
                        .collect();
                    print_json(&json!({
                        "report_version": 1,
                        "org_id": org_id,
                        "total": departments.len(),
                        "departments": departments,
                    }));
                }
                "department-create" => {
                    let slug = flags.get("--org").cloned().unwrap_or_default();
                    let Some(org) = find_org(&state, &slug) else {
                        fail(&format!("no org with slug `{slug}`"));
                    };
                    let org_id = org
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let name = flags.get("--name").cloned().unwrap_or_default();
                    let lowered = name.to_lowercase();
                    let duplicate = state["departments"]
                        .as_array()
                        .map(|items| {
                            items.iter().any(|item| {
                                item.get("org_id").and_then(Value::as_str) == Some(org_id.as_str())
                                    && item
                                        .get("name")
                                        .and_then(Value::as_str)
                                        .is_some_and(|other| other.to_lowercase() == lowered)
                            })
                        })
                        .unwrap_or(false);
                    if duplicate {
                        fail(&format!("a department with name `{name}` already exists"));
                    }
                    let timestamp = now_iso_timestamp();
                    let department = json!({
                        "id": format!("01890000-0000-7000-8000-{}", random_hex(8)),
                        "org_id": org_id,
                        "name": name,
                        "description": "",
                        "status": "active",
                        "version": 1,
                        "created_at": timestamp,
                        "updated_at": timestamp,
                    });
                    if let Some(departments) = state["departments"].as_array_mut() {
                        departments.push(department.clone());
                    }
                    write_json(&state_path, &state);
                    print_json(&json!({"report_version": 1, "department": department}));
                }
                _ => fail("fake-poph: unsupported command"),
            }
        }
    }
}

fn find_org(state: &Value, slug: &str) -> Option<Value> {
    state["orgs"]
        .as_array()
        .and_then(|orgs| {
            orgs.iter()
                .find(|item| item.get("slug").and_then(Value::as_str) == Some(slug))
        })
        .cloned()
}

fn print_json(value: &Value) {
    let text = serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".to_string());
    println!("{text}");
}
