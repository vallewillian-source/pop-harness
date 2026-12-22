use regex::{Regex, RegexBuilder};
use std::sync::LazyLock;

pub const REDACTED_VALUE: &str = "[redacted]";

const SECRET_NAME: &str = "[A-Za-z0-9_.-]*(?:api[_-]?key|apikey|access[_-]?key|secret[_-]?key|private[_-]?key|cipher[_-]?key|signing[_-]?key|llm[_-]?key|token|secret|password|passwd|authorization|credential)[A-Za-z0-9_.-]*";

static JSON_SECRET_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| build_case_insensitive(&format!(r#"("{}"\s*:\s*)"[^"]*""#, SECRET_NAME)));

static SINGLE_QUOTED_SECRET_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| build_case_insensitive(&format!(r#"('{}'\s*:\s*)'[^']*'"#, SECRET_NAME)));

static AUTHORIZATION_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    build_case_insensitive(
        r#"\b(proxy-authorization|authorization)(["']?\s*[:=]\s*)(?:(?:bearer|basic)\s+)?[^\s"',;&}]+"#,
    )
});

static BEARER_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| build_case_insensitive(r#"\b(bearer|basic)\s+[A-Za-z0-9._~+/=-]+"#));

static KEY_VALUE_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    build_case_insensitive(&format!(
        r#"\b({})(\s*[:=]\s*)(?:"[^"]*"|'[^']*'|[^\s,;&}}]+)"#,
        SECRET_NAME
    ))
});

static PRIVATE_KEY_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z0-9 ]*PRIVATE KEY-----")
        .expect("valid private key pattern")
});

static JWT_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\b")
        .expect("valid jwt pattern")
});

static TOKEN_JSON_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"((?:"[A-Za-z0-9_]+_token"\s*:\s*"))([^"]*)(")"#)
        .expect("valid token json pattern")
});

fn build_case_insensitive(pattern: &str) -> Regex {
    RegexBuilder::new(pattern)
        .case_insensitive(true)
        .build()
        .expect("valid redaction pattern")
}

pub(crate) fn normalize_secret_values<T: AsRef<str>>(values: &[T]) -> Vec<String> {
    let mut unique: Vec<String> = Vec::new();
    for value in values {
        let value = value.as_ref();
        if !value.is_empty() && !unique.iter().any(|existing| existing == value) {
            unique.push(value.to_string());
        }
    }
    unique.sort_by_key(|value| std::cmp::Reverse(value.len()));
    unique
}

pub(crate) fn redact_normalized(text: &str, secrets: &[String]) -> String {
    let mut output = text.to_string();
    for secret in secrets {
        output = output.replace(secret, REDACTED_VALUE);
    }
    output = PRIVATE_KEY_PATTERN
        .replace_all(&output, REDACTED_VALUE)
        .into_owned();
    output = JWT_PATTERN
        .replace_all(&output, REDACTED_VALUE)
        .into_owned();
    output = JSON_SECRET_PATTERN
        .replace_all(&output, format!("$1\"{REDACTED_VALUE}\""))
        .into_owned();
    output = SINGLE_QUOTED_SECRET_PATTERN
        .replace_all(&output, format!("$1'{REDACTED_VALUE}'"))
        .into_owned();
    output = AUTHORIZATION_PATTERN
        .replace_all(&output, format!("$1$2{REDACTED_VALUE}"))
        .into_owned();
    output = BEARER_PATTERN
        .replace_all(&output, format!("$1 {REDACTED_VALUE}"))
        .into_owned();
    output = KEY_VALUE_PATTERN
        .replace_all(&output, format!("$1$2{REDACTED_VALUE}"))
        .into_owned();
    output
}

pub fn redact_secrets<T: AsRef<str>>(text: &str, secret_values: &[T]) -> String {
    let secrets = normalize_secret_values(secret_values);
    redact_normalized(text, &secrets)
}

pub fn redact_token_json(text: &str) -> String {
    TOKEN_JSON_PATTERN
        .replace_all(text, "$1[hidden]$3")
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::{REDACTED_VALUE, redact_secrets, redact_token_json};

    #[test]
    fn replaces_exact_secret_values() {
        let text = "value exact-shared-secret-inside text";
        assert_eq!(
            redact_secrets(text, &["exact-shared-secret-inside"]),
            format!("value {REDACTED_VALUE} text")
        );
    }

    #[test]
    fn replaces_exact_secrets_longest_first() {
        let text = "cipher abcdef token abcdef-123 and key sk-key";
        assert_eq!(
            redact_secrets(text, &["abcdef", "abcdef-123", "sk-key", ""]),
            format!("cipher {REDACTED_VALUE} token {REDACTED_VALUE} and key {REDACTED_VALUE}")
        );
    }

    #[test]
    fn redacts_bearer_tokens_and_authorization_headers() {
        let header = redact_secrets("Authorization: Bearer abc.def-123456", &[] as &[&str]);
        assert!(!header.contains("abc.def-123456"));
        assert!(header.contains("Authorization"));
        assert!(header.contains(REDACTED_VALUE));
        let bearer = redact_secrets("sent Bearer sk-live-99887766 back", &[] as &[&str]);
        assert!(!bearer.contains("sk-live-99887766"));
        assert!(bearer.contains(REDACTED_VALUE));
        let basic = redact_secrets("Proxy-Authorization: Basic dXNlcjpwYXNz", &[] as &[&str]);
        assert!(!basic.contains("dXNlcjpwYXNz"));
        assert!(basic.contains("Proxy-Authorization"));
        assert!(basic.contains(REDACTED_VALUE));
    }

    #[test]
    fn redacts_json_fields_and_key_value_assignments() {
        let json = redact_secrets(
            r#"{"api_key":"secret-value-42","name":"demo"}"#,
            &[] as &[&str],
        );
        assert!(!json.contains("secret-value-42"));
        assert!(json.contains(r#""name":"demo""#));
        assert!(json.contains(REDACTED_VALUE));
        let single = redact_secrets("{'llm_key': 'secret-single-42'}", &[] as &[&str]);
        assert!(!single.contains("secret-single-42"));
        assert!(single.contains(REDACTED_VALUE));
        let env = redact_secrets(
            "POPH_CIPHER_KEY=supersecret-cipher token=abc123 password: hunter2",
            &[] as &[&str],
        );
        assert!(!env.contains("supersecret-cipher"));
        assert!(!env.contains("abc123"));
        assert!(!env.contains("hunter2"));
        assert!(env.contains(&format!("POPH_CIPHER_KEY={REDACTED_VALUE}")));
    }

    #[test]
    fn redacts_jwt_shaped_tokens_and_private_key_blocks() {
        let jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.abcdefghijklmnop";
        let text = redact_secrets(&format!("jwt {jwt} tail"), &[] as &[&str]);
        assert!(!text.contains(jwt));
        assert!(text.contains(REDACTED_VALUE));
        let key_block = "-----BEGIN PRIVATE KEY-----\nrows\n-----END PRIVATE KEY-----";
        let redacted = redact_secrets(&format!("before {key_block} after"), &[] as &[&str]);
        assert!(!redacted.contains("rows"));
        assert!(redacted.contains(REDACTED_VALUE));
        let rsa_block = "-----BEGIN RSA PRIVATE KEY-----\nmore\n-----END RSA PRIVATE KEY-----";
        assert!(!redact_secrets(rsa_block, &[] as &[&str]).contains("more"));
    }

    #[test]
    fn redacts_token_json_values() {
        let text = r#"{"admin_token":"poph_admin_secret","token_hash":"abc"}"#;
        let redacted = redact_token_json(text);
        assert!(!redacted.contains("poph_admin_secret"));
        assert!(redacted.contains(r#""admin_token":"[hidden]""#));
        assert!(redacted.contains(r#""token_hash":"abc""#));
    }

    #[test]
    fn matches_expected_redaction_outputs() {
        let cases = [
            (
                "Authorization: Bearer abc.def-123456",
                "Authorization: [redacted]",
            ),
            (
                "sent Bearer sk-live-99887766 back",
                "sent Bearer [redacted] back",
            ),
            (
                "Proxy-Authorization: Basic dXNlcjpwYXNz",
                "Proxy-Authorization: [redacted]",
            ),
            (
                "POPH_CIPHER_KEY=supersecret-cipher token=abc123 password: hunter2",
                "POPH_CIPHER_KEY=[redacted] token=[redacted] password: [redacted]",
            ),
            (
                r#"{"api_key":"secret-value-42","name":"demo"}"#,
                r#"{"api_key":"[redacted]","name":"demo"}"#,
            ),
            (
                "{'llm_key': 'secret-single-42'}",
                "{'llm_key': '[redacted]'}",
            ),
            (r#"x-api-key: "quoted value""#, "x-api-key: [redacted]"),
            ("Authorization=Bearer\ttoken123", "Authorization=[redacted]"),
            (
                "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.abcdefghijklmnop",
                "[redacted]",
            ),
            (
                "-----BEGIN RSA PRIVATE KEY-----\nmore\n-----END RSA PRIVATE KEY-----",
                "[redacted]",
            ),
            (
                "credential=abc; secret: def",
                "credential=[redacted]; secret: [redacted]",
            ),
            (
                "server started on the loopback address",
                "server started on the loopback address",
            ),
        ];
        for (input, expected) in cases {
            assert_eq!(redact_secrets(input, &[] as &[&str]), expected, "{input}");
        }
    }

    #[test]
    fn leaves_plain_text_untouched() {
        assert_eq!(
            redact_secrets("server started on the loopback address", &[] as &[&str]),
            "server started on the loopback address"
        );
        assert_eq!(redact_secrets("plain output", &["sk-key"]), "plain output");
    }
}
