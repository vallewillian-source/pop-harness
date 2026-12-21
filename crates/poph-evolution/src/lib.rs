pub mod avatar;
pub mod client;
pub mod error;
pub mod integration;
pub mod socket;
pub mod webhook;

pub use avatar::{
    AVATAR_DOWNLOAD_TIMEOUT, AvatarError, CdnPolicy, MAX_AVATAR_BYTES, MAX_AVATAR_DIMENSION,
    ValidatedImage, download, oe_expired, validate,
};
pub use client::{
    ATTACHMENT_CAP, ConfigEvolution, DEFAULT_BODY_CAP, DownloadedAttachment, EvolutionClient,
    MESSAGE_PAGE_SIZE, MessagePage, Pairing, REACTION_PAGE_SIZE, ReactionKey, ReactionPage,
    ReactionSent,
};
pub use error::EvolutionError;
pub use integration::{AttachmentSource, ChannelConfig, DiskBlobs, WhatsAppEvolution};
pub use poph_types::{TEXT_LIMIT, to_whatsapp, truncate};
pub use socket::{
    DisconnectReason, EventSocket, MAX_FRAME_BYTES, SocketError, SocketEvent, SocketOptions,
};
pub use webhook::{
    AttachmentToDownload, Decision, IgnoreReason, Policy, ReactionEvent, ReactionRecord,
    ReactorKind, ReceivedEntry, ReceivedMedia, SECRET_HEADER, TimestampPrecision, WebhookError,
    check_secret, embedded_attachment, interpret, reaction_record,
};
