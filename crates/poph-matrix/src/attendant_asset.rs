use serde_json::{Value, json};

use crate::events::MSGTYPE_NOTICE;

pub use crate::asset::ASSET_BYTES_LIMIT;

pub const PREFIX_NOTICE: &str = "I could not send the file to the customer: ";

pub const NOTICE_TXN_PREFIX: &str = "poph-midia-atendente-";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NotSendReason {
    Large,
    Empty,
    RefusedKind,
    WithoutFile,
    Unavailable,
    NotStored,
}

impl NotSendReason {
    pub fn code(self) -> &'static str {
        match self {
            Self::Large => "large_file",
            Self::Empty => "empty_file",
            Self::RefusedKind => "refused_type",
            Self::WithoutFile => "without_file_in_event",
            Self::Unavailable => "file_unavailable",
            Self::NotStored => "file_not_stored",
        }
    }

    pub fn text(self) -> &'static str {
        match self {
            Self::Large => "the file exceeds 16 MB",
            Self::Empty => "the file is empty",
            Self::RefusedKind => {
                "this file type is not accepted (the customer receives image, PDF, Office, audio and video)"
            }
            Self::WithoutFile => "the event did not bring the file",
            Self::Unavailable => "I could not download the file from the room",
            Self::NotStored => "I could not store the file for sending",
        }
    }
}

pub fn file_name(name: &str, default: &str) -> String {
    let clean = name.trim();
    if clean.is_empty() {
        default.to_owned()
    } else {
        clean.to_owned()
    }
}

pub fn notice_body(reason: NotSendReason) -> String {
    format!("{PREFIX_NOTICE}{}", reason.text())
}

pub fn notice_content(reason: NotSendReason) -> Value {
    json!({ "msgtype": MSGTYPE_NOTICE, "body": notice_body(reason) })
}

pub fn notice_txn(event_id: &str, reason: NotSendReason) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in event_id.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{NOTICE_TXN_PREFIX}{hash:016x}-{}", reason.code())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [NotSendReason; 6] = [
        NotSendReason::Large,
        NotSendReason::Empty,
        NotSendReason::RefusedKind,
        NotSendReason::WithoutFile,
        NotSendReason::Unavailable,
        NotSendReason::NotStored,
    ];

    #[test]
    fn each_reason_has_unique_code_and_own_text() {
        let mut codes = Vec::new();
        let mut texts = Vec::new();
        for reason in ALL {
            assert!(!codes.contains(&reason.code()), "{}", reason.code());
            assert!(!texts.contains(&reason.text()), "{}", reason.text());
            codes.push(reason.code());
            texts.push(reason.text());
        }
        assert_eq!(codes.len(), ALL.len());
    }

    #[test]
    fn notice_carries_reason_and_never_file_name() {
        for reason in ALL {
            let notice = notice_content(reason);
            assert_eq!(notice["msgtype"], json!(MSGTYPE_NOTICE));
            let body = notice["body"].as_str().expect("body is text");
            assert!(body.starts_with(PREFIX_NOTICE), "body: {body}");
            assert!(body.ends_with(reason.text()), "body: {body}");
            assert!(!body.contains("report"), "the notice carries no file name");
        }
    }

    #[test]
    fn notice_txn_is_stable_per_event_and_differs_per_reason() {
        let event = "$event-mx44:matrix-dev.local";
        assert_eq!(
            notice_txn(event, NotSendReason::Large),
            notice_txn(event, NotSendReason::Large)
        );
        assert_ne!(
            notice_txn(event, NotSendReason::Large),
            notice_txn("$other:matrix-dev.local", NotSendReason::Large)
        );
        assert_ne!(
            notice_txn(event, NotSendReason::Large),
            notice_txn(event, NotSendReason::RefusedKind)
        );
        for reason in ALL {
            let txn = notice_txn(event, reason);
            assert!(
                txn.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '~')),
                "txnId must be URL safe: {txn}"
            );
        }
    }

    #[test]
    fn empty_name_gets_caller_default() {
        assert_eq!(file_name("  report.pdf ", "file"), "report.pdf");
        assert_eq!(file_name("", "image"), "image");
        assert_eq!(file_name("   ", "file"), "file");
        assert_eq!(file_name("", "audio"), "audio");
        assert_eq!(file_name("", "video"), "video");
    }
}
