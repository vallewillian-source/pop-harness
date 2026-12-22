use url::Url;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ServerInputWarning {
    InsecureHttp,
}

impl ServerInputWarning {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InsecureHttp => "insecure_http",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ServerInputErrorCode {
    Empty,
    InvalidInput,
    InvalidScheme,
    InvalidUrl,
    InvalidHost,
    InvalidPort,
    CredentialsNotAllowed,
    PathNotAllowed,
    QueryNotAllowed,
    FragmentNotAllowed,
}

impl ServerInputErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::InvalidInput => "invalid_input",
            Self::InvalidScheme => "invalid_scheme",
            Self::InvalidUrl => "invalid_url",
            Self::InvalidHost => "invalid_host",
            Self::InvalidPort => "invalid_port",
            Self::CredentialsNotAllowed => "credentials_not_allowed",
            Self::PathNotAllowed => "path_not_allowed",
            Self::QueryNotAllowed => "query_not_allowed",
            Self::FragmentNotAllowed => "fragment_not_allowed",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NormalizeServerInputResult {
    Ok {
        origin: String,
        warning: Option<ServerInputWarning>,
    },
    Err(ServerInputErrorCode),
}

fn is_valid_ipv4(host: &str) -> bool {
    let parts: Vec<&str> = host.split('.').collect();
    if parts.len() != 4 {
        return false;
    }
    for part in parts {
        if !is_ipv4_octet(part) {
            return false;
        }
        match part.parse::<u32>() {
            Ok(value) if value <= 255 => {}
            _ => return false,
        }
    }
    true
}

fn is_ipv4_octet(part: &str) -> bool {
    if part.is_empty() || part.len() > 3 {
        return false;
    }
    if !part.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    if part.len() > 1 && part.starts_with('0') {
        return false;
    }
    true
}

fn is_valid_hostname(host: &str) -> bool {
    if host.is_empty() || host.len() > 253 {
        return false;
    }
    if !host.is_empty() && host.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return is_valid_ipv4(host);
    }
    host.split('.')
        .all(|label| !label.is_empty() && label.len() <= 63 && is_domain_label(label))
}

fn is_domain_label(label: &str) -> bool {
    let bytes = label.as_bytes();
    if bytes.is_empty() {
        return false;
    }
    if !bytes[0].is_ascii_alphanumeric() || !bytes[bytes.len() - 1].is_ascii_alphanumeric() {
        return false;
    }
    bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || *b == b'-')
}

fn normalize_port(value: &str) -> Option<String> {
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let port: u32 = value.parse().ok()?;
    if !(1..=65535).contains(&port) {
        return None;
    }
    Some(port.to_string())
}

enum SplitTail {
    Ok(String),
    Err(ServerInputErrorCode),
}

fn split_tail(remainder: &str) -> SplitTail {
    let index = remainder.find(['/', '?', '#']);
    let Some(index) = index else {
        return SplitTail::Ok(remainder.to_string());
    };
    let authority = &remainder[..index];
    let tail = &remainder[index..];
    if tail.starts_with('?') {
        return SplitTail::Err(ServerInputErrorCode::QueryNotAllowed);
    }
    if tail.starts_with('#') {
        return SplitTail::Err(ServerInputErrorCode::FragmentNotAllowed);
    }
    let query_index = tail.find('?');
    let fragment_index = tail.find('#');
    let mut path_end = tail.len();
    if let Some(q) = query_index {
        path_end = path_end.min(q);
    }
    if let Some(f) = fragment_index {
        path_end = path_end.min(f);
    }
    if &tail[..path_end] != "/" {
        return SplitTail::Err(ServerInputErrorCode::PathNotAllowed);
    }
    if query_index.is_some() {
        return SplitTail::Err(ServerInputErrorCode::QueryNotAllowed);
    }
    if fragment_index.is_some() {
        return SplitTail::Err(ServerInputErrorCode::FragmentNotAllowed);
    }
    SplitTail::Ok(authority.to_string())
}

struct AuthorityResult {
    host: String,
    authority: String,
}

enum AuthorityParse {
    Ok(AuthorityResult),
    Err(ServerInputErrorCode),
}

fn parse_authority(authority: &str) -> AuthorityParse {
    if authority.is_empty() {
        return AuthorityParse::Err(ServerInputErrorCode::InvalidHost);
    }
    if authority.contains('@') {
        return AuthorityParse::Err(ServerInputErrorCode::CredentialsNotAllowed);
    }
    let host: String;
    let mut port: Option<String> = None;
    if let Some(rest) = authority.strip_prefix('[') {
        let Some(close) = rest.find(']') else {
            return AuthorityParse::Err(ServerInputErrorCode::InvalidHost);
        };
        let inside = &rest[..close];
        if inside.is_empty() {
            return AuthorityParse::Err(ServerInputErrorCode::InvalidHost);
        }
        let after = &rest[close + 1..];
        if !after.is_empty() {
            let Some(p) = after.strip_prefix(':') else {
                return AuthorityParse::Err(ServerInputErrorCode::InvalidHost);
            };
            port = Some(p.to_string());
        }
        let probe_url = format!("http://[{inside}]");
        let Ok(probe) = Url::parse(&probe_url) else {
            return AuthorityParse::Err(ServerInputErrorCode::InvalidHost);
        };
        let Some(probe_host) = probe.host_str() else {
            return AuthorityParse::Err(ServerInputErrorCode::InvalidHost);
        };
        if probe_host.is_empty() {
            return AuthorityParse::Err(ServerInputErrorCode::InvalidHost);
        }
        host = probe_host.to_lowercase();
    } else {
        if authority.contains('[') || authority.contains(']') {
            return AuthorityParse::Err(ServerInputErrorCode::InvalidHost);
        }
        let mut host_part = authority;
        if let Some(colon) = authority.find(':') {
            if authority[colon + 1..].contains(':') {
                return AuthorityParse::Err(ServerInputErrorCode::InvalidHost);
            }
            host_part = &authority[..colon];
            port = Some(authority[colon + 1..].to_string());
        }
        if host_part.is_empty() || !is_valid_hostname(host_part) {
            return AuthorityParse::Err(ServerInputErrorCode::InvalidHost);
        }
        host = host_part.to_lowercase();
    }
    if let Some(port_value) = port {
        let Some(normalized_port) = normalize_port(&port_value) else {
            return AuthorityParse::Err(ServerInputErrorCode::InvalidPort);
        };
        return AuthorityParse::Ok(AuthorityResult {
            authority: format!("{host}:{normalized_port}"),
            host,
        });
    }
    AuthorityParse::Ok(AuthorityResult {
        authority: host.clone(),
        host,
    })
}

fn is_loopback_host(host: &str) -> bool {
    if host == "localhost" || host == "[::1]" {
        return true;
    }
    if is_valid_ipv4(host) {
        let first: u32 = host
            .split('.')
            .next()
            .and_then(|p| p.parse().ok())
            .unwrap_or(0);
        return first == 127;
    }
    false
}

fn is_private_host(host: &str) -> bool {
    if is_valid_ipv4(host) {
        let octets: Vec<u32> = host.split('.').filter_map(|p| p.parse().ok()).collect();
        if octets.len() != 4 {
            return false;
        }
        let first = octets[0];
        let second = octets[1];
        if first == 10 {
            return true;
        }
        if first == 172 && (16..=31).contains(&second) {
            return true;
        }
        if first == 192 && second == 168 {
            return true;
        }
        if first == 169 && second == 254 {
            return true;
        }
        if first == 100 && (64..=127).contains(&second) {
            return true;
        }
        return false;
    }
    if host.starts_with('[') && host.ends_with(']') {
        let inside = &host[1..host.len() - 1];
        let lowered = inside.to_lowercase();
        let Some(first_hextet) = lowered.split(':').find(|p| !p.is_empty()) else {
            return false;
        };
        let Ok(value) = u32::from_str_radix(first_hextet, 16) else {
            return false;
        };
        if (value & 0xfe00) == 0xfc00 {
            return true;
        }
        if (value & 0xffc0) == 0xfe80 {
            return true;
        }
    }
    false
}

fn default_scheme_for(host: &str) -> &'static str {
    if is_loopback_host(host) || is_private_host(host) {
        "http"
    } else {
        "https"
    }
}

pub fn normalize_server_input(input: &str) -> NormalizeServerInputResult {
    let raw = input.trim();
    if raw.is_empty() {
        return NormalizeServerInputResult::Err(ServerInputErrorCode::Empty);
    }
    if raw.chars().any(|c| c.is_whitespace()) {
        return NormalizeServerInputResult::Err(ServerInputErrorCode::InvalidInput);
    }
    let mut explicit_scheme: Option<&'static str> = None;
    let mut remainder = raw;
    if let Some(scheme_end) = find_scheme_end(raw) {
        let candidate = raw[..scheme_end].to_lowercase();
        if candidate != "http" && candidate != "https" {
            return NormalizeServerInputResult::Err(ServerInputErrorCode::InvalidScheme);
        }
        explicit_scheme = Some(if candidate == "http" { "http" } else { "https" });
        remainder = &raw[scheme_end + 3..];
    }
    let authority_string = match split_tail(remainder) {
        SplitTail::Ok(value) => value,
        SplitTail::Err(code) => return NormalizeServerInputResult::Err(code),
    };
    let parsed = match parse_authority(&authority_string) {
        AuthorityParse::Ok(value) => value,
        AuthorityParse::Err(code) => return NormalizeServerInputResult::Err(code),
    };
    let scheme = explicit_scheme.unwrap_or_else(|| default_scheme_for(&parsed.host));
    let url_text = format!("{scheme}://{}", parsed.authority);
    let Ok(parsed_url) = Url::parse(&url_text) else {
        return NormalizeServerInputResult::Err(ServerInputErrorCode::InvalidUrl);
    };
    let Some(hostname) = parsed_url.host_str() else {
        return NormalizeServerInputResult::Err(ServerInputErrorCode::InvalidHost);
    };
    if hostname.is_empty() {
        return NormalizeServerInputResult::Err(ServerInputErrorCode::InvalidHost);
    }
    let origin = parsed_url.origin().ascii_serialization();
    if origin == "null" {
        return NormalizeServerInputResult::Err(ServerInputErrorCode::InvalidHost);
    }
    if scheme == "http" && !is_loopback_host(&parsed.host) {
        return NormalizeServerInputResult::Ok {
            origin,
            warning: Some(ServerInputWarning::InsecureHttp),
        };
    }
    NormalizeServerInputResult::Ok {
        origin,
        warning: None,
    }
}

fn find_scheme_end(raw: &str) -> Option<usize> {
    let bytes = raw.as_bytes();
    if bytes.is_empty() || !bytes[0].is_ascii_alphabetic() {
        return None;
    }
    let mut index = 1;
    while index < bytes.len() {
        let b = bytes[index];
        if b == b':' {
            if raw[index..].starts_with("://") {
                return Some(index);
            }
            return None;
        }
        if !(b.is_ascii_alphanumeric() || b == b'+' || b == b'.' || b == b'-') {
            return None;
        }
        index += 1;
    }
    None
}
