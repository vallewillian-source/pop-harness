use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoiceRequest {
    pub language: String,
}

impl VoiceRequest {
    pub fn parse(language: impl Into<String>) -> Option<Self> {
        let language = language.into();
        language_tag(&language).then_some(Self { language })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoiceInstructions {
    pub language: String,
    pub rate: f64,
    pub pauses: Vec<VoicePause>,
}

impl VoiceInstructions {
    pub fn default_for(language: &str) -> Self {
        Self {
            language: language.to_owned(),
            rate: 1.0,
            pauses: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoicePause {
    pub after: String,
    pub ms: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoiceReply {
    pub text: String,
    pub instructions: VoiceInstructions,
}

impl VoiceReply {
    pub fn fallback(language: &str, text: String) -> Self {
        Self {
            text,
            instructions: VoiceInstructions::default_for(language),
        }
    }

    pub fn from_model_output(language: &str, raw: &str) -> Option<Self> {
        let envelope: ModelEnvelope = serde_json::from_str(unfence(raw)).ok()?;
        let text = envelope.speech.trim().to_owned();
        if text.is_empty() {
            return None;
        }
        let delivery = envelope.delivery.unwrap_or_default();
        let rate = delivery
            .rate
            .filter(|rate| rate.is_finite())
            .unwrap_or(1.0)
            .clamp(0.8, 1.2);
        let pauses = delivery
            .pauses
            .into_iter()
            .filter_map(|pause| {
                let after = pause.after.trim().to_owned();
                let ms = pause.ms?;
                if after.is_empty() || !(0..=2000).contains(&ms) || !text.contains(after.as_str()) {
                    return None;
                }
                Some(VoicePause {
                    after,
                    ms: u32::try_from(ms).ok()?,
                })
            })
            .take(3)
            .collect();
        Some(Self {
            text,
            instructions: VoiceInstructions {
                language: language.to_owned(),
                rate,
                pauses,
            },
        })
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ModelEnvelope {
    speech: String,
    #[serde(default)]
    delivery: Option<ModelDelivery>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ModelDelivery {
    #[serde(default)]
    rate: Option<f64>,
    #[serde(default)]
    pauses: Vec<ModelPause>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ModelPause {
    after: String,
    #[serde(default)]
    ms: Option<i64>,
}

fn unfence(raw: &str) -> &str {
    let text = raw.trim();
    let Some(rest) = text.strip_prefix("```") else {
        return text;
    };
    let rest = rest.strip_prefix("json").unwrap_or(rest);
    let rest = rest
        .strip_prefix("\r\n")
        .or_else(|| rest.strip_prefix('\n'))
        .unwrap_or(rest);
    let trimmed = rest.trim_end();
    match trimmed.strip_suffix("```") {
        Some(body) => body.trim(),
        None => text,
    }
}

fn language_tag(tag: &str) -> bool {
    if tag.is_empty() || tag.len() > 63 || tag.contains(' ') {
        return false;
    }
    let mut parts = tag.split('-');
    let Some(primary) = parts.next() else {
        return false;
    };
    let primary_ok = if primary == "x" || primary == "i" {
        true
    } else {
        (2..=8).contains(&primary.len()) && primary.bytes().all(|byte| byte.is_ascii_alphabetic())
    };
    primary_ok
        && parts.all(|part| {
            (1..=8).contains(&part.len()) && part.bytes().all(|byte| byte.is_ascii_alphanumeric())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_accepts_bcp47_and_rejects_empty_or_malformed_tags() {
        assert!(VoiceRequest::parse("pt-BR").is_some());
        assert!(VoiceRequest::parse("en").is_some());
        assert!(VoiceRequest::parse("zh-Hant-TW").is_some());
        assert!(VoiceRequest::parse("x-private").is_some());
        assert!(VoiceRequest::parse("").is_none());
        assert!(VoiceRequest::parse("pt BR").is_none());
        assert!(VoiceRequest::parse("pt_BR").is_none());
        assert!(VoiceRequest::parse("-BR").is_none());
        assert!(VoiceRequest::parse("p").is_none());
        assert!(VoiceRequest::parse("pt-").is_none());
        assert!(VoiceRequest::parse("pt-BR-").is_none());
    }

    #[test]
    fn model_output_reads_fenced_json_and_clamps_rate() {
        let reply = VoiceReply::from_model_output(
            "pt-BR",
            "```json\n{\"speech\":\" Good morning! \",\"delivery\":{\"rate\":1.7}}\n```",
        )
        .expect("valid envelope");
        assert_eq!(reply.text, "Good morning!");
        assert_eq!(reply.instructions.rate, 1.2);
        assert!(reply.instructions.pauses.is_empty());

        let reply = VoiceReply::from_model_output(
            "pt-BR",
            r#"{"speech":"Slow down.","delivery":{"rate":0.4}}"#,
        )
        .expect("valid envelope");
        assert_eq!(reply.instructions.rate, 0.8);

        let reply = VoiceReply::from_model_output("pt-BR", r#"{"speech":"Default."}"#)
            .expect("valid envelope");
        assert_eq!(reply.instructions.rate, 1.0);
        assert!(reply.instructions.pauses.is_empty());
    }

    #[test]
    fn model_output_discards_invalid_pauses_and_keeps_at_most_three() {
        let raw = r#"{"speech":"Good morning! We deliver on Saturdays.","delivery":{"rate":0.85,"pauses":[
            {"after":"Good morning!","ms":200},
            {"after":"not in the text","ms":200},
            {"after":"We deliver on Saturdays.","ms":2500},
            {"after":"We deliver on Saturdays.","ms":300},
            {"after":"on Saturdays.","ms":400},
            {"after":"Good morning!","ms":500}
        ]}}"#;
        let reply = VoiceReply::from_model_output("pt-BR", raw).expect("valid envelope");
        assert_eq!(reply.instructions.rate, 0.85);
        assert_eq!(
            reply.instructions.pauses,
            vec![
                VoicePause {
                    after: "Good morning!".to_owned(),
                    ms: 200
                },
                VoicePause {
                    after: "We deliver on Saturdays.".to_owned(),
                    ms: 300
                },
                VoicePause {
                    after: "on Saturdays.".to_owned(),
                    ms: 400
                },
            ]
        );
    }

    #[test]
    fn model_output_rejects_empty_speech_and_extra_text() {
        assert!(VoiceReply::from_model_output("pt-BR", r#"{"speech":"  "}"#).is_none());
        assert!(VoiceReply::from_model_output("pt-BR", r#"{"speech":"Hi"} trailing"#).is_none());
        assert!(
            VoiceReply::from_model_output(
                "pt-BR",
                r#"{"speech":"Hi","delivery":{"rate":1.0,"extra":true}}"#
            )
            .is_none()
        );
        assert!(VoiceReply::from_model_output("pt-BR", "plain text").is_none());
    }

    #[test]
    fn fallback_uses_the_raw_text_and_default_instructions() {
        let reply = VoiceReply::fallback("pt-BR", "plain text".to_owned());
        assert_eq!(reply.text, "plain text");
        assert_eq!(reply.instructions.language, "pt-BR");
        assert_eq!(reply.instructions.rate, 1.0);
        assert!(reply.instructions.pauses.is_empty());
    }
}
