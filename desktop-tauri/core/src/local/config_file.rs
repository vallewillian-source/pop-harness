use crate::local::state::write_file_atomic;
use crate::local::types::{DEFAULT_GLOBAL_TOKEN_LABEL, DEFAULT_LLM_KEY_ENV, LlmProviderInput};
use std::io;
use std::path::Path;

pub const DEFAULT_SERVER_ADDRESS: &str = "127.0.0.1";

pub const CONFIG_FILE_MODE: u32 = 0o600;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PophTomlInput {
    pub address: Option<String>,
    pub port: u16,
    pub data_directory: String,
    pub default_locale: String,
    pub llm: Option<LlmProviderInput>,
    pub global_token_hash: Option<String>,
    pub global_token_label: Option<String>,
}

pub fn toml_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{0008}' => out.push_str("\\b"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\u{000c}' => out.push_str("\\f"),
            '\r' => out.push_str("\\r"),
            _ => {
                let code = ch as u32;
                if code < 0x20 || code == 0x7f {
                    out.push_str(&format!("\\u{code:04x}"));
                } else {
                    out.push(ch);
                }
            }
        }
    }
    out.push('"');
    out
}

pub fn render_poph_toml(input: &PophTomlInput) -> String {
    let mut lines: Vec<String> = Vec::new();
    let address = input.address.as_deref().unwrap_or(DEFAULT_SERVER_ADDRESS);
    lines.push("[server]".to_string());
    lines.push(format!("address = {}", toml_string(address)));
    lines.push(format!("port = {}", input.port));
    lines.push(String::new());
    lines.push("[data]".to_string());
    lines.push(format!(
        "directory = {}",
        toml_string(&input.data_directory)
    ));
    lines.push(String::new());
    lines.push("[log]".to_string());
    lines.push("level = \"info\"".to_string());
    lines.push("format = \"json\"".to_string());
    lines.push(String::new());
    if let Some(llm) = &input.llm {
        let key_env = llm.key_env.as_deref().unwrap_or(DEFAULT_LLM_KEY_ENV);
        lines.push("[llm]".to_string());
        lines.push("provider = \"openai_compativel\"".to_string());
        lines.push(format!("url_base = {}", toml_string(&llm.url_base)));
        lines.push(format!("key_env = {}", toml_string(key_env)));
        lines.push(format!("model = {}", toml_string(&llm.model)));
        lines.push(String::new());
    }
    lines.push("[auth]".to_string());
    lines.push("mode = \"token\"".to_string());
    lines.push(String::new());
    lines.push("[ui]".to_string());
    lines.push(format!(
        "default_locale = {}",
        toml_string(&input.default_locale)
    ));
    lines.push(String::new());
    lines.push("[media]".to_string());
    lines.push("backend = \"disk\"".to_string());
    let has_token = matches!(
        input.global_token_hash.as_deref(),
        Some(hash) if !hash.is_empty()
    );
    if has_token && let Some(hash) = &input.global_token_hash {
        let label = input
            .global_token_label
            .as_deref()
            .unwrap_or(DEFAULT_GLOBAL_TOKEN_LABEL);
        lines.push(String::new());
        lines.push("[admin]".to_string());
        lines.push("global_tokens = [".to_string());
        lines.push(format!(
            "  {{ label = {}, hash = {} }},",
            toml_string(label),
            toml_string(hash)
        ));
        lines.push("]".to_string());
    }
    let mut rendered = lines.join("\n");
    rendered.push('\n');
    rendered
}

pub fn write_poph_toml(path: &Path, input: &PophTomlInput) -> io::Result<()> {
    let rendered = render_poph_toml(input);
    write_file_atomic(path, &rendered, CONFIG_FILE_MODE)
}
