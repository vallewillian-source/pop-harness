#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnsupportedContent {
    Audio,
    Video,
    Sticker,
    Contact,
    Location,
    Poll,
}

impl UnsupportedContent {
    pub const ALL_VALUES: [Self; 6] = [
        Self::Audio,
        Self::Video,
        Self::Sticker,
        Self::Contact,
        Self::Location,
        Self::Poll,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Audio => "audio",
            Self::Video => "video",
            Self::Sticker => "sticker",
            Self::Contact => "contact",
            Self::Location => "location",
            Self::Poll => "poll",
        }
    }

    pub fn history_text(self) -> &'static str {
        match self {
            Self::Audio => "[The customer sent an audio message, which the system cannot open]",
            Self::Video => "[The customer sent a video message, which the system cannot open]",
            Self::Sticker => "[The customer sent a sticker, which the system cannot open]",
            Self::Contact => "[The customer sent a contact, which the system cannot open]",
            Self::Location => "[The customer sent a location, which the system cannot open]",
            Self::Poll => "[The customer sent a poll, which the system cannot open]",
        }
    }

    pub fn room_notice(self) -> &'static str {
        match self {
            Self::Audio => {
                "The customer sent an audio message. This kind of message is not supported yet."
            }
            Self::Video => {
                "The customer sent a video message. This kind of message is not supported yet."
            }
            Self::Sticker => {
                "The customer sent a sticker. This kind of message is not supported yet."
            }
            Self::Contact => {
                "The customer sent a contact. This kind of message is not supported yet."
            }
            Self::Location => {
                "The customer sent a location. This kind of message is not supported yet."
            }
            Self::Poll => "The customer sent a poll. This kind of message is not supported yet.",
        }
    }

    pub fn from_history_text(text: &str) -> Option<Self> {
        Self::ALL_VALUES
            .into_iter()
            .find(|kind| kind.history_text() == text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_history_text_recognises_itself() {
        for kind in UnsupportedContent::ALL_VALUES {
            assert_eq!(
                UnsupportedContent::from_history_text(kind.history_text()),
                Some(kind)
            );
        }
    }

    #[test]
    fn any_change_in_sentence_stops_being_history() {
        let sentence = UnsupportedContent::Audio.history_text();
        assert_eq!(
            UnsupportedContent::from_history_text(&sentence.to_uppercase()),
            None
        );
        assert_eq!(
            UnsupportedContent::from_history_text(&format!("{sentence} ")),
            None
        );
        assert_eq!(
            UnsupportedContent::from_history_text("hi, how are you?"),
            None
        );
    }

    #[test]
    fn notice_matches_python_text() {
        assert_eq!(
            UnsupportedContent::Audio.room_notice(),
            "The customer sent an audio message. This kind of message is not supported yet."
        );
        assert_eq!(
            UnsupportedContent::Poll.room_notice(),
            "The customer sent a poll. This kind of message is not supported yet."
        );
    }
}
