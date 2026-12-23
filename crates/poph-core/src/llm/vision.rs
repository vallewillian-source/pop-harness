use serde_json::Value;

use super::error::LlmError;
use super::types::{Message, Part};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum VisionSupport {
    Supported,
    Unsupported,
    #[default]
    Unknown,
}

const IMAGE_MODALITY: &str = "image";

const IMAGE_TERMS: [&str; 7] = [
    "image",
    "vision",
    "multimodal",
    "image_url",
    "input_image",
    "media type",
    "modality",
];

const REFUSAL_TERMS: [&str; 10] = [
    "not supported",
    "unsupported",
    "does not support",
    "doesn't support",
    "cannot",
    "can't",
    "not accept",
    "does not accept",
    "only text",
    "text-only",
];

pub fn parse_models_vision(body: &str, model: &str) -> VisionSupport {
    let Ok(value) = serde_json::from_str::<Value>(body) else {
        return VisionSupport::Unknown;
    };
    let Some(entries) = value.get("data").and_then(Value::as_array) else {
        return VisionSupport::Unknown;
    };
    let wanted = model.trim();
    let entry = entries.iter().find(|entry| {
        entry
            .get("id")
            .and_then(Value::as_str)
            .is_some_and(|id| id == wanted)
            || entry
                .get("name")
                .and_then(Value::as_str)
                .is_some_and(|name| name == wanted)
    });
    let Some(entry) = entry else {
        return VisionSupport::Unknown;
    };
    model_entry_vision(entry).unwrap_or(VisionSupport::Unknown)
}

fn model_entry_vision(entry: &Value) -> Option<VisionSupport> {
    for pointer in [
        "/architecture/input_modalities",
        "/input_modalities",
        "/modalities/input",
        "/modalities",
    ] {
        if let Some(modalities) = entry.pointer(pointer).and_then(Value::as_array) {
            let supports = modalities.iter().any(|modality| {
                modality
                    .as_str()
                    .is_some_and(|name| name.eq_ignore_ascii_case(IMAGE_MODALITY))
            });
            return Some(if supports {
                VisionSupport::Supported
            } else {
                VisionSupport::Unsupported
            });
        }
    }
    for pointer in ["/capabilities/vision", "/vision"] {
        if let Some(value) = entry.pointer(pointer).and_then(Value::as_bool) {
            return Some(if value {
                VisionSupport::Supported
            } else {
                VisionSupport::Unsupported
            });
        }
    }
    if let Some(modality) = entry
        .pointer("/architecture/modality")
        .and_then(Value::as_str)
        && modality.contains("->")
    {
        let input = modality.split("->").next().unwrap_or_default();
        return Some(if input.to_ascii_lowercase().contains(IMAGE_MODALITY) {
            VisionSupport::Supported
        } else {
            VisionSupport::Unsupported
        });
    }
    None
}

pub fn is_image_refusal(error: &LlmError) -> bool {
    let (status, message) = match error {
        LlmError::Rejected { status, message } => (Some(*status), message.as_str()),
        LlmError::StreamError(message)
        | LlmError::InvalidRequest(message)
        | LlmError::InvalidResponse(message) => (None, message.as_str()),
        _ => return false,
    };
    if status.is_some_and(|code| code == 415 || code == 422) {
        return true;
    }
    let lower = message.to_lowercase();
    if !IMAGE_TERMS.iter().any(|term| lower.contains(term)) {
        return false;
    }
    REFUSAL_TERMS.iter().any(|term| lower.contains(term))
        || lower.contains("no image")
        || lower.contains("without image")
}

pub fn has_images(messages: &[Message]) -> bool {
    messages.iter().any(|message| {
        matches!(
            message,
            Message::User(parts) if parts.iter().any(|part| matches!(part, Part::Image { .. }))
        )
    })
}

pub fn replace_images_with_notice(messages: &mut [Message], notice: &str) -> bool {
    let mut replaced = false;
    for message in messages.iter_mut() {
        let Message::User(parts) = message else {
            continue;
        };
        let mut next: Vec<Part> = Vec::with_capacity(parts.len());
        for part in parts.drain(..) {
            match part {
                Part::Image { .. } => {
                    replaced = true;
                    next.push(Part::Text(notice.to_owned()));
                }
                other => next.push(other),
            }
        }
        *parts = next;
    }
    replaced
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_openrouter_input_modalities() {
        let body = serde_json::json!({
            "data": [
                {"id": "vision-model", "architecture": {"input_modalities": ["text", "image"]}},
                {"id": "text-model", "architecture": {"input_modalities": ["text"]}},
                {"id": "no-modalities", "architecture": {}},
            ]
        })
        .to_string();
        assert_eq!(
            parse_models_vision(&body, "vision-model"),
            VisionSupport::Supported
        );
        assert_eq!(
            parse_models_vision(&body, "text-model"),
            VisionSupport::Unsupported
        );
        assert_eq!(
            parse_models_vision(&body, "no-modalities"),
            VisionSupport::Unknown
        );
        assert_eq!(
            parse_models_vision(&body, "missing"),
            VisionSupport::Unknown
        );
        assert_eq!(
            parse_models_vision("not json", "vision-model"),
            VisionSupport::Unknown
        );
    }

    #[test]
    fn parses_flat_modalities_and_boolean_vision() {
        let body = serde_json::json!({
            "data": [
                {"id": "flat", "modalities": ["text", "IMAGE"]},
                {"id": "flag", "capabilities": {"vision": false}},
            ]
        })
        .to_string();
        assert_eq!(parse_models_vision(&body, "flat"), VisionSupport::Supported);
        assert_eq!(
            parse_models_vision(&body, "flag"),
            VisionSupport::Unsupported
        );
    }

    #[test]
    fn refusal_by_image_is_recognised() {
        assert!(is_image_refusal(&LlmError::Rejected {
            status: 400,
            message: "image input is not supported by this model".to_owned(),
        }));
        assert!(is_image_refusal(&LlmError::Rejected {
            status: 415,
            message: "unsupported content type".to_owned(),
        }));
        assert!(is_image_refusal(&LlmError::StreamError(
            "the model does not accept vision input".to_owned()
        )));
        assert!(!is_image_refusal(&LlmError::Rejected {
            status: 400,
            message: "invalid model name".to_owned(),
        }));
        assert!(!is_image_refusal(&LlmError::Unavailable {
            attempts: 2,
            last_error: "HTTP 503".to_owned(),
        }));
        assert!(!is_image_refusal(&LlmError::InvalidRequest(
            "repeated tool".to_owned()
        )));
    }

    #[test]
    fn replaces_every_image_with_the_notice() {
        let mut messages = vec![
            Message::System("system".to_owned()),
            Message::User(vec![
                Part::Text("look".to_owned()),
                Part::Image {
                    mime: "image/png".to_owned(),
                    bytes: vec![1, 2],
                },
                Part::Image {
                    mime: "image/jpeg".to_owned(),
                    bytes: vec![3],
                },
            ]),
            Message::User(vec![Part::Text("text only".to_owned())]),
        ];
        assert!(has_images(&messages));
        assert!(replace_images_with_notice(&mut messages, "cannot see"));
        assert!(!has_images(&messages));
        match &messages[1] {
            Message::User(parts) => {
                assert_eq!(
                    parts,
                    &vec![
                        Part::Text("look".to_owned()),
                        Part::Text("cannot see".to_owned()),
                        Part::Text("cannot see".to_owned()),
                    ]
                );
            }
            other => panic!("unexpected message: {other:?}"),
        }
        assert!(!replace_images_with_notice(&mut messages, "cannot see"));
    }
}
