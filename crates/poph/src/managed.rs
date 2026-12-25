use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use poph_server::CipherKey;
use poph_store::{RAG_MIGRATIONS, file_version, harness_target_version, migrate_databases};
use poph_types::HarnessConfig;
use poph_types::config::GlobalTokenConfig;
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};

use crate::config;
use crate::token;

const SECRETS_DIR: &str = "secrets";
const CIPHER_FILE: &str = "cipher.key";
const FIRST_TOKEN_FILE: &str = "first-admin-token";
const MANAGED_FILE: &str = "managed.json";
const BACKUPS_DIR: &str = "backups";
const LOCK_FILE: &str = "managed.lock";
const WRITE_LOCK_FILE: &str = "managed-write.lock";
const FIRST_TOKEN_LABEL: &str = "first-admin";
const MANAGED_VERSION: u32 = 1;
const KEEP_BACKUPS: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManagedToken {
    pub label: String,
    pub hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManagedFile {
    pub version: u32,
    #[serde(default)]
    pub tokens: Vec<ManagedToken>,
}

pub struct Prepared {
    pub cipher_key: CipherKey,
    _lock: File,
}

pub fn cipher_key_path(directory: &Path) -> PathBuf {
    directory.join(SECRETS_DIR).join(CIPHER_FILE)
}

pub fn first_token_path(directory: &Path) -> PathBuf {
    directory.join(FIRST_TOKEN_FILE)
}

pub fn prepare(
    configuration: &mut HarnessConfig,
    environment: &config::Environment,
) -> Result<Prepared, String> {
    let directory = configuration.data.directory.clone();
    create_data_directory(&directory)?;
    let lock = acquire_serve_lock(&directory)?;
    let plan = inspect_databases(configuration)?;
    let key = ensure_cipher_key(&directory, configuration, environment)?;
    ensure_first_admin_token(&directory, configuration)?;
    if plan.needs_migration() {
        back_up_and_migrate(&directory, configuration, &plan)?;
    }
    let cipher_key = CipherKey::derive(&key)
        .map_err(|error| format!("could not use the cipher key: {error}"))?;
    Ok(Prepared {
        cipher_key,
        _lock: lock,
    })
}

pub fn save_global_token(directory: &Path, label: &str) -> Result<(String, PathBuf), String> {
    create_data_directory(directory)?;
    let _lock = lock_managed_write(directory)?;
    let mut managed = read_managed(directory)?.unwrap_or(ManagedFile {
        version: MANAGED_VERSION,
        tokens: Vec::new(),
    });
    let value = format!("{}{}", token::GLOBAL_PREFIX, token::generate_secret());
    let hash = token::generate_hash(&value)?;
    managed.tokens.push(ManagedToken {
        label: label.to_owned(),
        hash,
    });
    write_managed(directory, &managed)?;
    Ok((value, directory.join(MANAGED_FILE)))
}

fn create_data_directory(directory: &Path) -> Result<(), String> {
    fs::create_dir_all(directory).map_err(|error| {
        format!(
            "could not create the data folder {}: {error}",
            directory.display()
        )
    })
}

fn acquire_serve_lock(directory: &Path) -> Result<File, String> {
    let path = directory.join(LOCK_FILE);
    let lock = open_private_lock(&path)?;
    lock.try_lock().map_err(|error| {
        format!(
            "another poph serve is already running with the data folder {} (lock {} is held): {error}",
            directory.display(),
            path.display()
        )
    })?;
    Ok(lock)
}

fn lock_managed_write(directory: &Path) -> Result<File, String> {
    let path = directory.join(WRITE_LOCK_FILE);
    let lock = open_private_lock(&path)?;
    lock.lock()
        .map_err(|error| format!("could not lock {}: {error}", path.display()))?;
    Ok(lock)
}

fn open_private_lock(path: &Path) -> Result<File, String> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options
        .open(path)
        .map_err(|error| format!("could not open the lock {}: {error}", path.display()))?;
    set_private_file_permissions(path)?;
    Ok(file)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DatabasePlan {
    harness_version: Option<u32>,
    rag_version: Option<u32>,
    harness_target: u32,
    rag_target: u32,
}

impl DatabasePlan {
    fn harness_behind(self) -> bool {
        self.harness_version
            .is_some_and(|version| version < self.harness_target)
    }

    fn rag_behind(self) -> bool {
        self.rag_version
            .is_some_and(|version| version < self.rag_target)
    }

    fn needs_migration(self) -> bool {
        self.harness_behind() || self.rag_behind()
    }

    fn backup_version(self) -> u32 {
        if self.harness_behind() {
            self.harness_version.unwrap_or(0)
        } else {
            self.rag_version.unwrap_or(0)
        }
    }
}

fn inspect_databases(configuration: &HarnessConfig) -> Result<DatabasePlan, String> {
    let harness_target = harness_target_version();
    let rag_target = RAG_MIGRATIONS
        .last()
        .map(|migration| migration.version)
        .unwrap_or(0);
    let harness_version =
        database_version("harness.db", &configuration.harness_db(), harness_target)?;
    let rag_version = database_version("rag.db", &configuration.rag_db(), rag_target)?;
    Ok(DatabasePlan {
        harness_version,
        rag_version,
        harness_target,
        rag_target,
    })
}

fn database_version(name: &str, path: &Path, target: u32) -> Result<Option<u32>, String> {
    if !path.exists() {
        return Ok(None);
    }
    if path.is_dir() {
        return Err(format!(
            "database {name} at {} is a folder, not a SQLite database",
            path.display()
        ));
    }
    let version = file_version(path)
        .map_err(|error| {
            format!(
                "could not read the version of {name} at {}: {error}",
                path.display()
            )
        })?
        .unwrap_or(0);
    if version > target {
        return Err(format!(
            "database {name} at {} is at version {version}, newer than this program supports ({target}): \
             use a newer POP Harness or restore a backup",
            path.display()
        ));
    }
    Ok(Some(version))
}

fn ensure_cipher_key(
    directory: &Path,
    configuration: &HarnessConfig,
    environment: &config::Environment,
) -> Result<String, String> {
    if let Some(value) = environment.get(config::VAR_CIPHER)
        && !value.trim().is_empty()
    {
        return Ok(value.clone());
    }
    let path = cipher_key_path(directory);
    if path.exists() {
        return read_cipher_key(&path);
    }
    let harness = configuration.harness_db();
    let rag = configuration.rag_db();
    if harness.exists() || rag.exists() {
        return Err(format!(
            "an existing database was found but the cipher key is missing: restore {} or set {}; no new key was created",
            path.display(),
            config::VAR_CIPHER
        ));
    }
    let value = token::generate_secret();
    let secrets = directory.join(SECRETS_DIR);
    ensure_private_directory(&secrets)?;
    write_private_atomic(&path, format!("{value}\n").as_bytes())?;
    tracing::info!(
        target: "poph::managed",
        path = %path.display(),
        "cipher key created in the data folder"
    );
    Ok(value)
}

fn read_cipher_key(path: &Path) -> Result<String, String> {
    let text = fs::read_to_string(path)
        .map_err(|error| format!("could not read the cipher key {}: {error}", path.display()))?;
    let value = text.trim();
    if value.is_empty() {
        return Err(format!(
            "the cipher key file {} is empty: restore it or set {}",
            path.display(),
            config::VAR_CIPHER
        ));
    }
    Ok(value.to_owned())
}

fn ensure_first_admin_token(
    directory: &Path,
    configuration: &mut HarnessConfig,
) -> Result<(), String> {
    let _lock = lock_managed_write(directory)?;
    let token_path = first_token_path(directory);
    let mut managed = read_managed(directory)?.unwrap_or(ManagedFile {
        version: MANAGED_VERSION,
        tokens: Vec::new(),
    });
    let created = if managed.tokens.is_empty() {
        let (value, hash) = new_global_token()?;
        write_private_atomic(&token_path, format!("{value}\n").as_bytes())?;
        managed.tokens.push(ManagedToken {
            label: FIRST_TOKEN_LABEL.to_owned(),
            hash,
        });
        write_managed(directory, &managed)?;
        true
    } else {
        if token_path.exists() {
            log_first_token_present(&token_path);
        }
        false
    };
    if created {
        log_first_token_created(&token_path);
    }
    for managed_token in &managed.tokens {
        let configured = configuration
            .admin
            .global_tokens
            .iter()
            .any(|configured| configured.hash == managed_token.hash);
        if !configured {
            configuration.admin.global_tokens.push(GlobalTokenConfig {
                label: managed_token.label.clone(),
                hash: managed_token.hash.clone(),
            });
        }
    }
    Ok(())
}

fn new_global_token() -> Result<(String, String), String> {
    let value = format!("{}{}", token::GLOBAL_PREFIX, token::generate_secret());
    let hash = token::generate_hash(&value)?;
    Ok((value, hash))
}

fn log_first_token_created(path: &Path) {
    let command = format!("cat {}", path.display());
    tracing::warn!(
        target: "poph::managed",
        path = %path.display(),
        %command,
        "first admin token created; read it with the command and remove the file after storing the token"
    );
}

fn log_first_token_present(path: &Path) {
    let command = format!("cat {}", path.display());
    tracing::info!(
        target: "poph::managed",
        path = %path.display(),
        %command,
        "first admin token file still exists; read it with the command and remove the file after storing the token"
    );
}

fn read_managed(directory: &Path) -> Result<Option<ManagedFile>, String> {
    let path = directory.join(MANAGED_FILE);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("could not read {}: {error}", path.display())),
    };
    let file: ManagedFile = serde_json::from_str(&text).map_err(|error| {
        format!(
            "{} is not a valid managed state file: {error}",
            path.display()
        )
    })?;
    if file.version != MANAGED_VERSION {
        return Err(format!(
            "{} is at version {}, and this program supports version {MANAGED_VERSION}",
            path.display(),
            file.version
        ));
    }
    if file
        .tokens
        .iter()
        .any(|managed| managed.label.trim().is_empty() || managed.hash.is_empty())
    {
        return Err(format!(
            "{} has a token entry without a label or hash",
            path.display()
        ));
    }
    Ok(Some(file))
}

fn write_managed(directory: &Path, managed: &ManagedFile) -> Result<(), String> {
    let path = directory.join(MANAGED_FILE);
    let mut text = serde_json::to_string_pretty(managed)
        .map_err(|error| format!("could not encode {}: {error}", path.display()))?;
    text.push('\n');
    write_private_atomic(&path, text.as_bytes())
}

fn back_up_and_migrate(
    directory: &Path,
    configuration: &HarnessConfig,
    plan: &DatabasePlan,
) -> Result<(), String> {
    let harness = configuration.harness_db();
    let rag = configuration.rag_db();
    let backup = back_up_databases(directory, &harness, &rag, plan.backup_version())?;
    tracing::info!(
        target: "poph::managed",
        path = %backup.display(),
        "database backup created before migration"
    );
    migrate_databases(&harness, &rag).map_err(|error| {
        format!(
            "could not migrate the databases after backing them up to {}: {error}",
            backup.display()
        )
    })?;
    tracing::info!(
        target: "poph::managed",
        path = %backup.display(),
        "databases migrated"
    );
    prune_backups(directory, &backup);
    Ok(())
}

fn back_up_databases(
    directory: &Path,
    harness: &Path,
    rag: &Path,
    version_label: u32,
) -> Result<PathBuf, String> {
    let root = directory.join(BACKUPS_DIR);
    let result = (|| -> Result<PathBuf, String> {
        ensure_private_directory(&root)?;
        let backup_dir = create_backup_directory(&root, version_label)?;
        for source in [harness, rag] {
            if !source.exists() {
                continue;
            }
            if let Err(error) = copy_database(source, &backup_dir) {
                let _ = fs::remove_dir_all(&backup_dir);
                return Err(error);
            }
        }
        Ok(backup_dir)
    })();
    result.map_err(|error| {
        format!("could not back up the databases before migration; nothing was migrated: {error}")
    })
}

fn create_backup_directory(root: &Path, version_label: u32) -> Result<PathBuf, String> {
    let stamp = utc_stamp(now_millis());
    let base = format!("{version_label}-{stamp}");
    for attempt in 1..=1000_u32 {
        let name = if attempt == 1 {
            base.clone()
        } else {
            format!("{base}-{attempt}")
        };
        let path = root.join(name);
        match fs::create_dir(&path) {
            Ok(()) => {
                set_private_directory_permissions(&path)?;
                return Ok(path);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => {
                return Err(format!(
                    "could not create the backup folder {}: {error}",
                    path.display()
                ));
            }
        }
    }
    Err(format!(
        "could not create a unique backup folder under {}",
        root.display()
    ))
}

fn copy_database(source: &Path, backup_dir: &Path) -> Result<(), String> {
    let name = source
        .file_name()
        .ok_or_else(|| format!("database path {} has no file name", source.display()))?;
    let destination = backup_dir.join(name);
    let connection = Connection::open_with_flags(
        source,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|error| format!("could not open {} for copying: {error}", source.display()))?;
    connection
        .busy_timeout(Duration::from_secs(5))
        .map_err(|error| {
            format!(
                "could not configure {} for copying: {error}",
                source.display()
            )
        })?;
    connection
        .execute("VACUUM INTO ?1", [destination.to_string_lossy().as_ref()])
        .map_err(|error| {
            format!(
                "could not copy {} to {}: {error}",
                source.display(),
                destination.display()
            )
        })?;
    set_private_file_permissions(&destination)?;
    let source_version = file_version(source).map_err(|error| {
        format!(
            "could not read the version of {}: {error}",
            source.display()
        )
    })?;
    let copy_version = file_version(&destination).map_err(|error| {
        format!(
            "could not read the version of the backup {}: {error}",
            destination.display()
        )
    })?;
    if source_version != copy_version {
        return Err(format!(
            "the backup {} has version {copy_version:?} instead of {source_version:?}",
            destination.display()
        ));
    }
    Ok(())
}

fn prune_backups(directory: &Path, protected: &Path) {
    let root = directory.join(BACKUPS_DIR);
    let entries = match fs::read_dir(&root) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    let mut backups: Vec<(String, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let Some((version, stamp)) = name.split_once('-') else {
            continue;
        };
        if version.is_empty() || !version.chars().all(|character| character.is_ascii_digit()) {
            continue;
        }
        let base_stamp = stamp.split_once('-').map(|(head, _)| head).unwrap_or(stamp);
        if !valid_stamp(base_stamp) {
            continue;
        }
        backups.push((stamp.to_owned(), path));
    }
    backups.sort_by(|left, right| right.0.cmp(&left.0));
    let mut keep = Vec::new();
    if backups.iter().any(|(_, path)| path == protected) {
        keep.push(protected.to_path_buf());
    }
    for (_, path) in &backups {
        if keep.len() >= KEEP_BACKUPS {
            break;
        }
        if path != protected {
            keep.push(path.clone());
        }
    }
    for (_, path) in backups {
        if keep.contains(&path) {
            continue;
        }
        if let Err(error) = fs::remove_dir_all(&path) {
            tracing::warn!(
                target: "poph::managed",
                path = %path.display(),
                %error,
                "could not remove an old database backup"
            );
        }
    }
}

fn ensure_private_directory(path: &Path) -> Result<(), String> {
    match fs::metadata(path) {
        Ok(metadata) => {
            if !metadata.is_dir() {
                return Err(format!("{} exists and is not a folder", path.display()));
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir(path)
                .map_err(|error| format!("could not create {}: {error}", path.display()))?;
        }
        Err(error) => {
            return Err(format!("could not inspect {}: {error}", path.display()));
        }
    }
    set_private_directory_permissions(path)
}

#[cfg(unix)]
fn set_private_directory_permissions(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))
        .map_err(|error| format!("could not protect {}: {error}", path.display()))
}

#[cfg(not(unix))]
fn set_private_directory_permissions(_path: &Path) -> Result<(), String> {
    Ok(())
}

#[cfg(unix)]
fn set_private_file_permissions(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
        .map_err(|error| format!("could not protect {}: {error}", path.display()))
}

#[cfg(not(unix))]
fn set_private_file_permissions(_path: &Path) -> Result<(), String> {
    Ok(())
}

fn write_private_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("{} has no usable file name", path.display()))?;
    let temp = parent.join(format!(
        ".{name}.tmp-{}-{}",
        std::process::id(),
        now_millis()
    ));
    let result = (|| -> Result<(), String> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options
            .open(&temp)
            .map_err(|error| format!("could not create {}: {error}", temp.display()))?;
        file.write_all(bytes)
            .map_err(|error| format!("could not write {}: {error}", temp.display()))?;
        file.sync_all()
            .map_err(|error| format!("could not sync {}: {error}", temp.display()))?;
        set_private_file_permissions(&temp)?;
        fs::rename(&temp, path)
            .map_err(|error| format!("could not replace {}: {error}", path.display()))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn utc_stamp(millis: u64) -> String {
    let seconds = (millis / 1000) as i64;
    let remainder = millis % 1000;
    let days = seconds.div_euclid(86_400);
    let within_day = seconds.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let hour = within_day / 3600;
    let minute = (within_day % 3600) / 60;
    let second = within_day % 60;
    format!("{year:04}{month:02}{day:02}T{hour:02}{minute:02}{second:02}{remainder:03}Z")
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let shifted = days + 719_468;
    let era = if shifted >= 0 {
        shifted
    } else {
        shifted - 146_096
    } / 146_097;
    let day_of_era = (shifted - era * 146_097) as u64;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era as i64 + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_prime + 2) / 5 + 1) as u32;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    } as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

fn valid_stamp(stamp: &str) -> bool {
    let bytes = stamp.as_bytes();
    bytes.len() == 19
        && bytes[8] == b'T'
        && bytes[18] == b'Z'
        && bytes
            .iter()
            .enumerate()
            .all(|(index, byte)| index == 8 || index == 18 || byte.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    const ENV_KEY: &str = "env-cipher-key-sentinel";
    const FILE_KEY: &str = "file-cipher-key-sentinel";

    fn temp_dir(label: &str) -> PathBuf {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let index = COUNTER.fetch_add(1, Ordering::Relaxed);
        let directory = std::env::temp_dir().join(format!(
            "poph-managed-unit-{label}-{}-{index}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).expect("creates the test folder");
        directory
    }

    fn config_for(directory: &Path) -> HarnessConfig {
        let mut configuration = HarnessConfig::default();
        configuration.data.directory = directory.join("data");
        configuration
    }

    #[test]
    fn utc_stamp_formats_epoch_and_known_date() {
        assert_eq!(utc_stamp(0), "19700101T000000000Z");
        assert_eq!(utc_stamp(1_700_000_000_123), "20231114T221320123Z");
        assert!(valid_stamp("20261224T205200123Z"));
        assert!(!valid_stamp("20261224T20520012Z"));
        assert!(!valid_stamp("2026-12-24T20:52:00Z"));
    }

    #[test]
    fn environment_key_takes_priority_over_file_and_creates_nothing() {
        let folder = temp_dir("priority");
        let configuration = config_for(&folder);
        let directory = &configuration.data.directory;
        create_data_directory(directory).expect("data folder");
        let path = cipher_key_path(directory);
        ensure_private_directory(&directory.join(SECRETS_DIR)).expect("secrets folder");
        write_private_atomic(&path, FILE_KEY.as_bytes()).expect("writes key");
        let environment =
            config::Environment::from([(config::VAR_CIPHER.to_owned(), ENV_KEY.to_owned())]);
        let key = ensure_cipher_key(directory, &configuration, &environment).expect("resolves");
        assert_eq!(key, ENV_KEY);
        assert_eq!(fs::read_to_string(&path).expect("reads"), FILE_KEY);
    }

    #[test]
    fn file_key_is_used_without_environment_and_missing_key_on_existing_database_is_refused() {
        let folder = temp_dir("file");
        let configuration = config_for(&folder);
        let directory = &configuration.data.directory;
        create_data_directory(directory).expect("data folder");
        let environment = config::Environment::new();
        let created = ensure_cipher_key(directory, &configuration, &environment).expect("creates");
        assert_eq!(created.len(), 64);
        assert!(created.chars().all(|c| c.is_ascii_hexdigit()));
        let path = cipher_key_path(directory);
        assert_eq!(fs::read_to_string(&path).expect("reads").trim(), created);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).expect("stat").permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
            let dir_mode = fs::metadata(directory.join(SECRETS_DIR))
                .expect("stat")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(dir_mode, 0o700);
        }
        let reused = ensure_cipher_key(directory, &configuration, &environment).expect("reuses");
        assert_eq!(reused, created);

        fs::remove_file(&path).expect("removes key");
        fs::write(configuration.harness_db(), b"database placeholder").expect("db file");
        let error = ensure_cipher_key(directory, &configuration, &environment)
            .expect_err("must refuse missing key");
        assert!(error.contains("cipher key is missing"), "{error}");
        assert!(error.contains("no new key"), "{error}");
        assert!(!path.exists());
    }

    #[test]
    fn environment_cipher_key_preserves_raw_bytes_for_managed_and_normal_modes() {
        let raw = "poph-cipher-key-with-trailing-newline\n";
        let folder = temp_dir("raw-key");
        let configuration = config_for(&folder);
        let directory = &configuration.data.directory;
        create_data_directory(directory).expect("data folder");
        let environment =
            config::Environment::from([(config::VAR_CIPHER.to_owned(), raw.to_owned())]);
        let managed_value =
            ensure_cipher_key(directory, &configuration, &environment).expect("resolves");
        assert_eq!(managed_value, raw);
        assert!(!cipher_key_path(directory).exists());
        let normal = CipherKey::derive(raw).expect("normal mode key");
        let managed = CipherKey::derive(&managed_value).expect("managed mode key");
        let mut secrets = BTreeMap::new();
        secrets.insert(
            "token".to_owned(),
            "secret-value-that-must-survive".to_owned(),
        );
        let from_normal = normal.cifrar(&secrets).expect("normal mode encrypts");
        assert_eq!(
            managed
                .decifrar(&from_normal)
                .expect("managed mode decrypts"),
            secrets
        );
        let from_managed = managed.cifrar(&secrets).expect("managed mode encrypts");
        assert_eq!(
            normal
                .decifrar(&from_managed)
                .expect("normal mode decrypts"),
            secrets
        );
        let trimmed = CipherKey::derive(raw.trim()).expect("trimmed key");
        assert!(
            trimmed.decifrar(&from_normal).is_err(),
            "the environment value must not be trimmed"
        );
    }

    #[test]
    fn blank_environment_cipher_key_is_ignored() {
        let folder = temp_dir("blank-key");
        let configuration = config_for(&folder);
        let directory = &configuration.data.directory;
        create_data_directory(directory).expect("data folder");
        let environment =
            config::Environment::from([(config::VAR_CIPHER.to_owned(), "  \n".to_owned())]);
        let value =
            ensure_cipher_key(directory, &configuration, &environment).expect("creates key");
        assert_eq!(value.len(), 64);
        assert_eq!(
            fs::read_to_string(cipher_key_path(directory))
                .expect("reads key")
                .trim(),
            value
        );
    }

    #[test]
    fn prune_backups_keeps_the_three_newest_directories() {
        let folder = temp_dir("prune");
        let configuration = config_for(&folder);
        let root = configuration.data.directory.join(BACKUPS_DIR);
        fs::create_dir_all(&root).expect("backups folder");
        for (index, stamp) in [
            "20260101T000000000Z",
            "20260102T000000000Z",
            "20260103T000000000Z",
            "20260104T000000000Z",
            "20260105T000000000Z",
        ]
        .iter()
        .enumerate()
        {
            let version = 10 + index;
            fs::create_dir(root.join(format!("{version}-{stamp}"))).expect("backup folder");
        }
        fs::create_dir(root.join("not-a-backup")).expect("unrelated folder");
        fs::write(root.join("20-20260106T000000000Z"), b"file").expect("unrelated file");
        let protected = root.join("10-20260101T000000000Z");
        prune_backups(&configuration.data.directory, &protected);
        let mut names: Vec<String> = fs::read_dir(&root)
            .expect("lists")
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(
            names,
            vec![
                "10-20260101T000000000Z",
                "13-20260104T000000000Z",
                "14-20260105T000000000Z",
                "20-20260106T000000000Z",
                "not-a-backup"
            ]
        );
    }
}
