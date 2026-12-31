use poph_types::DomainError;
use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Row};

use crate::error::StoreError;
use crate::model::Status;

mod active_contact;
mod actor_offboarding;
mod actor_profiles;
mod adapter_chat;
mod agents;
mod analytics;
mod assistant;
mod auto_close;
mod avatars;
mod boxes;
mod cart;
mod cases;
mod categories;
mod contact_admin;
mod contact_read;
mod contacts;
mod conversation_route;
mod conversation_start;
mod conversations;
mod department_invites;
mod department_memberships;
mod departments;
mod document_links;
mod document_templates;
mod effects;
mod executions;
mod flow_documents;
mod flow_publications;
mod flows;
mod instructions;
mod internal_chat;
mod knowledge;
mod library;
mod matrix;
mod matrix_asset;
mod mcp_settings;
mod media;
mod messages;
mod org_events;
mod orgs;
mod products;
mod push;
mod reactions;
pub(crate) mod replies;
mod retention;
mod revisions;
mod site_chat;
mod tokens;
mod turns;
mod usage;
pub use usage::{AgentUsage, DayUsage, TokenUsage, Usage};

pub use active_contact::{
    ActiveContact, ActiveContactAssistant, ActiveContactAttendant, ActiveContactChannel,
    ActiveContactContact, ActiveContactDepartment, ActiveContactDestination, ActiveContactExisting,
    ActiveContactExistingChoice, ActiveContactOpenRequest, ActiveContactOpened,
    ActiveContactOutcome, ActiveContactPreview, ActiveContactPreviewRequest, ActiveContactScope,
    ActiveContactSuggestion, ActiveContactTarget, REASON_ASSISTANT_UNAVAILABLE,
    REASON_CHANNEL_DISCONNECTED, REASON_NOT_COMPATIBLE,
};
pub(crate) use actor_offboarding::require_active;
pub use actor_offboarding::{ActorOffboarding, ActorOffboardingReceipt, OffboardingState};
pub use actor_profiles::ActorProfiles;
pub use adapter_chat::{
    AdapterChat, AdapterConversation, AdapterEvent, AdapterMessage, AdapterSubmission, AdapterTurn,
    AdapterTurnClaim, AdapterTurnKey, AdapterTurnOutcome, AdapterTurnProgress,
    AdapterTurnSubmission, LIMIT_AUTHOR_NAME, LIMIT_EXTERNAL_MESSAGE_ID, LIMIT_EXTERNAL_REF,
    LIMIT_IDEMPOTENCY_KEY, NewAdapterMessage, NewAdapterTurn, RESERVED_CHANNELS,
};
pub use agents::{
    Agents, RESERVED_AGENT_SLUGS, SLUG_NO_ASSISTANT, SLUG_RESERVED_AGENT, agents_by_provider_at,
};
pub(crate) use agents::{ensure_no_assistant_anchor, require_no_assistant_anchor_available};
pub use analytics::{Analytics, NodeCount, OperationalSummary};
pub use assistant::Assistant;
pub use auto_close::{AutoClose, AutoCloseCandidate, REASON_CLOSING_INACTIVITY};
pub use avatars::{
    AVATAR_CLOCK_SKEW_MS, AVATAR_EVENT_LIMIT, AVATAR_EVENT_WINDOW_MS, AVATAR_FAILURE_BACKOFF_MS,
    AVATAR_LEASE_MS, AVATAR_ORPHAN_GRACE_MS, AVATAR_SWEEP_EXPIRED_MS, AvatarAges, AvatarChange,
    AvatarContact, AvatarDeletion, AvatarEntry, AvatarEviction, AvatarFailure, AvatarImage,
    AvatarKey, AvatarKind, AvatarLimits, AvatarLookup, AvatarSource, AvatarStoredHash,
    AvatarSweepCounts, AvatarUsage, AvatarVersions, Avatars,
};
pub use boxes::{
    AWAITING_CONFIRMATION_PREFIX, Inbox, Outbox, OutboxLane, awaiting_confirmation_deadline,
    awaiting_confirmation_marker, awaits_confirmation,
};
pub use cart::{CartItem, CartSummary, Carts, LIMIT_QUANTITY};
pub use cases::{Cases, REASON_ABANDONMENT_SERVICE};
pub use categories::Categories;
pub use contact_admin::{BackfillReport, ContactAdmin, ContactPurgeSelector, PurgeReport};
pub use contact_read::{
    ContactConversationAccess, ContactConversationItem, ContactDetail, ContactOriginDetail,
};
pub use contacts::{
    AddressBookName, ContactAccess, ContactBatchReport, ContactLetter, ContactList,
    ContactListFilter, ContactListItem, ContactObservation, ContactOrigin, ContactSyncState,
    Contacts, DEFAULT_LIST_LIMIT, EVENT_WINDOW_MS, InboundContact, LineChangeReport,
    MAX_LIST_LIMIT, ObservationSource, SyncCompletion, SyncReservation, record_inbound,
};
pub(crate) use contacts::{
    clear_contact_list_for_owner_change, refresh_org_contact, saved_candidate_better,
};
pub use conversation_start::{
    ConversationStart, PriorConversation, StartChannelKey, StartConversationOutcome,
    StartConversationRequest, StartableContact, StartedMessage,
};
pub(crate) use conversations::repoint_conversations_for_integration_agent;
pub use conversations::{
    AUTO_REOPEN_CHANNELS, ConversationVisibility, Conversations, FilterConversations,
    LIMIT_NAME_CLIENT, LineFilter, MemberLineAccess, OrderConversations, normalise_name_client,
};
pub use department_invites::{DepartmentInvite, DepartmentInvites};
pub use department_memberships::{DepartmentMembers, DepartmentMemberships};
pub use departments::Departments;
pub use document_links::{DocumentLink, DocumentLinks, LENGTH_CODE_HASH, NewDocumentLink};
pub use document_templates::{
    DocumentFlowUsage, DocumentReason, DocumentStatus, DocumentTemplate, DocumentTemplateDraft,
    DocumentTemplates, DocumentUsage, LIMIT_DOCUMENT_ACTOR, LIMIT_DOCUMENT_FIELDS,
};
pub use effects::Effects;
pub use executions::{Executions, LIMIT_EXECUTIONS};
pub use flow_documents::{
    FlowDocuments, FlowRevisionDocument, LIMIT_COMPONENT_ID, NewFlowRevisionDocument,
};
pub use flow_publications::{FlowPublications, PublicationOutcome, actor_key};
pub use flows::{CAP_FLOWS_BY_AGENT, Flows, REASON_EXCLUSION_FLOW};
pub use instructions::InstructionsRepo;
pub use internal_chat::{
    CHANNEL_INTERNAL, InternalChat, InternalConversation, InternalConversationItem,
    InternalLastMessage, InternalMessage, InternalParticipant, LIMIT_PARTICIPANT_ID,
    LIMIT_PARTICIPANTS, NewInternalConversation, ParticipantRemoval,
};
pub use knowledge::Knowledge;
pub use library::{LIMIT_DESCRIPTION_FILE, LIMIT_NAME_FILE, Library};
pub use matrix::{
    CursorConversations, CursorsMatrix, DelayMatrix, FailureMatrix, HumanResponseFailure,
    LIMIT_FAILURES, LIMIT_REASON_FAILURE, Matrix, OutcomeNotice, RoomMatrix, SpaceDisabled,
    SpaceMatrix, SpaceOrigin, StateMatrixOrg, StateRoom,
};
pub use matrix_asset::{
    CategoryAsset, LIMIT_ERROR_ASSET, LIMIT_PENDING, MatrixAsset, NewAsset, RoomAsset,
};
pub use mcp_settings::McpSettings;
pub use media::{
    DOWNLOAD_MAX_ATTEMPTS, DOWNLOAD_RETRY_BASE_MS, DOWNLOAD_RETRY_CAP_MS, DOWNLOAD_RETRY_WINDOW_MS,
    Media, download_retry_allowed, download_retry_delay_ms, next_download_retry_at,
};
pub use messages::{LIMIT_SINCE, MessageSince, Messages, PendingAttachmentUpload};
pub(crate) use org_events::write as write_org_event;
pub use org_events::{
    EVENT_AGENT_AVATAR, EVENT_ASSIGNMENT_CHANGED, EVENT_CONTACTS_CHANGED,
    EVENT_CONVERSATION_AVATAR, EVENT_CONVERSATION_UPDATED, EVENT_MESSAGE_CREATED,
    EVENT_MESSAGE_REACTIONS, EVENT_MESSAGE_UPDATED, EVENT_READ_UPDATED, EVENT_TURN_FINISHED,
    EVENT_TURN_STARTED, LIMIT_EVENTS, OrgEvents,
};
pub use orgs::Orgs;
pub use products::{ProductReferences, Products};
pub use push::{
    LIMIT_PUSH_EVENTS, NewPushSubscription, PushSubscription, PushSubscriptions, PushTarget,
};
pub use reactions::{
    LIMIT_RECONCILIATION_CHATS, REACTION_LEDGER_RETENTION_MS, REACTION_PENDING_TTL_MS,
    REACTION_PERIODIC_WINDOW_MS, REACTION_STARTUP_WINDOW_MS, REACTOR_KEY_ACCOUNT,
    REACTOR_KEY_CONTACT, Reactions,
};
pub use replies::{
    InboundReply, LIMIT_REPLY_PAGE_THUMBNAIL_BYTES, LIMIT_REPLY_TEXT_CHARS,
    LIMIT_REPLY_THUMBNAIL_BYTES, MessageReply, OutboundReference, REPLY_CONFLICT_ENTITY,
    REPLY_NOT_SUPPORTED_REASON, Replies, ReplyAuthorKind, ReplyDelivery, ReplyKind, ReplyScope,
    ReplySummary, ReplyThumbnail, ResolvedReplyTarget,
};
pub use retention::{Retention, ScanRetention};
pub use revisions::{ACTION_PUBLISH, ACTORS_OF_AUDIT, LIMIT_REVISIONS, Revisions};
pub use site_chat::{
    SiteChat, SiteEvent, SiteMessage, SiteOutcome, SiteReply, SiteSubmission, SiteTurn, SiteTurnKey,
};
pub use tokens::Tokens;
pub use turns::{Audit, Turns};

pub(crate) use crate::readers::require;

pub(crate) fn column_id<T>(row: &Row<'_>, index: usize) -> rusqlite::Result<T>
where
    T: std::str::FromStr<Err = DomainError>,
{
    let text: String = row.get(index)?;
    text.parse().map_err(|error: DomainError| {
        rusqlite::Error::FromSqlConversionFailure(index, Type::Text, Box::new(error))
    })
}

pub(crate) fn id_optional<T>(row: &Row<'_>, index: usize) -> rusqlite::Result<Option<T>>
where
    T: std::str::FromStr<Err = DomainError>,
{
    let text: Option<String> = row.get(index)?;
    match text {
        Some(text) => text.parse().map(Some).map_err(|error: DomainError| {
            rusqlite::Error::FromSqlConversionFailure(index, Type::Text, Box::new(error))
        }),
        None => Ok(None),
    }
}

pub(crate) fn column_status(row: &Row<'_>, index: usize) -> rusqlite::Result<Status> {
    let text: String = row.get(index)?;
    Status::from_text(&text).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(index, Type::Text, Box::new(error))
    })
}

pub(crate) fn column_u64(row: &Row<'_>, index: usize) -> rusqlite::Result<u64> {
    let value: i64 = row.get(index)?;
    Ok(value.max(0) as u64)
}

pub(crate) fn belongs(
    conn: &Connection,
    table: &'static str,
    entity: &'static str,
    org_id: &str,
    id: &str,
) -> crate::error::TransitionOutcome<()> {
    let exists: Option<i64> = conn
        .query_row(
            &format!("SELECT 1 FROM {table} WHERE org_id = ?1 AND id = ?2"),
            rusqlite::params![org_id, id],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)?;
    match exists {
        Some(_) => Ok(()),
        None => Err(StoreError::Domain(DomainError::NotFound {
            entity,
            id: id.to_owned(),
        })),
    }
}

pub(crate) fn column_u32(row: &Row<'_>, index: usize) -> rusqlite::Result<u32> {
    let value: i64 = row.get(index)?;
    Ok(value.clamp(0, i64::from(u32::MAX)) as u32)
}

pub(crate) fn conflict_or_missing(
    conn: &Connection,
    table: &'static str,
    entity: &'static str,
    id: &str,
    org_id: &str,
    expected: u64,
) -> StoreError {
    let current: Result<Option<i64>, StoreError> = conn
        .query_row(
            &format!("SELECT version FROM {table} WHERE id = ?1 AND org_id = ?2"),
            rusqlite::params![id, org_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from);
    match current {
        Ok(Some(current)) => StoreError::Domain(DomainError::VersionConflict {
            entity,
            id: id.to_owned(),
            expected,
            current: current.max(0) as u64,
        }),
        Ok(None) | Err(_) => StoreError::Domain(DomainError::NotFound {
            entity,
            id: id.to_owned(),
        }),
    }
}

mod conversation_analytics;
pub use conversation_analytics::{
    ConversationAgent, ConversationAnalytics, ConversationChannel, ConversationCounts,
    ConversationDay, ConversationReport, ConversationSummary,
};

mod sla_analytics;
pub use sla_analytics::{SlaAnalytics, SlaItem, SlaReport};
