use std::collections::BTreeMap;

use poph_flows::locales::FlowsText;
use poph_types::PromptLocale;
use serde_json::{Map, Value, json};

pub fn format_yes_no(value: bool, locale: PromptLocale) -> String {
    let text = FlowsText::of(locale);
    let raw = if value { text.bool_yes } else { text.bool_no };
    capitalize(raw)
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

pub fn format_date(value: &str, locale: PromptLocale) -> String {
    let trimmed = value.trim();
    let date = trimmed.split('T').next().unwrap_or(trimmed);
    let mut parts = date.split('-');
    let (Some(year), Some(month), Some(day), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return trimmed.to_owned();
    };
    let valid = year.len() == 4
        && month.len() == 2
        && day.len() == 2
        && year.chars().all(|character| character.is_ascii_digit())
        && month.chars().all(|character| character.is_ascii_digit())
        && day.chars().all(|character| character.is_ascii_digit());
    if !valid {
        return trimmed.to_owned();
    }
    match locale {
        PromptLocale::En => format!("{month}/{day}/{year}"),
        PromptLocale::PtBr | PromptLocale::Es => format!("{day}/{month}/{year}"),
    }
}

pub fn format_number(value: &str, locale: PromptLocale) -> String {
    let trimmed = value.trim();
    match locale {
        PromptLocale::PtBr | PromptLocale::Es => trimmed.replace('.', ","),
        PromptLocale::En => trimmed.to_owned(),
    }
}

pub fn format_document_values(
    fields: &[Value],
    values: &BTreeMap<String, Value>,
    locale: PromptLocale,
) -> Result<Map<String, Value>, String> {
    let mut formatted = Map::new();
    for field in fields {
        let key = field
            .get("key")
            .and_then(Value::as_str)
            .ok_or_else(|| "a document field has no key".to_owned())?;
        let field_type = field.get("type").and_then(Value::as_str).unwrap_or("text");
        let value = match values.get(key) {
            Some(raw) => format_value(key, field_type, raw, locale)?,
            None => json!({ "kind": "blank" }),
        };
        formatted.insert(key.to_owned(), value);
    }
    Ok(formatted)
}

fn format_value(
    key: &str,
    field_type: &str,
    raw: &Value,
    locale: PromptLocale,
) -> Result<Value, String> {
    let Some(object) = raw.as_object() else {
        return Err(format!("field `{key}` has an invalid value"));
    };
    let kind = object
        .get("kind")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("field `{key}` has no value kind"))?;
    let value = object.get("value");
    match kind {
        "blank" => Ok(json!({ "kind": "blank" })),
        "text" => {
            let text = text_of(key, value)?;
            Ok(json!({ "kind": "text", "value": text }))
        }
        "date" => {
            let text = text_of(key, value)?;
            Ok(json!({ "kind": "text", "value": format_date(&text, locale) }))
        }
        "number" => {
            let text = text_of(key, value)?;
            Ok(json!({ "kind": "text", "value": format_number(&text, locale) }))
        }
        "yes_no" => {
            let flag = bool_of(key, value)?;
            if field_type == "boolean" {
                Ok(json!({ "kind": "mark", "value": flag }))
            } else {
                Ok(json!({ "kind": "text", "value": format_yes_no(flag, locale) }))
            }
        }
        "mark" => {
            let flag = bool_of(key, value)?;
            Ok(json!({ "kind": "mark", "value": flag }))
        }
        other => Err(format!("field `{key}` has an unknown value kind `{other}`")),
    }
}

fn text_of(key: &str, value: Option<&Value>) -> Result<String, String> {
    match value {
        Some(Value::String(text)) => Ok(text.clone()),
        Some(Value::Number(number)) => Ok(number.to_string()),
        Some(Value::Bool(flag)) => Ok(flag.to_string()),
        Some(Value::Null) | None => Ok(String::new()),
        Some(_) => Err(format!("field `{key}` has a value that is not text")),
    }
}

fn bool_of(key: &str, value: Option<&Value>) -> Result<bool, String> {
    match value {
        Some(Value::Bool(flag)) => Ok(*flag),
        _ => Err(format!(
            "field `{key}` has a boolean value that is not a boolean"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(kind: &str, value: Value) -> Value {
        json!({ "kind": kind, "value": value })
    }

    #[test]
    fn yes_no_uses_the_language_and_capitalizes() {
        assert_eq!(format_yes_no(true, PromptLocale::En), "Yes");
        assert_eq!(format_yes_no(false, PromptLocale::En), "No");
        assert_eq!(
            format_yes_no(true, PromptLocale::PtBr),
            capitalize(FlowsText::of(PromptLocale::PtBr).bool_yes)
        );
        assert_eq!(
            format_yes_no(false, PromptLocale::PtBr),
            capitalize(FlowsText::of(PromptLocale::PtBr).bool_no)
        );
        assert!(
            format_yes_no(true, PromptLocale::PtBr)
                .chars()
                .next()
                .is_some_and(char::is_uppercase)
        );
    }

    #[test]
    fn date_follows_the_language() {
        assert_eq!(format_date("2026-12-28", PromptLocale::PtBr), "28/12/2026");
        assert_eq!(format_date("2026-12-28", PromptLocale::En), "12/28/2026");
        assert_eq!(
            format_date("2026-12-28T10:30:00-03:00", PromptLocale::PtBr),
            "28/12/2026"
        );
        assert_eq!(format_date("28/12/2026", PromptLocale::PtBr), "28/12/2026");
    }

    #[test]
    fn number_uses_decimal_comma_without_thousands_separator() {
        assert_eq!(format_number("1234.5", PromptLocale::PtBr), "1234,5");
        assert_eq!(format_number("-0.25", PromptLocale::PtBr), "-0,25");
        assert_eq!(format_number("1234.5", PromptLocale::En), "1234.5");
        assert_eq!(format_number("42", PromptLocale::PtBr), "42");
    }

    #[test]
    fn values_become_the_fill_request_shape() {
        let fields = vec![
            json!({"key": "name", "type": "text"}),
            json!({"key": "date", "type": "text"}),
            json!({"key": "amount", "type": "text"}),
            json!({"key": "accepted", "type": "text"}),
            json!({"key": "marked", "type": "boolean"}),
            json!({"key": "notes", "type": "text"}),
        ];
        let values = BTreeMap::from([
            ("name".to_owned(), value("text", json!("Ana"))),
            ("date".to_owned(), value("date", json!("2026-12-28"))),
            ("amount".to_owned(), value("number", json!("12.5"))),
            ("accepted".to_owned(), value("yes_no", json!(true))),
            ("marked".to_owned(), value("mark", json!(true))),
            ("notes".to_owned(), json!({"kind": "blank"})),
        ]);
        let formatted = format_document_values(&fields, &values, PromptLocale::PtBr).unwrap();
        assert_eq!(formatted["name"], json!({"kind": "text", "value": "Ana"}));
        assert_eq!(
            formatted["date"],
            json!({"kind": "text", "value": "28/12/2026"})
        );
        assert_eq!(
            formatted["amount"],
            json!({"kind": "text", "value": "12,5"})
        );
        assert_eq!(
            formatted["accepted"],
            json!({"kind": "text", "value": format_yes_no(true, PromptLocale::PtBr)})
        );
        assert_eq!(formatted["marked"], json!({"kind": "mark", "value": true}));
        assert_eq!(formatted["notes"], json!({"kind": "blank"}));
    }

    #[test]
    fn invalid_value_error_does_not_repeat_the_value() {
        let fields = vec![json!({"key": "name", "type": "text"})];
        let values = BTreeMap::from([("name".to_owned(), value("mark", json!("75984123577")))]);
        let error = format_document_values(&fields, &values, PromptLocale::PtBr).unwrap_err();
        assert!(error.contains("name"), "{error}");
        assert!(!error.contains("75984123577"), "{error}");
    }
}
