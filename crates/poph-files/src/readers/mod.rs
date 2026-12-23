pub mod audio;
pub mod opendocument;
pub mod pdf;
pub mod rtf;
pub mod text;

pub const XML_BLOCK_LIMIT: u64 = 32 * 1024 * 1024;
pub const XML_TOTAL_LIMIT: u64 = 64 * 1024 * 1024;
pub const DEFAULT_CHARACTER_LIMIT: usize = 60_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    Password,
    Damaged,
    Timeout,
    TooLarge,
    NoText,
    Unsupported,
    Dangerous,
}

impl Reason {
    pub const ALL: [Reason; 7] = [
        Reason::Password,
        Reason::Damaged,
        Reason::Timeout,
        Reason::TooLarge,
        Reason::NoText,
        Reason::Unsupported,
        Reason::Dangerous,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Reason::Password => "password",
            Reason::Damaged => "damaged",
            Reason::Timeout => "timeout",
            Reason::TooLarge => "too_large",
            Reason::NoText => "no_text",
            Reason::Unsupported => "unsupported",
            Reason::Dangerous => "dangerous",
        }
    }

    pub fn parse(code: &str) -> Option<Reason> {
        Reason::ALL
            .into_iter()
            .find(|reason| reason.as_str() == code)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub reason: Reason,
    pub message: String,
}

impl Failure {
    pub fn new(reason: Reason, message: impl Into<String>) -> Self {
        Self {
            reason,
            message: message.into(),
        }
    }

    pub fn reason_code(&self) -> &'static str {
        self.reason.as_str()
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for Failure {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loaded {
    pub text: String,
    pub characters: usize,
    pub truncated: bool,
    pub duration_ms: Option<u64>,
    pub extraction_reason: Option<Reason>,
}

pub fn read(format: &str, bytes: &[u8], character_limit: usize) -> Result<Loaded, String> {
    extract(format, bytes, character_limit).map_err(|failure| failure.message)
}

pub fn extract(format: &str, bytes: &[u8], character_limit: usize) -> Result<Loaded, Failure> {
    let format = normalize_format(format);
    if is_dangerous_format(&format) {
        return Err(Failure::new(
            Reason::Dangerous,
            "the file type is potentially dangerous and was not read",
        ));
    }
    if is_script_checkable(&format) && looks_like_script_or_executable(bytes) {
        return Err(Failure::new(
            Reason::Dangerous,
            "the file content is an executable or a script and was not read",
        ));
    }
    if audio::is_audio_format(&format) {
        if bytes.is_empty() {
            return Ok(empty_loaded(None));
        }
        return Ok(audio::extract(bytes));
    }
    if !is_document_format(&format) {
        return Err(Failure::new(
            Reason::Unsupported,
            format!("unknown reading format: {format}"),
        ));
    }
    if bytes.is_empty() {
        return Ok(empty_loaded(Some(Reason::NoText)));
    }
    match format.as_str() {
        "pdf" => pdf::extract(bytes, character_limit),
        "docx" => opendocument::docx(bytes, character_limit),
        "pptx" => opendocument::pptx(bytes, character_limit),
        "xlsx" | "xls" => opendocument::spreadsheet(bytes, character_limit),
        "odt" | "ods" | "odp" => opendocument::opendocument(bytes, character_limit),
        "rtf" => rtf::extract(bytes, character_limit),
        "html" | "htm" => text::extract_html(bytes, character_limit),
        "txt" | "md" | "markdown" | "csv" | "tsv" | "json" | "xml" | "yaml" | "yml" | "log"
        | "ics" | "vcf" | "vcard" => text::extract_plain(bytes, character_limit),
        "doc" | "ppt" => Err(Failure::new(
            Reason::Unsupported,
            "legacy Word and PowerPoint files (.doc and .ppt) are not read; save as .docx, .pptx or PDF",
        )),
        _ => Err(Failure::new(
            Reason::Unsupported,
            format!("unknown reading format: {format}"),
        )),
    }
}

pub(crate) fn normalize_format(format: &str) -> String {
    let clean = format.trim().trim_start_matches('.').to_ascii_lowercase();
    match clean.as_str() {
        "htm" => "html".to_owned(),
        "yml" => "yaml".to_owned(),
        other => other.to_owned(),
    }
}

fn is_dangerous_format(format: &str) -> bool {
    matches!(
        format,
        "dangerous"
            | "exe"
            | "elf"
            | "dll"
            | "so"
            | "com"
            | "scr"
            | "msi"
            | "bat"
            | "cmd"
            | "ps1"
            | "vbs"
            | "vbe"
            | "js"
            | "jse"
            | "wsf"
            | "sh"
            | "bash"
            | "py"
            | "pl"
            | "rb"
            | "php"
            | "jar"
            | "apk"
    )
}

fn is_script_checkable(format: &str) -> bool {
    matches!(
        format,
        "txt"
            | "md"
            | "markdown"
            | "csv"
            | "tsv"
            | "json"
            | "xml"
            | "yaml"
            | "log"
            | "ics"
            | "vcf"
            | "vcard"
            | "rtf"
    )
}

fn is_document_format(format: &str) -> bool {
    matches!(
        format,
        "pdf"
            | "docx"
            | "pptx"
            | "xlsx"
            | "xls"
            | "odt"
            | "ods"
            | "odp"
            | "rtf"
            | "html"
            | "txt"
            | "md"
            | "markdown"
            | "csv"
            | "tsv"
            | "json"
            | "xml"
            | "yaml"
            | "log"
            | "ics"
            | "vcf"
            | "vcard"
            | "doc"
            | "ppt"
    )
}

fn looks_like_script_or_executable(bytes: &[u8]) -> bool {
    if bytes.starts_with(b"\x7fELF") || bytes.starts_with(b"MZ") {
        return true;
    }
    let mach_o = [
        [0xFE, 0xED, 0xFA, 0xCE],
        [0xFE, 0xED, 0xFA, 0xCF],
        [0xCE, 0xFA, 0xED, 0xFE],
        [0xCF, 0xFA, 0xED, 0xFE],
        [0xCA, 0xFE, 0xBA, 0xBE],
    ];
    if mach_o.iter().any(|magic| bytes.starts_with(magic)) {
        return true;
    }
    let start = &bytes[..bytes.len().min(256)];
    let text = String::from_utf8_lossy(start).trim_start().to_lowercase();
    text.starts_with("#!")
        || text.starts_with("<?php")
        || text.starts_with("<script")
        || text.starts_with("@echo")
        || text.starts_with("set-executionpolicy")
        || text.starts_with("powershell")
}

pub(crate) fn empty_loaded(reason: Option<Reason>) -> Loaded {
    Loaded {
        text: String::new(),
        characters: 0,
        truncated: false,
        duration_ms: None,
        extraction_reason: reason,
    }
}

pub(crate) fn finish(text: String, character_limit: usize) -> Loaded {
    let needs_trim = text.trim().len() != text.len();
    let trimmed = if needs_trim {
        text.trim().to_owned()
    } else {
        text
    };
    let characters = trimmed.chars().count();
    let truncated = characters > character_limit;
    let stored = if truncated {
        trimmed.chars().take(character_limit).collect()
    } else {
        trimmed
    };
    let extraction_reason = if characters == 0 {
        Some(Reason::NoText)
    } else {
        None
    };
    Loaded {
        text: stored,
        characters,
        truncated,
        duration_ms: None,
        extraction_reason,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reason_codes_roundtrip() {
        for reason in Reason::ALL {
            assert_eq!(Reason::parse(reason.as_str()), Some(reason));
        }
        assert_eq!(Reason::parse("other"), None);
    }

    #[test]
    fn cut_respects_character_limit() {
        let loaded = extract("pdf", b"not a pdf", 10);
        assert_eq!(loaded.unwrap_err().reason, Reason::Damaged);
    }

    #[test]
    fn whitespace_only_text_has_no_text_reason() {
        let loaded = extract("txt", b" \n\t ", 100).unwrap();
        assert_eq!(loaded.characters, 0);
        assert_eq!(loaded.extraction_reason, Some(Reason::NoText));
        assert!(!loaded.truncated);
    }

    #[test]
    fn unknown_format_is_unsupported() {
        let failure = extract("blob", b"x", 100).unwrap_err();
        assert_eq!(failure.reason, Reason::Unsupported);
    }
}
