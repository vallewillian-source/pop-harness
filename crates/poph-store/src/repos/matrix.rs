use std::collections::HashMap;

use poph_types::{ConversationId, DepartmentId, DomainError, MessageId, OrgId, OutboxId};
use rusqlite::{Connection, OptionalExtension, params};

use crate::Store;
use crate::error::{StoreError, TransitionOutcome};
use crate::model::ConversationStatus;
use crate::repos::{LIMIT_NAME_CLIENT, column_id, column_u32, column_u64};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateRoom {
    Creating,
    Ready,
}

impl StateRoom {
    pub fn as_text(self) -> &'static str {
        match self {
            StateRoom::Creating => "creating",
            StateRoom::Ready => "ready",
        }
    }

    fn from_text(value: &str) -> rusqlite::Result<Self> {
        match value {
            "creating" => Ok(StateRoom::Creating),
            "ready" => Ok(StateRoom::Ready),
            another => Err(rusqlite::Error::FromSqlConversionFailure(
                0,
                rusqlite::types::Type::Text,
                Box::new(std::io::Error::other(format!(
                    "unknown Matrix room state in the database: `{another}`"
                ))),
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpaceOrigin {
    Automatic,
    Linked,
}

impl SpaceOrigin {
    pub fn as_text(self) -> &'static str {
        match self {
            SpaceOrigin::Automatic => "auto",
            SpaceOrigin::Linked => "linked",
        }
    }

    fn from_text(value: &str) -> rusqlite::Result<Self> {
        match value {
            "auto" => Ok(SpaceOrigin::Automatic),
            "linked" => Ok(SpaceOrigin::Linked),
            another => Err(rusqlite::Error::FromSqlConversionFailure(
                0,
                rusqlite::types::Type::Text,
                Box::new(std::io::Error::other(format!(
                    "unknown Matrix space origin in the database: `{another}`"
                ))),
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateMatrixOrg {
    pub org_id: OrgId,
    pub linked: bool,
    pub linked_at: Option<i64>,
    pub updated_at: i64,
}

impl StateMatrixOrg {
    fn switched_off(org: OrgId) -> Self {
        Self {
            org_id: org,
            linked: false,
            linked_at: None,
            updated_at: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomMatrix {
    pub conversation: ConversationId,
    pub org_id: OrgId,
    pub room_id: String,
    pub space: Option<String>,
    pub last_status: Option<ConversationStatus>,
    pub name_client_mirrored: Option<String>,
    pub state: StateRoom,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpaceMatrix {
    pub id: uuid::Uuid,
    pub org_id: OrgId,
    pub department: DepartmentId,
    pub room_id: String,
    pub alias: String,
    pub origin: SpaceOrigin,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SpaceDisabled {
    pub removed: bool,
    pub rooms_forgotten: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DelayMatrix {
    pub pending: u64,
    pub oldest_at: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CursorConversations {
    pub updated_at: i64,
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CursorsMatrix {
    pub org_id: OrgId,
    pub messages: u64,
    pub message_ids: String,
    pub conversations: CursorConversations,
    pub version: u64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailureMatrix {
    pub id: uuid::Uuid,
    pub org_id: OrgId,
    pub message_id: MessageId,
    pub reason: String,
    pub attempts: u32,
    pub created_at: i64,
    pub updated_at: i64,
}

pub const LIMIT_REASON_FAILURE: usize = 64;

pub const LIMIT_FAILURES: u32 = 200;

pub struct Matrix<'a>(pub(crate) &'a Store);

impl Matrix<'_> {
    pub fn enable(&self, org: OrgId) -> TransitionOutcome<StateMatrixOrg> {
        let now = self.0.now();
        let text_org = org.to_string();
        self.0.write(move |conn| {
            conn.execute(
                "INSERT INTO matrix_orgs (org_id, enabled, enabled_at, updated_at)
                 VALUES (?1, 1, ?2, ?2)
                 ON CONFLICT (org_id) DO UPDATE SET
                     enabled = 1,
                     enabled_at = excluded.enabled_at,
                     updated_at = excluded.updated_at
                 WHERE matrix_orgs.enabled = 0",
                params![text_org, now],
            )
            .map(|_| ())
            .map_err(|error| StoreError::from_write("org", error))
        })?;
        self.state(org)
    }

    pub fn disable(&self, org: OrgId) -> TransitionOutcome<StateMatrixOrg> {
        let now = self.0.now();
        let text_org = org.to_string();
        self.0.write(move |conn| {
            conn.execute(
                "INSERT INTO matrix_orgs (org_id, enabled, enabled_at, updated_at)
                 VALUES (?1, 0, NULL, ?2)
                 ON CONFLICT (org_id) DO UPDATE SET
                     enabled = 0,
                     updated_at = excluded.updated_at
                 WHERE matrix_orgs.enabled = 1",
                params![text_org, now],
            )
            .map(|_| ())
            .map_err(|error| StoreError::from_write("org", error))
        })?;
        self.state(org)
    }

    pub fn state(&self, org: OrgId) -> TransitionOutcome<StateMatrixOrg> {
        let text_org = org.to_string();
        let located = self.0.read(move |conn| {
            conn.query_row(
                "SELECT org_id, enabled, enabled_at, updated_at FROM matrix_orgs WHERE org_id = ?1",
                params![text_org],
                org_state_row,
            )
            .optional()
            .map_err(StoreError::from)
        })?;
        Ok(located.unwrap_or_else(|| StateMatrixOrg::switched_off(org)))
    }

    pub fn linked_orgs(&self) -> TransitionOutcome<Vec<StateMatrixOrg>> {
        self.0.read(|conn| {
            let mut statement = conn.prepare(
                "SELECT org_id, enabled, enabled_at, updated_at FROM matrix_orgs
                  WHERE enabled = 1 ORDER BY org_id",
            )?;
            let rows = statement.query_map([], org_state_row)?;
            let mut orgs = Vec::new();
            for row in rows {
                orgs.push(row?);
            }
            Ok(orgs)
        })
    }

    pub fn ensure_room(
        &self,
        org: OrgId,
        conversation: ConversationId,
        room_id: &str,
        space: Option<&str>,
    ) -> TransitionOutcome<RoomMatrix> {
        require_text("room", "room_id", room_id, 255)?;
        if let Some(space) = space {
            require_text("space", "space_room_id", space, 255)?;
        }
        let now = self.0.now();
        let text_org = org.to_string();
        let text_conversation = conversation.to_string();
        let room = room_id.to_owned();
        let space = space.map(str::to_owned);
        let stored = self.0.write(move |conn| {
            let fem_owner: Option<String> = conn
                .query_row(
                    "SELECT conversation_id FROM matrix_rooms WHERE room_id = ?1",
                    params![room],
                    |row| row.get(0),
                )
                .optional()
                .map_err(StoreError::from)?;
            if let Some(fem_owner) = fem_owner.filter(|fem_owner| *fem_owner != text_conversation) {
                return Err(StoreError::Domain(DomainError::Conflict {
                    entity: "Matrix room",
                    id: room.clone(),
                    reason: format!("this room is already linked to conversation {fem_owner}"),
                }));
            }
            conn.execute(
                "INSERT INTO matrix_rooms
                    (conversation_id, org_id, room_id, space_room_id, state, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, 'creating', ?5, ?5)
                 ON CONFLICT (conversation_id) DO NOTHING",
                params![text_conversation, text_org, room, space, now],
            )
            .map_err(|error| StoreError::from_write("room", error))?;
            room_at(conn, &text_org, &text_conversation)
        })?;
        stored.ok_or_else(|| room_missing(&conversation.to_string()))
    }

    pub fn mark_room_ready(
        &self,
        org: OrgId,
        conversation: ConversationId,
    ) -> TransitionOutcome<RoomMatrix> {
        self.mark_room_ready_with_name(org, conversation, None)
    }

    pub fn mark_room_ready_with_name(
        &self,
        org: OrgId,
        conversation: ConversationId,
        name_mirrored: Option<&str>,
    ) -> TransitionOutcome<RoomMatrix> {
        if let Some(name) = name_mirrored {
            require_text(
                "client name",
                "client_name_mirrored",
                name,
                LIMIT_NAME_CLIENT,
            )?;
        }
        let now = self.0.now();
        let text_org = org.to_string();
        let text_conversation = conversation.to_string();
        let name = name_mirrored.map(str::to_owned);
        let stored = self.0.write(move |conn| {
            conn.execute(
                "UPDATE matrix_rooms SET state = 'ready', client_name_mirrored = ?3, updated_at = ?4
                  WHERE org_id = ?1 AND conversation_id = ?2 AND state = 'creating'",
                params![text_org, text_conversation, name, now],
            )
            .map_err(|error| StoreError::from_write("room", error))?;
            room_at(conn, &text_org, &text_conversation)
        })?;
        stored.ok_or_else(|| room_missing(&conversation.to_string()))
    }

    pub fn set_mirrored_customer_name(
        &self,
        org: OrgId,
        conversation: ConversationId,
        name: &str,
    ) -> TransitionOutcome<RoomMatrix> {
        require_text(
            "client name",
            "client_name_mirrored",
            name,
            LIMIT_NAME_CLIENT,
        )?;
        let now = self.0.now();
        let text_org = org.to_string();
        let text_conversation = conversation.to_string();
        let name = name.to_owned();
        let stored = self.0.write(move |conn| {
            conn.execute(
                "UPDATE matrix_rooms SET client_name_mirrored = ?3, updated_at = ?4
                  WHERE org_id = ?1 AND conversation_id = ?2 AND client_name_mirrored IS NOT ?3",
                params![text_org, text_conversation, name, now],
            )
            .map_err(|error| StoreError::from_write("room name", error))?;
            room_at(conn, &text_org, &text_conversation)
        })?;
        stored.ok_or_else(|| room_missing(&conversation.to_string()))
    }

    pub fn room(
        &self,
        org: OrgId,
        conversation: ConversationId,
    ) -> TransitionOutcome<Option<RoomMatrix>> {
        let text_org = org.to_string();
        let text_conversation = conversation.to_string();
        self.0
            .read(move |conn| room_at(conn, &text_org, &text_conversation))
    }

    pub fn rooms_ready(
        &self,
        org: OrgId,
        conversations: &[ConversationId],
    ) -> TransitionOutcome<HashMap<ConversationId, String>> {
        if conversations.is_empty() {
            return Ok(HashMap::new());
        }
        let text_org = org.to_string();
        let list = serde_json::to_string(
            &conversations
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
        )
        .unwrap_or_else(|_| "[]".to_owned());
        self.0.read(move |conn| {
            let mut statement = conn.prepare(
                "SELECT conversation_id, room_id FROM matrix_rooms
                  WHERE org_id = ?1 AND state = 'ready'
                    AND conversation_id IN (SELECT value FROM json_each(?2))",
            )?;
            let rows = statement.query_map(params![text_org, list], |row| {
                Ok((
                    column_id::<ConversationId>(row, 0)?,
                    row.get::<_, String>(1)?,
                ))
            })?;
            let mut rooms = HashMap::new();
            for row in rows {
                let (conversation, room) = row?;
                rooms.insert(conversation, room);
            }
            Ok(rooms)
        })
    }

    pub fn room_by_room_id(
        &self,
        org: OrgId,
        room_id: &str,
    ) -> TransitionOutcome<Option<RoomMatrix>> {
        let text_org = org.to_string();
        let room = room_id.to_owned();
        self.0.read(move |conn| {
            conn.query_row(
                &format!(
                    "SELECT {COLUMNS_ROOM} FROM matrix_rooms WHERE org_id = ?1 AND room_id = ?2"
                ),
                params![text_org, room],
                room_row,
            )
            .optional()
            .map_err(StoreError::from)
        })
    }

    pub fn define_last_status(
        &self,
        org: OrgId,
        conversation: ConversationId,
        status: ConversationStatus,
    ) -> TransitionOutcome<RoomMatrix> {
        let now = self.0.now();
        let text_org = org.to_string();
        let text_conversation = conversation.to_string();
        let stored = self.0.write(move |conn| {
            conn.execute(
                "UPDATE matrix_rooms SET last_status = ?3, updated_at = ?4
                  WHERE org_id = ?1 AND conversation_id = ?2",
                params![text_org, text_conversation, status.as_text(), now],
            )
            .map_err(|error| StoreError::from_write("room", error))?;
            room_at(conn, &text_org, &text_conversation)
        })?;
        stored.ok_or_else(|| room_missing(&conversation.to_string()))
    }

    pub fn set_space_of_room(
        &self,
        org: OrgId,
        conversation: ConversationId,
        space: Option<&str>,
    ) -> TransitionOutcome<RoomMatrix> {
        if let Some(space) = space {
            require_text("space", "space_room_id", space, 255)?;
        }
        let now = self.0.now();
        let text_org = org.to_string();
        let text_conversation = conversation.to_string();
        let space = space.map(str::to_owned);
        let stored = self.0.write(move |conn| {
            conn.execute(
                "UPDATE matrix_rooms SET space_room_id = ?3, updated_at = ?4
                  WHERE org_id = ?1 AND conversation_id = ?2 AND space_room_id IS NOT ?3",
                params![text_org, text_conversation, space, now],
            )
            .map_err(|error| StoreError::from_write("room space", error))?;
            room_at(conn, &text_org, &text_conversation)
        })?;
        stored.ok_or_else(|| room_missing(&conversation.to_string()))
    }

    pub fn ensure_space(
        &self,
        org: OrgId,
        department: DepartmentId,
        room_id: &str,
        alias: &str,
        origin: SpaceOrigin,
    ) -> TransitionOutcome<SpaceMatrix> {
        require_text("space", "space_room_id", room_id, 255)?;
        require_text("space", "alias", alias, 255)?;
        let now = self.0.now();
        let text_org = org.to_string();
        let text_department = department.to_string();
        let room = room_id.to_owned();
        let alias = alias.to_owned();
        let recorded = self.0.write(move |conn| {
            let owner: Option<String> = conn
                .query_row(
                    "SELECT department_id FROM matrix_spaces
                      WHERE org_id = ?1 AND (space_room_id = ?2 OR alias = ?3)",
                    params![text_org, room, alias],
                    |row| row.get(0),
                )
                .optional()
                .map_err(StoreError::from)?;
            if let Some(owner) = owner.filter(|owner| *owner != text_department) {
                return Err(StoreError::Domain(DomainError::Conflict {
                    entity: "Matrix space",
                    id: room.clone(),
                    reason: format!("this space is already linked to department {owner}"),
                }));
            }
            conn.execute(
                "INSERT INTO matrix_spaces
                    (id, org_id, department_id, space_room_id, alias, origin, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)
                 ON CONFLICT (org_id, department_id) DO NOTHING",
                params![
                    uuid::Uuid::now_v7().to_string(),
                    text_org,
                    text_department,
                    room,
                    alias,
                    origin.as_text(),
                    now
                ],
            )
            .map_err(|error| StoreError::from_write("space", error))?;
            space_at(conn, &text_org, &text_department)
        })?;
        recorded.ok_or_else(|| {
            StoreError::Domain(DomainError::NotFound {
                entity: "Matrix space",
                id: department.to_string(),
            })
        })
    }

    pub fn space(
        &self,
        org: OrgId,
        department: DepartmentId,
    ) -> TransitionOutcome<Option<SpaceMatrix>> {
        let text_org = org.to_string();
        let text_department = department.to_string();
        self.0
            .read(move |conn| space_at(conn, &text_org, &text_department))
    }

    pub fn list_spaces(&self, org: OrgId) -> TransitionOutcome<Vec<SpaceMatrix>> {
        let text_org = org.to_string();
        self.0.read(move |conn| {
            let mut statement = conn.prepare(&format!(
                "SELECT {COLUMNS_SPACE} FROM matrix_spaces WHERE org_id = ?1 ORDER BY id"
            ))?;
            let rows = statement.query_map(params![text_org], space_row)?;
            let mut spaces = Vec::new();
            for row in rows {
                spaces.push(row?);
            }
            Ok(spaces)
        })
    }

    pub fn disable_space(
        &self,
        org: OrgId,
        department: DepartmentId,
    ) -> TransitionOutcome<SpaceDisabled> {
        let now = self.0.now();
        let text_org = org.to_string();
        let text_department = department.to_string();
        self.0.write(move |conn| {
            let recorded: Option<String> = conn
                .query_row(
                    "SELECT space_room_id FROM matrix_spaces
                      WHERE org_id = ?1 AND department_id = ?2",
                    params![text_org, text_department],
                    |row| row.get(0),
                )
                .optional()
                .map_err(StoreError::from)?;
            let Some(space) = recorded else {
                return Ok(SpaceDisabled::default());
            };
            conn.execute(
                "DELETE FROM matrix_spaces WHERE org_id = ?1 AND department_id = ?2",
                params![text_org, text_department],
            )
            .map_err(|error| StoreError::from_write("space", error))?;
            let esquecidas = conn
                .execute(
                    "UPDATE matrix_rooms SET space_room_id = NULL, updated_at = ?3
                      WHERE org_id = ?1 AND space_room_id = ?2",
                    params![text_org, space, now],
                )
                .map_err(|error| StoreError::from_write("room space", error))?;
            Ok(SpaceDisabled {
                removed: true,
                rooms_forgotten: u64::try_from(esquecidas).unwrap_or(u64::MAX),
            })
        })
    }

    pub fn read_cursors(&self, org: OrgId) -> TransitionOutcome<CursorsMatrix> {
        let text_org = org.to_string();
        let located = self.0.read(move |conn| cursors_at(conn, &text_org))?;
        Ok(located.unwrap_or_else(|| CursorsMatrix {
            org_id: org,
            messages: 0,
            message_ids: String::new(),
            conversations: CursorConversations::default(),
            version: 0,
            updated_at: 0,
        }))
    }

    pub fn delay_of_messages(&self, org: OrgId, cursor: u64) -> TransitionOutcome<DelayMatrix> {
        let text_org = org.to_string();
        let cursor = i64::try_from(cursor).unwrap_or(i64::MAX);
        self.0.read(move |conn| {
            conn.query_row(
                "SELECT count(*), min(created_at) FROM messages
                  WHERE org_id = ?1 AND rowid > ?2 AND role IN ('user', 'assistant')",
                params![text_org, cursor],
                |row| {
                    Ok(DelayMatrix {
                        pending: column_u64(row, 0)?,
                        oldest_at: row.get::<_, Option<i64>>(1)?,
                    })
                },
            )
            .map_err(StoreError::from)
        })
    }

    pub fn advance_messages(&self, org: OrgId, rowid: u64) -> TransitionOutcome<CursorsMatrix> {
        if rowid > i64::MAX as u64 {
            return Err(StoreError::Domain(DomainError::Validation {
                field: "messages_cursor",
                reason: "message cursor out of range".to_owned(),
            }));
        }
        let now = self.0.now();
        let text_org = org.to_string();
        let cursor = rowid as i64;
        self.0.write(move |conn| {
            conn.execute(
                "INSERT INTO matrix_state (org_id, messages_cursor, updated_at)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT (org_id) DO UPDATE SET
                     messages_cursor = excluded.messages_cursor,
                     version = matrix_state.version + 1,
                     updated_at = excluded.updated_at
                 WHERE matrix_state.messages_cursor < excluded.messages_cursor",
                params![text_org, cursor, now],
            )
            .map(|_| ())
            .map_err(|error| StoreError::from_write("messages_cursor", error))
        })?;
        self.read_cursors(org)
    }

    pub fn advance_messages_with_id(
        &self,
        org: OrgId,
        rowid: u64,
        message: &str,
    ) -> TransitionOutcome<CursorsMatrix> {
        if rowid > i64::MAX as u64 {
            return Err(StoreError::Domain(DomainError::Validation {
                field: "messages_cursor",
                reason: "message cursor out of range".to_owned(),
            }));
        }
        let now = self.0.now();
        let text_org = org.to_string();
        let cursor = rowid as i64;
        let id = message.to_owned();
        self.0.write(move |conn| {
            conn.execute(
                "INSERT INTO matrix_state (org_id, messages_cursor, messages_cursor_id, updated_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (org_id) DO UPDATE SET
                     messages_cursor = excluded.messages_cursor,
                     messages_cursor_id = excluded.messages_cursor_id,
                     version = matrix_state.version + 1,
                     updated_at = excluded.updated_at
                 WHERE matrix_state.messages_cursor < excluded.messages_cursor",
                params![text_org, cursor, id, now],
            )
            .map(|_| ())
            .map_err(|error| StoreError::from_write("messages_cursor", error))
        })?;
        self.read_cursors(org)
    }

    pub fn rewind_cursor_messages(
        &self,
        org: OrgId,
        rowid: u64,
        message: &str,
    ) -> TransitionOutcome<CursorsMatrix> {
        if rowid > i64::MAX as u64 {
            return Err(StoreError::Domain(DomainError::Validation {
                field: "messages_cursor",
                reason: "message cursor out of range".to_owned(),
            }));
        }
        let now = self.0.now();
        let text_org = org.to_string();
        let cursor = rowid as i64;
        let id = message.to_owned();
        self.0.write(move |conn| {
            conn.execute(
                "INSERT INTO matrix_state (org_id, messages_cursor, messages_cursor_id, updated_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (org_id) DO UPDATE SET
                     messages_cursor = excluded.messages_cursor,
                     messages_cursor_id = excluded.messages_cursor_id,
                     version = matrix_state.version + 1,
                     updated_at = excluded.updated_at",
                params![text_org, cursor, id, now],
            )
            .map(|_| ())
            .map_err(|error| StoreError::from_write("messages_cursor", error))
        })?;
        self.read_cursors(org)
    }

    pub fn advance_conversations(
        &self,
        org: OrgId,
        updated_at: i64,
        id: &str,
    ) -> TransitionOutcome<CursorsMatrix> {
        if updated_at < 0 {
            return Err(StoreError::Domain(DomainError::Validation {
                field: "conversations_cursor_at",
                reason: "conversation cursor instant cannot be negative".to_owned(),
            }));
        }
        let now = self.0.now();
        let text_org = org.to_string();
        let conversation = id.to_owned();
        self.0.write(move |conn| {
            conn.execute(
                "INSERT INTO matrix_state
                    (org_id, conversations_cursor_at, conversations_cursor_id, updated_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (org_id) DO UPDATE SET
                     conversations_cursor_at = excluded.conversations_cursor_at,
                     conversations_cursor_id = excluded.conversations_cursor_id,
                     version = matrix_state.version + 1,
                     updated_at = excluded.updated_at
                 WHERE matrix_state.conversations_cursor_at < excluded.conversations_cursor_at
                    OR (matrix_state.conversations_cursor_at = excluded.conversations_cursor_at
                        AND matrix_state.conversations_cursor_id < excluded.conversations_cursor_id)",
                params![text_org, updated_at, conversation, now],
            )
            .map(|_| ())
            .map_err(|error| StoreError::from_write("conversations_cursor_at", error))
        })?;
        self.read_cursors(org)
    }

    pub fn register_failure(
        &self,
        org: OrgId,
        message: MessageId,
        reason: &str,
        attempts: u32,
    ) -> TransitionOutcome<FailureMatrix> {
        require_text("reason", "reason", reason, LIMIT_REASON_FAILURE)?;
        let now = self.0.now();
        let text_org = org.to_string();
        let text_message = message.to_string();
        let code = reason.to_owned();
        let attempts = i64::from(attempts.max(1));
        let stored = self.0.write(move |conn| {
            conn.execute(
                "INSERT INTO matrix_failures
                    (id, org_id, message_id, reason, attempts, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)
                 ON CONFLICT (org_id, message_id) DO UPDATE SET
                     reason = excluded.reason,
                     attempts = excluded.attempts,
                     updated_at = excluded.updated_at",
                params![
                    uuid::Uuid::now_v7().to_string(),
                    text_org,
                    text_message,
                    code,
                    attempts,
                    now
                ],
            )
            .map_err(|error| StoreError::from_write("reason", error))?;
            failure_at(conn, &text_org, &text_message)
        })?;
        stored.ok_or_else(|| {
            StoreError::Domain(DomainError::NotFound {
                entity: "Matrix failure",
                id: message.to_string(),
            })
        })
    }

    pub fn count_failures(&self, org: OrgId) -> TransitionOutcome<u64> {
        let text_org = org.to_string();
        self.0.read(move |conn| {
            conn.query_row(
                "SELECT count(*) FROM matrix_failures WHERE org_id = ?1",
                params![text_org],
                |row| column_u64(row, 0),
            )
            .map_err(StoreError::from)
        })
    }

    pub fn list_failures(&self, org: OrgId, limit: u32) -> TransitionOutcome<Vec<FailureMatrix>> {
        let text_org = org.to_string();
        let limit = i64::from(limit.clamp(1, LIMIT_FAILURES));
        self.0.read(move |conn| {
            let mut statement = conn.prepare(&format!(
                "SELECT {COLUMNS_FAILURE} FROM matrix_failures WHERE org_id = ?1
                  ORDER BY updated_at DESC, message_id LIMIT ?2"
            ))?;
            let rows = statement.query_map(params![text_org, limit], failure_row)?;
            let mut failures = Vec::new();
            for row in rows {
                failures.push(row?);
            }
            Ok(failures)
        })
    }

    pub fn remove_failure(&self, org: OrgId, message: MessageId) -> TransitionOutcome<bool> {
        let text_org = org.to_string();
        let text_message = message.to_string();
        let deleted = self.0.write(move |conn| {
            conn.execute(
                "DELETE FROM matrix_failures WHERE org_id = ?1 AND message_id = ?2",
                params![text_org, text_message],
            )
            .map_err(StoreError::from)
        })?;
        Ok(deleted > 0)
    }
}

const COLUMNS_ROOM: &str = "conversation_id, org_id, room_id, space_room_id, last_status, \
     client_name_mirrored, state, created_at, updated_at";
const COLUMNS_SPACE: &str =
    "id, org_id, department_id, space_room_id, alias, origin, created_at, updated_at";
const COLUMNS_FAILURE: &str = "id, org_id, message_id, reason, attempts, created_at, updated_at";

fn column_uuid(row: &rusqlite::Row<'_>, index: usize) -> rusqlite::Result<uuid::Uuid> {
    let text: String = row.get(index)?;
    text.parse().map_err(|error: uuid::Error| {
        rusqlite::Error::FromSqlConversionFailure(
            index,
            rusqlite::types::Type::Text,
            Box::new(error),
        )
    })
}

fn org_state_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<StateMatrixOrg> {
    Ok(StateMatrixOrg {
        org_id: column_id(row, 0)?,
        linked: row.get::<_, i64>(1)? != 0,
        linked_at: row.get(2)?,
        updated_at: row.get(3)?,
    })
}

fn room_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<RoomMatrix> {
    let last_status: Option<String> = row.get(4)?;
    let last_status = match last_status {
        Some(text) => Some(ConversationStatus::from_text(&text).map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(
                4,
                rusqlite::types::Type::Text,
                Box::new(error),
            )
        })?),
        None => None,
    };
    Ok(RoomMatrix {
        conversation: column_id(row, 0)?,
        org_id: column_id(row, 1)?,
        room_id: row.get(2)?,
        space: row.get(3)?,
        last_status,
        name_client_mirrored: row.get(5)?,
        state: StateRoom::from_text(&row.get::<_, String>(6)?)?,
        created_at: row.get(7)?,
        updated_at: row.get(8)?,
    })
}

fn space_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SpaceMatrix> {
    Ok(SpaceMatrix {
        id: column_uuid(row, 0)?,
        org_id: column_id(row, 1)?,
        department: column_id(row, 2)?,
        room_id: row.get(3)?,
        alias: row.get(4)?,
        origin: SpaceOrigin::from_text(&row.get::<_, String>(5)?)?,
        created_at: row.get(6)?,
        updated_at: row.get(7)?,
    })
}

fn failure_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<FailureMatrix> {
    Ok(FailureMatrix {
        id: column_uuid(row, 0)?,
        org_id: column_id(row, 1)?,
        message_id: column_id(row, 2)?,
        reason: row.get(3)?,
        attempts: column_u32(row, 4)?,
        created_at: row.get(5)?,
        updated_at: row.get(6)?,
    })
}

fn room_at(
    conn: &Connection,
    text_org: &str,
    text_conversation: &str,
) -> TransitionOutcome<Option<RoomMatrix>> {
    conn.query_row(
        &format!(
            "SELECT {COLUMNS_ROOM} FROM matrix_rooms
              WHERE org_id = ?1 AND conversation_id = ?2"
        ),
        params![text_org, text_conversation],
        room_row,
    )
    .optional()
    .map_err(StoreError::from)
}

fn space_at(
    conn: &Connection,
    text_org: &str,
    text_department: &str,
) -> TransitionOutcome<Option<SpaceMatrix>> {
    conn.query_row(
        &format!(
            "SELECT {COLUMNS_SPACE} FROM matrix_spaces
              WHERE org_id = ?1 AND department_id = ?2"
        ),
        params![text_org, text_department],
        space_row,
    )
    .optional()
    .map_err(StoreError::from)
}

fn failure_at(
    conn: &Connection,
    text_org: &str,
    text_message: &str,
) -> TransitionOutcome<Option<FailureMatrix>> {
    conn.query_row(
        &format!(
            "SELECT {COLUMNS_FAILURE} FROM matrix_failures
              WHERE org_id = ?1 AND message_id = ?2"
        ),
        params![text_org, text_message],
        failure_row,
    )
    .optional()
    .map_err(StoreError::from)
}

fn cursors_at(conn: &Connection, text_org: &str) -> TransitionOutcome<Option<CursorsMatrix>> {
    conn.query_row(
        "SELECT org_id, messages_cursor, conversations_cursor_at, conversations_cursor_id,
                version, updated_at, messages_cursor_id
           FROM matrix_state WHERE org_id = ?1",
        params![text_org],
        |row| {
            Ok(CursorsMatrix {
                org_id: column_id(row, 0)?,
                messages: column_u64(row, 1)?,
                message_ids: row.get(6)?,
                conversations: CursorConversations {
                    updated_at: row.get(2)?,
                    id: row.get(3)?,
                },
                version: column_u64(row, 4)?,
                updated_at: row.get(5)?,
            })
        },
    )
    .optional()
    .map_err(StoreError::from)
}

fn room_missing(text_conversation: &str) -> StoreError {
    StoreError::Domain(DomainError::NotFound {
        entity: "Matrix room",
        id: text_conversation.to_owned(),
    })
}

fn require_text(
    entity: &'static str,
    field: &'static str,
    value: &str,
    cap: usize,
) -> TransitionOutcome<()> {
    let size = value.chars().count();
    if value.trim().is_empty() {
        return Err(StoreError::Domain(DomainError::Validation {
            field,
            reason: format!("{entity} cannot be empty"),
        }));
    }
    if size > cap {
        return Err(StoreError::Domain(DomainError::Validation {
            field,
            reason: format!("{entity} exceeds {cap} characters ({size})"),
        }));
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutcomeNotice {
    Notify,
    WithoutRoom,
    Refused,
}

impl OutcomeNotice {
    pub fn as_text(self) -> &'static str {
        match self {
            OutcomeNotice::Notify => "notified",
            OutcomeNotice::WithoutRoom => "without_room",
            OutcomeNotice::Refused => "refused",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HumanResponseFailure {
    pub org_id: OrgId,
    pub outbox_id: OutboxId,
    pub conversation: ConversationId,
    pub last_error: Option<String>,
}

impl Matrix<'_> {
    pub fn human_response_failures(
        &self,
        org: OrgId,
        limit: u32,
    ) -> TransitionOutcome<Vec<HumanResponseFailure>> {
        let text_org = org.to_string();
        let limit = i64::from(limit.clamp(1, 500));
        self.0.read(move |conn| {
            let mut statement = conn.prepare(
                "SELECT o.id, o.conversation_id, o.last_error FROM outbox o
                  WHERE o.org_id = ?1 AND o.state = 'failed'
                    AND EXISTS (SELECT 1 FROM messages m
                                 WHERE m.org_id = o.org_id AND m.turn_id = o.turn_id
                                   AND m.origin = 'human')
                    AND NOT EXISTS (SELECT 1 FROM matrix_failure_notices a
                                     WHERE a.org_id = o.org_id AND a.outbox_id = o.id)
                  ORDER BY o.created_at, o.id LIMIT ?2",
            )?;
            let rows = statement.query_map(params![text_org, limit], |row| {
                Ok(HumanResponseFailure {
                    org_id: org,
                    outbox_id: column_id(row, 0)?,
                    conversation: column_id(row, 1)?,
                    last_error: row.get(2)?,
                })
            })?;
            let mut failures = Vec::new();
            for row in rows {
                failures.push(row?);
            }
            Ok(failures)
        })
    }

    pub fn record_notice_outcome(
        &self,
        org: OrgId,
        failure: OutboxId,
        outcome: OutcomeNotice,
        reason: &str,
    ) -> TransitionOutcome<bool> {
        require_text("notice reason", "reason", reason, 64)?;
        let now = self.0.now();
        let text_org = org.to_string();
        let text_failure = failure.to_string();
        let text_outcome = outcome.as_text();
        let reason = reason.to_owned();
        self.0.write(move |conn| {
            conn.execute(
                "INSERT INTO matrix_failure_notices
                    (org_id, outbox_id, outcome, reason, registered_at)
                 SELECT ?1, ?2, ?3, ?4, ?5 FROM outbox WHERE id = ?2 AND org_id = ?1
                 ON CONFLICT (org_id, outbox_id) DO NOTHING",
                params![text_org, text_failure, text_outcome, reason, now],
            )
            .map(|rows| rows > 0)
            .map_err(StoreError::from)
        })
    }
}
