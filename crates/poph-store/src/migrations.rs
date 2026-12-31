use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, params};

use crate::error::{StoreError, TransitionOutcome};

#[derive(Debug, Clone, Copy)]
pub struct Migration {
    pub version: u32,
    pub name: &'static str,
    pub sql: &'static str,
}

pub const HARNESS_MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        name: "0001_schema_initial",
        sql: include_str!("../migrations/harness/0001_schema_initial.sql"),
    },
    Migration {
        version: 2,
        name: "0002_inbox_next_attempt",
        sql: include_str!("../migrations/harness/0002_inbox_next_attempt.sql"),
    },
    Migration {
        version: 3,
        name: "0003_message_origin_author",
        sql: include_str!("../migrations/harness/0003_message_origin_author.sql"),
    },
    Migration {
        version: 4,
        name: "0004_audit_log_matrix_user",
        sql: include_str!("../migrations/harness/0004_audit_log_matrix_user.sql"),
    },
    Migration {
        version: 5,
        name: "0005_tables_matrix",
        sql: include_str!("../migrations/harness/0005_tables_matrix.sql"),
    },
    Migration {
        version: 6,
        name: "0006_index_conversations_updated",
        sql: include_str!("../migrations/harness/0006_index_conversations_updated.sql"),
    },
    Migration {
        version: 7,
        name: "0007_matrix_cursor_message_id",
        sql: include_str!("../migrations/harness/0007_matrix_cursor_message_id.sql"),
    },
    Migration {
        version: 8,
        name: "0008_conversation_client_name",
        sql: include_str!("../migrations/harness/0008_conversation_client_name.sql"),
    },
    Migration {
        version: 9,
        name: "0009_matrix_failure_notices",
        sql: include_str!("../migrations/harness/0009_matrix_failure_notices.sql"),
    },
    Migration {
        version: 10,
        name: "0010_matrix_rooms_client_name_mirrored",
        sql: include_str!("../migrations/harness/0010_matrix_rooms_client_name_mirrored.sql"),
    },
    Migration {
        version: 11,
        name: "0011_outbox_external_id",
        sql: include_str!("../migrations/harness/0011_outbox_external_id.sql"),
    },
    Migration {
        version: 12,
        name: "0012_cases_and_events",
        sql: include_str!("../migrations/harness/0012_cases_and_events.sql"),
    },
    Migration {
        version: 13,
        name: "0013_flows_revisions_executions_and_effects",
        sql: include_str!("../migrations/harness/0013_flows_revisions_executions_and_effects.sql"),
    },
    Migration {
        version: 15,
        name: "0015_conversations_by_client",
        sql: include_str!("../migrations/harness/0015_conversations_by_client.sql"),
    },
    Migration {
        version: 16,
        name: "0016_matrix_media_expiry",
        sql: include_str!("../migrations/harness/0016_matrix_media_expiry.sql"),
    },
    Migration {
        version: 17,
        name: "0017_analytics_operational_summary",
        sql: include_str!("../migrations/harness/0017_analytics_operational_summary.sql"),
    },
    Migration {
        version: 18,
        name: "0018_usage_tokens",
        sql: include_str!("../migrations/harness/0018_usage_tokens.sql"),
    },
    Migration {
        version: 19,
        name: "0019_site_conversations",
        sql: include_str!("../migrations/harness/0019_site_conversations.sql"),
    },
    Migration {
        version: 20,
        name: "0020_flow_http_effects",
        sql: include_str!("../migrations/harness/0020_flow_http_effects.sql"),
    },
    Migration {
        version: 21,
        name: "0021_adapter_conversations",
        sql: include_str!("../migrations/harness/0021_adapter_conversations.sql"),
    },
    Migration {
        version: 22,
        name: "0022_adapter_turns",
        sql: include_str!("../migrations/harness/0022_adapter_turns.sql"),
    },
    Migration {
        version: 23,
        name: "0023_adapter_events",
        sql: include_str!("../migrations/harness/0023_adapter_events.sql"),
    },
    Migration {
        version: 24,
        name: "0024_english_stored_values",
        sql: include_str!("../migrations/harness/0024_english_stored_values.sql"),
    },
    Migration {
        version: 25,
        name: "0025_org_external_tenant",
        sql: include_str!("../migrations/harness/0025_org_external_tenant.sql"),
    },
    Migration {
        version: 26,
        name: "0026_english_columns",
        sql: include_str!("../migrations/harness/0026_english_columns.sql"),
    },
    Migration {
        version: 27,
        name: "0027_inbox",
        sql: include_str!("../migrations/harness/0027_inbox.sql"),
    },
    Migration {
        version: 28,
        name: "0028_assistant",
        sql: include_str!("../migrations/harness/0028_assistant.sql"),
    },
    Migration {
        version: 29,
        name: "0029_assistant_tray",
        sql: include_str!("../migrations/harness/0029_assistant_tray.sql"),
    },
    Migration {
        version: 30,
        name: "0030_turn_messages",
        sql: include_str!("../migrations/harness/0030_turn_messages.sql"),
    },
    Migration {
        version: 31,
        name: "0031_drop_grouping_window",
        sql: include_str!("../migrations/harness/0031_drop_grouping_window.sql"),
    },
    Migration {
        version: 32,
        name: "0032_department_invites",
        sql: include_str!("../migrations/harness/0032_department_invites.sql"),
    },
    Migration {
        version: 33,
        name: "0033_actor_profiles",
        sql: include_str!("../migrations/harness/0033_actor_profiles.sql"),
    },
    Migration {
        version: 34,
        name: "0034_actor_offboarding",
        sql: include_str!("../migrations/harness/0034_actor_offboarding.sql"),
    },
    Migration {
        version: 35,
        name: "0035_pop_flow_publications",
        sql: include_str!("../migrations/harness/0035_pop_flow_publications.sql"),
    },
    Migration {
        version: 36,
        name: "0036_pop_flow_run_index",
        sql: include_str!("../migrations/harness/0036_pop_flow_run_index.sql"),
    },
    Migration {
        version: 37,
        name: "0037_message_reactions",
        sql: include_str!("../migrations/harness/0037_message_reactions.sql"),
    },
    Migration {
        version: 38,
        name: "0038_contact_avatars",
        sql: include_str!("../migrations/harness/0038_contact_avatars.sql"),
    },
    Migration {
        version: 39,
        name: "0039_attachment_storage",
        sql: include_str!("../migrations/harness/0039_attachment_storage.sql"),
    },
    Migration {
        version: 40,
        name: "0040_agent_avatars",
        sql: include_str!("../migrations/harness/0040_agent_avatars.sql"),
    },
    Migration {
        version: 41,
        name: "0041_integration_owner",
        sql: include_str!("../migrations/harness/0041_integration_owner.sql"),
    },
    Migration {
        version: 42,
        name: "0042_mcp_access",
        sql: include_str!("../migrations/harness/0042_mcp_access.sql"),
    },
    Migration {
        version: 43,
        name: "0043_media_processing",
        sql: include_str!("../migrations/harness/0043_media_processing.sql"),
    },
    Migration {
        version: 44,
        name: "0044_attachment_declared_size",
        sql: include_str!("../migrations/harness/0044_attachment_declared_size.sql"),
    },
    Migration {
        version: 45,
        name: "0045_contacts",
        sql: include_str!("../migrations/harness/0045_contacts.sql"),
    },
    Migration {
        version: 46,
        name: "0046_message_replies",
        sql: include_str!("../migrations/harness/0046_message_replies.sql"),
    },
    Migration {
        version: 47,
        name: "0047_document_templates",
        sql: include_str!("../migrations/harness/0047_document_templates.sql"),
    },
    Migration {
        version: 48,
        name: "0048_active_contact",
        sql: include_str!("../migrations/harness/0048_active_contact.sql"),
    },
    Migration {
        version: 49,
        name: "0049_push_subscription_person",
        sql: include_str!("../migrations/harness/0049_push_subscription_person.sql"),
    },
];

pub const RAG_MIGRATIONS: &[Migration] = &[];

pub fn harness_target_version() -> u32 {
    HARNESS_MIGRATIONS
        .last()
        .map(|migration| migration.version)
        .unwrap_or(0)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppliedMigration {
    pub version: u32,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationReport {
    pub database: &'static str,
    pub path: PathBuf,
    pub version_before: u32,
    pub version_after: u32,
    pub applied: Vec<AppliedMigration>,
}

impl MigrationReport {
    pub fn already_up_to_date(&self) -> bool {
        self.applied.is_empty()
    }

    pub fn empty_database(&self) -> bool {
        self.version_before == 0 && !self.applied.is_empty()
    }

    pub fn summary(&self) -> String {
        if self.already_up_to_date() {
            format!(
                "{}: already at version {} ({})",
                self.database,
                self.version_after,
                self.path.display()
            )
        } else {
            let names = self
                .applied
                .iter()
                .map(|m| format!("{} ({})", m.version, m.name))
                .collect::<Vec<_>>()
                .join(", ");
            format!(
                "{}: version {} → {}; applied: {} ({})",
                self.database,
                self.version_before,
                self.version_after,
                names,
                self.path.display()
            )
        }
    }
}

const BOOTSTRAP: &str = "CREATE TABLE IF NOT EXISTS schema_migrations (
    version    INTEGER PRIMARY KEY NOT NULL,
    name       TEXT    NOT NULL,
    applied_at INTEGER NOT NULL
) STRICT;";

pub fn migrate(
    conn: &Connection,
    database: &'static str,
    path: &Path,
    migrations: &[Migration],
    now: i64,
) -> TransitionOutcome<MigrationReport> {
    conn.execute_batch(BOOTSTRAP)?;
    let version_before = current_version(conn)?;
    let mut applied = Vec::new();

    for migration in migrations.iter().filter(|m| m.version > version_before) {
        conn.execute_batch("SAVEPOINT poph_migration")?;
        let result = conn
            .execute_batch(migration.sql)
            .and_then(|()| {
                conn.execute(
                    "INSERT INTO schema_migrations (version, name, applied_at) VALUES (?1, ?2, ?3)",
                    params![migration.version, migration.name, now],
                )
                .map(|_| ())
            })
            .and_then(|()| conn.execute_batch("RELEASE poph_migration"));
        match result {
            Ok(()) => applied.push(AppliedMigration {
                version: migration.version,
                name: migration.name.to_owned(),
            }),
            Err(error) => {
                let _ = conn.execute_batch("ROLLBACK TO poph_migration; RELEASE poph_migration");
                return Err(StoreError::Sqlite(error));
            }
        }
    }

    Ok(MigrationReport {
        database,
        path: path.to_path_buf(),
        version_before,
        version_after: current_version(conn)?,
        applied,
    })
}

pub fn current_version(conn: &Connection) -> TransitionOutcome<u32> {
    let exists: Option<String> = conn
        .query_row(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'schema_migrations'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    if exists.is_none() {
        return Ok(0);
    }
    let version: Option<u32> =
        conn.query_row("SELECT max(version) FROM schema_migrations", [], |row| {
            row.get(0)
        })?;
    Ok(version.unwrap_or(0))
}

pub fn file_version(path: &Path) -> TransitionOutcome<Option<u32>> {
    use rusqlite::OpenFlags;

    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|error| StoreError::OpenFailed {
        path: path.display().to_string(),
        reason: error.to_string(),
    })?;
    let exists: Option<String> = conn
        .query_row(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'schema_migrations'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    if exists.is_none() {
        return Ok(None);
    }
    let version: Option<u32> =
        conn.query_row("SELECT max(version) FROM schema_migrations", [], |row| {
            row.get(0)
        })?;
    Ok(Some(version.unwrap_or(0)))
}
