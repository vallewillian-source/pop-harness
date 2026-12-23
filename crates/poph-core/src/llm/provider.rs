use std::collections::HashSet;

use futures::future::BoxFuture;
use futures::stream::BoxStream;

use super::error::LlmError;
use super::types::{LlmEvent, Message, Part, Request};
use super::vision::VisionSupport;

pub type LlmStream = BoxStream<'static, Result<LlmEvent, LlmError>>;

pub trait LlmProvider: Send + Sync {
    fn stream<'a>(&'a self, request: Request) -> BoxFuture<'a, Result<LlmStream, LlmError>>;

    fn vision_support<'a>(&'a self, model: &'a str) -> BoxFuture<'a, VisionSupport> {
        let _ = model;
        Box::pin(async { VisionSupport::Unknown })
    }
}

pub const IMAGE_MIMES: [&str; 4] = ["image/jpeg", "image/png", "image/gif", "image/webp"];

pub fn validate_request(request: &Request, model_turn_refusal: bool) -> Result<(), LlmError> {
    let Some(last) = request.messages.last() else {
        return Err(LlmError::InvalidRequest("no messages".to_owned()));
    };
    if model_turn_refusal && let Message::Assistant { .. } = last {
        return Err(LlmError::InvalidRequest(
            "the last message is from the model and the provider refuses that format (llm.model_turn_refusal = true). End with the user instruction or with a tool result".to_owned(),
        ));
    }

    let mut names = HashSet::new();
    for tool in &request.tools {
        if tool.name.trim().is_empty() {
            return Err(LlmError::InvalidRequest("tool without a name".to_owned()));
        }
        if !names.insert(tool.name.as_str()) {
            return Err(LlmError::InvalidRequest(format!(
                "repeated tool: {}",
                tool.name
            )));
        }
    }

    for message in &request.messages {
        if let Message::User(parts) = message {
            for part in parts {
                if let Part::Image { mime, bytes } = part {
                    if !IMAGE_MIMES.contains(&mime.as_str()) {
                        return Err(LlmError::InvalidRequest(format!(
                            "image type not accepted: {mime}"
                        )));
                    }
                    if bytes.is_empty() {
                        return Err(LlmError::InvalidRequest("empty image".to_owned()));
                    }
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use poph_types::OrgId;

    use super::*;
    use crate::llm::types::Tool;

    fn request(messages: Vec<Message>) -> Request {
        Request::new(OrgId::generate(), messages)
    }

    fn request_ending_with_model() -> Request {
        request(vec![
            Message::User(vec![Part::Text("hi".into())]),
            Message::Assistant {
                text: "hello".into(),
                calls: vec![],
            },
        ])
    }

    #[test]
    fn rejects_request_ending_in_model_turn() {
        assert!(matches!(
            validate_request(&request_ending_with_model(), true),
            Err(LlmError::InvalidRequest(_))
        ));
    }

    #[test]
    fn accepts_model_turn_when_rule_disabled() {
        assert!(validate_request(&request_ending_with_model(), false).is_ok());
        assert!(validate_request(&request_ending_with_model(), true).is_err());
    }

    #[test]
    fn accepts_request_ending_with_tool_result() {
        let p = request(vec![
            Message::User(vec![Part::Text("price?".into())]),
            Message::Assistant {
                text: String::new(),
                calls: vec![crate::llm::types::ToolCall {
                    id: "c1".into(),
                    name: "buscar".into(),
                    arguments: serde_json::json!({}),
                }],
            },
            Message::TransitionOutcome {
                id: "c1".into(),
                content: "R$ 10".into(),
            },
        ]);
        assert!(validate_request(&p, true).is_ok());
    }

    #[test]
    fn rejects_image_type_and_duplicate_tool() {
        let mut p = request(vec![Message::User(vec![Part::Image {
            mime: "image/bmp".into(),
            bytes: vec![1],
        }])]);
        assert!(validate_request(&p, true).is_err());

        p.messages = vec![Message::User(vec![Part::Text("x".into())])];
        let f = Tool {
            name: "a".into(),
            description: String::new(),
            parameters: serde_json::json!({"type": "object"}),
        };
        p.tools = vec![f.clone(), f];
        assert!(validate_request(&p, true).is_err());
    }
}
