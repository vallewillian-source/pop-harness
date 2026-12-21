use std::collections::VecDeque;
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

pub use super::redact::{REDACTED_VALUE, redact_secrets};
use super::redact::{normalize_secret_values, redact_normalized};

pub const DEFAULT_LOG_MAX_BYTES: u64 = 10 * 1024 * 1024;
pub const DEFAULT_LOG_MAX_FILES: usize = 3;
pub const DEFAULT_RECENT_LOG_LINES: usize = 40;
pub const LOG_FILE_MODE: u32 = 0o600;
pub const LOG_DIR_MODE: u32 = 0o700;

#[derive(Debug, Clone)]
pub struct ServerLogOptions {
    pub log_path: PathBuf,
    pub max_bytes: u64,
    pub max_files: usize,
    pub recent_lines: usize,
    pub secret_values: Vec<String>,
}

impl ServerLogOptions {
    pub fn new(log_path: impl Into<PathBuf>) -> Self {
        Self {
            log_path: log_path.into(),
            max_bytes: DEFAULT_LOG_MAX_BYTES,
            max_files: DEFAULT_LOG_MAX_FILES,
            recent_lines: DEFAULT_RECENT_LOG_LINES,
            secret_values: Vec::new(),
        }
    }

    pub fn with_max_bytes(mut self, max_bytes: u64) -> Self {
        self.max_bytes = max_bytes;
        self
    }

    pub fn with_max_files(mut self, max_files: usize) -> Self {
        self.max_files = max_files;
        self
    }

    pub fn with_recent_lines(mut self, recent_lines: usize) -> Self {
        self.recent_lines = recent_lines;
        self
    }

    pub fn with_secret_values<I, S>(mut self, values: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        self.secret_values = values
            .into_iter()
            .map(|value| value.as_ref().to_string())
            .collect();
        self
    }
}

#[derive(Debug)]
pub struct ServerLog {
    log_path: PathBuf,
    max_bytes: u64,
    max_files: usize,
    recent_limit: usize,
    recent: VecDeque<String>,
    secret_values: Vec<String>,
    size: u64,
}

impl ServerLog {
    pub fn new(options: ServerLogOptions) -> Self {
        let log_path = options.log_path;
        if let Some(parent) = log_path.parent()
            && !parent.as_os_str().is_empty()
        {
            let mut builder = DirBuilder::new();
            builder.recursive(true);
            #[cfg(unix)]
            builder.mode(LOG_DIR_MODE);
            let _ = builder.create(parent);
        }
        let size = file_size(&log_path);
        Self {
            log_path,
            max_bytes: options.max_bytes,
            max_files: options.max_files,
            recent_limit: options.recent_lines,
            recent: VecDeque::new(),
            secret_values: normalize_secret_values(&options.secret_values),
            size,
        }
    }

    pub fn set_secret_values<I, S>(&mut self, values: I)
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let collected: Vec<String> = values
            .into_iter()
            .map(|value| value.as_ref().to_string())
            .collect();
        self.secret_values = normalize_secret_values(&collected);
    }

    pub fn append_line(&mut self, line: &str) {
        let redacted = redact_normalized(line, &self.secret_values);
        if redacted.is_empty() {
            return;
        }
        self.recent.push_back(redacted.clone());
        while self.recent.len() > self.recent_limit {
            self.recent.pop_front();
        }
        let data = format!("{redacted}\n");
        let bytes = data.len() as u64;
        if self.size > 0 && self.size.saturating_add(bytes) > self.max_bytes {
            self.rotate();
        }
        match self.write_append(data.as_bytes()) {
            Ok(()) => self.size = self.size.saturating_add(bytes),
            Err(_) => self.size = file_size(&self.log_path),
        }
    }

    pub fn append(&mut self, text: &str) {
        for part in text.split('\n') {
            let part = part.strip_suffix('\r').unwrap_or(part);
            if !part.is_empty() {
                self.append_line(part);
            }
        }
    }

    pub fn recent_lines(&self) -> Vec<String> {
        self.recent.iter().cloned().collect()
    }

    pub fn recent_lines_limited(&self, limit: usize) -> Vec<String> {
        if limit == 0 {
            return Vec::new();
        }
        let skip = self.recent.len().saturating_sub(limit);
        self.recent.iter().skip(skip).cloned().collect()
    }

    fn write_append(&self, data: &[u8]) -> std::io::Result<()> {
        let mut options = OpenOptions::new();
        options.append(true).create(true);
        #[cfg(unix)]
        options.mode(LOG_FILE_MODE);
        let mut file = options.open(&self.log_path)?;
        file.write_all(data)?;
        #[cfg(unix)]
        let _ = fs::set_permissions(&self.log_path, fs::Permissions::from_mode(LOG_FILE_MODE));
        Ok(())
    }

    fn rotate(&mut self) {
        let result = (|| -> std::io::Result<()> {
            if self.max_files <= 1 {
                remove_if_exists(&self.log_path)?;
                return Ok(());
            }
            remove_if_exists(&archive_path(&self.log_path, self.max_files - 1))?;
            if self.max_files > 2 {
                for index in (1..=self.max_files - 2).rev() {
                    let source = archive_path(&self.log_path, index);
                    if source.exists() {
                        fs::rename(&source, archive_path(&self.log_path, index + 1))?;
                    }
                }
            }
            if self.log_path.exists() {
                fs::rename(&self.log_path, archive_path(&self.log_path, 1))?;
            }
            Ok(())
        })();
        match result {
            Ok(()) => self.size = 0,
            Err(_) => self.size = file_size(&self.log_path),
        }
    }
}

pub fn create_server_log(options: ServerLogOptions) -> ServerLog {
    ServerLog::new(options)
}

fn archive_path(log_path: &Path, index: usize) -> PathBuf {
    let mut name = log_path.as_os_str().to_os_string();
    name.push(format!(".{index}"));
    PathBuf::from(name)
}

fn remove_if_exists(path: &Path) -> std::io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn file_size(path: &Path) -> u64 {
    fs::metadata(path).map(|meta| meta.len()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::{
        DEFAULT_LOG_MAX_BYTES, DEFAULT_LOG_MAX_FILES, DEFAULT_RECENT_LOG_LINES, LOG_FILE_MODE,
        REDACTED_VALUE, ServerLog, ServerLogOptions, redact_secrets,
    };
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TempRoot {
        path: PathBuf,
    }

    impl TempRoot {
        fn new(label: &str) -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let id = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "poph-log-file-{}-{}-{}",
                std::process::id(),
                label,
                id
            ));
            fs::create_dir_all(&path).expect("temp root");
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempRoot {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[cfg(unix)]
    fn mode_of(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path).expect("metadata").permissions().mode() & 0o777
    }

    #[test]
    fn uses_the_documented_defaults() {
        assert_eq!(DEFAULT_LOG_MAX_BYTES, 10 * 1024 * 1024);
        assert_eq!(DEFAULT_LOG_MAX_FILES, 3);
        assert_eq!(DEFAULT_RECENT_LOG_LINES, 40);
    }

    #[test]
    fn writes_redacted_lines_and_keeps_the_latest_lines_in_memory() {
        let root = TempRoot::new("redacted");
        let log_path = root.path().join("logs").join("poph.log");
        let mut log = ServerLog::new(
            ServerLogOptions::new(&log_path).with_secret_values(["shared-secret-value"]),
        );
        log.append_line("first line");
        log.append_line("secret is shared-secret-value here");
        log.append_line("Authorization: Bearer token-123456789");
        let content = fs::read_to_string(&log_path).expect("log content");
        assert!(content.contains("first line"));
        assert!(!content.contains("shared-secret-value"));
        assert!(!content.contains("token-123456789"));
        assert!(content.contains(REDACTED_VALUE));
        assert_eq!(log.recent_lines_limited(2).len(), 2);
        assert_eq!(log.recent_lines().len(), 3);
        #[cfg(unix)]
        assert_eq!(mode_of(&log_path), LOG_FILE_MODE);
        #[cfg(unix)]
        assert_eq!(mode_of(&root.path().join("logs")), 0o700);
    }

    #[test]
    fn keeps_only_the_latest_forty_lines_by_default() {
        let root = TempRoot::new("tail");
        let mut log = ServerLog::new(ServerLogOptions::new(root.path().join("poph.log")));
        for index in 1..=50 {
            log.append_line(&format!("line-{index}"));
        }
        let recent = log.recent_lines();
        assert_eq!(recent.len(), 40);
        assert_eq!(recent[0], "line-11");
        assert_eq!(recent[39], "line-50");
    }

    #[test]
    fn rotates_at_the_size_limit_and_keeps_three_files() {
        let root = TempRoot::new("rotate");
        let mut log = ServerLog::new(
            ServerLogOptions::new(root.path().join("poph.log"))
                .with_max_bytes(50)
                .with_max_files(3),
        );
        for index in 1..=10 {
            log.append_line(&format!("line-{index:02}-{}", "x".repeat(14)));
        }
        let mut files: Vec<String> = fs::read_dir(root.path())
            .expect("log dir")
            .map(|entry| {
                entry
                    .expect("entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        files.sort();
        assert_eq!(files, vec!["poph.log", "poph.log.1", "poph.log.2"]);
        assert!(!root.path().join("poph.log.3").exists());
        let combined: String = files
            .iter()
            .map(|name| fs::read_to_string(root.path().join(name)).expect("archive"))
            .collect();
        assert!(!combined.contains("line-01"));
        assert!(!combined.contains("line-03"));
        assert!(combined.contains("line-05"));
        assert!(combined.contains("line-09"));
        assert!(combined.contains("line-10"));
        for name in files {
            #[cfg(unix)]
            assert_eq!(mode_of(&root.path().join(name)), LOG_FILE_MODE);
        }
    }

    #[test]
    fn drops_the_oldest_archive_beyond_the_configured_file_count() {
        let root = TempRoot::new("archive");
        let mut log = ServerLog::new(
            ServerLogOptions::new(root.path().join("poph.log"))
                .with_max_bytes(30)
                .with_max_files(2),
        );
        for index in 1..=6 {
            log.append_line(&format!("entry-{index}-{}", "y".repeat(8)));
        }
        let mut files: Vec<String> = fs::read_dir(root.path())
            .expect("log dir")
            .map(|entry| {
                entry
                    .expect("entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        files.sort();
        assert_eq!(files, vec!["poph.log", "poph.log.1"]);
        let combined: String = files
            .iter()
            .map(|name| fs::read_to_string(root.path().join(name)).expect("archive"))
            .collect();
        assert!(!combined.contains("entry-1-"));
        assert!(combined.contains("entry-6-"));
    }

    #[test]
    fn keeps_only_the_active_file_when_max_files_is_one() {
        let root = TempRoot::new("single");
        let mut log = ServerLog::new(
            ServerLogOptions::new(root.path().join("poph.log"))
                .with_max_bytes(20)
                .with_max_files(1),
        );
        for index in 1..=5 {
            log.append_line(&format!("item-{index}-{}", "z".repeat(10)));
        }
        let files: Vec<String> = fs::read_dir(root.path())
            .expect("log dir")
            .map(|entry| {
                entry
                    .expect("entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(files, vec!["poph.log"]);
        let content = fs::read_to_string(root.path().join("poph.log")).expect("log");
        assert!(!content.contains("item-1-"));
        assert!(content.contains("item-5-"));
    }

    #[test]
    fn redacts_exact_values_supplied_through_the_setter() {
        let root = TempRoot::new("setter");
        let log_path = root.path().join("poph.log");
        let mut log = ServerLog::new(ServerLogOptions::new(&log_path));
        log.set_secret_values(["late-secret-value"]);
        log.append_line("payload late-secret-value end");
        let content = fs::read_to_string(&log_path).expect("log");
        assert!(!content.contains("late-secret-value"));
        assert!(log.recent_lines()[0].contains(REDACTED_VALUE));
    }

    #[test]
    fn append_splits_lines_and_skips_empty_parts() {
        let root = TempRoot::new("append");
        let log_path = root.path().join("poph.log");
        let mut log = ServerLog::new(ServerLogOptions::new(&log_path));
        log.append("alpha\r\n\r\nbeta\n");
        let content = fs::read_to_string(&log_path).expect("log");
        assert_eq!(content, "alpha\nbeta\n");
        assert_eq!(log.recent_lines(), vec!["alpha", "beta"]);
    }

    #[test]
    fn exported_redaction_matches_the_log_rules() {
        let text = redact_secrets("POPH_CIPHER_KEY=supersecret-value", &[] as &[&str]);
        assert_eq!(text, format!("POPH_CIPHER_KEY={REDACTED_VALUE}"));
    }
}
