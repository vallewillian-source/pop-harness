use std::collections::HashSet;

use axum::{
    Json,
    extract::{Path, Query, State, rejection::JsonRejection},
    http::StatusCode,
};
use poph_evolution::{EvolutionError, ReactionKey};
use poph_store::{
    ConversationStatus, MessageReactions, NewReaction, REACTOR_KEY_ACCOUNT, ReactionSource,
    ReactionTarget, ReactorKind, TimestampPrecision,
};
use poph_types::config::AuthLevel;
use poph_types::{ConversationId, MessageId, OrgId};
use serde::{Deserialize, Serialize};
use unicode_properties::UnicodeEmoji;
use unicode_segmentation::UnicodeSegmentation;
use utoipa::ToSchema;

use super::authz::level_of;
use super::conversations::{display_name, require_visible};
use super::members::{ActorVisibility, Authority, visibility_of};
use crate::error::{ApiError, id_from_url as parse_path_id};
use crate::{auth::Identity, state::ServerState};

const LIMIT_EMOJI_BYTES: usize = 64;
const LIMIT_BATCH_IDS: usize = 100;
const VARIATION_SELECTOR_16: char = '\u{fe0f}';
const ZERO_WIDTH_JOINER: char = '\u{200d}';

#[derive(Debug, Deserialize)]
pub struct ReactionsPath {
    org_id: String,
    conversation_id: String,
}

#[derive(Debug, Deserialize)]
pub struct ReactionPath {
    org_id: String,
    conversation_id: String,
    message_id: String,
}

#[derive(Debug, Default, Deserialize, ToSchema)]
#[schema(as = ReactionBody)]
pub struct BodyReaction {
    #[schema(min_length = 1)]
    emoji: String,
}

#[derive(Debug, Default, Deserialize)]
pub struct ReactionsQuery {
    message_ids: Option<String>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = ReactionActorJson)]
pub struct ReactionActorJson {
    pub kind: String,
    pub name: Option<String>,
    pub participant_number: Option<u32>,
    pub operator_actor_id: Option<String>,
    pub operator_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = ReactionGroupJson)]
pub struct ReactionGroupJson {
    pub emoji: String,
    pub count: u64,
    pub reactors: Vec<ReactionActorJson>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = MessageReactionsJson)]
pub struct MessageReactionsJson {
    pub message_id: String,
    pub reactions: Vec<ReactionGroupJson>,
    pub reactions_revision: u64,
    pub can_react: bool,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = ReactionSendJson)]
pub struct ReactionSendJson {
    pub message_id: String,
    pub revision: u64,
    pub can_react: bool,
    pub reactions: Vec<ReactionGroupJson>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = ReactionsBatchJson)]
pub struct ReactionsBatchJson {
    pub items: Vec<MessageReactionsJson>,
}

pub(crate) fn groups_json(groups: &[poph_store::ReactionGroup]) -> Vec<ReactionGroupJson> {
    groups
        .iter()
        .map(|group| ReactionGroupJson {
            emoji: group.emoji.clone(),
            count: group.count,
            reactors: group
                .reactors
                .iter()
                .map(|actor| ReactionActorJson {
                    kind: actor.kind.as_text().to_owned(),
                    name: actor.name.clone(),
                    participant_number: actor.participant_number,
                    operator_actor_id: actor.operator_actor_id.clone(),
                    operator_name: actor.operator_name.clone(),
                })
                .collect(),
        })
        .collect()
}

pub(crate) fn caller_can_write(state: &ServerState, identity: &Identity) -> bool {
    matches!(
        level_of(state, identity),
        Some(AuthLevel::Write | AuthLevel::Admin | AuthLevel::Platform)
    )
}

pub(crate) fn can_react_for(
    store_can_react: bool,
    conversation: &poph_store::Conversation,
    caller_write: bool,
) -> bool {
    store_can_react
        && caller_write
        && conversation.status != ConversationStatus::Closed
        && conversation.channel == "whatsapp"
}

fn message_reactions_json(
    message: MessageId,
    current: &MessageReactions,
    can_react: bool,
) -> MessageReactionsJson {
    MessageReactionsJson {
        message_id: message.to_string(),
        reactions: groups_json(&current.reactions),
        reactions_revision: current.reactions_revision,
        can_react,
    }
}

fn send_json(message: MessageId, current: &MessageReactions, can_react: bool) -> ReactionSendJson {
    ReactionSendJson {
        message_id: message.to_string(),
        revision: current.reactions_revision,
        can_react,
        reactions: groups_json(&current.reactions),
    }
}

fn invalid_emoji() -> ApiError {
    ApiError::new(
        StatusCode::BAD_REQUEST,
        "invalid_emoji",
        "provide exactly one emoji grapheme of at most 64 bytes",
    )
}

const KEYCAP: char = '\u{20e3}';

fn is_regional_indicator(character: char) -> bool {
    ('\u{1f1e6}'..='\u{1f1ff}').contains(&character)
}

fn is_emoji_cluster(cluster: &str) -> bool {
    let chars: Vec<char> = cluster.chars().collect();
    let Some(first) = chars.first().copied() else {
        return false;
    };
    if ('\u{1f3fb}'..='\u{1f3ff}').contains(&first)
        || first == VARIATION_SELECTOR_16
        || first == ZERO_WIDTH_JOINER
        || ('\u{e0020}'..='\u{e007f}').contains(&first)
        || chars.last().copied() == Some(ZERO_WIDTH_JOINER)
    {
        return false;
    }
    let regional_indicators = chars.iter().filter(|c| is_regional_indicator(**c)).count();
    if regional_indicators > 0
        && !(chars.len() == 2 && chars.iter().all(|c| is_regional_indicator(*c)))
    {
        return false;
    }
    if matches!(first, '0'..='9' | '#' | '*') {
        return chars.len() == 3 && chars[1] == VARIATION_SELECTOR_16 && chars[2] == KEYCAP;
    }
    if chars.len() == 1 && matches!(first, '\u{00a9}' | '\u{00ae}' | '\u{2122}') {
        return false;
    }
    if !chars.iter().any(|character| character.is_emoji_char()) {
        return false;
    }
    chars.iter().all(|character| {
        character.is_emoji_char_or_emoji_component()
            || ('\u{e0020}'..='\u{e007f}').contains(character)
    })
}

pub(crate) fn validate_emoji(raw: &str) -> Result<String, ApiError> {
    if raw.is_empty() || raw.len() > LIMIT_EMOJI_BYTES {
        return Err(invalid_emoji());
    }
    let mut graphemes = raw.graphemes(true);
    let Some(cluster) = graphemes.next() else {
        return Err(invalid_emoji());
    };
    if graphemes.next().is_some() || !is_emoji_cluster(cluster) {
        return Err(invalid_emoji());
    }
    Ok(cluster.to_owned())
}

fn same_emoji(left: &str, right: &str) -> bool {
    left.replace(VARIATION_SELECTOR_16, "") == right.replace(VARIATION_SELECTOR_16, "")
}

fn account_emoji(current: &MessageReactions) -> Option<String> {
    current
        .reactions
        .iter()
        .filter(|group| {
            group
                .reactors
                .iter()
                .any(|actor| actor.kind == ReactorKind::Account)
        })
        .map(|group| group.emoji.clone())
        .next()
}

fn remote_jid(target: &ReactionTarget) -> String {
    if let Some(jid) = target
        .remote_jid
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return jid.to_owned();
    }
    if target.chat_key.contains('@') {
        target.chat_key.clone()
    } else {
        format!("{}@s.whatsapp.net", target.chat_key)
    }
}

fn visible_conversation(
    state: &ServerState,
    identity: &Identity,
    org_raw: &str,
    conversation_raw: &str,
) -> Result<(OrgId, poph_store::Conversation, ActorVisibility), ApiError> {
    let org = parse_path_id::<OrgId>(org_raw)?;
    identity.require_org(org)?;
    let id = parse_path_id::<ConversationId>(conversation_raw)?;
    let conversation = state.store.conversations().get(org, id)?;
    let visibility = visibility_of(state, org, identity)?;
    require_visible(state, org, &visibility, &conversation)?;
    Ok((org, conversation, visibility))
}

fn conflict(code: &'static str, message: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::CONFLICT, code, message)
}

fn require_writer(visibility: &ActorVisibility) -> Result<(), ApiError> {
    if visibility.authority == Authority::Viewer {
        return Err(ApiError::forbidden("a viewer only reads"));
    }
    Ok(())
}

async fn send_change(
    state: &ServerState,
    identity: &Identity,
    org: OrgId,
    conversation: &poph_store::Conversation,
    message_raw: &str,
    desired: Option<String>,
) -> Result<Json<ReactionSendJson>, ApiError> {
    let message = parse_path_id::<MessageId>(message_raw)?;
    state.store.messages().get(org, conversation.id, message)?;
    let lock = state.reaction_lock(org, message);
    let guard = lock.lock().await;
    let result = send_change_locked(state, identity, org, conversation, message, desired).await;
    drop(guard);
    state.forget_reaction_lock(org, message);
    result
}

async fn send_change_locked(
    state: &ServerState,
    identity: &Identity,
    org: OrgId,
    conversation: &poph_store::Conversation,
    message: MessageId,
    desired: Option<String>,
) -> Result<Json<ReactionSendJson>, ApiError> {
    let caller_write = caller_can_write(state, identity);
    let current = current_reactions(state, org, conversation.id, message)?;
    let unchanged = match (&desired, account_emoji(&current)) {
        (None, None) => true,
        (Some(wanted), Some(existing)) => same_emoji(wanted, &existing),
        _ => false,
    };
    if unchanged {
        let can_react = can_react_for(current.can_react, conversation, caller_write);
        return Ok(Json(send_json(message, &current, can_react)));
    }
    if conversation.status == ConversationStatus::Closed {
        return Err(conflict(
            "conversation_closed",
            format!(
                "conversation `{}` is closed: it does not take a reaction",
                conversation.id
            ),
        ));
    }
    if conversation.channel != "whatsapp" {
        return Err(conflict(
            "reaction_unavailable",
            "this conversation has no WhatsApp channel for reactions",
        ));
    }
    let Some(target) = state
        .store
        .reactions()
        .target_for(org, conversation.id, message)?
    else {
        return Err(conflict(
            "reaction_unavailable",
            "this message has no channel identification for a reaction",
        ));
    };
    let connected = match state.store.get_org_integration(org, target.integration_id) {
        Ok(integration) => integration
            .connection_state
            .trim()
            .eq_ignore_ascii_case("connected"),
        Err(error) if error.is_not_found() => false,
        Err(error) => return Err(error.into()),
    };
    if !connected {
        return Err(conflict(
            "channel_disconnected",
            "the WhatsApp channel is not connected",
        ));
    }
    let channel = state
        .whatsapp_resolver()
        .by_integration(org, target.integration_id);
    let client = match channel {
        Some(channel) => channel
            .client
            .clone()
            .or_else(|| state.evolution_client(&channel.instance)),
        None => None,
    };
    let Some(client) = client else {
        return Err(conflict(
            "channel_disconnected",
            "the WhatsApp channel is not connected",
        ));
    };
    let was_dirty =
        state
            .store
            .reactions()
            .is_dirty(org, target.integration_id, &target.chat_key)?;
    state
        .store
        .reactions()
        .mark_dirty(org, target.integration_id, &target.chat_key)?;
    let requested_at = state.store.now();
    let key = ReactionKey {
        id: target.external_id.clone(),
        remote_jid: remote_jid(&target),
        from_me: target.from_me,
    };
    let outgoing = desired.as_deref().unwrap_or("");
    match client
        .send_reaction(&key, target.participant.as_deref(), outgoing)
        .await
    {
        Err(EvolutionError::Response { .. }) => {
            tracing::warn!(
                org = %org,
                message_id = %message,
                reason = "channel_send_failed",
                "reaction send refused by the channel"
            );
            if !was_dirty
                && let Err(dirty_error) = state.store.reactions().clear_dirty(
                    org,
                    target.integration_id,
                    &target.chat_key,
                )
            {
                tracing::warn!(
                    org = %org,
                    message_id = %message,
                    error = %dirty_error,
                    "could not clear the reaction reconciliation mark"
                );
            }
            Err(ApiError::new(
                StatusCode::BAD_GATEWAY,
                "channel_send_failed",
                "the channel refused the reaction",
            ))
        }
        Err(error) => {
            let reason = match &error {
                EvolutionError::Network(_) => "network",
                EvolutionError::InvalidConfiguration(_) => "invalid_configuration",
                EvolutionError::InvalidResponse(_) => "invalid_response",
                EvolutionError::ResponseTooLarge { .. } => "response_too_large",
                EvolutionError::AttachmentTooLarge { .. } => "attachment_too_large",
                EvolutionError::AttachmentExpired(_) => "attachment_expired",
                EvolutionError::BlobUnreadable { .. } => "blob_unreadable",
                EvolutionError::Response { .. } => "response",
            };
            tracing::warn!(
                org = %org,
                message_id = %message,
                reason = reason,
                "reaction send outcome unknown"
            );
            Err(ApiError::new(
                StatusCode::GATEWAY_TIMEOUT,
                "channel_outcome_unknown",
                "the reaction outcome is unknown: it will be reconciled",
            ))
        }
        Ok(sent) => {
            let (source_ts_ms, precision) = match sent.timestamp_seconds {
                Some(seconds) if seconds > 0 => {
                    (seconds.saturating_mul(1000), TimestampPrecision::Second)
                }
                _ => (state.store.now(), TimestampPrecision::Millisecond),
            };
            let envelope = sent
                .envelope_id
                .filter(|value| !value.trim().is_empty())
                .unwrap_or_else(|| format!("console-reaction-{}", uuid::Uuid::new_v4()));
            super::internal_chat::remember_own_name(state, org, identity)?;
            let operator_name = display_name(state, org, identity)?;
            let applied = state.store.reactions().apply(
                org,
                NewReaction {
                    integration_id: target.integration_id,
                    chat_key: &target.chat_key,
                    chat_alias: target.chat_alias.as_deref(),
                    target_external_id: &target.external_id,
                    reactor_key: REACTOR_KEY_ACCOUNT,
                    reactor_kind: ReactorKind::Account,
                    reactor_alias: None,
                    reactor_name: None,
                    emoji: outgoing,
                    source_ts_ms,
                    source_ts_precision: precision,
                    source_event_id: &envelope,
                    operator_actor_id: Some(&identity.actor_id()),
                    operator_name: Some(&operator_name),
                    source: ReactionSource::Console,
                    requested_at_ms: Some(requested_at),
                },
            )?;
            if !applied.visible_changed {
                tracing::warn!(
                    org = %org,
                    message_id = %message,
                    outcome = ?applied.outcome,
                    "the confirmed reaction did not change the stored state"
                );
            }
            if let Err(dirty_error) =
                state
                    .store
                    .reactions()
                    .clear_dirty(org, target.integration_id, &target.chat_key)
            {
                tracing::warn!(
                    org = %org,
                    message_id = %message,
                    error = %dirty_error,
                    "could not clear the reaction reconciliation mark"
                );
            }
            let fresh = current_reactions(state, org, conversation.id, message)?;
            let can_react = can_react_for(fresh.can_react, conversation, caller_write);
            Ok(Json(send_json(message, &fresh, can_react)))
        }
    }
}

fn current_reactions(
    state: &ServerState,
    org: OrgId,
    conversation: ConversationId,
    message: MessageId,
) -> Result<MessageReactions, ApiError> {
    let map = state
        .store
        .reactions()
        .reactions_for(org, conversation, &[message])?;
    Ok(map.get(&message).cloned().unwrap_or(MessageReactions {
        reactions: Vec::new(),
        reactions_revision: 0,
        can_react: false,
    }))
}

#[utoipa::path(put, path="/admin/v1/orgs/{org_id}/conversations/{conversation_id}/messages/{message_id}/reaction", tag="conversations", operation_id="conversations_message_reaction_put", security(("bearer"=[])), params(("org_id"=String, Path), ("conversation_id"=String, Path), ("message_id"=String, Path)), request_body = BodyReaction, responses((status=200, description="Reaction set by the account", body=ReactionSendJson), (status=400, description="Invalid emoji", body=crate::error::ErrorResponse), (status=403, description="Read level or identity outside the org", body=crate::error::ErrorResponse), (status=404, description="Conversation or message not visible", body=crate::error::ErrorResponse), (status=409, description="Closed conversation, unavailable reaction or disconnected channel", body=crate::error::ErrorResponse), (status=502, description="Channel refused the reaction", body=crate::error::ErrorResponse), (status=504, description="Reaction outcome unknown", body=crate::error::ErrorResponse)))]
pub async fn set_reaction(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<ReactionPath>,
    body: Result<Json<BodyReaction>, JsonRejection>,
) -> Result<Json<ReactionSendJson>, ApiError> {
    let (org, conversation, visibility) =
        visible_conversation(&state, &identity, &path.org_id, &path.conversation_id)?;
    require_writer(&visibility)?;
    let Json(data) = body.map_err(|_| {
        ApiError::new(
            StatusCode::BAD_REQUEST,
            "invalid_emoji",
            "invalid JSON body: use {\"emoji\": \"...\"}",
        )
    })?;
    let emoji = validate_emoji(&data.emoji)?;
    send_change(
        &state,
        &identity,
        org,
        &conversation,
        &path.message_id,
        Some(emoji),
    )
    .await
}

#[utoipa::path(delete, path="/admin/v1/orgs/{org_id}/conversations/{conversation_id}/messages/{message_id}/reaction", tag="conversations", operation_id="conversations_message_reaction_delete", security(("bearer"=[])), params(("org_id"=String, Path), ("conversation_id"=String, Path), ("message_id"=String, Path)), responses((status=200, description="Reaction removed by the account", body=ReactionSendJson), (status=403, description="Read level or identity outside the org", body=crate::error::ErrorResponse), (status=404, description="Conversation or message not visible", body=crate::error::ErrorResponse), (status=409, description="Closed conversation, unavailable reaction or disconnected channel", body=crate::error::ErrorResponse), (status=502, description="Channel refused the reaction", body=crate::error::ErrorResponse), (status=504, description="Reaction outcome unknown", body=crate::error::ErrorResponse)))]
pub async fn clear_reaction(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<ReactionPath>,
) -> Result<Json<ReactionSendJson>, ApiError> {
    let (org, conversation, visibility) =
        visible_conversation(&state, &identity, &path.org_id, &path.conversation_id)?;
    require_writer(&visibility)?;
    send_change(
        &state,
        &identity,
        org,
        &conversation,
        &path.message_id,
        None,
    )
    .await
}

#[utoipa::path(get, path="/admin/v1/orgs/{org_id}/conversations/{conversation_id}/reactions", tag="conversations", operation_id="conversations_reactions_list", security(("bearer"=[])), params(("org_id"=String, Path), ("conversation_id"=String, Path), ("message_ids"=String, Query)), responses((status=200, description="Reactions of the requested messages of this conversation", body=ReactionsBatchJson), (status=400, description="Invalid or too many message ids", body=crate::error::ErrorResponse), (status=404, description="Conversation not visible", body=crate::error::ErrorResponse)))]
pub async fn batch(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<ReactionsPath>,
    Query(query): Query<ReactionsQuery>,
) -> Result<Json<ReactionsBatchJson>, ApiError> {
    let (org, conversation, _visibility) =
        visible_conversation(&state, &identity, &path.org_id, &path.conversation_id)?;
    let raw = query
        .message_ids
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            ApiError::validation("message_ids", "provide the message ids separated by commas")
        })?;
    let parts: Vec<&str> = raw.split(',').collect();
    if parts.len() > LIMIT_BATCH_IDS {
        return Err(ApiError::validation(
            "message_ids",
            format!("provide at most {LIMIT_BATCH_IDS} message ids"),
        ));
    }
    let mut ids = Vec::with_capacity(parts.len());
    let mut seen = HashSet::new();
    for part in parts {
        let text = part.trim();
        if text.is_empty() {
            return Err(ApiError::validation(
                "message_ids",
                "provide message ids separated by commas",
            ));
        }
        let id = parse_path_id::<MessageId>(text)?;
        if seen.insert(id) {
            ids.push(id);
        }
    }
    let caller_write = caller_can_write(&state, &identity);
    let map = state
        .store
        .reactions()
        .reactions_for(org, conversation.id, &ids)?;
    let items = ids
        .iter()
        .filter_map(|id| {
            map.get(id).map(|current| {
                let can_react = can_react_for(current.can_react, &conversation, caller_write);
                message_reactions_json(*id, current, can_react)
            })
        })
        .collect();
    Ok(Json(ReactionsBatchJson { items }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_one_emoji_grapheme() {
        for emoji in [
            "👍",
            "❤️",
            "❤",
            "👍🏽",
            "👨‍👩‍👧‍👦",
            "🇧🇷",
            "1️⃣",
            "#️⃣",
            "🏳️‍🌈",
            "☀️",
            "©️",
            "®️",
            "™️",
        ] {
            assert_eq!(
                validate_emoji(emoji).expect("one emoji grapheme"),
                emoji,
                "{emoji:?} is one emoji grapheme"
            );
        }
    }

    #[test]
    fn rejects_non_emoji_and_multiple_graphemes() {
        let long_family = "👨‍👩‍👧‍👦".repeat(6);
        assert!(long_family.len() > LIMIT_EMOJI_BYTES);
        for emoji in [
            "",
            " ",
            "a",
            "ab",
            "hello",
            ":smile:",
            "👍👍",
            "👍a",
            "a👍",
            "#",
            "1",
            "*",
            "🏽",
            "é",
            "e\u{301}",
            "©",
            "®",
            "™",
            "\u{1f1e7}",
            "👍\u{200d}",
            "1\u{20e3}",
            "1\u{fe0f}",
            "#\u{fe0f}",
        ] {
            let error = validate_emoji(emoji).expect_err("not one emoji grapheme");
            assert_eq!(error.status(), StatusCode::BAD_REQUEST, "{emoji:?}");
            assert_eq!(error.code(), "invalid_emoji", "{emoji:?}");
        }
        let error = validate_emoji(&long_family).expect_err("over the byte limit");
        assert_eq!(error.code(), "invalid_emoji");
    }
}
