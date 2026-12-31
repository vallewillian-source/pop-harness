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
    AUTO_REOPEN_CHANNELS, CloseSource, ReopenOutcome, ReopenSource, close_conversation_conn,
    reopen_conversation_conn,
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
    status: String,
    agent_id: String,
    reserved: bool,
}

fn is_reserved_slug(slug: Option<&str>) -> bool {
    slug.is_some_and(|slug| RESERVED_AGENT_SLUGS.contains(&slug))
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
    let mut cleanup = false;
    let (conversation_id, personal_owner, agent_id, has_assistant) = match selected {
        Some(selected) => {
            stale = match source {
                RouteSource::Device { occurred_at, .. } => {
                    device_message_is_stale(conn, org, &selected.id, occurred_at)?
                }
                RouteSource::Customer { .. } => false,
            };
            let has_assistant = selected.personal_owner.is_none() && !selected.reserved;
            if stale {
                (
                    selected.id,
                    selected.personal_owner,
                    selected.agent_id,
                    has_assistant,
                )
            } else if selected.status == "closed" {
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
                        cleanup = true;
                        (
                            selected.id,
                            selected.personal_owner,
                            selected.agent_id,
                            has_assistant,
                        )
                    }
                    ReopenOutcome::NotReopened => {
                        created = true;
                        cleanup = true;
                        let (id, personal_owner, agent_id, has_assistant) = create_conversation(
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
                        )?;
                        (id, personal_owner, agent_id, has_assistant)
                    }
                }
            } else {
                (
                    selected.id,
                    selected.personal_owner,
                    selected.agent_id,
                    has_assistant,
                )
            }
        }
        None => {
            created = true;
            cleanup = true;
            let (id, personal_owner, agent_id, has_assistant) = create_conversation(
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
            )?;
            (id, personal_owner, agent_id, has_assistant)
        }
    };
    if cleanup {
        close_competing_conversations(
            conn,
            org,
            integration_id,
            peer,
            &conversation_id,
            personal_owner.as_deref(),
            now,
        )?;
    }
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
    let found = conn
        .query_row(
            "SELECT r.conversation_id, c.personal_owner_id, c.status, c.agent_id,
                    (SELECT a.slug FROM agents a
                      WHERE a.org_id = c.org_id AND a.id = c.agent_id)
               FROM message_channel_refs r
               JOIN conversations c ON c.org_id = r.org_id AND c.id = r.conversation_id
              WHERE r.org_id = ?1 AND r.integration_id = ?2 AND r.external_id = ?3
                AND c.integration_id = ?2 AND c.external_peer = ?4
              LIMIT 1",
            params![org, integration_id, external_id, peer],
            |row| {
                let slug: Option<String> = row.get(4)?;
                Ok(Selected {
                    id: row.get(0)?,
                    personal_owner: row.get(1)?,
                    status: row.get(2)?,
                    agent_id: row.get(3)?,
                    reserved: is_reserved_slug(slug.as_deref()),
                })
            },
        )
        .optional()
        .map_err(StoreError::from)?;
    Ok(found)
}

fn close_competing_conversations(
    conn: &Connection,
    org: &str,
    integration_id: &str,
    peer: &str,
    keep: &str,
    personal_owner: Option<&str>,
    now: i64,
) -> TransitionOutcome<()> {
    let competing: Vec<String> = {
        let mut statement = conn.prepare(
            "SELECT id FROM conversations
              WHERE org_id = ?1 AND integration_id = ?2 AND external_peer = ?3
                AND ((?5 IS NULL AND personal_owner_id IS NULL)
                     OR (?5 IS NOT NULL AND personal_owner_id = ?5))
                AND status IN ('open', 'transferred') AND id <> ?4
              ORDER BY updated_at DESC, id DESC",
        )?;
        let rows = statement.query_map(
            params![org, integration_id, peer, keep, personal_owner],
            |row| row.get::<_, String>(0),
        )?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
    };
    for conversation in competing {
        close_conversation_conn(
            conn,
            org,
            &conversation,
            CloseSource::Superseded { preferred: keep },
            now,
            None,
        )?;
    }
    Ok(())
}

fn last_writer(
    conn: &Connection,
    org: &str,
    integration_id: &str,
    peer: &str,
) -> TransitionOutcome<Option<Selected>> {
    let found = conn
        .query_row(
            "SELECT id, personal_owner_id, status, agent_id,
                    (SELECT a.slug FROM agents a
                      WHERE a.org_id = conversations.org_id AND a.id = conversations.agent_id)
               FROM conversations
              WHERE org_id = ?1 AND integration_id = ?2 AND external_peer = ?3
                AND last_outbound_at IS NOT NULL
              ORDER BY last_outbound_at DESC, updated_at DESC, id DESC
              LIMIT 1",
            params![org, integration_id, peer],
            |row| {
                let slug: Option<String> = row.get(4)?;
                Ok(Selected {
                    id: row.get(0)?,
                    personal_owner: row.get(1)?,
                    status: row.get(2)?,
                    agent_id: row.get(3)?,
                    reserved: is_reserved_slug(slug.as_deref()),
                })
            },
        )
        .optional()
        .map_err(StoreError::from)?;
    Ok(found)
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
        let active = conn
            .query_row(
                "SELECT id, personal_owner_id, status, agent_id,
                        (SELECT a.slug FROM agents a
                          WHERE a.org_id = conversations.org_id
                            AND a.id = conversations.agent_id)
                   FROM conversations
                  WHERE org_id = ?1 AND integration_id = ?2 AND external_peer = ?3
                    AND personal_owner_id = ?4 AND status IN ('open', 'transferred')
                  ORDER BY updated_at DESC, id DESC
                  LIMIT 1",
                params![org, integration_id, peer, owner],
                |row| {
                    let slug: Option<String> = row.get(4)?;
                    Ok(Selected {
                        id: row.get(0)?,
                        personal_owner: row.get(1)?,
                        status: row.get(2)?,
                        agent_id: row.get(3)?,
                        reserved: is_reserved_slug(slug.as_deref()),
                    })
                },
            )
            .optional()
            .map_err(StoreError::from)?;
        if let Some(active) = active {
            return Ok(Some(active));
        }
        let closed = conn
            .query_row(
                "SELECT id, personal_owner_id, status, agent_id,
                        (SELECT a.slug FROM agents a
                          WHERE a.org_id = conversations.org_id
                            AND a.id = conversations.agent_id)
                   FROM conversations
                  WHERE org_id = ?1 AND integration_id = ?2 AND external_peer = ?3
                    AND personal_owner_id = ?4 AND status = 'closed'
                  ORDER BY updated_at DESC, id DESC
                  LIMIT 1",
                params![org, integration_id, peer, owner],
                |row| {
                    let slug: Option<String> = row.get(4)?;
                    Ok(Selected {
                        id: row.get(0)?,
                        personal_owner: row.get(1)?,
                        status: row.get(2)?,
                        agent_id: row.get(3)?,
                        reserved: is_reserved_slug(slug.as_deref()),
                    })
                },
            )
            .optional()
            .map_err(StoreError::from)?;
        return Ok(closed);
    }
    let active = conn
        .query_row(
            "SELECT id, personal_owner_id, status, agent_id,
                    (SELECT a.slug FROM agents a
                      WHERE a.org_id = conversations.org_id AND a.id = conversations.agent_id)
               FROM conversations
              WHERE org_id = ?1 AND integration_id = ?2 AND external_peer = ?3
                AND personal_owner_id IS NULL AND status IN ('open', 'transferred')
              ORDER BY updated_at DESC, id DESC
              LIMIT 1",
            params![org, integration_id, peer],
            |row| {
                let slug: Option<String> = row.get(4)?;
                Ok(Selected {
                    id: row.get(0)?,
                    personal_owner: row.get(1)?,
                    status: row.get(2)?,
                    agent_id: row.get(3)?,
                    reserved: is_reserved_slug(slug.as_deref()),
                })
            },
        )
        .optional()
        .map_err(StoreError::from)?;
    if let Some(active) = active {
        return Ok(Some(active));
    }
    let closed = conn
        .query_row(
            "SELECT id, personal_owner_id, status, agent_id, channel,
                    (SELECT a.slug FROM agents a
                      WHERE a.org_id = conversations.org_id AND a.id = conversations.agent_id)
               FROM conversations
              WHERE org_id = ?1 AND integration_id = ?2 AND external_peer = ?3
                AND personal_owner_id IS NULL AND status = 'closed'
              ORDER BY updated_at DESC, id DESC
              LIMIT 1",
            params![org, integration_id, peer],
            |row| {
                let slug: Option<String> = row.get(5)?;
                Ok((
                    Selected {
                        id: row.get(0)?,
                        personal_owner: row.get(1)?,
                        status: row.get(2)?,
                        agent_id: row.get(3)?,
                        reserved: is_reserved_slug(slug.as_deref()),
                    },
                    row.get::<_, String>(4)?,
                ))
            },
        )
        .optional()
        .map_err(StoreError::from)?;
    if let Some((selected, channel)) = closed
        && selected.agent_id == company_agent
        && AUTO_REOPEN_CHANNELS.contains(&channel.as_str())
    {
        return Ok(Some(selected));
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
) -> TransitionOutcome<(String, Option<String>, String, bool)> {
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
    let has_assistant = personal.is_none() && integration.has_assistant;
    Ok((id, personal, agent, has_assistant))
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
