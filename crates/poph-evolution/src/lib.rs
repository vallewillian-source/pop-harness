pub mod avatar;
pub mod client;
pub mod contacts;
pub mod error;
pub mod integration;
pub mod reply_in;
pub mod reply_out;
pub mod socket;
pub mod transfer;
pub mod webhook;

pub use avatar::{
    AVATAR_DOWNLOAD_TIMEOUT, AvatarError, CdnPolicy, MAX_AVATAR_BYTES, MAX_AVATAR_DIMENSION,
    ValidatedImage, download, oe_expired, validate,
};
pub use client::{
    ATTACHMENT_CAP, CONTACT_LIST_CAP, ConfigEvolution, DEFAULT_BODY_CAP, DownloadedAttachment,
    EvolutionClient, MESSAGE_PAGE_SIZE, MessagePage, Pairing, REACTION_PAGE_SIZE, ReactionKey,
    ReactionPage, ReactionSent,
};
pub use contacts::{
    CONTACTS_UPDATE_EVENT, CONTACTS_UPSERT_EVENT, NumberStatus, ProfileData, build_details,
    parse_contacts_event, parse_contacts_snapshot, parse_number_status, profile_observation,
};
pub use error::{EvolutionError, TransferError};
pub use integration::{AttachmentSource, ChannelConfig, DiskBlobs, WhatsAppEvolution};
pub use poph_types::{TEXT_LIMIT, to_whatsapp, truncate};
pub use reply_in::parse_reply;
pub use reply_out::{ReplyOutError, quoted_json, quoted_multipart_fields};
pub use socket::{
    DisconnectReason, EventSocket, MAX_FRAME_BYTES, SocketError, SocketEvent, SocketOptions,
};
pub use transfer::{
    ATTACHMENT_TIMEOUT_BASE_SECS, ATTACHMENT_TIMEOUT_CAP, ATTACHMENT_TIMEOUT_CAP_SECS,
    ATTACHMENT_TIMEOUT_STEP_BYTES, DownloadedMediaFile, LARGE_TRANSFER_BYTES,
    MAX_LARGE_TRANSFERS_PER_SERVER, MAX_SMALL_TRANSFERS_PER_SERVER, OutboundMediaType,
    TEXT_TIMEOUT, TransferPermit, attachment_timeout, outbound_media_type,
};
pub use webhook::{
    AttachmentToDownload, Decision, IgnoreReason, MediaKind, Policy, ReactionEvent, ReactionRecord,
    ReactorKind, ReceivedEntry, ReceivedMedia, SECRET_HEADER, TimestampPrecision, WebhookError,
    check_secret, embedded_attachment, interpret, interpret_media, reaction_record,
};
