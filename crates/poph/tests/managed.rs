use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use rusqlite::Connection;

const MANAGED_KEY: &str = "managed-test-cipher-key-6f2a";
const OLD_SCHEMA_VERSION: u32 = 43;

fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("binds an ephemeral port");
    listener.local_addr().expect("reads the port").port()
}

fn temp_root(label: &str) -> PathBuf {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let index = COUNTER.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!(
        "poph-managed-{label}-{}-{index}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("creates the test folder");
    root
}

fn write_config(root: &Path, name: &str, port: u16) -> PathBuf {
    let data = root.join("data");
    let text = format!(
        "[data]\ndirectory = \"{}\"\n\n[server]\nport = {port}\n",
        data.display()
    );
    let path = root.join(name);
    fs::write(&path, text).expect("writes the configuration");
    path
}

fn run_poph(dir: &Path, args: &[&str], environment: &[(&str, &str)]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_poph"));
    command.args(args).current_dir(dir).env_clear();
    for (name, value) in environment {
        command.env(name, value);
    }
    command.output().expect("runs poph")
}

fn stderr_text(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn stdout_text(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn http(port: u16, method: &str, path: &str, token: Option<&str>) -> Result<(u16, String), String> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).map_err(|error| error.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .map_err(|error| error.to_string())?;
    stream
        .set_write_timeout(Some(Duration::from_secs(10)))
        .map_err(|error| error.to_string())?;
    let mut request =
        format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n");
    if let Some(token) = token {
        request.push_str(&format!("Authorization: Bearer {token}\r\n"));
    }
    request.push_str("\r\n");
    stream
        .write_all(request.as_bytes())
        .map_err(|error| error.to_string())?;
    let mut response = String::new();
    stream
        .read_to_string(&mut response)
        .map_err(|error| error.to_string())?;
    let status = response
        .split_whitespace()
        .nth(1)
        .and_then(|text| text.parse::<u16>().ok())
        .ok_or_else(|| format!("invalid response: {response}"))?;
    Ok((status, response))
}

fn healthy(port: u16) -> bool {
    matches!(http(port, "GET", "/healthz", None), Ok((200, _)))
}

fn admin_orgs(port: u16, token: &str) -> (u16, String) {
    http(port, "GET", "/admin/v1/orgs", Some(token)).expect("calls the admin API")
}

struct Running {
    child: Child,
    logs: Arc<Mutex<Vec<u8>>>,
    reader: Option<thread::JoinHandle<()>>,
    port: u16,
}

impl Running {
    fn log(&self) -> String {
        String::from_utf8_lossy(&self.logs.lock().expect("without poison")).into_owned()
    }

    fn try_status(&mut self) -> Option<ExitStatus> {
        self.child.try_wait().expect("checks the child")
    }

    fn wait_healthy(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            if let Some(status) = self.try_status() {
                panic!(
                    "the server exited early with {status}; log:\n{}",
                    self.log()
                );
            }
            if healthy(self.port) {
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
        panic!(
            "the server did not become healthy on port {}; log:\n{}",
            self.port,
            self.log()
        );
    }

    fn wait_exit(&mut self, timeout: Duration) -> ExitStatus {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(status) = self.try_status() {
                return status;
            }
            if Instant::now() >= deadline {
                let _ = self.child.kill();
                let _ = self.child.wait();
                panic!(
                    "the process did not exit within {} s; log:\n{}",
                    timeout.as_secs(),
                    self.log()
                );
            }
            thread::sleep(Duration::from_millis(25));
        }
    }

    fn join_log(mut self) -> String {
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
        self.log()
    }

    fn stop(mut self) -> String {
        drop(self.child.stdin.take());
        let status = self.wait_exit(Duration::from_secs(15));
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
        let log = self.log();
        assert!(status.success(), "server stop status {status}; log:\n{log}");
        log
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

fn spawn_serve(
    dir: &Path,
    config: &str,
    port: u16,
    managed: bool,
    environment: &[(&str, &str)],
) -> Running {
    let mut command = Command::new(env!("CARGO_BIN_EXE_poph"));
    command
        .args(["serve", "--config", config])
        .current_dir(dir)
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    if managed {
        command.arg("--managed");
    }
    command.arg("--stop-on-stdin-eof");
    for (name, value) in environment {
        command.env(name, value);
    }
    let mut child = command.spawn().expect("spawns poph serve");
    let logs = Arc::new(Mutex::new(Vec::new()));
    let mut stderr = child.stderr.take().expect("stderr is piped");
    let stored = Arc::clone(&logs);
    let reader = thread::spawn(move || {
        let mut buffer = [0u8; 4096];
        loop {
            match stderr.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(count) => stored
                    .lock()
                    .expect("without poison")
                    .extend_from_slice(&buffer[..count]),
            }
        }
    });
    Running {
        child,
        logs,
        reader: Some(reader),
        port,
    }
}

fn start_managed(dir: &Path, config: &str, port: u16, environment: &[(&str, &str)]) -> Running {
    let mut server = spawn_serve(dir, config, port, true, environment);
    server.wait_healthy();
    server
}

fn failed_serve(
    dir: &Path,
    config: &str,
    port: u16,
    managed: bool,
    environment: &[(&str, &str)],
) -> (Option<i32>, String) {
    let mut server = spawn_serve(dir, config, port, managed, environment);
    let status = server.wait_exit(Duration::from_secs(20));
    (status.code(), server.join_log())
}

fn create_database_at(path: &Path, version: u32, marker_slug: Option<&str>) {
    for suffix in ["-wal", "-shm"] {
        let _ = fs::remove_file(format!("{}{suffix}", path.display()));
    }
    let _ = fs::remove_file(path);
    let connection = Connection::open(path).expect("opens the old database");
    connection
        .execute_batch(
            "CREATE TABLE schema_migrations (
                version    INTEGER PRIMARY KEY NOT NULL,
                name       TEXT    NOT NULL,
                applied_at INTEGER NOT NULL
            ) STRICT;",
        )
        .expect("creates schema_migrations");
    for migration in poph_store::HARNESS_MIGRATIONS
        .iter()
        .filter(|migration| migration.version <= version)
    {
        connection
            .execute_batch(migration.sql)
            .expect("applies the old migration");
        connection
            .execute(
                "INSERT INTO schema_migrations (version, name, applied_at) VALUES (?1, ?2, ?3)",
                rusqlite::params![migration.version, migration.name, 1_i64],
            )
            .expect("records the old migration");
    }
    if let Some(slug) = marker_slug {
        connection
            .execute(
                "INSERT INTO orgs (id, name, slug, status, config_json, version, created_at, updated_at) \
                 VALUES (?1, ?2, ?3, 'active', '{}', 1, 1, 1)",
                rusqlite::params![
                    poph_types::OrgId::generate().to_string(),
                    "Old Store",
                    slug
                ],
            )
            .expect("inserts the marker org");
    }
    drop(connection);
}

fn create_empty_rag(path: &Path) {
    let _ = fs::remove_file(path);
    let connection = Connection::open(path).expect("opens rag.db");
    connection
        .execute_batch(
            "CREATE TABLE schema_migrations (
                version    INTEGER PRIMARY KEY NOT NULL,
                name       TEXT    NOT NULL,
                applied_at INTEGER NOT NULL
            ) STRICT;",
        )
        .expect("creates schema_migrations");
}

fn read_token(path: &Path) -> String {
    fs::read_to_string(path)
        .expect("reads the token file")
        .trim()
        .to_owned()
}

fn read_managed_tokens(path: &Path) -> Vec<(String, String)> {
    let text = fs::read_to_string(path).expect("reads managed.json");
    let value: serde_json::Value = serde_json::from_str(&text).expect("valid managed.json");
    value["tokens"]
        .as_array()
        .expect("tokens array")
        .iter()
        .map(|token| {
            (
                token["label"].as_str().expect("label").to_owned(),
                token["hash"].as_str().expect("hash").to_owned(),
            )
        })
        .collect()
}

fn version(path: &Path) -> Option<u32> {
    poph_store::file_version(path).expect("reads database version")
}

fn assert_not_leaked(text: &str, secrets: &[&str], context: &str) {
    for secret in secrets {
        assert!(!text.contains(secret), "{context} leaked a secret: {text}");
    }
}

#[cfg(unix)]
fn mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path)
        .expect("reads metadata")
        .permissions()
        .mode()
        & 0o777
}

fn backup_names(data: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(data.join("backups"))
        .expect("lists backups")
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn cipher_key_environment_value_with_trailing_whitespace_is_kept() {
    let raw = "env-cipher-key-with-newline-37ac\n";
    let trimmed = raw.trim();
    let root = temp_root("raw-environment-key");
    let port = free_port();
    write_config(&root, "poph.toml", port);
    let server = start_managed(&root, "poph.toml", port, &[("POPH_CIPHER_KEY", raw)]);
    let data = root.join("data");
    let token = read_token(&data.join("first-admin-token"));
    assert!(!data.join("secrets/cipher.key").exists());
    let (status, response) = admin_orgs(port, &token);
    assert_eq!(status, 200, "admin request: {response}");
    let logs = server.stop();
    assert_not_leaked(&logs, &[raw, trimmed, &token, "pophg_"], "serve log");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn backup_with_future_timestamp_folders_keeps_the_current_copy() {
    let root = temp_root("future-backups");
    let port = free_port();
    write_config(&root, "poph.toml", port);
    let data = root.join("data");
    let backups = data.join("backups");
    fs::create_dir_all(&backups).expect("creates the backups folder");
    for name in [
        "20-20300101T000000000Z",
        "21-20300102T000000000Z",
        "22-20300103T000000000Z",
    ] {
        fs::create_dir(backups.join(name)).expect("creates a future backup folder");
    }
    let harness = data.join("harness.db");
    let rag = data.join("rag.db");
    create_database_at(&harness, OLD_SCHEMA_VERSION, Some("future-store"));
    create_empty_rag(&rag);
    let server = start_managed(
        &root,
        "poph.toml",
        port,
        &[("POPH_CIPHER_KEY", MANAGED_KEY)],
    );
    let logs = server.stop();
    assert!(
        logs.contains("database backup created before migration"),
        "log: {logs}"
    );
    assert_eq!(
        version(&harness),
        Some(poph_store::harness_target_version())
    );
    let names = backup_names(&data);
    assert_eq!(names.len(), 3, "names: {names:?}");
    let current: Vec<&String> = names
        .iter()
        .filter(|name| name.starts_with(&format!("{OLD_SCHEMA_VERSION}-")))
        .collect();
    assert_eq!(current.len(), 1, "current backup must survive: {names:?}");
    assert!(!names.iter().any(|name| name == "20-20300101T000000000Z"));
    assert!(names.iter().any(|name| name == "21-20300102T000000000Z"));
    assert!(names.iter().any(|name| name == "22-20300103T000000000Z"));
    let backup_harness = backups.join(current[0]).join("harness.db");
    assert_eq!(version(&backup_harness), Some(OLD_SCHEMA_VERSION));
    let connection = Connection::open(&backup_harness).expect("opens the current backup");
    let count: i64 = connection
        .query_row(
            "SELECT count(*) FROM orgs WHERE slug = 'future-store'",
            [],
            |row| row.get(0),
        )
        .expect("counts the marker org");
    assert_eq!(count, 1);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn failed_migration_retries_keep_the_original_snapshot() {
    let root = temp_root("failed-retries");
    let port = free_port();
    write_config(&root, "poph.toml", port);
    let data = root.join("data");
    fs::create_dir_all(&data).expect("creates the data folder");
    let harness = data.join("harness.db");
    let rag = data.join("rag.db");
    let original_version = OLD_SCHEMA_VERSION - 1;
    create_database_at(&harness, original_version, Some("retry-store"));
    create_empty_rag(&rag);
    let connection = Connection::open(&harness).expect("opens harness");
    connection
        .execute_batch("ALTER TABLE attachments ADD COLUMN declared_size INTEGER;")
        .expect("adds the conflicting column");
    drop(connection);
    let environment = [("POPH_CIPHER_KEY", MANAGED_KEY)];
    for attempt in 1..=4 {
        let (code, log) = failed_serve(&root, "poph.toml", port, true, &environment);
        assert_eq!(code, Some(1), "attempt {attempt}: {log}");
        assert!(
            log.contains("could not migrate the databases"),
            "attempt {attempt}: {log}"
        );
    }
    assert_eq!(
        version(&harness),
        Some(OLD_SCHEMA_VERSION),
        "migration 43 committed and 44 failed"
    );
    let backups = data.join("backups");
    let names = backup_names(&data);
    assert_eq!(names.len(), 4, "failed retries must not prune: {names:?}");
    let original: Vec<&String> = names
        .iter()
        .filter(|name| name.starts_with(&format!("{original_version}-")))
        .collect();
    assert_eq!(original.len(), 1, "original snapshot: {names:?}");
    let original_dir = backups.join(original[0]);
    assert_eq!(
        version(&original_dir.join("harness.db")),
        Some(original_version)
    );
    let connection = Connection::open(original_dir.join("harness.db")).expect("opens original");
    let count: i64 = connection
        .query_row(
            "SELECT count(*) FROM orgs WHERE slug = 'retry-store'",
            [],
            |row| row.get(0),
        )
        .expect("counts the marker org");
    assert_eq!(count, 1);
    let partial: Vec<&String> = names
        .iter()
        .filter(|name| name.starts_with(&format!("{OLD_SCHEMA_VERSION}-")))
        .collect();
    assert_eq!(
        partial.len(),
        3,
        "one backup per retry after schema 43 committed: {names:?}"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn first_start_creates_private_key_token_and_managed_state_without_leaking() {
    let root = temp_root("first-start");
    let port = free_port();
    write_config(&root, "poph.toml", port);
    let server = start_managed(&root, "poph.toml", port, &[("POPH_LOG_LEVEL", "trace")]);
    let data = root.join("data");
    let key_path = data.join("secrets/cipher.key");
    let token_path = data.join("first-admin-token");
    let managed_path = data.join("managed.json");
    assert!(key_path.is_file(), "cipher key was not created");
    assert!(token_path.is_file(), "first admin token was not created");
    assert!(managed_path.is_file(), "managed.json was not created");
    let key = fs::read_to_string(&key_path)
        .expect("reads cipher key")
        .trim()
        .to_owned();
    let token = read_token(&token_path);
    let managed_text = fs::read_to_string(&managed_path).expect("reads managed.json");
    let managed: serde_json::Value =
        serde_json::from_str(&managed_text).expect("managed.json is valid JSON");
    assert_eq!(managed["version"], 1);
    let tokens = read_managed_tokens(&managed_path);
    assert_eq!(tokens.len(), 1);
    assert_eq!(tokens[0].0, "first-admin");
    let hash = tokens[0].1.clone();
    assert!(hash.starts_with("$argon2"), "hash format");
    assert!(token.starts_with("pophg_"), "token prefix");
    assert!(!managed_text.contains(&token), "plain token stored");
    assert_eq!(key.len(), 64, "cipher key length");
    assert!(key.chars().all(|character| character.is_ascii_hexdigit()));

    #[cfg(unix)]
    {
        assert_eq!(mode(&key_path), 0o600);
        assert_eq!(mode(&token_path), 0o600);
        assert_eq!(mode(&managed_path), 0o600);
        assert_eq!(mode(&data.join("secrets")), 0o700);
    }

    let (status, response) = admin_orgs(port, &token);
    assert_eq!(status, 200, "admin request: {response}");
    let logs = server.stop();
    assert!(logs.contains("cat"), "log lacks the read command: {logs}");
    assert!(
        logs.contains(&token_path.display().to_string()),
        "log lacks the token path: {logs}"
    );
    assert_not_leaked(&logs, &[&key, &token, &hash, "pophg_"], "serve log");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn second_start_is_idempotent() {
    let root = temp_root("second-start");
    let port = free_port();
    write_config(&root, "poph.toml", port);
    let first = start_managed(&root, "poph.toml", port, &[]);
    let token = read_token(&root.join("data/first-admin-token"));
    let first_logs = first.stop();
    let data = root.join("data");
    let key_before = fs::read(data.join("secrets/cipher.key")).expect("key");
    let token_before = fs::read(data.join("first-admin-token")).expect("token");
    let managed_before = fs::read(data.join("managed.json")).expect("managed");
    assert!(!data.join("backups").exists());

    let second = start_managed(&root, "poph.toml", port, &[]);
    let (status, response) = admin_orgs(port, &token);
    assert_eq!(status, 200, "admin request after restart: {response}");
    let second_logs = second.stop();
    assert!(
        fs::read(data.join("secrets/cipher.key")).expect("key") == key_before,
        "the cipher key changed"
    );
    assert!(
        fs::read(data.join("first-admin-token")).expect("token") == token_before,
        "the first admin token changed"
    );
    assert!(
        fs::read(data.join("managed.json")).expect("managed") == managed_before,
        "managed.json changed"
    );
    assert_eq!(read_managed_tokens(&data.join("managed.json")).len(), 1);
    assert!(!data.join("backups").exists());
    assert_not_leaked(&first_logs, &[&token], "first log");
    assert_not_leaked(&second_logs, &[&token], "second log");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn existing_database_without_cipher_key_fails_and_creates_no_key() {
    let root = temp_root("missing-key-migrated");
    let port = free_port();
    write_config(&root, "poph.toml", port);
    let migrated = run_poph(&root, &["--config", "poph.toml", "migrate"], &[]);
    assert!(
        migrated.status.success(),
        "migrate: {}",
        stderr_text(&migrated)
    );
    let (code, log) = failed_serve(&root, "poph.toml", port, true, &[]);
    assert_eq!(code, Some(1), "log: {log}");
    assert!(log.contains("cipher key is missing"), "log: {log}");
    assert!(log.contains("POPH_CIPHER_KEY"), "log: {log}");
    assert!(log.contains("no new key was created"), "log: {log}");
    let data = root.join("data");
    assert!(!data.join("secrets/cipher.key").exists());
    assert!(!data.join("first-admin-token").exists());
    assert!(!data.join("managed.json").exists());
    let _ = fs::remove_dir_all(&root);

    let root = temp_root("missing-key-deleted");
    let port = free_port();
    write_config(&root, "poph.toml", port);
    let server = start_managed(&root, "poph.toml", port, &[]);
    server.stop();
    let data = root.join("data");
    let key_path = data.join("secrets/cipher.key");
    assert!(key_path.exists());
    fs::remove_file(&key_path).expect("removes the key");
    let (code, log) = failed_serve(&root, "poph.toml", port, true, &[]);
    assert_eq!(code, Some(1), "log: {log}");
    assert!(log.contains("cipher key is missing"), "log: {log}");
    assert!(!key_path.exists(), "a new key must not be created");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn cipher_key_variable_has_priority_and_no_file_is_created() {
    let sentinel = "env-cipher-key-sentinel-71ab";
    let root = temp_root("environment-key");
    let port = free_port();
    write_config(&root, "poph.toml", port);
    let first = start_managed(&root, "poph.toml", port, &[("POPH_CIPHER_KEY", sentinel)]);
    let data = root.join("data");
    let token = read_token(&data.join("first-admin-token"));
    assert!(!data.join("secrets/cipher.key").exists());
    let (status, response) = admin_orgs(port, &token);
    assert_eq!(status, 200, "admin request: {response}");
    let logs = first.stop();
    assert_not_leaked(&logs, &[sentinel, &token, "pophg_"], "serve log");

    let second = start_managed(&root, "poph.toml", port, &[("POPH_CIPHER_KEY", sentinel)]);
    let (status, response) = admin_orgs(port, &token);
    assert_eq!(status, 200, "second start: {response}");
    let logs = second.stop();
    assert!(!data.join("secrets/cipher.key").exists());
    assert_not_leaked(&logs, &[sentinel, &token, "pophg_"], "second log");
    let _ = fs::remove_dir_all(&root);

    let file_key = "file-cipher-key-sentinel-82cd";
    let env_key = "env-cipher-key-wins-93ef";
    let root = temp_root("priority-over-file");
    let port = free_port();
    write_config(&root, "poph.toml", port);
    let data = root.join("data");
    let key_path = data.join("secrets/cipher.key");
    fs::create_dir_all(key_path.parent().expect("parent")).expect("secrets folder");
    fs::write(&key_path, format!("{file_key}\n")).expect("writes key");
    let server = start_managed(&root, "poph.toml", port, &[("POPH_CIPHER_KEY", env_key)]);
    let logs = server.stop();
    assert_eq!(
        fs::read_to_string(&key_path).expect("reads"),
        format!("{file_key}\n")
    );
    assert_not_leaked(&logs, &[file_key, env_key, "pophg_"], "priority log");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn backup_failure_blocks_migration() {
    let root = temp_root("backup-failure");
    let port = free_port();
    write_config(&root, "poph.toml", port);
    let data = root.join("data");
    fs::create_dir_all(&data).expect("data folder");
    let harness = data.join("harness.db");
    let rag = data.join("rag.db");
    create_database_at(&harness, OLD_SCHEMA_VERSION, Some("blocked-store"));
    create_empty_rag(&rag);
    let blocker = data.join("backups");
    fs::write(&blocker, b"not a folder").expect("creates blocker file");

    let (code, log) = failed_serve(
        &root,
        "poph.toml",
        port,
        true,
        &[("POPH_CIPHER_KEY", MANAGED_KEY)],
    );
    assert_eq!(code, Some(1), "log: {log}");
    assert!(log.contains("could not back up"), "log: {log}");
    assert!(log.contains("nothing was migrated"), "log: {log}");
    assert_eq!(version(&harness), Some(OLD_SCHEMA_VERSION));
    let connection = Connection::open(&harness).expect("opens harness");
    let columns: Vec<String> = connection
        .prepare("PRAGMA table_info(attachments)")
        .expect("table info")
        .query_map([], |row| row.get(1))
        .expect("rows")
        .map(|row| row.expect("column"))
        .collect();
    assert!(
        !columns.iter().any(|column| column == "declared_size"),
        "migration 44 ran despite the backup failure: {columns:?}"
    );
    assert_eq!(fs::read(&blocker).expect("blocker"), b"not a folder");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn old_database_is_backed_up_before_migration_and_keeps_three_backups() {
    let root = temp_root("old-backup");
    let port = free_port();
    write_config(&root, "poph.toml", port);
    let data = root.join("data");
    fs::create_dir_all(&data).expect("data folder");
    let harness = data.join("harness.db");
    let rag = data.join("rag.db");
    let environment = [("POPH_CIPHER_KEY", MANAGED_KEY)];
    let mut observed: Vec<Vec<String>> = Vec::new();
    for _ in 0..4 {
        create_database_at(&harness, OLD_SCHEMA_VERSION, Some("old-store"));
        create_empty_rag(&rag);
        let server = start_managed(&root, "poph.toml", port, &environment);
        let logs = server.stop();
        assert!(
            logs.contains("database backup created before migration"),
            "log: {logs}"
        );
        assert!(logs.contains("databases migrated"), "log: {logs}");
        assert_eq!(
            version(&harness),
            Some(poph_store::harness_target_version()),
            "harness must be migrated after the backup"
        );
        let names = backup_names(&data);
        assert!(names.len() <= 3, "more than three backups kept: {names:?}");
        observed.push(names);
    }
    assert_eq!(observed[0].len(), 1);
    assert_eq!(observed[1].len(), 2);
    assert_eq!(observed[2].len(), 3);
    assert_eq!(observed[3].len(), 3);
    assert_eq!(observed[3][0..2], observed[2][1..3]);
    assert!(
        !observed[2].contains(&observed[3][2]),
        "the fourth backup is new: {:?}",
        observed[3]
    );
    let backups = data.join("backups");
    for name in backup_names(&data) {
        assert!(name.starts_with("43-"), "backup name: {name}");
        let folder = backups.join(&name);
        let backup_harness = folder.join("harness.db");
        let backup_rag = folder.join("rag.db");
        assert!(backup_harness.is_file(), "missing harness backup in {name}");
        assert!(backup_rag.is_file(), "missing rag backup in {name}");
        assert_eq!(version(&backup_harness), Some(OLD_SCHEMA_VERSION));
        assert_eq!(version(&backup_rag), Some(0));
        let connection = Connection::open(&backup_harness).expect("opens backup");
        let count: i64 = connection
            .query_row(
                "SELECT count(*) FROM orgs WHERE slug = 'old-store'",
                [],
                |row| row.get(0),
            )
            .expect("counts marker org");
        assert_eq!(count, 1, "backup {name} lost the marker org");
        #[cfg(unix)]
        {
            assert_eq!(mode(&folder), 0o700);
            assert_eq!(mode(&backup_harness), 0o600);
        }
    }
    let connection = Connection::open(&harness).expect("opens migrated harness");
    let count: i64 = connection
        .query_row(
            "SELECT count(*) FROM orgs WHERE slug = 'old-store'",
            [],
            |row| row.get(0),
        )
        .expect("counts marker org");
    assert_eq!(count, 1, "the migrated database lost the marker org");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn newer_database_is_refused_with_a_clear_error() {
    let root = temp_root("newer-database");
    let port = free_port();
    write_config(&root, "poph.toml", port);
    let data = root.join("data");
    fs::create_dir_all(&data).expect("data folder");
    let harness = data.join("harness.db");
    let target = poph_store::harness_target_version();
    let future = target + 1;
    create_database_at(&harness, target, None);
    let connection = Connection::open(&harness).expect("opens harness");
    connection
        .execute(
            "INSERT INTO schema_migrations (version, name, applied_at) VALUES (?1, 'future_migration', 1)",
            [future],
        )
        .expect("inserts future migration");
    drop(connection);
    let (code, log) = failed_serve(&root, "poph.toml", port, true, &[]);
    assert_eq!(code, Some(1), "log: {log}");
    assert!(
        log.contains("newer than this program supports"),
        "log: {log}"
    );
    assert!(log.contains(&format!("version {future}")), "log: {log}");
    assert!(log.contains(&format!("({target})")), "log: {log}");
    assert!(!data.join("secrets").exists());
    assert!(!data.join("first-admin-token").exists());
    assert!(!data.join("managed.json").exists());
    assert!(!data.join("backups").exists());
    assert_eq!(version(&harness), Some(future));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn concurrent_servers_serialize_on_the_managed_lock() {
    let root = temp_root("concurrent");
    let port_one = free_port();
    let port_two = free_port();
    write_config(&root, "one.toml", port_one);
    write_config(&root, "two.toml", port_two);
    let mut first = spawn_serve(&root, "one.toml", port_one, true, &[]);
    let mut second = spawn_serve(&root, "two.toml", port_two, true, &[]);
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut first_exit: Option<ExitStatus> = None;
    let mut second_exit: Option<ExitStatus> = None;
    let mut winner: Option<&str> = None;
    while Instant::now() < deadline {
        if first_exit.is_none() {
            first_exit = first.try_status();
        }
        if second_exit.is_none() {
            second_exit = second.try_status();
        }
        let first_up = healthy(port_one);
        let second_up = healthy(port_two);
        if first_up && second_up {
            panic!("both servers are running against the same data folder");
        }
        if first_up && second_exit.is_some() {
            winner = Some("first");
            break;
        }
        if second_up && first_exit.is_some() {
            winner = Some("second");
            break;
        }
        if first_exit.is_some() && second_exit.is_some() {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    let Some(winner) = winner else {
        let first_log = first.log();
        let second_log = second.log();
        panic!(
            "exactly one server did not win: first={first_exit:?} second={second_exit:?}\n{first_log}\n{second_log}"
        );
    };
    let winner_port = if winner == "first" {
        port_one
    } else {
        port_two
    };
    let data = root.join("data");
    let token = read_token(&data.join("first-admin-token"));
    let managed = read_managed_tokens(&data.join("managed.json"));
    let key = fs::read_to_string(data.join("secrets/cipher.key"))
        .expect("reads key")
        .trim()
        .to_owned();
    let (status, response) = admin_orgs(winner_port, &token);
    assert_eq!(status, 200, "winner admin request: {response}");
    let (winner_log, loser_log, loser_status) = if winner == "first" {
        let winner_log = first.stop();
        let loser_status = second_exit.and_then(|status| status.code());
        let loser_log = second.join_log();
        (winner_log, loser_log, loser_status)
    } else {
        let winner_log = second.stop();
        let loser_status = first_exit.and_then(|status| status.code());
        let loser_log = first.join_log();
        (winner_log, loser_log, loser_status)
    };
    assert_eq!(loser_status, Some(1));
    assert!(
        loser_log.contains("another poph serve is already running"),
        "loser log: {loser_log}"
    );
    assert!(loser_log.contains("lock"), "loser log: {loser_log}");
    assert_eq!(managed.len(), 1, "managed tokens duplicated: {managed:?}");
    assert_eq!(
        version(&data.join("harness.db")),
        Some(poph_store::harness_target_version())
    );
    assert_not_leaked(
        &winner_log,
        &[&key, &token, &managed[0].1, "pophg_"],
        "winner log",
    );
    assert_not_leaked(
        &loser_log,
        &[&key, &token, &managed[0].1, "pophg_"],
        "loser log",
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn serve_without_managed_changes_nothing() {
    let root = temp_root("unmanaged");
    let port = free_port();
    write_config(&root, "poph.toml", port);
    let mut server = spawn_serve(&root, "poph.toml", port, false, &[]);
    server.wait_healthy();
    server.stop();
    let data = root.join("data");
    assert!(!data.join("secrets").exists());
    assert!(!data.join("first-admin-token").exists());
    assert!(!data.join("managed.json").exists());
    assert!(!data.join("backups").exists());
    assert!(!data.join("managed.lock").exists());
    assert!(!data.join("managed-write.lock").exists());
    assert_eq!(
        version(&data.join("harness.db")),
        Some(poph_store::harness_target_version())
    );
    let _ = fs::remove_dir_all(&root);

    let root = temp_root("unmanaged-old");
    let port = free_port();
    write_config(&root, "poph.toml", port);
    let data = root.join("data");
    fs::create_dir_all(&data).expect("data folder");
    let harness = data.join("harness.db");
    create_database_at(&harness, OLD_SCHEMA_VERSION, Some("untouched-store"));
    let (code, log) = failed_serve(
        &root,
        "poph.toml",
        port,
        false,
        &[("POPH_CIPHER_KEY", MANAGED_KEY)],
    );
    assert_eq!(code, Some(1), "log: {log}");
    assert!(log.contains("poph migrate"), "log: {log}");
    assert_eq!(version(&harness), Some(OLD_SCHEMA_VERSION));
    assert!(!data.join("backups").exists());
    assert!(!data.join("secrets").exists());
    assert!(!data.join("managed.json").exists());
    assert!(!data.join("first-admin-token").exists());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn restoring_a_backup_and_starting_again_keeps_the_data() {
    let root = temp_root("restore");
    let port = free_port();
    write_config(&root, "poph.toml", port);
    let data = root.join("data");
    fs::create_dir_all(&data).expect("data folder");
    let harness = data.join("harness.db");
    let rag = data.join("rag.db");
    create_database_at(&harness, OLD_SCHEMA_VERSION, Some("restored-store"));
    create_empty_rag(&rag);

    let environment = [("POPH_CIPHER_KEY", MANAGED_KEY)];
    let first = start_managed(&root, "poph.toml", port, &environment);
    let token = read_token(&data.join("first-admin-token"));
    first.stop();
    let first_backup = data
        .join("backups")
        .join(backup_names(&data).last().expect("first backup"));
    assert_eq!(
        version(&harness),
        Some(poph_store::harness_target_version())
    );

    for suffix in ["", "-wal", "-shm"] {
        let _ = fs::remove_file(format!("{}{suffix}", harness.display()));
        let _ = fs::remove_file(format!("{}{suffix}", rag.display()));
    }
    fs::copy(first_backup.join("harness.db"), &harness).expect("restores harness backup");
    fs::copy(first_backup.join("rag.db"), &rag).expect("restores rag backup");
    assert_eq!(version(&harness), Some(OLD_SCHEMA_VERSION));
    assert_eq!(version(&rag), Some(0));

    let second = start_managed(&root, "poph.toml", port, &environment);
    let (status, response) = admin_orgs(port, &token);
    assert_eq!(status, 200, "admin request after restore: {response}");
    let logs = second.stop();
    assert_eq!(
        version(&harness),
        Some(poph_store::harness_target_version())
    );
    let connection = Connection::open(&harness).expect("opens restored harness");
    let count: i64 = connection
        .query_row(
            "SELECT count(*) FROM orgs WHERE slug = 'restored-store'",
            [],
            |row| row.get(0),
        )
        .expect("counts restored org");
    assert_eq!(count, 1, "restored data was lost");
    assert_eq!(backup_names(&data).len(), 2);
    assert_not_leaked(&logs, &[&token, "pophg_"], "restore log");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn doctor_warns_while_first_admin_token_exists_and_token_global_save_adds_an_access() {
    let root = temp_root("doctor-save");
    let port = free_port();
    write_config(&root, "poph.toml", port);
    let server = start_managed(&root, "poph.toml", port, &[]);
    server.stop();
    let data = root.join("data");
    let token_path = data.join("first-admin-token");
    let key_path = data.join("secrets/cipher.key");
    let managed_path = data.join("managed.json");
    let first_token = read_token(&token_path);
    let key = fs::read_to_string(&key_path)
        .expect("reads key")
        .trim()
        .to_owned();
    let first_hash = read_managed_tokens(&managed_path)[0].1.clone();

    let doctor = run_poph(&root, &["--config", "poph.toml", "doctor"], &[]);
    let doctor_stdout = stdout_text(&doctor);
    assert_eq!(doctor.status.code(), Some(0), "doctor: {doctor_stdout}");
    assert!(
        doctor_stdout.contains("[warning] first admin token"),
        "doctor: {doctor_stdout}"
    );
    assert!(doctor_stdout.contains("cat"), "doctor: {doctor_stdout}");
    assert!(
        doctor_stdout.contains(&token_path.display().to_string()),
        "doctor: {doctor_stdout}"
    );
    assert!(
        doctor_stdout.contains("variable POPH_CIPHER_KEY: set in"),
        "doctor: {doctor_stdout}"
    );
    assert_not_leaked(
        &doctor_stdout,
        &[&first_token, &key, &first_hash, "pophg_"],
        "doctor output",
    );
    let doctor_json = run_poph(&root, &["--config", "poph.toml", "doctor", "--json"], &[]);
    let doctor_json_text = stdout_text(&doctor_json);
    assert_eq!(doctor_json.status.code(), Some(0));
    let report: serde_json::Value = serde_json::from_str(&doctor_json_text).expect("doctor JSON");
    let warning = report["checks"]
        .as_array()
        .expect("checks")
        .iter()
        .find(|check| check["name"] == "first admin token")
        .expect("first admin token check");
    assert_eq!(warning["level"], "warning");
    assert_not_leaked(
        &doctor_json_text,
        &[&first_token, &key, &first_hash, "pophg_"],
        "doctor JSON",
    );

    fs::remove_file(&token_path).expect("removes token file");
    let doctor_after = run_poph(&root, &["--config", "poph.toml", "doctor"], &[]);
    let after_text = stdout_text(&doctor_after);
    assert_eq!(doctor_after.status.code(), Some(0), "doctor: {after_text}");
    assert!(
        !after_text.contains("first admin token"),
        "doctor: {after_text}"
    );

    let save = run_poph(
        &root,
        &[
            "--config",
            "poph.toml",
            "token",
            "global",
            "--save",
            "--json",
            "--label",
            "second-admin",
        ],
        &[],
    );
    let save_stdout = stdout_text(&save);
    assert_eq!(
        save.status.code(),
        Some(0),
        "save: {save_stdout}{}",
        stderr_text(&save)
    );
    let saved: serde_json::Value = serde_json::from_str(&save_stdout).expect("save JSON");
    let second_token = saved["token_value"]
        .as_str()
        .expect("token value")
        .to_owned();
    assert!(second_token.starts_with("pophg_"));
    assert_eq!(saved["label"], "second-admin");
    assert_eq!(
        saved["managed_file"].as_str().expect("managed file"),
        managed_path.display().to_string()
    );
    assert_not_leaked(&save_stdout, &[&first_token, &key], "save output");
    assert!(
        !token_path.exists(),
        "--save must not recreate the first token file"
    );
    let tokens = read_managed_tokens(&managed_path);
    assert_eq!(tokens.len(), 2);
    assert_eq!(tokens[1].0, "second-admin");
    assert!(
        tokens[1].1 != first_hash,
        "the second token hash must differ"
    );

    let running = start_managed(&root, "poph.toml", port, &[]);
    let (status, response) = admin_orgs(port, &second_token);
    assert_eq!(status, 200, "new token request: {response}");
    let (status, response) = admin_orgs(port, &first_token);
    assert_eq!(status, 200, "first token request: {response}");
    let logs = running.stop();
    assert_not_leaked(
        &logs,
        &[
            &first_token,
            &second_token,
            &key,
            &first_hash,
            &tokens[1].1,
            "pophg_",
        ],
        "serve log after save",
    );
    let _ = fs::remove_dir_all(&root);
}
