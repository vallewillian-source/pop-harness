use poph_types::ConversationId;
use rusqlite::{Connection, OptionalExtension, params};

use crate::error::{StoreError, TransitionOutcome};
use crate::model::ChannelIntegration;
use crate::repos::agents::{RESERVED_AGENT_SLUGS, ensure_no_assistant_anchor};
use crate::repos::boxes::{
    active_department, active_member_owner, agent_destination_department, device_message_is_stale,
};
use crate::repos::cases::create_case_for_conversation;
use crate::repos::conversations::{
    AUTO_REOPEN_CHANNELS, ReopenOutcome, ReopenSource, reopen_conversation_conn,
};
use crate::repos::replies::InboundReply;

pub(crate) enum RouteSource<'a> {
    Customer {
        message_id: &'a str,
    },
    Device {
        message_id: &'a str,
        occurred_at: i64,
    },
}

pub(crate) struct ConversationRoute {
    pub conversation_id: String,
    pub created: bool,
    pub reopened: bool,
    pub stale: bool,
    pub has_assistant: bool,
    pub personal_owner: Option<String>,
    pub agent_id: String,
}

struct Selected {
    id: String,
    personal_owner: Option<String>,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn conversation_route(
    conn: &Connection,
    org: &str,
    integration: &ChannelIntegration,
    integration_id: &str,
    channel: &str,
    peer: &str,
    now: i64,
    source: RouteSource<'_>,
    reply: Option<&InboundReply>,
) -> TransitionOutcome<ConversationRoute> {
    let quoted = quoted_conversation(conn, org, integration_id, peer, reply)?;
    let line_owner = if integration.has_assistant {
        None
    } else {
        active_member_owner(conn, org, integration.owner_actor_id.as_deref())?
    };
    let mut force_company = false;
    let mut selected = None;
    if let Some(quoted) = quoted {
        if personal_owner_inactive(conn, org, quoted.personal_owner.as_deref())? {
            force_company = true;
        } else {
            selected = Some(quoted);
        }
    } else if let Some(last) = last_writer(conn, org, integration_id, peer)? {
        if personal_owner_inactive(conn, org, last.personal_owner.as_deref())? {
            force_company = true;
        } else {
            selected = Some(last);
        }
    }
    let company_agent = if integration.has_assistant {
        integration.agent_id.to_string()
    } else {
        ensure_no_assistant_anchor(conn, org, now)?
    };
    let creation_owner = if force_company {
        None
    } else {
        line_owner.as_deref()
    };
    if selected.is_none() {
        selected = default_target(
            conn,
            org,
            integration_id,
            peer,
            creation_owner,
            &company_agent,
        )?;
    }
    let device = matches!(source, RouteSource::Device { .. });
    let mut created = false;
    let mut reopened = false;
    let mut stale = false;
    let conversation_id = match selected {
        Some(selected) => {
            stale = match source {
                RouteSource::Device { occurred_at, .. } => {
                    device_message_is_stale(conn, org, &selected.id, occurred_at)?
                }
                RouteSource::Customer { .. } => false,
            };
            if stale {
                selected.id
            } else {
                let status: Option<String> = conn
                    .query_row(
                        "SELECT status FROM conversations WHERE org_id = ?1 AND id = ?2",
                        params![org, &selected.id],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(StoreError::from)?;
                if status.as_deref() == Some("closed") {
                    let reopen = match &source {
                        RouteSource::Customer { message_id } => ReopenSource::Customer {
                            message_id: Some(message_id),
                        },
                        RouteSource::Device { message_id, .. } => ReopenSource::Device {
                            message_id: Some(message_id),
                        },
                    };
                    match reopen_conversation_conn(conn, org, &selected.id, reopen, now, false)? {
                        ReopenOutcome::Reopened { .. } => {
                            reopened = true;
                            selected.id
                        }
                        ReopenOutcome::NotReopened => {
                            created = true;
                            create_conversation(
                                conn,
                                org,
                                integration,
                                integration_id,
                                channel,
                                peer,
                                now,
                                creation_owner,
                                &company_agent,
                                device,
                            )?
                        }
                    }
                } else {
                    selected.id
                }
            }
        }
        None => {
            created = true;
            create_conversation(
                conn,
                org,
                integration,
                integration_id,
                channel,
                peer,
                now,
                creation_owner,
                &company_agent,
                device,
            )?
        }
    };
    let (personal_owner, agent_id) = conversation_identity(conn, org, &conversation_id)?;
    let has_assistant = personal_owner.is_none() && !agent_reserved(conn, org, &agent_id)?;
    Ok(ConversationRoute {
        conversation_id,
        created,
        reopened,
        stale,
        has_assistant,
        personal_owner,
        agent_id,
    })
}

fn quoted_conversation(
    conn: &Connection,
    org: &str,
    integration_id: &str,
    peer: &str,
    reply: Option<&InboundReply>,
) -> TransitionOutcome<Option<Selected>> {
    let Some(reply) = reply else {
        return Ok(None);
    };
    let external_id = reply.external_id.trim();
    if external_id.is_empty() {
        return Ok(None);
    }
    let chat_key = reply
        .peer
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(peer);
    let found: Option<(String, Option<String>)> = conn
        .query_row(
            "SELECT r.conversation_id, c.personal_owner_id
               FROM message_channel_refs r
               JOIN conversations c ON c.org_id = r.org_id AND c.id = r.conversation_id
              WHERE r.org_id = ?1 AND r.integration_id = ?2 AND r.chat_key = ?3
                AND r.external_id = ?4
              LIMIT 1",
            params![org, integration_id, chat_key, external_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(StoreError::from)?;
    Ok(found.map(|(id, personal_owner)| Selected { id, personal_owner }))
}

fn last_writer(
    conn: &Connection,
    org: &str,
    integration_id: &str,
    peer: &str,
) -> TransitionOutcome<Option<Selected>> {
    let found: Option<(String, Option<String>)> = conn
        .query_row(
            "SELECT id, personal_owner_id
               FROM conversations
              WHERE org_id = ?1 AND integration_id = ?2 AND external_peer = ?3
                AND last_outbound_at IS NOT NULL
              ORDER BY last_outbound_at DESC, updated_at DESC, id DESC
              LIMIT 1",
            params![org, integration_id, peer],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(StoreError::from)?;
    Ok(found.map(|(id, personal_owner)| Selected { id, personal_owner }))
}

fn personal_owner_inactive(
    conn: &Connection,
    org: &str,
    owner: Option<&str>,
) -> TransitionOutcome<bool> {
    let Some(owner) = owner.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(false);
    };
    conn.query_row(
        "SELECT EXISTS(
            SELECT 1 FROM actor_offboarding_state
             WHERE org_id = ?1 AND actor_id = ?2 AND inactive_at IS NOT NULL
         )",
        params![org, owner],
        |row| row.get(0),
    )
    .map_err(StoreError::from)
}

fn default_target(
    conn: &Connection,
    org: &str,
    integration_id: &str,
    peer: &str,
    owner: Option<&str>,
    company_agent: &str,
) -> TransitionOutcome<Option<Selected>> {
    if let Some(owner) = owner {
        let active: Option<(String, Option<String>)> = conn
            .query_row(
                "SELECT id, personal_owner_id
                   FROM conversations
                  WHERE org_id = ?1 AND integration_id = ?2 AND external_peer = ?3
                    AND personal_owner_id = ?4 AND status IN ('open', 'transferred')
                  ORDER BY updated_at DESC, id DESC
                  LIMIT 1",
                params![org, integration_id, peer, owner],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(StoreError::from)?;
        if let Some((id, personal_owner)) = active {
            return Ok(Some(Selected { id, personal_owner }));
        }
        let closed: Option<(String, Option<String>)> = conn
            .query_row(
                "SELECT id, personal_owner_id
                   FROM conversations
                  WHERE org_id = ?1 AND integration_id = ?2 AND external_peer = ?3
                    AND personal_owner_id = ?4 AND status = 'closed'
                  ORDER BY updated_at DESC, id DESC
                  LIMIT 1",
                params![org, integration_id, peer, owner],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(StoreError::from)?;
        return Ok(closed.map(|(id, personal_owner)| Selected { id, personal_owner }));
    }
    let active: Option<String> = conn
        .query_row(
            "SELECT id
               FROM conversations
              WHERE org_id = ?1 AND integration_id = ?2 AND external_peer = ?3
                AND personal_owner_id IS NULL AND status IN ('open', 'transferred')
              ORDER BY updated_at DESC, id DESC
              LIMIT 1",
            params![org, integration_id, peer],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)?;
    if let Some(id) = active {
        return Ok(Some(Selected {
            id,
            personal_owner: None,
        }));
    }
    let closed: Option<(String, String, String)> = conn
        .query_row(
            "SELECT id, agent_id, channel
               FROM conversations
              WHERE org_id = ?1 AND integration_id = ?2 AND external_peer = ?3
                AND personal_owner_id IS NULL AND status = 'closed'
              ORDER BY updated_at DESC, id DESC
              LIMIT 1",
            params![org, integration_id, peer],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(StoreError::from)?;
    if let Some((id, agent_id, channel)) = closed
        && agent_id == company_agent
        && AUTO_REOPEN_CHANNELS.contains(&channel.as_str())
    {
        return Ok(Some(Selected {
            id,
            personal_owner: None,
        }));
    }
    Ok(None)
}

#[allow(clippy::too_many_arguments)]
fn create_conversation(
    conn: &Connection,
    org: &str,
    integration: &ChannelIntegration,
    integration_id: &str,
    channel: &str,
    peer: &str,
    now: i64,
    personal_owner: Option<&str>,
    company_agent: &str,
    device: bool,
) -> TransitionOutcome<String> {
    let id = ConversationId::generate().to_string();
    let (agent, status, assignee, assigned_at, department, personal) =
        if let Some(owner) = personal_owner {
            (
                ensure_no_assistant_anchor(conn, org, now)?,
                "transferred",
                Some(owner.to_owned()),
                Some(now),
                None,
                Some(owner.to_owned()),
            )
        } else if integration.has_assistant && !device {
            (
                company_agent.to_owned(),
                "open",
                None,
                None,
                customer_agent_department(conn, org, company_agent)?,
                None,
            )
        } else if integration.has_assistant {
            (
                company_agent.to_owned(),
                "transferred",
                None,
                None,
                agent_destination_department(conn, org, company_agent)?,
                None,
            )
        } else {
            (
                company_agent.to_owned(),
                "transferred",
                None,
                None,
                active_department(conn, org, integration.department_id)?.map(|id| id.to_string()),
                None,
            )
        };
    let last_message_at = device.then_some(now);
    conn.execute(
        "INSERT INTO conversations
            (id, org_id, agent_id, integration_id, channel, external_peer, status,
             target_department_id, summary, version, created_at, updated_at,
             last_message_at, assignee_id, assigned_at, personal_owner_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, NULL, 1, ?9, ?9, ?10, ?11, ?12, ?13)",
        params![
            &id,
            org,
            &agent,
            integration_id,
            channel,
            peer,
            status,
            department.as_deref(),
            now,
            last_message_at,
            assignee.as_deref(),
            assigned_at,
            personal.as_deref(),
        ],
    )
    .map_err(StoreError::from)?;
    create_case_for_conversation(conn, org, &id, &agent, channel, Some(peer), now)?;
    Ok(id)
}

fn customer_agent_department(
    conn: &Connection,
    org: &str,
    agent: &str,
) -> TransitionOutcome<Option<String>> {
    let row: Option<Option<String>> = conn
        .query_row(
            "SELECT default_department_id FROM agents WHERE org_id = ?1 AND id = ?2",
            params![org, agent],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)?;
    Ok(row.flatten())
}

fn conversation_identity(
    conn: &Connection,
    org: &str,
    conversation: &str,
) -> TransitionOutcome<(Option<String>, String)> {
    let row: Option<(Option<String>, String)> = conn
        .query_row(
            "SELECT personal_owner_id, agent_id FROM conversations
              WHERE org_id = ?1 AND id = ?2",
            params![org, conversation],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(StoreError::from)?;
    row.ok_or_else(|| StoreError::Internal("routed conversation does not exist".to_owned()))
}

fn agent_reserved(conn: &Connection, org: &str, agent: &str) -> TransitionOutcome<bool> {
    conn.query_row(
        "SELECT EXISTS(
            SELECT 1 FROM agents
             WHERE org_id = ?1 AND id = ?2 AND slug IN (?3, ?4)
         )",
        params![org, agent, RESERVED_AGENT_SLUGS[0], RESERVED_AGENT_SLUGS[1]],
        |row| row.get(0),
    )
    .map_err(StoreError::from)
}
