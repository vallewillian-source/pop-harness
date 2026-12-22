use poph_desktop_tauri_core::local::secrets::{
    DEFAULT_KEYRING_SERVICE, MemoryKeyring, SECRETS_BACKEND_FILE, SECRETS_BACKEND_SAFE_STORAGE,
    SECRETS_SCHEMA, SecretsBackend, SecretsErrorCode, SecretsOptions, SecretsPatch, ensure_secrets,
    load_secrets, update_secrets,
};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let serial = TEMP_COUNTER.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!(
            "poph-portability-secrets-{}-{}-{}",
            std::process::id(),
            label,
            serial
        ));
        fs::create_dir_all(&path).expect("temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[test]
fn keyring_service_is_pop_harness() {
    assert_eq!(DEFAULT_KEYRING_SERVICE, "pop-harness");
    assert_eq!(SECRETS_SCHEMA, 1);
    assert_eq!(SECRETS_BACKEND_FILE, "file_0600");
}

#[test]
fn keyring_unavailable_falls_back_with_an_explicit_notice() {
    let dir = TempDir::new("unavailable");
    let path = dir.path().join("secrets.bin");
    let keyring = Arc::new(MemoryKeyring::unavailable());
    let options = SecretsOptions::with_keyring(keyring);
    let ensured = ensure_secrets(&path, &options, Some("sk-explicit-notice")).expect("ensure");
    assert!(ensured.created);
    assert_eq!(ensured.backend, SecretsBackend::File0600);
    assert!(ensured.fallback_notice);
    let reason = ensured.fallback_reason.clone().expect("fallback reason");
    assert!(reason.contains("keyring"));
    assert!(reason.contains("unavailable"));
    let envelope: Value =
        serde_json::from_str(&fs::read_to_string(&path).expect("secrets content"))
            .expect("envelope");
    assert_eq!(envelope["backend"], json!("file_0600"));
    let loaded = load_secrets(&path, &options).expect("load");
    assert_eq!(loaded.backend, SecretsBackend::File0600);
    assert!(loaded.fallback_notice);
    assert!(loaded.fallback_reason.is_some());
}

#[test]
fn keyring_probe_failure_and_write_failure_keep_the_notice() {
    let dir = TempDir::new("probe-write");
    let probe_path = dir.path().join("probe.bin");
    let probe_keyring = Arc::new(MemoryKeyring::new());
    probe_keyring.set_probe_error(Some("backend probe failed"));
    let probe_options = SecretsOptions::with_keyring(probe_keyring);
    let probed = ensure_secrets(&probe_path, &probe_options, None).expect("probe fallback");
    assert_eq!(probed.backend, SecretsBackend::File0600);
    assert!(probed.fallback_notice);
    assert!(
        probed
            .fallback_reason
            .as_deref()
            .is_some_and(|reason| reason.contains("probe failed"))
    );

    let write_path = dir.path().join("write.bin");
    let write_keyring = Arc::new(MemoryKeyring::new());
    write_keyring.set_set_error(Some("store rejected"));
    let write_options = SecretsOptions::with_keyring(write_keyring);
    let written = ensure_secrets(&write_path, &write_options, None).expect("write fallback");
    assert_eq!(written.backend, SecretsBackend::File0600);
    assert!(written.fallback_notice);
    let reason = written
        .fallback_reason
        .clone()
        .expect("write fallback reason");
    assert!(reason.contains("keyring"));
    assert!(reason.contains("store rejected"));
    let envelope: Value =
        serde_json::from_str(&fs::read_to_string(&write_path).expect("content")).expect("json");
    assert_eq!(envelope["backend"], json!("file_0600"));
}

#[test]
fn encrypted_secrets_never_fall_back_silently_when_the_keyring_is_unavailable() {
    let dir = TempDir::new("locked");
    let path = dir.path().join("secrets.bin");
    let keyring = Arc::new(MemoryKeyring::new());
    let options = SecretsOptions::with_keyring(keyring);
    let ensured = ensure_secrets(&path, &options, Some("sk-locked")).expect("ensure");
    assert_eq!(ensured.backend, SecretsBackend::SecretService);
    let before = fs::read(&path).expect("before bytes");
    let unavailable = SecretsOptions::with_keyring(Arc::new(MemoryKeyring::unavailable()));
    let error = load_secrets(&path, &unavailable).expect_err("must not switch silently");
    assert_eq!(error.code, SecretsErrorCode::SecretsUnreadable);
    assert_eq!(fs::read(&path).expect("after bytes"), before);
    let locked = Arc::new(MemoryKeyring::new());
    locked.set_get_error(Some("keyring locked"));
    let locked_options = SecretsOptions::with_keyring(locked);
    let error = load_secrets(&path, &locked_options).expect_err("locked keyring");
    assert_eq!(error.code, SecretsErrorCode::SecretsUnreadable);
    assert_eq!(fs::read(&path).expect("after locked bytes"), before);
    let update_error = update_secrets(
        &path,
        &SecretsPatch::new().with_llm_key(Some("sk-new")),
        &unavailable,
    )
    .expect_err("update must not switch silently");
    assert_eq!(update_error.code, SecretsErrorCode::SecretsUnreadable);
    assert_eq!(fs::read(&path).expect("after update bytes"), before);
}

#[test]
fn safe_storage_file_is_refused_with_a_clear_error_and_left_byte_identical() {
    let dir = TempDir::new("safe-storage");
    let path = dir.path().join("secrets.bin");
    let original = format!(
        "{}\n",
        serde_json::to_string_pretty(&json!({
            "schema": SECRETS_SCHEMA,
            "backend": SECRETS_BACKEND_SAFE_STORAGE,
            "payload": "Y2lwaGVydGV4dA==",
        }))
        .expect("json")
    );
    fs::write(&path, original.as_bytes()).expect("write legacy");
    let before = fs::read(&path).expect("before bytes");
    let options = SecretsOptions::file_only();
    let loaded = load_secrets(&path, &options).expect_err("safe_storage must be refused");
    assert_eq!(loaded.code, SecretsErrorCode::LegacySafeStorage);
    assert_eq!(loaded.code.as_str(), "legacy_safe_storage");
    assert!(loaded.message.contains("safeStorage"));
    assert!(loaded.message.contains("0.3"));
    assert!(loaded.message.contains("left unchanged"));
    assert_eq!(fs::read(&path).expect("after load"), before);
    let ensured = ensure_secrets(&path, &options, None).expect_err("ensure must refuse");
    assert_eq!(ensured.code, SecretsErrorCode::LegacySafeStorage);
    assert_eq!(fs::read(&path).expect("after ensure"), before);
    let updated = update_secrets(
        &path,
        &SecretsPatch::new().with_llm_key(Some("sk-new")),
        &options,
    )
    .expect_err("update must refuse");
    assert_eq!(updated.code, SecretsErrorCode::LegacySafeStorage);
    assert_eq!(fs::read(&path).expect("after update"), before);
    let files: Vec<String> = fs::read_dir(dir.path())
        .expect("dir")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert_eq!(files, vec!["secrets.bin"]);
}
