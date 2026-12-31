use poph_types::{ConversationId, DomainError, IntegrationId, MessageId, OrgId, OutboxId, TurnId};
use rusqlite::types::Value as SqlValue;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use serde_json::json;

use crate::Store;
use crate::admin_integrations::channel_integration_in;
use crate::error::{StoreError, TransitionOutcome};
use crate::model::ConversationStatus;
use crate::repos::agents::ensure_no_assistant_anchor;
use crate::repos::boxes::agent_destination_department;
use crate::repos::cases::create_case_for_conversation;
use crate::repos::column_id;
use crate::repos::contacts::{
    ContactAccess, Params, channel_visible_condition, ensure_active_contact, org_visible_condition,
    origin_visible_condition,
};
use crate::repos::conversations::{ReopenOutcome, ReopenSource, reopen_conversation_conn};
use crate::repos::messages::{HumanMessageInsert, insert_human_message_conn};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartChannelKey {
    pub integration_id: IntegrationId,
    pub external_key: String,
    pub phone: Option<String>,
    pub alias: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartableContact {
    pub id: String,
    pub phone: Option<String>,
    pub channels: Vec<StartChannelKey>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PriorConversation {
    Active(ConversationId),
    Closed(ConversationId),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartedMessage {
    pub conversation_id: ConversationId,
    pub message_id: MessageId,
    pub text: String,
    pub attachments_json: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartConversationOutcome {
    Created {
        conversation_id: ConversationId,
        message_id: MessageId,
    },
    Reopened {
        conversation_id: ConversationId,
        message_id: MessageId,
    },
    Repeated {
        conversation_id: ConversationId,
        message_id: MessageId,
    },
    Conflict,
    ConversationExists {
        conversation_id: ConversationId,
    },
}

pub struct StartConversationRequest<'a> {
    pub integration_id: IntegrationId,
    pub peer: &'a str,
    pub keys: &'a [String],
    pub client_message_id: &'a str,
    pub raw_text: &'a str,
    pub sent_text: &'a str,
    pub author_id: &'a str,
    pub author_name: &'a str,
}

type ChannelContactRow = (String, Option<String>, String, String, Option<String>);
type StartedMessageRow = (MessageId, ConversationId, String, String);

pub struct ConversationStart<'a>(pub(crate) &'a Store);

impl Store {
    pub fn conversation_start(&self) -> ConversationStart<'_> {
        ConversationStart(self)
    }
}

fn phone_value(raw: Option<&str>) -> Option<String> {
    let value = raw?.trim();
    if value.is_empty() || value.contains('@') {
        return None;
    }
    let digits: String = value.chars().filter(char::is_ascii_digit).collect();
    (!digits.is_empty()).then_some(digits)
}

fn normalized_keys(keys: &[String]) -> Vec<String> {
    let mut seen = std::collections::BTreeSet::new();
    let mut output = Vec::new();
    for key in keys {
        let trimmed = key.trim();
        if !trimmed.is_empty() && seen.insert(trimmed.to_owned()) {
            output.push(trimmed.to_owned());
        }
    }
    output
}

fn key_values(
    org: &str,
    integration: &str,
    owner: Option<&str>,
    keys: &[String],
) -> (Vec<SqlValue>, String) {
    let mut values = vec![
        SqlValue::Text(org.to_owned()),
        SqlValue::Text(integration.to_owned()),
        owner
            .map(|value| SqlValue::Text(value.to_owned()))
            .unwrap_or(SqlValue::Null),
    ];
    let placeholders: Vec<String> = keys
        .iter()
        .enumerate()
        .map(|(index, key)| {
            values.push(SqlValue::Text(key.clone()));
            format!("?{}", 4 + index)
        })
        .collect();
    (values, placeholders.join(", "))
}

fn contact_phone(peer: &str, keys: &[String]) -> Option<String> {
    let candidates = std::iter::once(peer).chain(keys.iter().map(String::as_str));
    for candidate in candidates {
        let trimmed = candidate.trim();
        if !trimmed.is_empty()
            && trimmed.chars().all(|character| character.is_ascii_digit())
            && (8..=15).contains(&trimmed.len())
        {
            return Some(trimmed.to_owned());
        }
    }
    None
}

fn integration_owner(
    conn: &Connection,
    org: &str,
    integration: &str,
) -> TransitionOutcome<Option<String>> {
    conn.query_row(
        "SELECT owner_actor_id FROM integrations WHERE org_id = ?1 AND id = ?2",
        params![org, integration],
        |row| row.get(0),
    )
    .optional()
    .map_err(StoreError::from)
    .map(Option::flatten)
}

fn org_contact_for_start(
    conn: &Connection,
    org: &str,
    access: &ContactAccess,
    contact_id: &str,
) -> TransitionOutcome<Option<StartableContact>> {
    let mut params = Params::new();
    let org_mark = params.text(org);
    let id_mark = params.text(contact_id);
    let visible = org_visible_condition("oc", access, &mut params);
    let sql = format!(
        "SELECT oc.id, oc.phone
           FROM org_contacts oc
          WHERE oc.org_id = {org_mark} AND oc.id = {id_mark} AND {visible}"
    );
    let row: Option<(String, Option<String>)> = conn
        .query_row(&sql, params_from_iter(params.values.iter()), |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .optional()
        .map_err(StoreError::from)?;
    let Some((id, contact_phone)) = row else {
        return Ok(None);
    };
    let mut params = Params::new();
    let org_mark = params.text(org);
    let id_mark = params.text(contact_id);
    let visible = origin_visible_condition(access, &mut params);
    let sql = format!(
        "SELECT o.integration_id, o.external_key, cc.phone, cc.alias
           FROM org_contact_origins o
           JOIN integrations i ON i.org_id = o.org_id AND i.id = o.integration_id
           JOIN agents a ON a.org_id = i.org_id AND a.id = i.agent_id
           LEFT JOIN channel_contacts cc
                  ON cc.org_id = o.org_id
                 AND cc.integration_id = o.integration_id
                 AND cc.external_key = o.external_key
          WHERE o.org_id = {org_mark} AND o.org_contact_id = {id_mark} AND {visible}
          ORDER BY o.last_contact_at DESC, o.id"
    );
    let mut statement = conn.prepare(&sql)?;
    let rows = statement.query_map(params_from_iter(params.values.iter()), |row| {
        Ok((
            row.get::<_, Option<String>>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, Option<String>>(3)?,
        ))
    })?;
    let mut channels = Vec::new();
    for row in rows {
        let (integration_raw, external_key, phone, alias) = row?;
        let Some(integration_raw) = integration_raw else {
            continue;
        };
        let integration_id = integration_raw.parse::<IntegrationId>().map_err(|_| {
            StoreError::Internal(format!(
                "malformed integration id `{integration_raw}` on org contact origin"
            ))
        })?;
        channels.push(StartChannelKey {
            integration_id,
            external_key,
            phone: phone_value(phone.as_deref()),
            alias,
        });
    }
    let mut phone = phone_value(contact_phone.as_deref());
    if phone.is_none() {
        phone = channels.iter().find_map(|channel| channel.phone.clone());
    }
    Ok(Some(StartableContact {
        id,
        phone,
        channels,
    }))
}

fn channel_contact_for_start(
    conn: &Connection,
    org: &str,
    access: &ContactAccess,
    contact_id: &str,
) -> TransitionOutcome<Option<StartableContact>> {
    let mut params = Params::new();
    let org_mark = params.text(org);
    let id_mark = params.text(contact_id);
    let visible = channel_visible_condition("i", "a", access, &mut params);
    let sql = format!(
        "SELECT cc.id, cc.phone, cc.integration_id, cc.external_key, cc.alias
           FROM channel_contacts cc
           JOIN integrations i ON i.org_id = cc.org_id AND i.id = cc.integration_id
           JOIN agents a ON a.org_id = i.org_id AND a.id = i.agent_id
          WHERE cc.org_id = {org_mark} AND cc.id = {id_mark} AND {visible}"
    );
    let row: Option<ChannelContactRow> = conn
        .query_row(&sql, params_from_iter(params.values.iter()), |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        })
        .optional()
        .map_err(StoreError::from)?;
    let Some((id, phone, integration_raw, external_key, alias)) = row else {
        return Ok(None);
    };
    let integration_id = integration_raw.parse::<IntegrationId>().map_err(|_| {
        StoreError::Internal(format!(
            "malformed integration id `{integration_raw}` on channel contact"
        ))
    })?;
    let phone = phone_value(phone.as_deref());
    Ok(Some(StartableContact {
        id,
        phone: phone.clone(),
        channels: vec![StartChannelKey {
            integration_id,
            external_key,
            phone,
            alias,
        }],
    }))
}

fn find_active_conversation_conn(
    conn: &Connection,
    org: &str,
    integration: &str,
    keys: &[String],
    owner: Option<&str>,
) -> TransitionOutcome<Option<ConversationId>> {
    if keys.is_empty() {
        return Ok(None);
    }
    let (values, placeholders) = key_values(org, integration, owner, keys);
    let sql = format!(
        "SELECT id FROM conversations
          WHERE org_id = ?1 AND integration_id = ?2 AND personal_owner_id IS ?3
            AND external_peer IN ({placeholders})
            AND channel <> 'internal' AND status IN ('open', 'transferred')
          ORDER BY updated_at DESC, id DESC LIMIT 1"
    );
    let found = conn
        .query_row(&sql, params_from_iter(values.iter()), |row| {
            column_id::<ConversationId>(row, 0)
        })
        .optional()
        .map_err(StoreError::from)?;
    Ok(found)
}

fn find_closed_conversation_conn(
    conn: &Connection,
    org: &str,
    integration: &str,
    keys: &[String],
    owner: Option<&str>,
) -> TransitionOutcome<Option<ConversationId>> {
    if keys.is_empty() {
        return Ok(None);
    }
    let (values, placeholders) = key_values(org, integration, owner, keys);
    let sql = format!(
        "SELECT id FROM conversations
          WHERE org_id = ?1 AND integration_id = ?2 AND personal_owner_id IS ?3
            AND external_peer IN ({placeholders})
            AND channel <> 'internal' AND status = 'closed'
          ORDER BY updated_at DESC, id DESC LIMIT 1"
    );
    let found = conn
        .query_row(&sql, params_from_iter(values.iter()), |row| {
            column_id::<ConversationId>(row, 0)
        })
        .optional()
        .map_err(StoreError::from)?;
    Ok(found)
}

fn find_started_message_conn(
    conn: &Connection,
    org: &str,
    integration: &str,
    keys: &[String],
    client_message_id: &str,
) -> TransitionOutcome<Option<StartedMessage>> {
    if keys.is_empty() {
        return Ok(None);
    }
    let mut values = vec![
        SqlValue::Text(org.to_owned()),
        SqlValue::Text(integration.to_owned()),
        SqlValue::Text(client_message_id.to_owned()),
    ];
    let placeholders: Vec<String> = keys
        .iter()
        .enumerate()
        .map(|(index, key)| {
            values.push(SqlValue::Text(key.clone()));
            format!("?{}", 4 + index)
        })
        .collect();
    let sql = format!(
        "SELECT m.id, m.conversation_id, m.text, m.attachments_json
           FROM messages m
           JOIN conversations c ON c.org_id = m.org_id AND c.id = m.conversation_id
           JOIN integrations i ON i.org_id = c.org_id AND i.id = c.integration_id
          WHERE m.org_id = ?1 AND c.integration_id = ?2 AND m.external_id = ?3
            AND m.direction = 'out' AND m.origin = 'human' AND c.channel <> 'internal'
            AND ((i.owner_actor_id IS NULL AND c.personal_owner_id IS NULL)
                 OR (i.owner_actor_id IS NOT NULL AND c.personal_owner_id = i.owner_actor_id))
            AND c.external_peer IN ({})
          ORDER BY m.created_at DESC, m.id DESC LIMIT 1",
        placeholders.join(", ")
    );
    let row: Option<StartedMessageRow> = conn
        .query_row(&sql, params_from_iter(values.iter()), |row| {
            Ok((
                column_id::<MessageId>(row, 0)?,
                column_id::<ConversationId>(row, 1)?,
                row.get(2)?,
                row.get(3)?,
            ))
        })
        .optional()
        .map_err(StoreError::from)?;
    Ok(row.map(
        |(message_id, conversation_id, text, attachments_json)| StartedMessage {
            conversation_id,
            message_id,
            text,
            attachments_json,
        },
    ))
}

impl ConversationStart<'_> {
    pub fn contact_for_start(
        &self,
        org: OrgId,
        access: &ContactAccess,
        contact_id: &str,
    ) -> TransitionOutcome<Option<StartableContact>> {
        let text_org = org.to_string();
        let contact_id = contact_id.to_owned();
        let access = access.clone();
        self.0.read(move |conn| {
            if let Some(contact) = org_contact_for_start(conn, &text_org, &access, &contact_id)? {
                return Ok(Some(contact));
            }
            channel_contact_for_start(conn, &text_org, &access, &contact_id)
        })
    }

    pub fn prior_conversation(
        &self,
        org: OrgId,
        integration: IntegrationId,
        keys: &[String],
    ) -> TransitionOutcome<Option<PriorConversation>> {
        let text_org = org.to_string();
        let text_integration = integration.to_string();
        let keys = normalized_keys(keys);
        self.0.read(move |conn| {
            let owner = integration_owner(conn, &text_org, &text_integration)?;
            if let Some(id) = find_active_conversation_conn(
                conn,
                &text_org,
                &text_integration,
                &keys,
                owner.as_deref(),
            )? {
                return Ok(Some(PriorConversation::Active(id)));
            }
            if let Some(id) = find_closed_conversation_conn(
                conn,
                &text_org,
                &text_integration,
                &keys,
                owner.as_deref(),
            )? {
                return Ok(Some(PriorConversation::Closed(id)));
            }
            Ok(None)
        })
    }

    pub fn repeated_start(
        &self,
        org: OrgId,
        integration: IntegrationId,
        keys: &[String],
        client_message_id: &str,
    ) -> TransitionOutcome<Option<StartedMessage>> {
        let text_org = org.to_string();
        let text_integration = integration.to_string();
        let keys = normalized_keys(keys);
        let client_message_id = client_message_id.to_owned();
        self.0.read(move |conn| {
            find_started_message_conn(
                conn,
                &text_org,
                &text_integration,
                &keys,
                &client_message_id,
            )
        })
    }

    pub fn start(
        &self,
        org: OrgId,
        request: StartConversationRequest<'_>,
    ) -> TransitionOutcome<StartConversationOutcome> {
        let text_org = org.to_string();
        let integration = request.integration_id;
        let text_integration = integration.to_string();
        let peer = request.peer.to_owned();
        let keys = normalized_keys(request.keys);
        let client_message_id = request.client_message_id.to_owned();
        let raw_text = request.raw_text.to_owned();
        let sent_text = request.sent_text.to_owned();
        let author_id = request.author_id.to_owned();
        let author_name = request.author_name.to_owned();
        let now = self.0.now();
        let message_id = MessageId::generate();
        let output_id = OutboxId::generate();
        let turn_id = TurnId::generate();
        self.0.write(move |conn| {
            let Some(channel) =
                channel_integration_in(conn, &text_org, &text_integration, integration)?
            else {
                return Err(StoreError::Domain(DomainError::NotFound {
                    entity: "integration",
                    id: text_integration,
                }));
            };
            let line_owner = channel.owner_actor_id.clone();
            if let Some(owner) = line_owner.as_deref()
                && owner != author_id
            {
                return Err(StoreError::Domain(DomainError::NotFound {
                    entity: "integration",
                    id: text_integration,
                }));
            }
            if let Some(found) = find_started_message_conn(
                conn,
                &text_org,
                &text_integration,
                &keys,
                &client_message_id,
            )? {
                if found.text == raw_text && found.attachments_json == "[]" {
                    return Ok(StartConversationOutcome::Repeated {
                        conversation_id: found.conversation_id,
                        message_id: found.message_id,
                    });
                }
                return Ok(StartConversationOutcome::Conflict);
            }
            if let Some(conversation_id) = find_active_conversation_conn(
                conn,
                &text_org,
                &text_integration,
                &keys,
                line_owner.as_deref(),
            )? {
                return Ok(StartConversationOutcome::ConversationExists { conversation_id });
            }
            let phone = contact_phone(&peer, &keys);
            ensure_active_contact(
                conn,
                &text_org,
                &text_integration,
                &peer,
                phone.as_deref(),
                now,
            )?;
            if let Some(closed_id) = find_closed_conversation_conn(
                conn,
                &text_org,
                &text_integration,
                &keys,
                line_owner.as_deref(),
            )? {
                let message_text = message_id.to_string();
                let outcome = reopen_conversation_conn(
                    conn,
                    &text_org,
                    &closed_id.to_string(),
                    ReopenSource::Human {
                        actor: &author_id,
                        message_id: Some(&message_text),
                    },
                    now,
                    false,
                )?;
                if let ReopenOutcome::Reopened { .. } = outcome {
                    let content_json = json!({ "text": sent_text }).to_string();
                    let recording = insert_human_message_conn(
                        conn,
                        HumanMessageInsert {
                            org,
                            conversation: closed_id,
                            message_id,
                            output_id,
                            turn_id,
                            event: &client_message_id,
                            raw_text: &raw_text,
                            audit_actor: &author_id,
                            author_id: Some(&author_id),
                            author_name: &author_name,
                            output_kind: "text",
                            content_json: &content_json,
                            attachments_json: "[]",
                            attachment: None,
                            now,
                            situation: ConversationStatus::Closed,
                            just_transferred: false,
                            reopened: true,
                        },
                    )?;
                    return Ok(StartConversationOutcome::Reopened {
                        conversation_id: closed_id,
                        message_id: recording.message.id,
                    });
                }
            }
            let agent = if channel.has_assistant {
                channel.agent_id.to_string()
            } else {
                ensure_no_assistant_anchor(conn, &text_org, now)?
            };
            let mut department = if line_owner.is_some() {
                None
            } else {
                agent_destination_department(conn, &text_org, &agent)?
            };
            if department.is_none()
                && line_owner.is_none()
                && !channel.has_assistant
                && let Some(department_id) = channel.department_id
            {
                let active: bool = conn
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM departments
                                        WHERE org_id = ?1 AND id = ?2 AND status = 'active')",
                        params![&text_org, department_id.to_string()],
                        |row| row.get(0),
                    )
                    .map_err(StoreError::from)?;
                if active {
                    department = Some(department_id.to_string());
                }
            }
            let conversation_id = ConversationId::generate();
            let conversation_text = conversation_id.to_string();
            conn.execute(
                "INSERT INTO conversations
                    (id, org_id, agent_id, integration_id, channel, external_peer, status,
                     target_department_id, summary, version, created_at, updated_at,
                     last_message_at, assignee_id, assigned_at, personal_owner_id,
                     assistant_after_first_message)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'transferred', ?7, NULL, 1, ?8, ?8, ?8, ?9, ?8, ?10, 0)",
                params![
                    &conversation_text,
                    &text_org,
                    &agent,
                    &text_integration,
                    &channel.kind,
                    &peer,
                    department.as_deref(),
                    now,
                    &author_id,
                    line_owner.as_deref(),
                ],
            )
            .map_err(StoreError::from)?;
            create_case_for_conversation(
                conn,
                &text_org,
                &conversation_text,
                &agent,
                &channel.kind,
                Some(&peer),
                now,
            )?;
            let content_json = json!({ "text": sent_text }).to_string();
            let recording = insert_human_message_conn(
                conn,
                HumanMessageInsert {
                    org,
                    conversation: conversation_id,
                    message_id,
                    output_id,
                    turn_id,
                    event: &client_message_id,
                    raw_text: &raw_text,
                    audit_actor: &author_id,
                    author_id: Some(&author_id),
                    author_name: &author_name,
                    output_kind: "text",
                    content_json: &content_json,
                    attachments_json: "[]",
                    attachment: None,
                    now,
                    situation: ConversationStatus::Transferred,
                    just_transferred: false,
                    reopened: false,
                },
            )?;
            Ok(StartConversationOutcome::Created {
                conversation_id,
                message_id: recording.message.id,
            })
        })
    }
}
