use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PromptLocale {
    #[default]
    En,
    PtBr,
    Es,
}

impl PromptLocale {
    pub fn from_value(value: &str) -> Self {
        let normalized = normalize(value);
        if normalized == "pt"
            || normalized.starts_with("pt-")
            || normalized == "portuguese"
            || normalized == "brazilian portuguese"
        {
            Self::PtBr
        } else if normalized == "es" || normalized.starts_with("es-") || normalized == "spanish" {
            Self::Es
        } else {
            Self::En
        }
    }

    pub fn resolve_structured_json(json: &str) -> Self {
        match Self::explicit_language_value(json) {
            Some(value) => Self::from_value(&value),
            None => Self::En,
        }
    }

    pub fn explicit_language_value(json: &str) -> Option<String> {
        let value: Value = serde_json::from_str(json).ok()?;
        let object = match value {
            Value::String(internal) => serde_json::from_str::<Value>(&internal).ok()?,
            other => other,
        };
        if !object.is_object() {
            return None;
        }
        object
            .get("tone")
            .and_then(Value::as_object)
            .and_then(|tone| tone.get("language"))
            .and_then(Value::as_str)
            .map(str::to_owned)
    }

    pub fn is_customer_language_value(value: &str) -> bool {
        matches!(normalize(value).as_str(), "" | "auto" | "automatic")
    }
}

fn normalize(value: &str) -> String {
    value
        .trim()
        .to_lowercase()
        .replace('_', "-")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portuguese_values_resolve_to_pt_br() {
        for value in [
            "pt",
            "pt-BR",
            "pt-PT",
            "PT",
            "Pt-Br",
            "pt_BR",
            "PT_BR",
            "  pt-BR  ",
            "portuguese",
            "Portuguese",
            "brazilian portuguese",
            "Brazilian Portuguese",
            "  brazilian   portuguese ",
        ] {
            assert_eq!(
                PromptLocale::from_value(value),
                PromptLocale::PtBr,
                "value `{value}`"
            );
        }
    }

    #[test]
    fn english_values_resolve_to_en() {
        for value in [
            "en", "en-US", "en-GB", "EN", "En", "en_US", "english", "English",
        ] {
            assert_eq!(
                PromptLocale::from_value(value),
                PromptLocale::En,
                "value `{value}`"
            );
        }
    }

    #[test]
    fn spanish_values_resolve_to_es() {
        for value in ["es", "es-ES", "es-MX", "ES", "es_ES", "spanish", "Spanish"] {
            assert_eq!(
                PromptLocale::from_value(value),
                PromptLocale::Es,
                "value `{value}`"
            );
        }
    }

    #[test]
    fn empty_and_automatic_values_ask_for_customer_language() {
        for value in ["", "   ", "auto", "Auto", "AUTO", "automatic", "Automatic"] {
            assert_eq!(
                PromptLocale::from_value(value),
                PromptLocale::En,
                "value `{value}`"
            );
            assert!(
                PromptLocale::is_customer_language_value(value),
                "value `{value}`"
            );
        }
        for value in ["en", "pt-BR", "es", "fr", "customer"] {
            assert!(
                !PromptLocale::is_customer_language_value(value),
                "value `{value}`"
            );
        }
    }

    #[test]
    fn unknown_values_fall_back_to_en_and_keep_the_written_value() {
        for value in ["fr", "fr-FR", "de", "klingon"] {
            assert_eq!(
                PromptLocale::from_value(value),
                PromptLocale::En,
                "value `{value}`"
            );
            let json = format!(r#"{{"tone":{{"language":"{value}"}}}}"#);
            assert_eq!(
                PromptLocale::explicit_language_value(&json).as_deref(),
                Some(value),
                "value `{value}`"
            );
        }
    }

    #[test]
    fn resolve_reads_only_the_explicit_tone_language_key() {
        let cases: &[(&str, PromptLocale)] = &[
            (r#"{"tone":{"language":"pt-BR"}}"#, PromptLocale::PtBr),
            (r#"{"tone":{"language":"PT_br"}}"#, PromptLocale::PtBr),
            (r#"{"tone":{"language":"es"}}"#, PromptLocale::Es),
            (r#"{"tone":{"language":"spanish"}}"#, PromptLocale::Es),
            (r#"{"tone":{"language":"en"}}"#, PromptLocale::En),
            (r#"{"tone":{"language":"english"}}"#, PromptLocale::En),
            (r#"{"tone":{"language":"fr"}}"#, PromptLocale::En),
            (r#"{"tone":{"language":""}}"#, PromptLocale::En),
            (r#"{"tone":{"language":"auto"}}"#, PromptLocale::En),
            (r#"{"tone":{"language":"automatic"}}"#, PromptLocale::En),
            (r#"{"tone":{"language":"  PT-BR "}}"#, PromptLocale::PtBr),
        ];
        for (json, expected) in cases {
            assert_eq!(
                PromptLocale::resolve_structured_json(json),
                *expected,
                "json `{json}`"
            );
        }
    }

    #[test]
    fn resolve_without_explicit_key_is_legacy_en() {
        for json in [
            "{}",
            r#"{"tone":{}}"#,
            r#"{"tone":{"style":"professional"}}"#,
            r#"{"identity":{"name":"Bia"}}"#,
            r#"{"tone":{"language":42}}"#,
            "",
            "not json",
            "{",
            r#"{"tone":"pt-BR"}"#,
            "[]",
            r#""pt-BR""#,
        ] {
            assert_eq!(
                PromptLocale::resolve_structured_json(json),
                PromptLocale::En,
                "json `{json}`"
            );
            assert_eq!(
                PromptLocale::explicit_language_value(json),
                None,
                "json `{json}`"
            );
        }
    }

    #[test]
    fn explicit_value_reads_tone_language_as_written() {
        assert_eq!(
            PromptLocale::explicit_language_value(r#"{"tone":{"language":"PT_br"}}"#).as_deref(),
            Some("PT_br")
        );
        assert_eq!(
            PromptLocale::explicit_language_value(r#"{"tone":{"language":""}}"#).as_deref(),
            Some("")
        );
        let double_encoded = serde_json::to_string(r#"{"tone":{"language":"es"}}"#).unwrap();
        assert_eq!(
            PromptLocale::resolve_structured_json(&double_encoded),
            PromptLocale::Es
        );
        assert_eq!(
            PromptLocale::explicit_language_value(&double_encoded).as_deref(),
            Some("es")
        );
    }
}
