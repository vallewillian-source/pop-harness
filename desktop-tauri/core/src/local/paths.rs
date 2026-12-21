use std::path::Path;

pub const SERVER_RESOURCE_DIR: &str = "server";

pub const SERVER_CONFIG_FILENAME: &str = "poph.toml";

pub const SERVER_STATE_FILENAME: &str = "state.json";

pub const SERVER_SECRETS_FILENAME: &str = "secrets.bin";

pub const SERVER_DATA_DIRNAME: &str = "data";

pub const SERVER_LOGS_DIRNAME: &str = "logs";

pub const SERVER_LOG_FILENAME: &str = "poph.log";

pub const POPH_BINARY_BASENAME: &str = "poph";

pub const POPH_EXTRACTOR_BASENAME: &str = "poph-extractor";

pub const TAURI_DATA_DIR_SUFFIX: &str = "-tauri";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerPlatform {
    Linux,
    Macos,
    Windows,
}

impl ServerPlatform {
    pub fn current() -> Self {
        if cfg!(target_os = "windows") {
            ServerPlatform::Windows
        } else if cfg!(target_os = "macos") {
            ServerPlatform::Macos
        } else {
            ServerPlatform::Linux
        }
    }

    pub fn separator(self) -> char {
        match self {
            ServerPlatform::Windows => '\\',
            _ => '/',
        }
    }
}

pub struct ServerDirOptions<'a> {
    pub platform: ServerPlatform,
    pub home_dir: &'a str,
    pub env: &'a dyn Fn(&str) -> Option<String>,
    pub override_dir: Option<&'a str>,
    pub data_dir_suffix: &'a str,
    pub current_dir: &'a str,
}

impl<'a> ServerDirOptions<'a> {
    pub fn new(
        platform: ServerPlatform,
        home_dir: &'a str,
        env: &'a dyn Fn(&str) -> Option<String>,
    ) -> Self {
        ServerDirOptions {
            platform,
            home_dir,
            env,
            override_dir: None,
            data_dir_suffix: TAURI_DATA_DIR_SUFFIX,
            current_dir: ".",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerPaths {
    pub server_dir: String,
    pub data_dir: String,
    pub config_path: String,
    pub state_path: String,
    pub secrets_path: String,
    pub logs_dir: String,
    pub log_path: String,
}

fn non_empty(value: Option<&str>) -> Option<String> {
    let raw = value?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn is_root_segment(platform: ServerPlatform, segment: &str) -> bool {
    match platform {
        ServerPlatform::Windows => {
            let bytes = segment.as_bytes();
            bytes.len() >= 3
                && bytes[0].is_ascii_alphabetic()
                && bytes[1] == b':'
                && (bytes[2] == b'\\' || bytes[2] == b'/')
                && segment.trim_matches(|c| c == '\\' || c == '/').len() == 2
        }
        _ => segment.starts_with('/'),
    }
}

pub(crate) fn join_platform_path(platform: ServerPlatform, parts: &[&str]) -> String {
    let separator = platform.separator();
    let mut joined = String::new();
    for part in parts {
        if part.is_empty() {
            continue;
        }
        let trimmed_end = part.trim_end_matches(['/', '\\']);
        let segment = trimmed_end;
        if segment.is_empty() {
            continue;
        }
        if joined.is_empty() {
            joined.push_str(segment);
            if is_root_segment(platform, segment) && !joined.ends_with(separator) {
                joined.push(separator);
            }
        } else {
            if !joined.ends_with(separator) {
                joined.push(separator);
            }
            let stripped = segment.trim_start_matches(['/', '\\']);
            joined.push_str(stripped);
        }
    }
    if joined.is_empty() {
        ".".to_string()
    } else {
        joined
    }
}

fn is_absolute_path(platform: ServerPlatform, value: &str) -> bool {
    match platform {
        ServerPlatform::Windows => {
            let bytes = value.as_bytes();
            (bytes.len() >= 2 && bytes[1] == b':')
                || value.starts_with('\\')
                || value.starts_with('/')
        }
        _ => value.starts_with('/'),
    }
}

fn normalize_path(platform: ServerPlatform, value: &str) -> String {
    let separator = platform.separator();
    let root = if is_root_segment(platform, value) {
        let drive = if platform == ServerPlatform::Windows && value.len() >= 2 {
            value[..2].to_string()
        } else {
            String::new()
        };
        format!("{drive}{separator}")
    } else if matches!(platform, ServerPlatform::Linux | ServerPlatform::Macos)
        && value.starts_with('/')
    {
        separator.to_string()
    } else {
        String::new()
    };
    let mut segments: Vec<&str> = Vec::new();
    for segment in value.split(['/', '\\']) {
        match segment {
            "" | "." => {}
            ".." => {
                if segments.last().is_some_and(|last| *last != "..") {
                    segments.pop();
                } else if root.is_empty() {
                    segments.push("..");
                }
            }
            other => segments.push(other),
        }
    }
    if root.is_empty() {
        if segments.is_empty() {
            ".".to_string()
        } else {
            segments.join(&separator.to_string())
        }
    } else if segments.is_empty() {
        root
    } else {
        format!("{root}{}", segments.join(&separator.to_string()))
    }
}

fn resolve_override(platform: ServerPlatform, override_dir: &str, current_dir: &str) -> String {
    if is_absolute_path(platform, override_dir) {
        normalize_path(platform, override_dir)
    } else {
        let joined = join_platform_path(platform, &[current_dir, override_dir]);
        normalize_path(platform, &joined)
    }
}

pub fn linux_data_dirname(data_dir_suffix: &str) -> String {
    format!("pop-harness{data_dir_suffix}")
}

pub fn resolve_server_dir(options: &ServerDirOptions<'_>) -> String {
    if let Some(override_dir) = non_empty(options.override_dir) {
        return resolve_override(options.platform, &override_dir, options.current_dir);
    }
    match options.platform {
        ServerPlatform::Windows => {
            let base = non_empty((options.env)("LOCALAPPDATA").as_deref()).unwrap_or_else(|| {
                join_platform_path(
                    ServerPlatform::Windows,
                    &[options.home_dir, "AppData", "Local"],
                )
            });
            join_platform_path(
                ServerPlatform::Windows,
                &[&base, "POP Harness", SERVER_RESOURCE_DIR],
            )
        }
        ServerPlatform::Macos => join_platform_path(
            ServerPlatform::Macos,
            &[
                options.home_dir,
                "Library",
                "Application Support",
                "POP Harness",
                SERVER_RESOURCE_DIR,
            ],
        ),
        ServerPlatform::Linux => {
            let base = non_empty((options.env)("XDG_DATA_HOME").as_deref()).unwrap_or_else(|| {
                join_platform_path(
                    ServerPlatform::Linux,
                    &[options.home_dir, ".local", "share"],
                )
            });
            let dirname = linux_data_dirname(options.data_dir_suffix);
            join_platform_path(
                ServerPlatform::Linux,
                &[&base, &dirname, SERVER_RESOURCE_DIR],
            )
        }
    }
}

pub fn resolve_user_data_dir(
    platform: ServerPlatform,
    home_dir: &str,
    env: &dyn Fn(&str) -> Option<String>,
    override_dir: Option<&str>,
    identifier: &str,
    current_dir: &str,
) -> String {
    if let Some(override_dir) = non_empty(override_dir) {
        return resolve_override(platform, &override_dir, current_dir);
    }
    match platform {
        ServerPlatform::Windows => {
            join_platform_path(platform, &[home_dir, "AppData", "Roaming", identifier])
        }
        ServerPlatform::Macos => join_platform_path(
            platform,
            &[home_dir, "Library", "Application Support", identifier],
        ),
        ServerPlatform::Linux => {
            let base = non_empty(env("XDG_CONFIG_HOME").as_deref())
                .unwrap_or_else(|| join_platform_path(platform, &[home_dir, ".config"]));
            join_platform_path(platform, &[&base, identifier])
        }
    }
}

pub fn server_binary_name(platform: ServerPlatform) -> String {
    match platform {
        ServerPlatform::Windows => format!("{POPH_BINARY_BASENAME}.exe"),
        _ => POPH_BINARY_BASENAME.to_string(),
    }
}

pub fn extractor_binary_name(platform: ServerPlatform) -> String {
    match platform {
        ServerPlatform::Windows => format!("{POPH_EXTRACTOR_BASENAME}.exe"),
        _ => POPH_EXTRACTOR_BASENAME.to_string(),
    }
}

pub fn build_server_paths(server_dir: &str, platform: ServerPlatform) -> ServerPaths {
    let logs_dir = join_platform_path(platform, &[server_dir, SERVER_LOGS_DIRNAME]);
    ServerPaths {
        data_dir: join_platform_path(platform, &[server_dir, SERVER_DATA_DIRNAME]),
        config_path: join_platform_path(platform, &[server_dir, SERVER_CONFIG_FILENAME]),
        state_path: join_platform_path(platform, &[server_dir, SERVER_STATE_FILENAME]),
        secrets_path: join_platform_path(platform, &[server_dir, SERVER_SECRETS_FILENAME]),
        log_path: join_platform_path(platform, &[&logs_dir, SERVER_LOG_FILENAME]),
        logs_dir,
        server_dir: server_dir.to_string(),
    }
}

pub fn resolve_server_paths(options: &ServerDirOptions<'_>) -> ServerPaths {
    build_server_paths(&resolve_server_dir(options), options.platform)
}

fn parse_flag_value<'a>(argv: &[&'a str], flag: &str) -> Option<Option<&'a str>> {
    let prefix = format!("{flag}=");
    let mut index = 0;
    while index < argv.len() {
        let arg = argv[index];
        if let Some(value) = arg.strip_prefix(&prefix) {
            return Some(Some(value));
        }
        if arg == flag {
            let next = argv.get(index + 1).copied();
            return Some(match next {
                Some(value) if !value.starts_with("--") => Some(value),
                _ => None,
            });
        }
        index += 1;
    }
    None
}

fn parse_pop_dir_arg(
    argv: &[&str],
    flag: &str,
    platform: ServerPlatform,
    current_dir: &str,
) -> Option<String> {
    let parsed = parse_flag_value(argv, flag)?;
    let value = parsed?;
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return None;
    }
    Some(resolve_override(platform, trimmed, current_dir))
}

pub fn parse_pop_user_data_arg(
    argv: &[&str],
    platform: ServerPlatform,
    current_dir: &str,
) -> Option<String> {
    parse_pop_dir_arg(argv, "--pop-user-data", platform, current_dir)
}

pub fn parse_pop_server_data_arg(
    argv: &[&str],
    platform: ServerPlatform,
    current_dir: &str,
) -> Option<String> {
    parse_pop_dir_arg(argv, "--pop-server-data", platform, current_dir)
}

pub fn current_dir_string() -> String {
    std::env::current_dir()
        .unwrap_or_else(|_| Path::new(".").to_path_buf())
        .to_string_lossy()
        .into_owned()
}
