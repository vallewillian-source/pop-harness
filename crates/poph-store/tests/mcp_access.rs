use std::fs;
use std::path::PathBuf;

use poph_store::migrations::{HARNESS_MIGRATIONS, migrate};
use poph_store::{
    Audience, ExternalActions, Level, NewOrg, NewOrgMcpSettings, OrgMcpSettings, Page, Store,
    StoreError, harness_target_version,
};
use poph_types::{DomainError, OrgId};
use rusqlite::Connection;

struct Scenario {
    folder: PathBuf,
    store: Option<Store>,
}

impl Scenario {
    fn new(label: &str) -> Self {
        let folder =
            std::env::temp_dir().join(format!("poph-mcp-access-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("test folder");
        let store = Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
            .expect("opens the database");
        Self {
            folder,
            store: Some(store),
        }
    }

    fn store(&self) -> &Store {
        self.store.as_ref().expect("live store")
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = self.store.take();
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn schema(conn: &Connection) -> Vec<String> {
    let mut statement = conn
        .prepare(
            "SELECT type, name, tbl_name, coalesce(sql, '')
               FROM sqlite_master
              WHERE name NOT LIKE 'sqlite_%'
              ORDER BY type, name",
        )
        .expect("schema query");
    statement
        .query_map([], |row| {
            Ok(format!(
                "{}|{}|{}|{}",
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?
            ))
        })
        .expect("schema rows")
        .collect::<rusqlite::Result<Vec<_>>>()
        .expect("schema collect")
}

#[test]
fn migration_41_to_42_adds_mcp_access_and_matches_the_fresh_schema() {
    let folder =
        std::env::temp_dir().join(format!("poph-mcp-access-migration-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).expect("migration folder");

    let fresh_path = folder.join("fresh.db");
    let fresh = Connection::open(&fresh_path).expect("fresh database");
    let fresh_report =
        migrate(&fresh, "harness.db", &fresh_path, HARNESS_MIGRATIONS, 1).expect("fresh migrate");
    assert_eq!(fresh_report.version_before, 0);
    assert_eq!(fresh_report.version_after, 49);
    assert_eq!(harness_target_version(), 49);
    assert_eq!(
        HARNESS_MIGRATIONS.last().map(|m| (m.version, m.name)),
        Some((49, "0049_push_subscription_person"))
    );
    assert_eq!(
        fresh_report
            .applied
            .last()
            .map(|m| (m.version, m.name.as_str())),
        Some((49, "0049_push_subscription_person"))
    );
    let fresh_schema = schema(&fresh);
    assert!(
        fresh_schema
            .iter()
            .any(|row| row.starts_with("table|org_mcp_settings|"))
    );

    let old_path = folder.join("old.db");
    let old = Connection::open(&old_path).expect("old database");
    old.pragma_update(None, "foreign_keys", "ON")
        .expect("pragma");
    let up_to_41: Vec<_> = HARNESS_MIGRATIONS
        .iter()
        .copied()
        .filter(|migration| migration.version <= 41)
        .collect();
    assert_eq!(up_to_41.last().map(|m| m.version), Some(41));
    migrate(&old, "harness.db", &old_path, &up_to_41, 1).expect("migrates to 41");
    old.execute(
        "INSERT INTO orgs (id, name, slug, created_at, updated_at)
         VALUES ('org-old', 'Old Org', 'old-org', 1, 1)",
        [],
    )
    .expect("old org");
    old.execute(
        "INSERT INTO admin_tokens (id, org_id, label, token_hash, created_at, revoked_at)
         VALUES ('token-old', 'org-old', 'existing', 'hash-old', 10, NULL)",
        [],
    )
    .expect("old token");

    let upgrade =
        migrate(&old, "harness.db", &old_path, HARNESS_MIGRATIONS, 2).expect("migrates to 49");
    assert_eq!(upgrade.version_before, 41);
    assert_eq!(upgrade.version_after, 49);
    assert_eq!(upgrade.applied.len(), 8);
    assert_eq!(upgrade.applied[0].version, 42);
    assert_eq!(upgrade.applied[0].name, "0042_mcp_access");
    assert_eq!(upgrade.applied[1].version, 43);
    assert_eq!(upgrade.applied[1].name, "0043_media_processing");
    assert_eq!(upgrade.applied[2].version, 44);
    assert_eq!(upgrade.applied[2].name, "0044_attachment_declared_size");
    assert_eq!(upgrade.applied[3].version, 45);
    assert_eq!(upgrade.applied[3].name, "0045_contacts");
    assert_eq!(upgrade.applied[4].version, 46);
    assert_eq!(upgrade.applied[4].name, "0046_message_replies");
    assert_eq!(upgrade.applied[5].version, 47);
    assert_eq!(upgrade.applied[5].name, "0047_document_templates");
    assert_eq!(upgrade.applied[6].version, 48);
    assert_eq!(upgrade.applied[6].name, "0048_active_contact");
    assert_eq!(upgrade.applied[7].version, 49);
    assert_eq!(upgrade.applied[7].name, "0049_push_subscription_person");

    let row: (Option<String>, String) = old
        .query_row(
            "SELECT access_level, audience FROM admin_tokens WHERE id = 'token-old'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("existing token row");
    assert_eq!(row, (None, "api".to_owned()));

    let columns: Vec<(String, String, i64, Option<String>, i64)> = old
        .prepare("PRAGMA table_info(admin_tokens)")
        .expect("table info")
        .query_map([], |row| {
            Ok((
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
            ))
        })
        .expect("columns query")
        .collect::<rusqlite::Result<Vec<_>>>()
        .expect("columns collect");
    let access = columns
        .iter()
        .find(|(name, _, _, _, _)| name == "access_level")
        .expect("access_level column");
    assert_eq!(
        (access.1.as_str(), access.2, access.3.as_deref()),
        ("TEXT", 0, None)
    );
    let audience = columns
        .iter()
        .find(|(name, _, _, _, _)| name == "audience")
        .expect("audience column");
    assert_eq!(
        (audience.1.as_str(), audience.2, audience.3.as_deref()),
        ("TEXT", 1, Some("'api'"))
    );

    let invalid_level = old
        .execute(
            "UPDATE admin_tokens SET access_level = 'owner' WHERE id = 'token-old'",
            [],
        )
        .expect_err("invalid access level");
    assert!(
        invalid_level.to_string().contains("CHECK"),
        "{invalid_level}"
    );
    let invalid_audience = old
        .execute(
            "UPDATE admin_tokens SET audience = 'other' WHERE id = 'token-old'",
            [],
        )
        .expect_err("invalid audience");
    assert!(
        invalid_audience.to_string().contains("CHECK"),
        "{invalid_audience}"
    );

    let settings_columns: Vec<(String, String, i64, Option<String>, i64)> = old
        .prepare("PRAGMA table_info(org_mcp_settings)")
        .expect("settings table info")
        .query_map([], |row| {
            Ok((
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
            ))
        })
        .expect("settings columns query")
        .collect::<rusqlite::Result<Vec<_>>>()
        .expect("settings columns collect");
    let names: Vec<(&str, &str)> = settings_columns
        .iter()
        .map(|(name, kind, _, _, _)| (name.as_str(), kind.as_str()))
        .collect();
    assert_eq!(
        names,
        vec![
            ("org_id", "TEXT"),
            ("enabled", "INTEGER"),
            ("toolsets_json", "TEXT"),
            ("external_actions", "TEXT"),
            ("version", "INTEGER"),
            ("updated_at", "INTEGER"),
        ]
    );
    let defaults: Vec<(&str, Option<&str>)> = settings_columns
        .iter()
        .map(|(name, _, _, default, _)| (name.as_str(), default.as_deref()))
        .collect();
    assert_eq!(
        defaults,
        vec![
            ("org_id", None),
            ("enabled", Some("0")),
            ("toolsets_json", Some("'[]'")),
            ("external_actions", Some("'confirm_when_supported'")),
            ("version", Some("1")),
            ("updated_at", None),
        ]
    );

    assert_eq!(near_schema(&schema(&old)), near_schema(&fresh_schema));
    drop(old);
    drop(fresh);
    let _ = fs::remove_dir_all(&folder);
}

fn near_schema(rows: &[String]) -> Vec<String> {
    let mut normalized: Vec<String> = rows
        .iter()
        .map(|row| {
            let compact = row.split_whitespace().collect::<Vec<_>>().join(" ");
            compact.replace("on delete cascade", "ON DELETE CASCADE")
        })
        .collect();
    normalized.sort();
    normalized
}

#[test]
fn org_mcp_settings_upsert_uses_optimistic_concurrency() {
    let scenario = Scenario::new("settings");
    let store = scenario.store();
    let org = store
        .orgs()
        .create(NewOrg {
            name: "Org settings".to_owned(),
            slug: "org-settings".to_owned(),
            config_json: String::new(),
        })
        .expect("org");
    assert_eq!(store.mcp_settings().get(org.id).expect("reads"), None);

    let first = store
        .mcp_settings()
        .upsert(
            org.id,
            NewOrgMcpSettings {
                enabled: true,
                toolsets_json: "[\"inbox\"]".to_owned(),
                external_actions: ExternalActions::AlwaysConfirm,
            },
            0,
        )
        .expect("insert settings");
    assert_eq!(first.org_id, org.id);
    assert!(first.enabled);
    assert_eq!(first.toolsets_json, "[\"inbox\"]");
    assert_eq!(first.external_actions, ExternalActions::AlwaysConfirm);
    assert_eq!(first.version, 1);
    assert!(first.updated_at > 0);
    assert_eq!(
        store.mcp_settings().get(org.id).expect("reads"),
        Some(first.clone())
    );

    let second = store
        .mcp_settings()
        .upsert(
            org.id,
            NewOrgMcpSettings {
                enabled: false,
                toolsets_json: "[]".to_owned(),
                external_actions: ExternalActions::Off,
            },
            1,
        )
        .expect("update settings");
    assert_eq!(second.version, 2);
    assert!(!second.enabled);
    assert_eq!(second.toolsets_json, "[]");
    assert_eq!(second.external_actions, ExternalActions::Off);

    let stale = store
        .mcp_settings()
        .upsert(
            org.id,
            NewOrgMcpSettings {
                enabled: true,
                toolsets_json: "[]".to_owned(),
                external_actions: ExternalActions::ConfirmWhenSupported,
            },
            1,
        )
        .expect_err("stale version");
    match stale {
        StoreError::Domain(DomainError::VersionConflict {
            entity,
            expected,
            current,
            ..
        }) => {
            assert_eq!(entity, "org mcp settings");
            assert_eq!(expected, 1);
            assert_eq!(current, 2);
        }
        other => panic!("expected version conflict, got {other:?}"),
    }
    assert_eq!(
        store.mcp_settings().get(org.id).expect("reads"),
        Some(second)
    );

    let other_org = store
        .orgs()
        .create(NewOrg {
            name: "Other".to_owned(),
            slug: "other-mcp".to_owned(),
            config_json: String::new(),
        })
        .expect("other org");
    let missing = store
        .mcp_settings()
        .upsert(
            other_org.id,
            NewOrgMcpSettings {
                enabled: true,
                toolsets_json: "[]".to_owned(),
                external_actions: ExternalActions::ConfirmWhenSupported,
            },
            1,
        )
        .expect_err("missing row with expected version");
    assert!(matches!(
        missing,
        StoreError::Domain(DomainError::VersionConflict {
            expected: 1,
            current: 0,
            ..
        })
    ));

    let absent = store
        .mcp_settings()
        .upsert(OrgId::generate(), NewOrgMcpSettings::default(), 0)
        .expect_err("org does not exist");
    assert!(matches!(
        absent,
        StoreError::Domain(DomainError::NotFound { entity: "org", .. })
    ));
}

#[test]
fn tokens_carry_access_level_and_audience_and_list_filters_by_audience() {
    let scenario = Scenario::new("tokens");
    let store = scenario.store();
    let org = store
        .orgs()
        .create(NewOrg {
            name: "Org tokens".to_owned(),
            slug: "org-tokens".to_owned(),
            config_json: String::new(),
        })
        .expect("org");

    let mcp = store
        .tokens()
        .create_with_access(
            Some(org.id),
            "mcp read",
            "hash-mcp-read",
            Some(Level::Read),
            Audience::Mcp,
        )
        .expect("mcp token");
    assert_eq!(mcp.access_level, Some(Level::Read));
    assert_eq!(mcp.audience, Audience::Mcp);
    assert_eq!(store.tokens().get(org.id, mcp.id).expect("get"), mcp);
    assert_eq!(
        store.tokens().by_id(mcp.id).expect("by id"),
        Some(mcp.clone())
    );
    assert_eq!(
        store
            .tokens()
            .by_hash("hash-mcp-read")
            .expect("by hash")
            .map(|token| (token.access_level, token.audience)),
        Some((Some(Level::Read), Audience::Mcp))
    );

    let legacy = store
        .tokens()
        .create(Some(org.id), "api admin", "hash-api-admin")
        .expect("api token");
    assert_eq!(legacy.access_level, None);
    assert_eq!(legacy.audience, Audience::Api);

    let write = store
        .tokens()
        .create_with_access(
            Some(org.id),
            "api write",
            "hash-api-write",
            Some(Level::Write),
            Audience::Api,
        )
        .expect("write token");
    assert_eq!(write.access_level, Some(Level::Write));

    let all = store
        .tokens()
        .list(org.id, Page::with_limit(50))
        .expect("list all");
    assert_eq!(all.len(), 3);
    let only_mcp = store
        .tokens()
        .list_by_audience(org.id, Page::with_limit(50), Some(Audience::Mcp))
        .expect("list mcp");
    assert_eq!(only_mcp.len(), 1);
    assert_eq!(only_mcp[0].id, mcp.id);
    let only_api = store
        .tokens()
        .list_by_audience(org.id, Page::with_limit(50), Some(Audience::Api))
        .expect("list api");
    assert_eq!(only_api.len(), 2);
    assert!(only_api.iter().all(|token| token.audience == Audience::Api));

    let global_level = store
        .tokens()
        .create_with_access(
            None,
            "global",
            "hash-global",
            Some(Level::Read),
            Audience::Api,
        )
        .expect_err("global token cannot carry a level");
    assert!(matches!(
        global_level,
        StoreError::Domain(DomainError::Validation {
            field: "audience",
            ..
        })
    ));
    let global_mcp = store
        .tokens()
        .create_with_access(None, "global", "hash-global", None, Audience::Mcp)
        .expect_err("global token cannot be mcp");
    assert!(matches!(
        global_mcp,
        StoreError::Domain(DomainError::Validation {
            field: "audience",
            ..
        })
    ));
}

#[test]
fn settings_struct_is_reachable_from_the_crate_root() {
    let value = OrgMcpSettings {
        org_id: OrgId::generate(),
        enabled: false,
        toolsets_json: "[]".to_owned(),
        external_actions: ExternalActions::ConfirmWhenSupported,
        version: 1,
        updated_at: 0,
    };
    assert_eq!(value.external_actions.as_text(), "confirm_when_supported");
}
