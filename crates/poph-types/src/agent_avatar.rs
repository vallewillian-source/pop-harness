use std::fmt;
use std::str::FromStr;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::error::{DomainError, DomainResult};

pub const MAX_AGENT_AVATAR_BYTES: u64 = 2_097_152;
pub const MAX_AGENT_AVATAR_DIMENSION: u32 = 2048;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AgentAvatarColor {
    Blue,
    Cyan,
    Teal,
    Emerald,
    Amber,
    Orange,
    Rose,
    Indigo,
}

impl AgentAvatarColor {
    pub const ALL: &'static [Self] = &[
        Self::Blue,
        Self::Cyan,
        Self::Teal,
        Self::Emerald,
        Self::Amber,
        Self::Orange,
        Self::Rose,
        Self::Indigo,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Blue => "blue",
            Self::Cyan => "cyan",
            Self::Teal => "teal",
            Self::Emerald => "emerald",
            Self::Amber => "amber",
            Self::Orange => "orange",
            Self::Rose => "rose",
            Self::Indigo => "indigo",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|color| color.as_str() == value)
    }

    pub fn from_text(value: &str) -> DomainResult<Self> {
        Self::parse(value).ok_or_else(|| DomainError::Validation {
            field: "avatar_border_color",
            reason: format!(
                "unknown value `{value}`; accepted: {}",
                Self::ALL
                    .iter()
                    .map(|color| color.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        })
    }
}

impl fmt::Display for AgentAvatarColor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for AgentAvatarColor {
    type Err = DomainError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::from_text(text)
    }
}

impl Serialize for AgentAvatarColor {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for AgentAvatarColor {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::from_text(&text).map_err(D::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_keys_round_trip_through_parse_as_str_and_from_str() {
        let expected = [
            (AgentAvatarColor::Blue, "blue"),
            (AgentAvatarColor::Cyan, "cyan"),
            (AgentAvatarColor::Teal, "teal"),
            (AgentAvatarColor::Emerald, "emerald"),
            (AgentAvatarColor::Amber, "amber"),
            (AgentAvatarColor::Orange, "orange"),
            (AgentAvatarColor::Rose, "rose"),
            (AgentAvatarColor::Indigo, "indigo"),
        ];
        assert_eq!(AgentAvatarColor::ALL.len(), 8);
        for (color, key) in expected {
            assert_eq!(color.as_str(), key);
            assert_eq!(AgentAvatarColor::parse(key), Some(color));
            assert_eq!(key.parse::<AgentAvatarColor>().expect("parses"), color);
            assert_eq!(color.to_string(), key);
            assert!(AgentAvatarColor::ALL.contains(&color));
        }
    }

    #[test]
    fn parse_rejects_non_canonical_values() {
        for value in [
            "",
            "purple",
            "BLUE",
            "Blue",
            " blue",
            "blue ",
            "teal-blue",
            "#14B8A6",
            "null",
        ] {
            assert_eq!(AgentAvatarColor::parse(value), None, "value `{value}`");
            let error = AgentAvatarColor::from_text(value).expect_err("rejected");
            assert_eq!(error.api_code(), "validation_error");
            assert_eq!(error.http_status(), 400);
            assert!(error.to_string().contains("avatar_border_color"));
        }
    }

    #[test]
    fn limits_match_the_two_mebibyte_and_dimension_caps() {
        assert_eq!(MAX_AGENT_AVATAR_BYTES, 2_097_152);
        assert_eq!(MAX_AGENT_AVATAR_DIMENSION, 2048);
    }

    #[test]
    fn serde_uses_the_canonical_key() {
        let text = serde_json::to_string(&AgentAvatarColor::Teal).expect("serializes");
        assert_eq!(text, "\"teal\"");
        let parsed: AgentAvatarColor = serde_json::from_str("\"indigo\"").expect("deserializes");
        assert_eq!(parsed, AgentAvatarColor::Indigo);
        assert!(serde_json::from_str::<AgentAvatarColor>("\"purple\"").is_err());
    }
}
