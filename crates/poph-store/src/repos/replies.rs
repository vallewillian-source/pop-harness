use std::collections::HashMap;

use poph_types::{ConversationId, DomainError, IntegrationId, MessageId, OrgId};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::Store;
use crate::backup_document::{descodificar, encode};
use crate::error::{StoreError, TransitionOutcome};
use crate::model::{Direction, Origin, Role};
use crate::repos::messages::publishes_org_events;
use crate::repos::org_events::publish_message_updated;
use crate::repos::{column_id, id_optional};

pub const LIMIT_REPLY_TEXT_CHARS: usize = 600;
pub const LIMIT_REPLY_THUMBNAIL_BYTES: usize = 16 * 1024;
pub const LIMIT_REPLY_PAGE_THUMBNAIL_BYTES: usize = 1024 * 1024;
pub const REPLY_CONFLICT_ENTITY: &str = "reply";
pub const REPLY_NOT_SUPPORTED_REASON: &str = "the message cannot be quoted";

const REPLY_COLUMNS: &str = "org_id, message_id, conversation_id, quoted_message_id, integration_id, \
    chat_key, quoted_external_id, scope, author_kind, author_id, author_name, kind, text, \
    duration_ms, file_name, mime, protected, thumb_mime, thumb_data, delivery, created_at";

const INBOUND_SAVEPOINT: &str = "poph_reply_inbound";
const PENDING_LINK_SAVEPOINT: &str = "poph_reply_link";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ReplyScope {
    #[default]
    Conversation,
    Chat,
    Elsewhere,
}

impl ReplyScope {
    pub fn as_text(self) -> &'static str {
        match self {
            ReplyScope::Conversation => "conversation",
            ReplyScope::Chat => "chat",
            ReplyScope::Elsewhere => "elsewhere",
        }
    }

    pub fn from_text(value: &str) -> TransitionOutcome<Self> {
        match value {
            "conversation" => Ok(ReplyScope::Conversation),
            "chat" => Ok(ReplyScope::Chat),
            "elsewhere" => Ok(ReplyScope::Elsewhere),
            other => Err(StoreError::Internal(format!(
                "unknown reply scope in the database: `{other}`"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ReplyAuthorKind {
    Contact,
    Agent,
    Member,
    Account,
    Participant,
    #[default]
    Unknown,
}

impl ReplyAuthorKind {
    pub fn as_text(self) -> &'static str {
        match self {
            ReplyAuthorKind::Contact => "contact",
            ReplyAuthorKind::Agent => "agent",
            ReplyAuthorKind::Member => "member",
            ReplyAuthorKind::Account => "account",
            ReplyAuthorKind::Participant => "participant",
            ReplyAuthorKind::Unknown => "unknown",
        }
    }

    pub fn from_text(value: &str) -> TransitionOutcome<Self> {
        match value {
            "contact" => Ok(ReplyAuthorKind::Contact),
            "agent" => Ok(ReplyAuthorKind::Agent),
            "member" => Ok(ReplyAuthorKind::Member),
            "account" => Ok(ReplyAuthorKind::Account),
            "participant" => Ok(ReplyAuthorKind::Participant),
            "unknown" => Ok(ReplyAuthorKind::Unknown),
            other => Err(StoreError::Internal(format!(
                "unknown reply author kind in the database: `{other}`"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ReplyKind {
    #[default]
    Text,
    Image,
    Video,
    Gif,
    Sticker,
    Voice,
    Audio,
    Document,
    Location,
    Contact,
    Poll,
    Other,
}

impl ReplyKind {
    pub fn as_text(self) -> &'static str {
        match self {
            ReplyKind::Text => "text",
            ReplyKind::Image => "image",
            ReplyKind::Video => "video",
            ReplyKind::Gif => "gif",
            ReplyKind::Sticker => "sticker",
            ReplyKind::Voice => "voice",
            ReplyKind::Audio => "audio",
            ReplyKind::Document => "document",
            ReplyKind::Location => "location",
            ReplyKind::Contact => "contact",
            ReplyKind::Poll => "poll",
            ReplyKind::Other => "other",
        }
    }

    pub fn from_text(value: &str) -> TransitionOutcome<Self> {
        match value {
            "text" => Ok(ReplyKind::Text),
            "image" => Ok(ReplyKind::Image),
            "video" => Ok(ReplyKind::Video),
            "gif" => Ok(ReplyKind::Gif),
            "sticker" => Ok(ReplyKind::Sticker),
            "voice" => Ok(ReplyKind::Voice),
            "audio" => Ok(ReplyKind::Audio),
            "document" => Ok(ReplyKind::Document),
            "location" => Ok(ReplyKind::Location),
            "contact" => Ok(ReplyKind::Contact),
            "poll" => Ok(ReplyKind::Poll),
            "other" => Ok(ReplyKind::Other),
            other => Err(StoreError::Internal(format!(
                "unknown reply kind in the database: `{other}`"
            ))),
        }
    }

    pub fn is_media(self) -> bool {
        matches!(
            self,
            ReplyKind::Image
                | ReplyKind::Video
                | ReplyKind::Gif
                | ReplyKind::Sticker
                | ReplyKind::Voice
                | ReplyKind::Audio
                | ReplyKind::Document
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyDelivery {
    Pending,
    Sent,
    Skipped,
}

impl ReplyDelivery {
    pub fn as_text(self) -> &'static str {
        match self {
            ReplyDelivery::Pending => "pending",
            ReplyDelivery::Sent => "sent",
            ReplyDelivery::Skipped => "skipped",
        }
    }

    pub fn from_text(value: &str) -> TransitionOutcome<Self> {
        match value {
            "pending" => Ok(ReplyDelivery::Pending),
            "sent" => Ok(ReplyDelivery::Sent),
            "skipped" => Ok(ReplyDelivery::Skipped),
            other => Err(StoreError::Internal(format!(
                "unknown reply delivery in the database: `{other}`"
            ))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplyThumbnail {
    pub mime: String,
    pub data: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReplySummary {
    pub author_kind: ReplyAuthorKind,
    pub author_id: Option<String>,
    pub author_name: Option<String>,
    pub kind: ReplyKind,
    pub text: String,
    pub duration_ms: Option<i64>,
    pub file_name: Option<String>,
    pub mime: Option<String>,
    pub protected: bool,
    pub thumbnail: Option<ReplyThumbnail>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedReplyTarget {
    pub message_id: MessageId,
    pub conversation_id: ConversationId,
    pub integration_id: Option<IntegrationId>,
    pub chat_key: Option<String>,
    pub quoted_external_id: Option<String>,
    pub summary: ReplySummary,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageReply {
    pub org_id: OrgId,
    pub message_id: MessageId,
    pub conversation_id: ConversationId,
    pub quoted_message_id: Option<MessageId>,
    pub integration_id: Option<IntegrationId>,
    pub chat_key: Option<String>,
    pub quoted_external_id: Option<String>,
    pub scope: ReplyScope,
    pub summary: ReplySummary,
    pub delivery: Option<ReplyDelivery>,
    pub created_at: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InboundReply {
    pub external_id: String,
    pub peer: Option<String>,
    pub from_account: bool,
    pub author_address: Option<String>,
    pub author_name: Option<String>,
    pub kind: ReplyKind,
    pub text: String,
    pub duration_ms: Option<i64>,
    pub file_name: Option<String>,
    pub mime: Option<String>,
    pub thumbnail: Option<ReplyThumbnail>,
    pub protected: bool,
}

impl InboundReply {
    pub fn from_wire(reply: &poph_types::InboundReply) -> Self {
        let kind = match reply.kind {
            poph_types::ReplyKind::Text => ReplyKind::Text,
            poph_types::ReplyKind::Image => ReplyKind::Image,
            poph_types::ReplyKind::Video => ReplyKind::Video,
            poph_types::ReplyKind::Gif => ReplyKind::Gif,
            poph_types::ReplyKind::Sticker => ReplyKind::Sticker,
            poph_types::ReplyKind::Voice => ReplyKind::Voice,
            poph_types::ReplyKind::Audio => ReplyKind::Audio,
            poph_types::ReplyKind::Document => ReplyKind::Document,
            poph_types::ReplyKind::Location => ReplyKind::Location,
            poph_types::ReplyKind::Contact => ReplyKind::Contact,
            poph_types::ReplyKind::Poll => ReplyKind::Poll,
            poph_types::ReplyKind::Other => ReplyKind::Other,
        };
        Self {
            external_id: reply.external_id.clone(),
            peer: reply.peer.clone(),
            from_account: reply.from_account,
            author_address: reply.author_address.clone(),
            author_name: reply.author_name.clone(),
            kind,
            text: reply.text.clone().unwrap_or_default(),
            duration_ms: reply.duration_ms,
            file_name: reply.file_name.clone(),
            mime: reply.mime.clone(),
            thumbnail: reply.thumbnail.as_ref().map(|thumbnail| ReplyThumbnail {
                mime: thumbnail.mime.clone(),
                data: thumbnail.data.clone(),
            }),
            protected: false,
        }
    }
}

impl From<&poph_types::InboundReply> for InboundReply {
    fn from(reply: &poph_types::InboundReply) -> Self {
        Self::from_wire(reply)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboundReference {
    pub quoted_message_id: MessageId,
    pub external_id: String,
    pub chat_address: String,
    pub author_address: Option<String>,
    pub from_account: bool,
    pub summary: ReplySummary,
}

pub struct Replies<'a>(pub(crate) &'a Store);

struct LocalAttachment {
    name: String,
    mime: String,
    kind: String,
    voice: bool,
    duration_ms: Option<i64>,
    media_state: String,
    extraction_reason: Option<String>,
    dangerous: bool,
}

impl LocalAttachment {
    fn protected(&self) -> bool {
        self.extraction_reason.as_deref() == Some("password")
    }

    fn preview_allowed(&self) -> bool {
        self.media_state == "ready"
            && !self.dangerous
            && !matches!(
                self.extraction_reason.as_deref(),
                Some("dangerous") | Some("password")
            )
    }
}

struct LocalMessage {
    id: String,
    conversation_id: String,
    direction: Direction,
    role: Role,
    origin: Origin,
    text: String,
    turn_id: Option<String>,
    author_id: Option<String>,
    author_name: Option<String>,
    channel: String,
    integration_id: Option<String>,
    external_peer: Option<String>,
    client_name: Option<String>,
    agent_id: String,
    agent_name: Option<String>,
    attachment: Option<LocalAttachment>,
    participant: Option<String>,
    from_me: bool,
    personal: bool,
}

struct ChannelRefRow {
    external_id: String,
    chat_key: String,
    remote_jid: Option<String>,
    participant: Option<String>,
    from_me: bool,
}

struct PendingReplyRow {
    message_id: String,
    conversation_id: String,
    scope: String,
    text: String,
    thumb_mime: Option<String>,
    thumb_data: Option<String>,
}

impl Replies<'_> {
    pub fn resolve_target(
        &self,
        org: OrgId,
        conversation: ConversationId,
        message: MessageId,
    ) -> TransitionOutcome<ResolvedReplyTarget> {
        let text_org = org.to_string();
        let text_conversation = conversation.to_string();
        let text_message = message.to_string();
        self.0.read(move |conn| {
            resolve_target_conn(conn, &text_org, &text_conversation, &text_message)
        })
    }

    pub fn insert_outbound(
        &self,
        org: OrgId,
        conversation: ConversationId,
        message: MessageId,
        target: &ResolvedReplyTarget,
        delivery: Option<ReplyDelivery>,
    ) -> TransitionOutcome<MessageReply> {
        let now = self.0.now();
        let text_org = org.to_string();
        let text_conversation = conversation.to_string();
        let text_message = message.to_string();
        let target = target.clone();
        self.0.write(move |conn| {
            insert_outbound_conn(
                conn,
                &text_org,
                &text_conversation,
                &text_message,
                &target,
                delivery,
                now,
            )
        })
    }

    pub fn insert_inbound(
        &self,
        org: OrgId,
        conversation: ConversationId,
        message: MessageId,
        reply: InboundReply,
    ) -> TransitionOutcome<Option<MessageReply>> {
        let now = self.0.now();
        let text_org = org.to_string();
        let text_conversation = conversation.to_string();
        let text_message = message.to_string();
        self.0.write(move |conn| {
            insert_inbound_conn(
                conn,
                &text_org,
                &text_conversation,
                &text_message,
                &reply,
                now,
            )
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn link_pending(
        &self,
        org: OrgId,
        integration: IntegrationId,
        chat_key: &str,
        quoted_external_id: &str,
        conversation: ConversationId,
        message: MessageId,
    ) -> TransitionOutcome<Vec<MessageId>> {
        let now = self.0.now();
        let text_org = org.to_string();
        let text_integration = integration.to_string();
        let chat_key = chat_key.to_owned();
        let quoted_external_id = quoted_external_id.to_owned();
        let text_conversation = conversation.to_string();
        let text_message = message.to_string();
        self.0.write(move |conn| {
            link_pending_conn(
                conn,
                &text_org,
                &text_integration,
                &chat_key,
                &quoted_external_id,
                &text_conversation,
                &text_message,
                now,
            )
        })
    }

    pub fn load_for_messages(
        &self,
        org: OrgId,
        conversation: ConversationId,
        messages: &[MessageId],
    ) -> TransitionOutcome<HashMap<MessageId, MessageReply>> {
        if messages.is_empty() {
            return Ok(HashMap::new());
        }
        let text_org = org.to_string();
        let text_conversation = conversation.to_string();
        let ids = messages
            .iter()
            .map(MessageId::to_string)
            .collect::<Vec<String>>();
        self.0
            .read(move |conn| load_for_messages_conn(conn, &text_org, &text_conversation, &ids))
    }

    pub fn outbound_reference(
        &self,
        org: OrgId,
        message: MessageId,
    ) -> TransitionOutcome<Option<OutboundReference>> {
        let text_org = org.to_string();
        let text_message = message.to_string();
        self.0
            .read(move |conn| outbound_reference_conn(conn, &text_org, &text_message))
    }

    pub fn mark_delivery(
        &self,
        org: OrgId,
        message: MessageId,
        delivery: ReplyDelivery,
    ) -> TransitionOutcome<bool> {
        let now = self.0.now();
        let text_org = org.to_string();
        let text_message = message.to_string();
        self.0
            .write(move |conn| mark_delivery_conn(conn, &text_org, &text_message, delivery, now))
    }

    pub fn set_thumbnail(
        &self,
        org: OrgId,
        message: MessageId,
        thumbnail: Option<ReplyThumbnail>,
    ) -> TransitionOutcome<bool> {
        let text_org = org.to_string();
        let text_message = message.to_string();
        self.0
            .write(move |conn| set_thumbnail_conn(conn, &text_org, &text_message, thumbnail))
    }
}

pub(crate) fn resolve_target_conn(
    conn: &Connection,
    org: &str,
    conversation: &str,
    target_id: &str,
) -> TransitionOutcome<ResolvedReplyTarget> {
    let local = load_local_message(conn, org, target_id, Some(conversation))?
        .ok_or_else(|| target_not_found(target_id))?;
    ensure_citable(conn, org, &local)?;
    let summary = local_reply_summary(conn, org, &local, "", None)?;
    let (integration_id, chat_key, quoted_external_id) = target_address(conn, org, &local)?;
    Ok(ResolvedReplyTarget {
        message_id: parse_id(&local.id, "message")?,
        conversation_id: parse_id(&local.conversation_id, "conversation")?,
        integration_id,
        chat_key,
        quoted_external_id,
        summary,
    })
}

pub(crate) fn insert_outbound_conn(
    conn: &Connection,
    org: &str,
    conversation: &str,
    message_id: &str,
    target: &ResolvedReplyTarget,
    delivery: Option<ReplyDelivery>,
    now: i64,
) -> TransitionOutcome<MessageReply> {
    let belongs: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM messages
              WHERE org_id = ?1 AND conversation_id = ?2 AND id = ?3",
            params![org, conversation, message_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)?;
    if belongs.is_none() {
        return Err(StoreError::Domain(DomainError::NotFound {
            entity: "message",
            id: message_id.to_owned(),
        }));
    }
    let target_id = target.message_id.to_string();
    let local = load_local_message(conn, org, &target_id, Some(conversation))?
        .ok_or_else(|| target_not_found(&target_id))?;
    ensure_citable(conn, org, &local)?;
    let summary = local_reply_summary(conn, org, &local, "", None)?;
    let (integration_id, chat_key, quoted_external_id) = target_address(conn, org, &local)?;
    let (thumb_mime, thumb_data) = thumbnail_columns(&summary.thumbnail);
    conn.execute(
        "INSERT INTO message_replies
            (org_id, message_id, conversation_id, quoted_message_id, integration_id, chat_key,
             quoted_external_id, scope, author_kind, author_id, author_name, kind, text,
             duration_ms, file_name, mime, protected, thumb_mime, thumb_data, delivery, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17,
                 ?18, ?19, ?20, ?21)",
        params![
            org,
            message_id,
            conversation,
            target_id,
            integration_id.map(|value| value.to_string()),
            chat_key.as_deref(),
            quoted_external_id.as_deref(),
            ReplyScope::Conversation.as_text(),
            summary.author_kind.as_text(),
            summary.author_id.as_deref(),
            summary.author_name.as_deref(),
            summary.kind.as_text(),
            summary.text.as_str(),
            summary.duration_ms,
            summary.file_name.as_deref(),
            summary.mime.as_deref(),
            i64::from(summary.protected),
            thumb_mime,
            thumb_data,
            delivery.map(ReplyDelivery::as_text),
            now
        ],
    )
    .map_err(StoreError::from)?;
    load_reply_conn(conn, org, message_id)?.ok_or_else(|| {
        StoreError::Internal("the reply was inserted but could not be read back".to_owned())
    })
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn insert_inbound_conn(
    conn: &Connection,
    org: &str,
    conversation: &str,
    message_id: &str,
    reply: &InboundReply,
    now: i64,
) -> TransitionOutcome<Option<MessageReply>> {
    conn.execute_batch(&format!("SAVEPOINT {INBOUND_SAVEPOINT}"))?;
    let outcome = insert_inbound_inner(conn, org, conversation, message_id, reply, now);
    match outcome {
        Ok(value) => {
            conn.execute_batch(&format!("RELEASE {INBOUND_SAVEPOINT}"))?;
            Ok(value)
        }
        Err(_) => {
            conn.execute_batch(&format!(
                "ROLLBACK TO {INBOUND_SAVEPOINT}; RELEASE {INBOUND_SAVEPOINT}"
            ))?;
            Ok(None)
        }
    }
}

fn insert_inbound_inner(
    conn: &Connection,
    org: &str,
    conversation: &str,
    message_id: &str,
    reply: &InboundReply,
    now: i64,
) -> TransitionOutcome<Option<MessageReply>> {
    let external_id = reply.external_id.trim();
    if external_id.is_empty() {
        return Ok(None);
    }
    let stored: Option<String> = conn
        .query_row(
            "SELECT id FROM conversations
              WHERE org_id = ?1 AND id = ?2",
            params![org, conversation],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)?;
    let Some(conversation_check) = stored else {
        return Ok(None);
    };
    let message_belongs: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM messages
              WHERE org_id = ?1 AND conversation_id = ?2 AND id = ?3",
            params![org, conversation_check, message_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)?;
    if message_belongs.is_none() {
        return Ok(None);
    }

    let peer = reply
        .peer
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    let context: Option<(String, String, String)> = conn
        .query_row(
            "SELECT integration_id, external_peer, channel FROM conversations
              WHERE org_id = ?1 AND id = ?2",
            params![org, conversation],
            |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )
        .optional()
        .map_err(StoreError::from)?
        .and_then(
            |(integration, external_peer, channel)| match (integration, external_peer) {
                (Some(integration), Some(external_peer))
                    if channel != crate::repos::internal_chat::CHANNEL_INTERNAL
                        && !external_peer.trim().is_empty() =>
                {
                    Some((integration, external_peer, channel))
                }
                _ => None,
            },
        );

    let received_text = reply.text.as_str();
    let received_thumbnail = reply.thumbnail.clone();
    let mut quoted_message_id: Option<String> = None;
    let mut scope = ReplyScope::Conversation;
    let mut integration_id: Option<String> = None;
    let mut chat_key: Option<String> = None;
    let mut stored_external_id: Option<String> = None;
    let mut summary;

    if let Some((integration, external_peer, _channel)) = context {
        let group = is_group_chat(Some(&external_peer)) || is_group_chat(peer.as_deref());
        if let Some(other_peer) = peer.as_deref()
            && other_peer != external_peer.as_str()
        {
            scope = ReplyScope::Elsewhere;
            let personal = quoted_personal_conversation(
                conn,
                org,
                &integration,
                other_peer,
                external_id,
                &conversation_check,
            )?;
            integration_id = Some(integration);
            chat_key = Some(other_peer.to_owned());
            stored_external_id = Some(external_id.to_owned());
            summary = received_summary(reply, group);
            if personal {
                omit_personal_quote(&mut summary);
            }
        } else {
            let linked: Option<(String, String)> = conn
                .query_row(
                    "SELECT conversation_id, message_id FROM message_channel_refs
                      WHERE org_id = ?1 AND integration_id = ?2 AND chat_key = ?3
                        AND external_id = ?4",
                    params![org, integration, external_peer, external_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()
                .map_err(StoreError::from)?;
            match linked {
                Some((ref_conversation, ref_message)) if ref_conversation == conversation_check => {
                    let local = load_local_message(
                        conn,
                        org,
                        &ref_message,
                        Some(ref_conversation.as_str()),
                    )?
                    .ok_or_else(|| {
                        StoreError::Internal(
                            "the channel reference points to a missing message".to_owned(),
                        )
                    })?;
                    quoted_message_id = Some(ref_message);
                    integration_id = Some(integration);
                    chat_key = Some(external_peer);
                    stored_external_id = Some(external_id.to_owned());
                    summary =
                        local_reply_summary(conn, org, &local, received_text, received_thumbnail)?;
                }
                Some((ref_conversation, _)) => {
                    scope = ReplyScope::Chat;
                    let personal = conversation_is_personal(conn, org, &ref_conversation)?;
                    integration_id = Some(integration);
                    chat_key = Some(external_peer);
                    stored_external_id = Some(external_id.to_owned());
                    summary = received_summary(reply, group);
                    if personal {
                        omit_personal_quote(&mut summary);
                    }
                }
                None => {
                    integration_id = Some(integration);
                    chat_key = Some(external_peer);
                    stored_external_id = Some(external_id.to_owned());
                    summary = received_summary(reply, group);
                    if conversation_is_personal(conn, org, &conversation_check)? {
                        omit_personal_quote(&mut summary);
                    }
                }
            }
        }
    } else {
        summary = received_summary(reply, false);
    }

    let (thumb_mime, thumb_data) = thumbnail_columns(&summary.thumbnail);
    let inserted = conn
        .execute(
            "INSERT OR IGNORE INTO message_replies
                (org_id, message_id, conversation_id, quoted_message_id, integration_id, chat_key,
                 quoted_external_id, scope, author_kind, author_id, author_name, kind, text,
                 duration_ms, file_name, mime, protected, thumb_mime, thumb_data, delivery,
                 created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16,
                     ?17, ?18, ?19, NULL, ?20)",
            params![
                org,
                message_id,
                conversation,
                quoted_message_id.as_deref(),
                integration_id.as_deref(),
                chat_key.as_deref(),
                stored_external_id.as_deref(),
                scope.as_text(),
                summary.author_kind.as_text(),
                summary.author_id.as_deref(),
                summary.author_name.as_deref(),
                summary.kind.as_text(),
                summary.text.as_str(),
                summary.duration_ms,
                summary.file_name.as_deref(),
                summary.mime.as_deref(),
                i64::from(summary.protected),
                thumb_mime,
                thumb_data,
                now
            ],
        )
        .map_err(StoreError::from)?;
    if inserted == 0 {
        return Ok(None);
    }
    load_reply_conn(conn, org, message_id)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn link_pending_conn(
    conn: &Connection,
    org: &str,
    integration_id: &str,
    chat_key: &str,
    quoted_external_id: &str,
    conversation_id: &str,
    message_id: &str,
    now: i64,
) -> TransitionOutcome<Vec<MessageId>> {
    conn.execute_batch(&format!("SAVEPOINT {PENDING_LINK_SAVEPOINT}"))?;
    let outcome = link_pending_inner(
        conn,
        org,
        integration_id,
        chat_key,
        quoted_external_id,
        conversation_id,
        message_id,
        now,
    );
    match outcome {
        Ok(linked) => {
            conn.execute_batch(&format!("RELEASE {PENDING_LINK_SAVEPOINT}"))?;
            Ok(linked)
        }
        Err(_) => {
            conn.execute_batch(&format!(
                "ROLLBACK TO {PENDING_LINK_SAVEPOINT}; RELEASE {PENDING_LINK_SAVEPOINT}"
            ))?;
            Ok(Vec::new())
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn link_pending_inner(
    conn: &Connection,
    org: &str,
    integration_id: &str,
    chat_key: &str,
    quoted_external_id: &str,
    conversation_id: &str,
    message_id: &str,
    now: i64,
) -> TransitionOutcome<Vec<MessageId>> {
    let pending: Vec<PendingReplyRow> = {
        let mut statement = conn.prepare(
            "SELECT message_id, conversation_id, scope, text, thumb_mime, thumb_data
               FROM message_replies
              WHERE org_id = ?1 AND integration_id = ?2 AND chat_key = ?3
                AND quoted_external_id = ?4 AND quoted_message_id IS NULL
                AND scope IN ('conversation', 'elsewhere')
              ORDER BY created_at, message_id",
        )?;
        let rows = statement.query_map(
            params![org, integration_id, chat_key, quoted_external_id],
            |row| {
                Ok(PendingReplyRow {
                    message_id: row.get(0)?,
                    conversation_id: row.get(1)?,
                    scope: row.get(2)?,
                    text: row.get(3)?,
                    thumb_mime: row.get(4)?,
                    thumb_data: row.get(5)?,
                })
            },
        )?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
    };
    let local = load_local_message(conn, org, message_id, Some(conversation_id))?;
    let Some(local) = local else {
        return Ok(Vec::new());
    };
    let mut linked = Vec::new();
    for pending in pending {
        let reply_message = pending.message_id;
        let reply_conversation = pending.conversation_id;
        let received_text = pending.text;
        let elsewhere = pending.scope == ReplyScope::Elsewhere.as_text();
        let updated = if elsewhere {
            if local.personal {
                conn.execute(
                    "UPDATE message_replies
                        SET text = '', thumb_mime = NULL, thumb_data = NULL
                      WHERE org_id = ?1 AND message_id = ?2
                        AND quoted_message_id IS NULL AND scope = 'elsewhere'
                        AND (text <> '' OR thumb_mime IS NOT NULL OR thumb_data IS NOT NULL)",
                    params![org, reply_message],
                )
                .map_err(StoreError::from)?
            } else {
                0
            }
        } else if reply_conversation == conversation_id {
            let existing_thumbnail = match (pending.thumb_mime, pending.thumb_data) {
                (Some(mime), Some(data)) => Some(ReplyThumbnail { mime, data }),
                _ => None,
            };
            let summary =
                local_reply_summary(conn, org, &local, &received_text, existing_thumbnail)?;
            let (new_mime, new_data) = thumbnail_columns(&summary.thumbnail);
            conn.execute(
                "UPDATE message_replies
                    SET quoted_message_id = ?3,
                        scope = 'conversation',
                        author_kind = ?4,
                        author_id = ?5,
                        author_name = ?6,
                        kind = ?7,
                        text = ?8,
                        duration_ms = ?9,
                        file_name = ?10,
                        mime = ?11,
                        protected = ?12,
                        thumb_mime = ?13,
                        thumb_data = ?14,
                        delivery = NULL
                  WHERE org_id = ?1 AND message_id = ?2
                    AND quoted_message_id IS NULL AND scope = 'conversation'",
                params![
                    org,
                    reply_message,
                    message_id,
                    summary.author_kind.as_text(),
                    summary.author_id.as_deref(),
                    summary.author_name.as_deref(),
                    summary.kind.as_text(),
                    summary.text.as_str(),
                    summary.duration_ms,
                    summary.file_name.as_deref(),
                    summary.mime.as_deref(),
                    i64::from(summary.protected),
                    new_mime,
                    new_data
                ],
            )
            .map_err(StoreError::from)?
        } else if local.personal {
            conn.execute(
                "UPDATE message_replies
                    SET scope = 'chat', text = '', thumb_mime = NULL, thumb_data = NULL
                  WHERE org_id = ?1 AND message_id = ?2
                    AND quoted_message_id IS NULL AND scope = 'conversation'",
                params![org, reply_message],
            )
            .map_err(StoreError::from)?
        } else {
            conn.execute(
                "UPDATE message_replies
                    SET scope = 'chat'
                  WHERE org_id = ?1 AND message_id = ?2
                    AND quoted_message_id IS NULL AND scope = 'conversation'",
                params![org, reply_message],
            )
            .map_err(StoreError::from)?
        };
        if updated > 0 {
            if publishes_org_events(conn, org, &reply_conversation)? {
                publish_message_updated(conn, org, &reply_conversation, &reply_message, now)?;
            }
            if !elsewhere {
                linked.push(parse_id::<MessageId>(&reply_message, "message")?);
            }
        }
    }
    Ok(linked)
}

pub(crate) fn load_for_messages_conn(
    conn: &Connection,
    org: &str,
    conversation: &str,
    messages: &[String],
) -> TransitionOutcome<HashMap<MessageId, MessageReply>> {
    if messages.is_empty() {
        return Ok(HashMap::new());
    }
    let list = serde_json::to_string(messages).map_err(|error| {
        StoreError::Internal(format!("message list does not serialize: {error}"))
    })?;
    let mut statement = conn.prepare(&format!(
        "SELECT {columns}
           FROM message_replies r
           JOIN messages m ON m.org_id = r.org_id AND m.id = r.message_id
          WHERE r.org_id = ?1 AND r.conversation_id = ?2
            AND r.message_id IN (SELECT value FROM json_each(?3))
          ORDER BY m.created_at DESC, r.message_id DESC",
        columns = prefixed_columns("r")
    ))?;
    let rows = statement.query_map(params![org, conversation, list], reply_row)?;
    let mut output = HashMap::new();
    let mut used = 0usize;
    for row in rows {
        let mut reply = row?;
        if let Some(thumbnail) = reply.summary.thumbnail.as_ref() {
            let size = thumbnail.data.len();
            if used.saturating_add(size) > LIMIT_REPLY_PAGE_THUMBNAIL_BYTES {
                reply.summary.thumbnail = None;
            } else {
                used += size;
            }
        }
        output.insert(reply.message_id, reply);
    }
    Ok(output)
}

fn prefixed_columns(alias: &str) -> String {
    REPLY_COLUMNS
        .split(',')
        .map(|column| format!("{alias}.{}", column.trim()))
        .collect::<Vec<_>>()
        .join(", ")
}

pub(crate) fn outbound_reference_conn(
    conn: &Connection,
    org: &str,
    message_id: &str,
) -> TransitionOutcome<Option<OutboundReference>> {
    let Some(reply) = load_reply_conn(conn, org, message_id)? else {
        return Ok(None);
    };
    let Some(quoted_message_id) = reply.quoted_message_id else {
        return Ok(None);
    };
    let reference: Option<ChannelRefRow> = conn
        .query_row(
            "SELECT external_id, chat_key, remote_jid, participant, from_me
               FROM message_channel_refs
              WHERE org_id = ?1 AND message_id = ?2 AND conversation_id = ?3
              ORDER BY part_seq, created_at, external_id
              LIMIT 1",
            params![
                org,
                quoted_message_id.to_string(),
                reply.conversation_id.to_string()
            ],
            |row| {
                Ok(ChannelRefRow {
                    external_id: row.get(0)?,
                    chat_key: row.get(1)?,
                    remote_jid: row.get(2)?,
                    participant: row.get(3)?,
                    from_me: row.get::<_, i64>(4)? != 0,
                })
            },
        )
        .optional()
        .map_err(StoreError::from)?;
    let Some(reference) = reference else {
        return Ok(None);
    };
    if reference.external_id.trim().is_empty() {
        return Ok(None);
    }
    let remote = reference
        .remote_jid
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    let chat_address = remote.unwrap_or_else(|| reference.chat_key.clone());
    let participant = reference
        .participant
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    let group = reference.chat_key.to_ascii_lowercase().ends_with("@g.us")
        || chat_address.to_ascii_lowercase().ends_with("@g.us");
    let author_address = if reference.from_me || group {
        participant
    } else {
        participant.or_else(|| Some(reference.chat_key.clone()))
    };
    let mut summary = reply.summary;
    if let Some(sent_text) = sent_text_for_message(conn, org, &quoted_message_id.to_string())? {
        summary.text = truncate_reply_text(&sent_text);
    }
    Ok(Some(OutboundReference {
        quoted_message_id,
        external_id: reference.external_id.trim().to_owned(),
        chat_address,
        author_address,
        from_account: reference.from_me,
        summary,
    }))
}

pub(crate) fn mark_delivery_conn(
    conn: &Connection,
    org: &str,
    message_id: &str,
    delivery: ReplyDelivery,
    now: i64,
) -> TransitionOutcome<bool> {
    let conversation: Option<String> = conn
        .query_row(
            "SELECT conversation_id FROM message_replies
              WHERE org_id = ?1 AND message_id = ?2",
            params![org, message_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)?;
    let Some(conversation) = conversation else {
        return Ok(false);
    };
    let changed = conn
        .execute(
            "UPDATE message_replies SET delivery = ?3
              WHERE org_id = ?1 AND message_id = ?2 AND delivery IS NOT ?3",
            params![org, message_id, delivery.as_text()],
        )
        .map_err(StoreError::from)?
        > 0;
    if changed && publishes_org_events(conn, org, &conversation)? {
        publish_message_updated(conn, org, &conversation, message_id, now)?;
    }
    Ok(changed)
}

pub(crate) fn set_thumbnail_conn(
    conn: &Connection,
    org: &str,
    message_id: &str,
    thumbnail: Option<ReplyThumbnail>,
) -> TransitionOutcome<bool> {
    let original: Option<Option<String>> = conn
        .query_row(
            "SELECT r.quoted_message_id
               FROM message_replies r
               JOIN messages m ON m.org_id = r.org_id AND m.id = r.quoted_message_id
              WHERE r.org_id = ?1 AND r.message_id = ?2",
            params![org, message_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)?;
    let Some(Some(_)) = original else {
        return Ok(false);
    };
    let normalized = normalize_thumbnail(thumbnail);
    let accepted = normalized.is_some();
    let (mime, data) = match normalized {
        Some(thumbnail) => (Some(thumbnail.mime), Some(thumbnail.data)),
        None => (None, None),
    };
    let updated = conn
        .execute(
            "UPDATE message_replies SET thumb_mime = ?3, thumb_data = ?4
              WHERE org_id = ?1 AND message_id = ?2",
            params![org, message_id, mime, data],
        )
        .map_err(StoreError::from)?;
    Ok(accepted && updated > 0)
}

pub(crate) fn thumbnail_is_valid(thumbnail: &ReplyThumbnail) -> bool {
    normalize_thumbnail(Some(thumbnail.clone())).is_some_and(|normalized| {
        normalized.mime == thumbnail.mime && normalized.data == thumbnail.data
    })
}

fn load_reply_conn(
    conn: &Connection,
    org: &str,
    message_id: &str,
) -> TransitionOutcome<Option<MessageReply>> {
    conn.query_row(
        &format!(
            "SELECT {REPLY_COLUMNS} FROM message_replies
              WHERE org_id = ?1 AND message_id = ?2"
        ),
        params![org, message_id],
        reply_row,
    )
    .optional()
    .map_err(StoreError::from)
}

fn reply_row(row: &Row<'_>) -> rusqlite::Result<MessageReply> {
    let scope = enum_column(row, 7, ReplyScope::from_text)?;
    let author_kind = enum_column(row, 8, ReplyAuthorKind::from_text)?;
    let kind = enum_column(row, 11, ReplyKind::from_text)?;
    let delivery = optional_enum_column(row, 19, ReplyDelivery::from_text)?;
    let thumb_mime: Option<String> = row.get(17)?;
    let thumb_data: Option<String> = row.get(18)?;
    let thumbnail = match (thumb_mime, thumb_data) {
        (Some(mime), Some(data)) => Some(ReplyThumbnail { mime, data }),
        _ => None,
    };
    Ok(MessageReply {
        org_id: column_id(row, 0)?,
        message_id: column_id(row, 1)?,
        conversation_id: column_id(row, 2)?,
        quoted_message_id: id_optional(row, 3)?,
        integration_id: id_optional(row, 4)?,
        chat_key: row.get(5)?,
        quoted_external_id: row.get(6)?,
        scope,
        summary: ReplySummary {
            author_kind,
            author_id: row.get(9)?,
            author_name: row.get(10)?,
            kind,
            text: row.get(12)?,
            duration_ms: row.get(13)?,
            file_name: row.get(14)?,
            mime: row.get(15)?,
            protected: row.get::<_, i64>(16)? != 0,
            thumbnail,
        },
        delivery,
        created_at: row.get(20)?,
    })
}

fn enum_column<T>(
    row: &Row<'_>,
    index: usize,
    parse: fn(&str) -> TransitionOutcome<T>,
) -> rusqlite::Result<T> {
    let text: String = row.get(index)?;
    parse(&text).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            index,
            rusqlite::types::Type::Text,
            Box::new(error),
        )
    })
}

fn optional_enum_column<T>(
    row: &Row<'_>,
    index: usize,
    parse: fn(&str) -> TransitionOutcome<T>,
) -> rusqlite::Result<Option<T>> {
    let text: Option<String> = row.get(index)?;
    match text {
        Some(text) => parse(&text).map(Some).map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(
                index,
                rusqlite::types::Type::Text,
                Box::new(error),
            )
        }),
        None => Ok(None),
    }
}

fn load_local_message(
    conn: &Connection,
    org: &str,
    message_id: &str,
    conversation_hint: Option<&str>,
) -> TransitionOutcome<Option<LocalMessage>> {
    let row = conn
        .query_row(
            "SELECT m.id, m.conversation_id, m.direction, m.role, m.origin, m.text, m.turn_id,
                    m.author_id, m.author_name, c.channel, c.integration_id, c.external_peer,
                    c.client_name, c.agent_id, a.name, c.personal_owner_id IS NOT NULL
               FROM messages m
               JOIN conversations c ON c.org_id = m.org_id AND c.id = m.conversation_id
               LEFT JOIN agents a ON a.org_id = c.org_id AND a.id = c.agent_id
              WHERE m.org_id = ?1 AND m.id = ?2
                AND (?3 IS NULL OR m.conversation_id = ?3)",
            params![org, message_id, conversation_hint],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, Option<String>>(6)?,
                    row.get::<_, Option<String>>(7)?,
                    row.get::<_, Option<String>>(8)?,
                    row.get::<_, String>(9)?,
                    row.get::<_, Option<String>>(10)?,
                    row.get::<_, Option<String>>(11)?,
                    row.get::<_, Option<String>>(12)?,
                    row.get::<_, String>(13)?,
                    row.get::<_, Option<String>>(14)?,
                    row.get::<_, bool>(15)?,
                ))
            },
        )
        .optional()
        .map_err(StoreError::from)?;
    let Some((
        id,
        conversation_id,
        direction_text,
        role_text,
        origin_text,
        text,
        turn_id,
        author_id,
        author_name,
        channel,
        integration_id,
        external_peer,
        client_name,
        agent_id,
        agent_name,
        personal,
    )) = row
    else {
        return Ok(None);
    };
    let direction = match direction_text.as_str() {
        "in" => Direction::Inbound,
        "out" => Direction::Outbound,
        other => {
            return Err(StoreError::Internal(format!(
                "unknown message direction in the database: `{other}`"
            )));
        }
    };
    let role = Role::from_text(&role_text)?;
    let origin = Origin::from_text(&origin_text)?;
    let attachment = conn
        .query_row(
            "SELECT name, mime, kind, voice, duration_ms, media_state, extraction_reason,
                    dangerous
               FROM attachments
              WHERE org_id = ?1 AND message_id = ?2
              ORDER BY created_at, id
              LIMIT 1",
            params![org, message_id],
            |row| {
                Ok(LocalAttachment {
                    name: row.get(0)?,
                    mime: row.get(1)?,
                    kind: row.get(2)?,
                    voice: row.get::<_, i64>(3)? != 0,
                    duration_ms: row.get(4)?,
                    media_state: row.get(5)?,
                    extraction_reason: row.get(6)?,
                    dangerous: row.get::<_, i64>(7)? != 0,
                })
            },
        )
        .optional()
        .map_err(StoreError::from)?;
    let reference: Option<(Option<String>, bool)> = conn
        .query_row(
            "SELECT participant, from_me FROM message_channel_refs
              WHERE org_id = ?1 AND message_id = ?2
              ORDER BY part_seq, created_at, external_id
              LIMIT 1",
            params![org, message_id],
            |row| Ok((row.get(0)?, row.get::<_, i64>(1)? != 0)),
        )
        .optional()
        .map_err(StoreError::from)?;
    let (participant, from_me) = match reference {
        Some((participant, from_me)) => (participant, from_me),
        None => (None, false),
    };
    Ok(Some(LocalMessage {
        id,
        conversation_id,
        direction,
        role,
        origin,
        text,
        turn_id,
        author_id,
        author_name,
        channel,
        integration_id,
        external_peer,
        client_name: client_name.filter(|value| !value.trim().is_empty()),
        agent_id,
        agent_name: agent_name.filter(|value| !value.trim().is_empty()),
        attachment,
        participant: participant.filter(|value| !value.trim().is_empty()),
        from_me,
        personal,
    }))
}

fn local_author(local: &LocalMessage) -> (ReplyAuthorKind, Option<String>, Option<String>) {
    if local.channel == crate::repos::internal_chat::CHANNEL_INTERNAL {
        return (
            ReplyAuthorKind::Member,
            local.author_id.clone(),
            local.author_name.clone(),
        );
    }
    match local.direction {
        Direction::Outbound => match local.origin {
            Origin::Human => (
                ReplyAuthorKind::Member,
                local.author_id.clone(),
                local.author_name.clone(),
            ),
            Origin::Device => (
                ReplyAuthorKind::Account,
                local.author_id.clone(),
                local.author_name.clone(),
            ),
            Origin::Agent => (
                ReplyAuthorKind::Agent,
                Some(local.agent_id.clone()),
                local
                    .agent_name
                    .clone()
                    .or_else(|| local.author_name.clone()),
            ),
        },
        Direction::Inbound => {
            if is_group_chat(local.external_peer.as_deref()) {
                (
                    ReplyAuthorKind::Participant,
                    local
                        .participant
                        .clone()
                        .or_else(|| local.author_id.clone()),
                    local.author_name.clone(),
                )
            } else if local.from_me {
                (
                    ReplyAuthorKind::Account,
                    local
                        .participant
                        .clone()
                        .or_else(|| local.author_id.clone()),
                    local.author_name.clone(),
                )
            } else {
                (
                    ReplyAuthorKind::Contact,
                    None,
                    local
                        .client_name
                        .clone()
                        .or_else(|| local.author_name.clone()),
                )
            }
        }
    }
}

fn local_kind(local: &LocalMessage) -> (ReplyKind, Option<String>, Option<String>, Option<i64>) {
    if let Some(attachment) = local.attachment.as_ref() {
        let effective = crate::model::effective_media_kind(&attachment.kind, &attachment.mime);
        let kind = match effective.as_str() {
            "image" => {
                if attachment.mime.eq_ignore_ascii_case("image/gif") {
                    ReplyKind::Gif
                } else {
                    ReplyKind::Image
                }
            }
            "audio" => {
                if attachment.voice {
                    ReplyKind::Voice
                } else {
                    ReplyKind::Audio
                }
            }
            "video" => ReplyKind::Video,
            "sticker" => ReplyKind::Sticker,
            "document" => ReplyKind::Document,
            _ => ReplyKind::Other,
        };
        return (
            kind,
            Some(attachment.name.clone()),
            Some(attachment.mime.clone()),
            attachment.duration_ms,
        );
    }
    if matches!(local.role, Role::System | Role::Tool)
        && local.channel != crate::repos::internal_chat::CHANNEL_INTERNAL
    {
        return (ReplyKind::Other, None, None, None);
    }
    (ReplyKind::Text, None, None, None)
}

fn outbox_texts(
    conn: &Connection,
    org: &str,
    local: &LocalMessage,
) -> TransitionOutcome<Vec<String>> {
    let mut statement = conn.prepare(
        "SELECT payload_json FROM outbox
          WHERE org_id = ?1
            AND (message_id = ?2 OR (?3 IS NOT NULL AND message_id IS NULL AND turn_id = ?3))
          ORDER BY seq, created_at, id",
    )?;
    let rows = statement.query_map(params![org, local.id, local.turn_id], |row| {
        row.get::<_, String>(0)
    })?;
    let mut texts = Vec::new();
    for row in rows {
        let payload = row?;
        let text = serde_json::from_str::<serde_json::Value>(&payload)
            .ok()
            .and_then(|value| {
                value
                    .get("text")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned)
            })
            .filter(|value| !value.is_empty());
        if let Some(text) = text {
            texts.push(text);
        }
    }
    Ok(texts)
}

fn sent_text_for_message(
    conn: &Connection,
    org: &str,
    message_id: &str,
) -> TransitionOutcome<Option<String>> {
    let found: Option<(String, String, Option<String>)> = conn
        .query_row(
            "SELECT direction, origin, turn_id FROM messages
              WHERE org_id = ?1 AND id = ?2",
            params![org, message_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(StoreError::from)?;
    let Some((direction, origin, turn_id)) = found else {
        return Ok(None);
    };
    if direction != "out" || !matches!(origin.as_str(), "human" | "agent") {
        return Ok(None);
    }
    let payload: Option<String> = conn
        .query_row(
            "SELECT payload_json FROM outbox
              WHERE org_id = ?1
                AND (message_id = ?2 OR (?3 IS NOT NULL AND message_id IS NULL AND turn_id = ?3))
              ORDER BY seq, created_at, id
              LIMIT 1",
            params![org, message_id, turn_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)?;
    Ok(payload
        .and_then(|payload| serde_json::from_str::<serde_json::Value>(&payload).ok())
        .and_then(|value| {
            value
                .get("text")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        })
        .filter(|value| !value.is_empty()))
}

fn local_reply_summary(
    conn: &Connection,
    org: &str,
    local: &LocalMessage,
    received_text: &str,
    received_thumbnail: Option<ReplyThumbnail>,
) -> TransitionOutcome<ReplySummary> {
    let (author_kind, author_id, author_name) = local_author(local);
    let (kind, file_name, mime, duration_ms) = local_kind(local);
    let text = if local.direction == Direction::Outbound
        && local.origin == Origin::Agent
        && !received_text.is_empty()
        && local.text.contains(received_text)
    {
        let texts = outbox_texts(conn, org, local)?;
        let split = texts.len() > 1 || texts.iter().any(|text| text != &local.text);
        if split {
            truncate_reply_text(received_text)
        } else {
            truncate_reply_text(&local.text)
        }
    } else {
        truncate_reply_text(&local.text)
    };
    let attachment = local.attachment.as_ref();
    let thumbnail = if kind.is_media() && attachment.is_some_and(LocalAttachment::preview_allowed) {
        normalize_thumbnail(received_thumbnail)
    } else {
        None
    };
    Ok(ReplySummary {
        author_kind,
        author_id,
        author_name,
        kind,
        text,
        duration_ms: duration_ms.filter(|value| *value >= 0),
        file_name,
        mime,
        protected: attachment.is_some_and(LocalAttachment::protected),
        thumbnail,
    })
}

fn received_summary(reply: &InboundReply, group: bool) -> ReplySummary {
    let author_kind = if reply.from_account {
        ReplyAuthorKind::Account
    } else if group {
        ReplyAuthorKind::Participant
    } else {
        ReplyAuthorKind::Contact
    };
    ReplySummary {
        author_kind,
        author_id: reply
            .author_address
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned),
        author_name: reply
            .author_name
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned),
        kind: reply.kind,
        text: truncate_reply_text(&reply.text),
        duration_ms: reply.duration_ms.filter(|value| *value >= 0),
        file_name: non_empty_option(reply.file_name.as_deref()),
        mime: non_empty_option(reply.mime.as_deref()),
        protected: reply.protected,
        thumbnail: normalize_thumbnail(reply.thumbnail.clone()),
    }
}

fn omit_personal_quote(summary: &mut ReplySummary) {
    summary.text.clear();
    summary.thumbnail = None;
}

fn conversation_is_personal(
    conn: &Connection,
    org: &str,
    conversation: &str,
) -> TransitionOutcome<bool> {
    conn.query_row(
        "SELECT EXISTS(
            SELECT 1 FROM conversations
             WHERE org_id = ?1 AND id = ?2 AND personal_owner_id IS NOT NULL
         )",
        params![org, conversation],
        |row| row.get(0),
    )
    .map_err(StoreError::from)
}

fn quoted_personal_conversation(
    conn: &Connection,
    org: &str,
    integration: &str,
    chat_key: &str,
    external_id: &str,
    conversation: &str,
) -> TransitionOutcome<bool> {
    conn.query_row(
        "SELECT EXISTS(
            SELECT 1 FROM message_channel_refs r
            JOIN conversations c ON c.org_id = r.org_id AND c.id = r.conversation_id
             WHERE r.org_id = ?1 AND r.integration_id = ?2 AND r.chat_key = ?3
               AND r.external_id = ?4 AND r.conversation_id <> ?5
               AND c.personal_owner_id IS NOT NULL
         )",
        params![org, integration, chat_key, external_id, conversation],
        |row| row.get(0),
    )
    .map_err(StoreError::from)
}

fn non_empty_option(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn thumbnail_columns(thumbnail: &Option<ReplyThumbnail>) -> (Option<String>, Option<String>) {
    match thumbnail {
        Some(thumbnail) => (Some(thumbnail.mime.clone()), Some(thumbnail.data.clone())),
        None => (None, None),
    }
}

fn normalize_thumbnail(thumbnail: Option<ReplyThumbnail>) -> Option<ReplyThumbnail> {
    let thumbnail = thumbnail?;
    let bytes = descodificar(thumbnail.data.trim()).ok()?;
    if bytes.is_empty() || bytes.len() > LIMIT_REPLY_THUMBNAIL_BYTES {
        return None;
    }
    let mime = if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg"
    } else if bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]) {
        "image/png"
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else {
        return None;
    };
    Some(ReplyThumbnail {
        mime: mime.to_owned(),
        data: encode(&bytes),
    })
}

fn truncate_reply_text(text: &str) -> String {
    text.chars().take(LIMIT_REPLY_TEXT_CHARS).collect()
}

fn is_group_chat(peer: Option<&str>) -> bool {
    peer.is_some_and(|value| value.trim().to_ascii_lowercase().ends_with("@g.us"))
}

fn ensure_citable(conn: &Connection, org: &str, local: &LocalMessage) -> TransitionOutcome<()> {
    if local.role == Role::Tool {
        return Err(target_not_supported(&local.id));
    }
    let internal_human = local.channel == crate::repos::internal_chat::CHANNEL_INTERNAL
        && local.origin == Origin::Human;
    if local.role == Role::System && !internal_human {
        return Err(target_not_supported(&local.id));
    }
    let failed: bool = conn
        .query_row(
            "SELECT EXISTS(
                SELECT 1 FROM outbox o
                 WHERE o.org_id = ?1 AND o.state = 'failed'
                   AND (o.message_id = ?2
                        OR (?3 IS NOT NULL AND o.message_id IS NULL AND o.turn_id = ?3))
             )",
            params![org, local.id, local.turn_id],
            |row| row.get(0),
        )
        .map_err(StoreError::from)?;
    if failed {
        return Err(target_not_supported(&local.id));
    }
    Ok(())
}

fn target_address(
    conn: &Connection,
    org: &str,
    local: &LocalMessage,
) -> TransitionOutcome<(Option<IntegrationId>, Option<String>, Option<String>)> {
    let reference: Option<(String, String, String)> = conn
        .query_row(
            "SELECT integration_id, chat_key, external_id FROM message_channel_refs
              WHERE org_id = ?1 AND message_id = ?2
              ORDER BY part_seq, created_at, external_id
              LIMIT 1",
            params![org, local.id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(StoreError::from)?;
    if let Some((integration_id, chat_key, external_id)) = reference {
        return Ok((
            Some(parse_id::<IntegrationId>(&integration_id, "integration")?),
            Some(chat_key),
            Some(external_id),
        ));
    }
    if local.channel != crate::repos::internal_chat::CHANNEL_INTERNAL
        && let Some(integration_id) = local.integration_id.as_deref()
        && let Some(external_peer) = local.external_peer.as_deref()
        && !external_peer.trim().is_empty()
    {
        return Ok((
            Some(parse_id::<IntegrationId>(integration_id, "integration")?),
            Some(external_peer.to_owned()),
            None,
        ));
    }
    Ok((None, None, None))
}

fn parse_id<T>(value: &str, label: &str) -> TransitionOutcome<T>
where
    T: std::str::FromStr<Err = DomainError>,
{
    value.parse().map_err(|error: DomainError| {
        StoreError::Internal(format!("invalid {label} id in the database: {error:?}"))
    })
}

fn target_not_found(id: &str) -> StoreError {
    StoreError::Domain(DomainError::NotFound {
        entity: "message",
        id: id.to_owned(),
    })
}

fn target_not_supported(id: &str) -> StoreError {
    StoreError::Domain(DomainError::Conflict {
        entity: REPLY_CONFLICT_ENTITY,
        id: id.to_owned(),
        reason: REPLY_NOT_SUPPORTED_REASON.to_owned(),
    })
}
