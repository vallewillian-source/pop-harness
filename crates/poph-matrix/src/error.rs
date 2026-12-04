use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Classification {
    Transient,
    Definitive,
}

impl fmt::Display for Classification {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Classification::Transient => f.write_str("transient"),
            Classification::Definitive => f.write_str("definitive"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallError {
    Configuration(String),
    Network {
        operation: &'static str,
        reason: String,
    },
    Deadline {
        operation: &'static str,
        ms: u64,
    },
    Response {
        operation: &'static str,
        status: u16,
        errcode: Option<String>,
        message: String,
        retry_after_ms: Option<u64>,
    },
    InvalidResponse {
        operation: &'static str,
        reason: String,
    },
}

impl CallError {
    pub fn classification(&self) -> Classification {
        match self {
            CallError::Network { .. } | CallError::Deadline { .. } => Classification::Transient,
            CallError::Response { status, .. } => {
                if *status == 429 || *status >= 500 {
                    Classification::Transient
                } else {
                    Classification::Definitive
                }
            }
            CallError::Configuration(_) | CallError::InvalidResponse { .. } => {
                Classification::Definitive
            }
        }
    }

    pub fn transient(&self) -> bool {
        self.classification() == Classification::Transient
    }

    pub fn retry_after_ms(&self) -> Option<u64> {
        match self {
            CallError::Response { retry_after_ms, .. } => *retry_after_ms,
            _ => None,
        }
    }
}

impl fmt::Display for CallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CallError::Configuration(reason) => {
                write!(f, "invalid Matrix client configuration: {reason}")
            }
            CallError::Network { operation, reason } => {
                write!(
                    f,
                    "network failure in `{operation}` while talking to Synapse: {reason}"
                )
            }
            CallError::Deadline { operation, ms } => {
                write!(f, "Synapse did not answer `{operation}` within {ms} ms")
            }
            CallError::Response {
                operation,
                status,
                errcode,
                message,
                retry_after_ms,
            } => {
                write!(f, "Synapse answered {status} in `{operation}`")?;
                if let Some(errcode) = errcode {
                    write!(f, " ({errcode})")?;
                }
                write!(f, ": {message}")?;
                if let Some(ms) = retry_after_ms {
                    write!(f, " [asked to wait {ms} ms]")?;
                }
                Ok(())
            }
            CallError::InvalidResponse { operation, reason } => {
                write!(
                    f,
                    "unexpected response from Synapse in `{operation}`: {reason}"
                )
            }
        }
    }
}

impl std::error::Error for CallError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssetError {
    Call(CallError),
    Large { bytes: u64, cap: u64 },
    Empty,
    Address(String),
}

impl AssetError {
    pub fn classification(&self) -> Classification {
        match self {
            AssetError::Call(error) => error.classification(),
            AssetError::Large { .. } | AssetError::Empty | AssetError::Address(_) => {
                Classification::Definitive
            }
        }
    }

    pub fn transient(&self) -> bool {
        self.classification() == Classification::Transient
    }
}

impl From<CallError> for AssetError {
    fn from(error: CallError) -> Self {
        AssetError::Call(error)
    }
}

impl fmt::Display for AssetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AssetError::Call(error) => write!(f, "{error}"),
            AssetError::Large { bytes, cap } => {
                write!(
                    f,
                    "the media has {bytes} bytes and exceeds the cap of {cap} bytes"
                )
            }
            AssetError::Empty => f.write_str("the media came empty"),
            AssetError::Address(reason) => {
                write!(f, "the media address does not work: {reason}")
            }
        }
    }
}

impl std::error::Error for AssetError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_and_deadline_are_transient_so_is_5xx() {
        for error in [
            CallError::Network {
                operation: "createRoom",
                reason: "could not connect".to_owned(),
            },
            CallError::Deadline {
                operation: "send",
                ms: 10,
            },
            CallError::Response {
                operation: "createRoom",
                status: 503,
                errcode: None,
                message: "unavailable".to_owned(),
                retry_after_ms: None,
            },
            CallError::Response {
                operation: "createRoom",
                status: 429,
                errcode: Some("M_LIMIT_EXCEEDED".to_owned()),
                message: "steady".to_owned(),
                retry_after_ms: Some(500),
            },
        ] {
            assert!(error.transient(), "it should be transient: {error}");
        }
    }

    #[test]
    fn contract_and_configuration_are_definitive() {
        for error in [
            CallError::Configuration("the URL must start with http:// or https://".to_owned()),
            CallError::Response {
                operation: "invite",
                status: 403,
                errcode: Some("M_FORBIDDEN".to_owned()),
                message: "without permission".to_owned(),
                retry_after_ms: None,
            },
            CallError::InvalidResponse {
                operation: "createRoom",
                reason: "missing `room_id` field".to_owned(),
            },
        ] {
            assert!(!error.transient(), "it should not be transient: {error}");
            assert_eq!(error.classification(), Classification::Definitive);
        }
    }

    #[test]
    fn display_shows_status_errcode_and_wait_without_token_value() {
        let error = CallError::Response {
            operation: "send",
            status: 429,
            errcode: Some("M_LIMIT_EXCEEDED".to_owned()),
            message: "Too Many Requests".to_owned(),
            retry_after_ms: Some(1500),
        };
        let text = error.to_string();
        assert!(text.contains("429"), "{text}");
        assert!(text.contains("M_LIMIT_EXCEEDED"), "{text}");
        assert!(text.contains("1500 ms"), "{text}");
        assert_eq!(error.retry_after_ms(), Some(1500));
    }

    #[test]
    fn attachment_error_separates_what_retry_solves() {
        let transient = AssetError::Call(CallError::Network {
            operation: "download",
            reason: "could not connect".to_owned(),
        });
        assert!(transient.transient(), "{transient}");

        for definitivo in [
            AssetError::Call(CallError::Response {
                operation: "download",
                status: 404,
                errcode: Some("M_NOT_FOUND".to_owned()),
                message: "did not find".to_owned(),
                retry_after_ms: None,
            }),
            AssetError::Large { bytes: 20, cap: 16 },
            AssetError::Empty,
            AssetError::Address("the event did not bring a url".to_owned()),
        ] {
            assert!(
                !definitivo.transient(),
                "it should be definitive: {definitivo}"
            );
            assert_eq!(definitivo.classification(), Classification::Definitive);
        }

        let text = AssetError::Address("missing the identifier".to_owned()).to_string();
        assert!(text.contains("media address"), "{text}");
        assert!(!text.contains("mxc://"), "{text}");
    }
}
