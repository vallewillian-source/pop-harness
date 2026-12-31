use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

use poph_store::migrations::migrate;
use poph_store::{
    Direction, DocumentReason, DocumentStatus, DocumentTemplateDraft, ExecutionStart,
    ExecutionState, HARNESS_MIGRATIONS, NewAgent, NewAuditEntry, NewConversation, NewDocumentLink,
    NewFlow, NewFlowRevisionDocument, NewLibraryFile, NewMessage, NewOrg, Origin,
    RevisionPublication, Role, Status, Store, StoreError, file_version, harness_target_version,
};
use poph_types::{
    AgentId, AttachmentId, DomainError, EventActor, ExecutionStatus, FileId, OrgId, RevisionId,
};
use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};

const DOCUMENT_SHA: &str = "0d88730353705d4d4896c6fc2c36d46eca3b146aa069b51be7cdd2a0bceac2b6";
const OTHER_SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn one_field() -> String {
    serde_json::json!([{
        "key": "name",
        "label": "Name",
        "type": "text",
        "page": 1,
        "x": 0.12,
        "y": 0.31,
        "w": 0.4,
        "h": 0.03
    }])
    .to_string()
}

fn two_fields() -> String {
    serde_json::json!([
        {
            "key": "name",
            "label": "Name",
            "type": "text",
            "page": 1,
            "x": 0.12,
            "y": 0.31,
            "w": 0.4,
            "h": 0.03
        },
        {
            "key": "accept",
            "label": "Accept",
            "type": "boolean",
            "page": 1,
            "x": 0.1,
            "y": 0.1,
            "w": 0.05,
            "h": 0.02
        }
    ])
    .to_string()
}

fn pages() -> String {
    serde_json::json!([{ "number": 1, "width": 595.0, "height": 842.0 }]).to_string()
}

fn draft(fields_json: &str, updated_by: &str) -> DocumentTemplateDraft {
    DocumentTemplateDraft {
        status: DocumentStatus::Ready,
        reason: None,
        signed: false,
        pages_json: pages(),
        fields_json: fields_json.to_owned(),
        updated_by: updated_by.to_owned(),
    }
}

fn sha256_hex(text: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(text.as_bytes());
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn temp_folder(label: &str) -> PathBuf {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let folder =
        std::env::temp_dir().join(format!("poph-documents-{label}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).expect("creates the test folder");
    folder
}

fn connection(path: &PathBuf) -> Connection {
    let conn = Connection::open(path).expect("opens the database to check");
    conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;")
        .expect("pragmas");
    conn
}

struct Scenario {
    folder: PathBuf,
    store: Option<Store>,
    clock: Arc<AtomicI64>,
}

impl Scenario {
    fn new(label: &str, now: i64) -> Self {
        let folder = temp_folder(label);
        let clock = Arc::new(AtomicI64::new(now));
        let handle = Arc::clone(&clock);
        let store = Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
            .expect("opens the database")
            .with_clock(Arc::new(move || handle.load(Ordering::SeqCst)));
        Self {
            folder,
            store: Some(store),
            clock,
        }
    }

    fn store(&self) -> &Store {
        self.store.as_ref().expect("live store")
    }

    fn set_now(&self, now: i64) {
        self.clock.store(now, Ordering::SeqCst);
    }

    fn connection(&self) -> Connection {
        connection(&self.folder.join("harness.db"))
    }

    fn org(&self, slug: &str) -> OrgId {
        self.store()
            .orgs()
            .create(NewOrg {
                name: format!("Org {slug}"),
                slug: slug.to_owned(),
                config_json: String::new(),
            })
            .expect("creates the org")
            .id
    }

    fn agent(&self, org: OrgId, slug: &str) -> AgentId {
        self.store()
            .agents()
            .create(
                org,
                NewAgent {
                    name: format!("Agent {slug}"),
                    slug: slug.to_owned(),
                    ..NewAgent::default()
                },
            )
            .expect("creates the agent")
            .id
    }

    fn file(&self, org: OrgId, agent: AgentId, name: &str, sha: &str) -> FileId {
        self.store()
            .library()
            .create(
                org,
                NewLibraryFile {
                    agent_id: agent,
                    name: name.to_owned(),
                    description: String::new(),
                    mime: "application/pdf".to_owned(),
                    size_bytes: 1024,
                    sha256: sha.to_owned(),
                    blob_path: format!("orgs/{org}/files/{sha}"),
                },
            )
            .expect("creates the library file")
            .id
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = self.store.take();
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn flow(scenario: &Scenario, org: OrgId, slug: &str, name: &str) -> poph_store::Flow {
    scenario
        .store()
        .flows()
        .create(
            org,
            NewFlow {
                slug: slug.to_owned(),
                name: name.to_owned(),
                description: String::new(),
                draft_source: String::new(),
            },
        )
        .expect("creates the flow")
}

fn publish(scenario: &Scenario, org: OrgId, current: &poph_store::Flow) -> RevisionId {
    scenario
        .store()
        .revisions()
        .publish_revision(
            org,
            current.id,
            RevisionPublication {
                expected: current.version,
                source: "flow()".to_owned(),
                definition_json: "{}".to_owned(),
                schema_version: Some(1),
                resolutions_json: "{}".to_owned(),
                actor_kind: "admin_token".to_owned(),
                actor_id: None,
            },
        )
        .expect("publishes the revision")
        .id
}

fn snapshot(
    scenario: &Scenario,
    org: OrgId,
    revision: RevisionId,
    component: &str,
    file: FileId,
    fields: &str,
) {
    scenario
        .store()
        .flow_documents()
        .save(
            org,
            revision,
            vec![NewFlowRevisionDocument {
                component_id: component.to_owned(),
                file_id: file,
                sha256: DOCUMENT_SHA.to_owned(),
                name: "proposal.pdf".to_owned(),
                fields_json: fields.to_owned(),
            }],
        )
        .expect("saves the revision document");
}

fn start_execution(
    scenario: &Scenario,
    org: OrgId,
    agent: AgentId,
    flow: &poph_store::Flow,
    revision: RevisionId,
    peer: &str,
) -> poph_store::StoredExecution {
    let conversation = scenario
        .store()
        .conversations()
        .create(
            org,
            NewConversation {
                agent_id: agent,
                integration_id: None,
                channel: "console".to_owned(),
                external_peer: Some(peer.to_owned()),
                target_department: None,
            },
        )
        .expect("creates the conversation");
    let case = scenario
        .store()
        .cases()
        .by_conversation(org, conversation.id)
        .expect("queries the case")
        .expect("the conversation has a case")
        .id;
    scenario
        .store()
        .executions()
        .start_execution(
            org,
            ExecutionStart {
                case,
                flow: flow.id,
                revision,
                actor: EventActor::System,
                actor_ref: None,
                jev_decision: None,
                initial_state: ExecutionState {
                    status: ExecutionStatus::Active,
                    current_node: "start".to_owned(),
                    data_json: "{}".to_owned(),
                    acting_actors: Vec::new(),
                    result: None,
                    reason: None,
                },
                inbound_effects: Vec::new(),
                idempotency_key: None,
            },
        )
        .expect("starts the execution")
}

fn attachment(scenario: &Scenario, org: OrgId, agent: AgentId, label: &str) -> AttachmentId {
    let conversation = scenario
        .store()
        .conversations()
        .create(
            org,
            NewConversation {
                agent_id: agent,
                integration_id: None,
                channel: "console".to_owned(),
                external_peer: Some(format!("peer-{label}")),
                target_department: None,
            },
        )
        .expect("creates the conversation");
    let message = scenario
        .store()
        .messages()
        .write(
            org,
            NewMessage {
                conversation_id: conversation.id,
                direction: Direction::Outbound,
                role: Role::Assistant,
                origin: Origin::Agent,
                author_name: None,
                text: "document".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: None,
            },
        )
        .expect("writes the message");
    let id = AttachmentId::generate();
    let sha = sha256_hex(label);
    scenario
        .connection()
        .execute(
            "INSERT INTO attachments
                (id, org_id, message_id, name, mime, size_bytes, sha256, blob_path, created_at)
             VALUES (?1, ?2, ?3, ?4, 'application/pdf', 10, ?5, ?6, 1)",
            params![
                id.to_string(),
                org.to_string(),
                message.id.to_string(),
                format!("{label}.pdf"),
                sha,
                format!("orgs/{org}/attachments/{sha}")
            ],
        )
        .expect("inserts the attachment");
    id
}

fn assert_not_found<T: std::fmt::Debug>(result: Result<T, StoreError>, expected: &str) {
    match result {
        Err(StoreError::Domain(DomainError::NotFound { entity, .. })) => {
            assert_eq!(entity, expected);
        }
        other => panic!("expected not found {expected}, got {other:?}"),
    }
}

fn assert_validation<T: std::fmt::Debug>(result: Result<T, StoreError>, expected: &str) {
    match result {
        Err(StoreError::Domain(DomainError::Validation { field, .. })) => {
            assert_eq!(field, expected);
        }
        other => panic!("expected validation on {expected}, got {other:?}"),
    }
}

fn effect_rows(conn: &Connection) -> Vec<String> {
    let mut statement = conn
        .prepare(
            "SELECT id, org_id, case_id, execution_id, key, kind, payload_json, state, attempts,
                    last_error, next_attempt_at, sent_at, created_at
               FROM flow_effects ORDER BY id",
        )
        .expect("prepares effect query");
    statement
        .query_map([], |row| {
            Ok(serde_json::json!({
                "id": row.get::<_, String>(0)?,
                "org_id": row.get::<_, String>(1)?,
                "case_id": row.get::<_, String>(2)?,
                "execution_id": row.get::<_, String>(3)?,
                "key": row.get::<_, String>(4)?,
                "kind": row.get::<_, String>(5)?,
                "payload_json": row.get::<_, String>(6)?,
                "state": row.get::<_, String>(7)?,
                "attempts": row.get::<_, i64>(8)?,
                "last_error": row.get::<_, Option<String>>(9)?,
                "next_attempt_at": row.get::<_, Option<i64>>(10)?,
                "sent_at": row.get::<_, Option<i64>>(11)?,
                "created_at": row.get::<_, i64>(12)?,
            })
            .to_string())
        })
        .expect("queries effects")
        .collect::<rusqlite::Result<Vec<_>>>()
        .expect("collects effects")
}

fn effect_indexes(conn: &Connection) -> Vec<(String, String)> {
    let mut statement = conn
        .prepare(
            "SELECT name, COALESCE(sql, '') FROM sqlite_master
              WHERE type = 'index' AND tbl_name = 'flow_effects' AND name NOT LIKE 'sqlite_%'
              ORDER BY name",
        )
        .expect("prepares index query");
    statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .expect("queries indexes")
        .collect::<rusqlite::Result<Vec<_>>>()
        .expect("collects indexes")
}

fn schema_rows(conn: &Connection) -> Vec<(String, String, String, Option<String>)> {
    let mut statement = conn
        .prepare(
            "SELECT type, name, tbl_name, sql FROM sqlite_master
              WHERE name NOT LIKE 'sqlite_%' ORDER BY type, name, tbl_name",
        )
        .expect("prepares schema query");
    statement
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .expect("queries schema")
        .collect::<rusqlite::Result<Vec<_>>>()
        .expect("collects schema")
}

#[test]
fn migration_46_to_47_preserves_every_effect_row_state_attempt_and_index() {
    let folder = temp_folder("migration");
    let path = folder.join("harness.db");
    let conn = connection(&path);
    let up_to_46: Vec<_> = HARNESS_MIGRATIONS
        .iter()
        .copied()
        .filter(|migration| migration.version <= 46)
        .collect();
    migrate(&conn, "harness.db", &path, &up_to_46, 1).expect("migrates to version 46");
    assert_eq!(file_version(&path).expect("version"), Some(46));
    conn.execute_batch(
        "INSERT INTO orgs (id, name, slug, created_at, updated_at)
            VALUES ('org-old', 'Old Org', 'org-old', 1, 1);
         INSERT INTO cases
            (id, org_id, agent_id, channel, status, opened_at, version)
            VALUES ('case-old', 'org-old', 'agent-old', 'console', 'open', 1, 1);
         INSERT INTO flow_executions
            (id, org_id, case_id, flow_id, revision_id, status, current_node, started_at)
            VALUES ('exec-old', 'org-old', 'case-old', 'flow-old', 'rev-old', 'active',
                    'start', 1);",
    )
    .expect("seeds version 46");
    for (id, kind, state, attempts, last_error, next_attempt, sent_at, created) in [
        (
            "eff-pending",
            "message_to_customer",
            "pending",
            0_i64,
            None,
            Some(5_000_i64),
            None,
            10_i64,
        ),
        (
            "eff-sending",
            "notify_whatsapp",
            "sending",
            3,
            Some("temporary"),
            Some(6_000),
            None,
            20,
        ),
        (
            "eff-sent",
            "forward",
            "sent",
            1,
            None,
            None,
            Some(9_000),
            30,
        ),
        (
            "eff-failed",
            "sync_calendar",
            "failed",
            8,
            Some("permanent"),
            None,
            None,
            40,
        ),
    ] {
        conn.execute(
            "INSERT INTO flow_effects
                (id, org_id, case_id, execution_id, key, kind, payload_json, state, attempts,
                 last_error, next_attempt_at, sent_at, created_at)
             VALUES (?1, 'org-old', 'case-old', 'exec-old', ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                id,
                kind,
                format!("{{\"source\":\"{id}\"}}"),
                state,
                attempts,
                last_error,
                next_attempt,
                sent_at,
                created
            ],
        )
        .expect("inserts old effect");
    }
    let rows_before = effect_rows(&conn);
    let indexes_before = effect_indexes(&conn);
    assert_eq!(rows_before.len(), 4);
    assert_eq!(indexes_before.len(), 3);
    assert_eq!(
        indexes_before
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>(),
        vec![
            "ix_flow_effects_org",
            "ix_flow_effects_queue",
            "ux_flow_effects_key"
        ]
    );

    let report =
        migrate(&conn, "harness.db", &path, HARNESS_MIGRATIONS, 2).expect("migrates to version 49");
    assert_eq!(report.version_before, 46);
    assert_eq!(report.version_after, 49);
    assert_eq!(report.applied.len(), 3);
    assert_eq!(report.applied[0].version, 47);
    assert_eq!(report.applied[0].name, "0047_document_templates");
    assert_eq!(report.applied[1].version, 48);
    assert_eq!(report.applied[1].name, "0048_active_contact");
    assert_eq!(report.applied[2].version, 49);
    assert_eq!(report.applied[2].name, "0049_push_subscription_person");
    assert_eq!(file_version(&path).expect("version"), Some(49));
    assert_eq!(harness_target_version(), 49);

    let rows_after = effect_rows(&conn);
    assert_eq!(
        rows_after, rows_before,
        "no effect row may change in the rebuild"
    );
    assert_eq!(
        effect_indexes(&conn),
        indexes_before,
        "the three indexes must keep their definition"
    );

    for (position, kind) in [
        "message_to_customer",
        "notify_whatsapp",
        "forward",
        "sync_calendar",
        "schedule_transition",
        "send_document",
    ]
    .into_iter()
    .enumerate()
    {
        conn.execute(
            "INSERT INTO flow_effects
                (id, org_id, case_id, execution_id, key, kind, state, created_at)
             VALUES (?1, 'org-old', 'case-old', 'exec-old', ?2, ?3, 'pending', ?4)",
            params![
                format!("eff-new-{kind}"),
                format!("new-{kind}"),
                kind,
                50 + position as i64
            ],
        )
        .unwrap_or_else(|error| panic!("kind {kind} must be accepted: {error}"));
    }
    let unknown = conn
        .execute(
            "INSERT INTO flow_effects
                (id, org_id, case_id, execution_id, key, kind, state, created_at)
             VALUES ('eff-unknown', 'org-old', 'case-old', 'exec-old', 'unknown',
                     'call_customer', 'pending', 70)",
            [],
        )
        .expect_err("an unknown kind is refused");
    assert!(unknown.to_string().contains("CHECK"), "{unknown}");
    let repeated = conn
        .execute(
            "INSERT INTO flow_effects
                (id, org_id, case_id, execution_id, key, kind, state, created_at)
             VALUES ('eff-repeat', 'org-old', 'case-old', 'exec-old', 'new-send_document',
                     'forward', 'pending', 80)",
            [],
        )
        .expect_err("a repeated key in the execution is refused");
    assert!(repeated.to_string().contains("UNIQUE"), "{repeated}");
    assert!(
        conn.execute(
            "INSERT INTO flow_effects
                (id, org_id, case_id, execution_id, key, kind, state, created_at)
             VALUES ('eff-bad-state', 'org-old', 'case-old', 'exec-old', 'bad-state',
                     'forward', 'delivered', 90)",
            [],
        )
        .is_err(),
        "an unknown state is refused"
    );

    let rows_final = effect_rows(&conn);
    let schema_final = schema_rows(&conn);
    let again = migrate(&conn, "harness.db", &path, HARNESS_MIGRATIONS, 3).expect("migrates again");
    assert!(again.already_up_to_date(), "{again:?}");
    assert_eq!(again.version_after, 49);
    assert_eq!(effect_rows(&conn), rows_final);
    assert_eq!(schema_rows(&conn), schema_final);
    assert_eq!(
        conn.query_row("PRAGMA integrity_check", [], |row| row.get::<_, String>(0))
            .expect("integrity"),
        "ok"
    );
    let foreign_keys: i64 = conn
        .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| {
            row.get(0)
        })
        .expect("foreign key check");
    assert_eq!(foreign_keys, 0);

    let fresh_path = folder.join("fresh.db");
    let fresh = connection(&fresh_path);
    migrate(&fresh, "harness.db", &fresh_path, HARNESS_MIGRATIONS, 1)
        .expect("migrates a fresh database");
    assert_eq!(
        schema_rows(&fresh),
        schema_final,
        "fresh and upgraded schemas must match"
    );
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn new_tables_carry_org_id_composite_keys_and_strict() {
    let scenario = Scenario::new("schema", 1_000);
    let conn = scenario.connection();
    for table in [
        "document_templates",
        "flow_revision_documents",
        "document_links",
    ] {
        let sql: String = conn
            .query_row(
                "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = ?1",
                [table],
                |row| row.get(0),
            )
            .expect("reads table sql");
        assert!(sql.contains("STRICT"), "{table} must be STRICT");
        assert!(sql.contains("org_id"), "{table} must carry org_id");
        assert!(
            sql.contains("PRIMARY KEY (org_id"),
            "{table} must key by org: {sql}"
        );
    }
    let columns: Vec<String> = conn
        .prepare("PRAGMA table_info(document_links)")
        .expect("table info")
        .query_map([], |row| row.get(1))
        .expect("columns")
        .collect::<rusqlite::Result<Vec<_>>>()
        .expect("collects");
    assert_eq!(
        columns,
        vec![
            "org_id",
            "code_hash",
            "attachment_id",
            "created_at",
            "expires_at"
        ],
        "document_links stores the hash of the code, never the code"
    );
    let effects_sql: String = conn
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'flow_effects'",
            [],
            |row| row.get(0),
        )
        .expect("reads flow_effects sql");
    assert!(effects_sql.contains("'send_document'"));
    for kind in [
        "message_to_customer",
        "notify_whatsapp",
        "forward",
        "sync_calendar",
        "schedule_transition",
    ] {
        assert!(effects_sql.contains(kind), "kind {kind} disappeared");
    }
    for index in [
        "ux_flow_effects_key",
        "ix_flow_effects_queue",
        "ix_flow_effects_org",
        "ux_document_links_code_hash",
        "ix_document_links_expires",
        "ix_flow_revision_documents_file",
    ] {
        let exists: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = ?1",
                [index],
                |row| row.get(0),
            )
            .expect("counts index");
        assert_eq!(exists, 1, "index {index} is missing");
    }
    assert!(
        scenario
            .store()
            .broken_foreign_keys()
            .expect("fk check")
            .is_empty()
    );
}

#[test]
fn saving_fields_requires_the_expected_version_and_validates_the_input() {
    let scenario = Scenario::new("templates", 1_000);
    let store = scenario.store();
    let org = scenario.org("templates");
    let other = scenario.org("other");
    let agent = scenario.agent(org, "assistant");
    let other_agent = scenario.agent(other, "assistant");
    let file = scenario.file(org, agent, "proposal.pdf", DOCUMENT_SHA);
    let other_file = scenario.file(other, other_agent, "other.pdf", OTHER_SHA);
    let templates = store.document_templates();

    assert_eq!(templates.get(org, file).expect("reads"), None);
    let created = templates
        .save(org, file, 0, draft(&one_field(), "admin"))
        .expect("creates the template");
    assert_eq!(created.version, 1);
    assert_eq!(created.status, DocumentStatus::Ready);
    assert_eq!(created.reason, None);
    assert!(!created.signed);
    assert_eq!(created.fields_json, one_field());
    assert_eq!(created.pages_json, pages());
    assert_eq!(created.updated_by, "admin");
    assert_eq!(created.created_at, 1_000);

    scenario.set_now(2_000);
    let updated = templates
        .save(org, file, 1, draft(&two_fields(), "editor"))
        .expect("saves a new version");
    assert_eq!(updated.version, 2);
    assert_eq!(updated.fields_json, two_fields());
    assert_eq!(updated.updated_by, "editor");
    assert_eq!(updated.created_at, 1_000);
    assert_eq!(updated.updated_at, 2_000);

    let stale = templates
        .save(org, file, 1, draft(&one_field(), "stale"))
        .expect_err("an old version is refused");
    match stale {
        StoreError::Domain(DomainError::VersionConflict {
            entity,
            id,
            expected,
            current,
        }) => {
            assert_eq!(entity, "document template");
            assert_eq!(id, file.to_string());
            assert_eq!(expected, 1);
            assert_eq!(current, 2);
        }
        other => panic!("expected version conflict, got {other:?}"),
    }
    let kept = templates
        .get(org, file)
        .expect("reads")
        .expect("template exists");
    assert_eq!(kept.fields_json, two_fields());
    assert_eq!(kept.version, 2);

    let missing = templates
        .save(other, other_file, 2, draft(&one_field(), "admin"))
        .expect_err("a missing template has no version 2");
    match missing {
        StoreError::Domain(DomainError::VersionConflict {
            expected, current, ..
        }) => {
            assert_eq!(expected, 2);
            assert_eq!(current, 0);
        }
        other => panic!("expected version conflict, got {other:?}"),
    }

    assert_eq!(templates.get(other, file).expect("reads"), None);
    assert_not_found(
        templates
            .save(other, file, 0, draft(&one_field(), "admin"))
            .map(|_| ()),
        "agent library file",
    );
    assert_not_found(
        templates
            .save(org, other_file, 0, draft(&one_field(), "admin"))
            .map(|_| ()),
        "agent library file",
    );

    assert_validation(
        templates.save(org, file, 2, draft("{not-json", "admin")),
        "fields_json",
    );
    assert_validation(
        templates.save(org, file, 2, draft("{}", "admin")),
        "fields_json",
    );
    let too_many: Vec<_> = (0..101)
        .map(|index| {
            serde_json::json!({
                "key": format!("field_{index}"),
                "label": format!("Field {index}"),
                "type": "text",
                "page": 1,
                "x": 0.1,
                "y": 0.1,
                "w": 0.1,
                "h": 0.02
            })
        })
        .collect();
    assert_validation(
        templates.save(
            org,
            file,
            2,
            draft(&serde_json::Value::Array(too_many).to_string(), "admin"),
        ),
        "fields_json",
    );
    let mut bad_pages = draft(&one_field(), "admin");
    bad_pages.pages_json = "{}".to_owned();
    assert_validation(templates.save(org, file, 2, bad_pages), "pages_json");
    assert_validation(
        templates.save(org, file, 2, draft(&one_field(), "  ")),
        "updated_by",
    );
    let mut no_reason = draft(&one_field(), "admin");
    no_reason.status = DocumentStatus::Unsupported;
    assert_validation(templates.save(org, file, 2, no_reason), "reason");
    let mut unexpected_reason = draft(&one_field(), "admin");
    unexpected_reason.reason = Some(DocumentReason::Encrypted);
    assert_validation(templates.save(org, file, 2, unexpected_reason), "reason");

    let mut unsupported = draft("[]", "inspector");
    unsupported.status = DocumentStatus::Unsupported;
    unsupported.reason = Some(DocumentReason::TooManyPages);
    unsupported.signed = true;
    let stored = templates
        .save(org, file, 2, unsupported)
        .expect("stores the unsupported state");
    assert_eq!(stored.version, 3);
    assert_eq!(stored.status, DocumentStatus::Unsupported);
    assert_eq!(stored.reason, Some(DocumentReason::TooManyPages));
    assert!(stored.signed);

    store
        .library()
        .delete(org, agent, file)
        .expect("deletes the file");
    assert_eq!(templates.get(org, file).expect("reads"), None);
    let conn = scenario.connection();
    let remaining: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM document_templates WHERE file_id = ?1",
            [file.to_string()],
            |row| row.get(0),
        )
        .expect("counts templates");
    assert_eq!(remaining, 0, "deleting the file removes its fields");
}

#[test]
fn usage_finds_active_published_flows_and_running_executions_by_org() {
    let scenario = Scenario::new("usage", 1_000);
    let store = scenario.store();
    let org = scenario.org("usage");
    let other = scenario.org("other");
    let agent = scenario.agent(org, "assistant");
    let file_a = scenario.file(org, agent, "proposal.pdf", DOCUMENT_SHA);
    let file_b = scenario.file(org, agent, "contract.pdf", OTHER_SHA);
    let free_sha = sha256_hex("free");
    let file_free = scenario.file(org, agent, "free.pdf", &free_sha);

    let active = flow(&scenario, org, "proposal", "Business proposal");
    let active_revision = publish(&scenario, org, &active);
    snapshot(
        &scenario,
        org,
        active_revision,
        "send_proposal",
        file_a,
        &one_field(),
    );
    store
        .flows()
        .release(org, agent, active.id)
        .expect("releases the flow");
    let _running = start_execution(&scenario, org, agent, &active, active_revision, "a1");
    let finished = start_execution(&scenario, org, agent, &active, active_revision, "a2");
    scenario
        .connection()
        .execute(
            "UPDATE flow_executions SET status = 'completed', completed_at = 1
              WHERE org_id = ?1 AND id = ?2",
            params![org.to_string(), finished.execution.id.to_string()],
        )
        .expect("finishes the second execution");

    let contract = flow(&scenario, org, "contract", "Active contract");
    let contract_revision = publish(&scenario, org, &contract);
    snapshot(
        &scenario,
        org,
        contract_revision,
        "send_contract",
        file_a,
        &one_field(),
    );

    let inactive = flow(&scenario, org, "legacy", "Legacy flow");
    let inactive_revision = publish(&scenario, org, &inactive);
    snapshot(
        &scenario,
        org,
        inactive_revision,
        "send_proposal",
        file_a,
        &one_field(),
    );
    let inactive_current = store.flows().get(org, inactive.id).expect("reads the flow");
    let inactive_after = store
        .flows()
        .update_status_audited(
            org,
            inactive.id,
            inactive_current.version,
            Status::Inactive,
            NewAuditEntry {
                actor_kind: "admin_token".to_owned(),
                actor_id: None,
                action: "flow_update".to_owned(),
                entity: "flow".to_owned(),
                entity_id: Some(inactive.id.to_string()),
                detail_json: "{}".to_owned(),
            },
        )
        .expect("deactivates the flow");
    assert_eq!(inactive_after.status, Status::Inactive);

    let other_flow = flow(&scenario, org, "other", "Other flow");
    let other_revision = publish(&scenario, org, &other_flow);
    snapshot(
        &scenario,
        org,
        other_revision,
        "send_contract",
        file_b,
        &one_field(),
    );

    let usage = store
        .document_templates()
        .usage(org, file_a)
        .expect("reads usage");
    assert!(usage.in_use());
    assert_eq!(usage.active_executions, 1);
    let names: Vec<&str> = usage
        .flows
        .iter()
        .map(|entry| entry.name.as_str())
        .collect();
    assert_eq!(names, vec!["Active contract", "Business proposal"]);
    assert_eq!(
        usage
            .flows
            .iter()
            .map(|entry| entry.flow_id)
            .collect::<Vec<_>>(),
        vec![contract.id, active.id]
    );

    let other_usage = store
        .document_templates()
        .usage(org, file_b)
        .expect("reads usage");
    assert_eq!(other_usage.active_executions, 0);
    assert_eq!(other_usage.flows.len(), 1);
    assert_eq!(other_usage.flows[0].flow_id, other_flow.id);
    assert_eq!(other_usage.flows[0].name, "Other flow");
    assert!(other_usage.in_use());

    let free_usage = store
        .document_templates()
        .usage(org, file_free)
        .expect("reads usage");
    assert!(free_usage.flows.is_empty());
    assert_eq!(free_usage.active_executions, 0);
    assert!(!free_usage.in_use());

    assert_not_found(
        store.document_templates().usage(other, file_a),
        "agent library file",
    );
}

#[test]
fn revision_documents_are_kept_per_revision_component_and_org() {
    let scenario = Scenario::new("revision-docs", 5_000);
    let store = scenario.store();
    let org = scenario.org("docs");
    let other = scenario.org("other");
    let agent = scenario.agent(org, "assistant");
    let other_agent = scenario.agent(other, "assistant");
    let file = scenario.file(org, agent, "proposal.pdf", DOCUMENT_SHA);
    let other_file = scenario.file(other, other_agent, "other.pdf", OTHER_SHA);
    let first = flow(&scenario, org, "proposal", "Proposal");
    let revision = publish(&scenario, org, &first);
    let second = flow(&scenario, org, "contract", "Contract");
    let second_revision = publish(&scenario, org, &second);
    let other_flow = flow(&scenario, other, "other", "Other");
    let other_revision = publish(&scenario, other, &other_flow);

    let documents = store.flow_documents();
    assert!(documents.list(org, revision).expect("lists").is_empty());
    let saved = documents
        .save(
            org,
            revision,
            vec![
                NewFlowRevisionDocument {
                    component_id: "send_proposal".to_owned(),
                    file_id: file,
                    sha256: DOCUMENT_SHA.to_owned(),
                    name: "proposal.pdf".to_owned(),
                    fields_json: one_field(),
                },
                NewFlowRevisionDocument {
                    component_id: "attachment".to_owned(),
                    file_id: file,
                    sha256: DOCUMENT_SHA.to_owned(),
                    name: "proposal.pdf".to_owned(),
                    fields_json: two_fields(),
                },
            ],
        )
        .expect("saves the snapshot");
    assert_eq!(saved.len(), 2);
    assert_eq!(
        saved
            .iter()
            .map(|entry| entry.component_id.as_str())
            .collect::<Vec<_>>(),
        vec!["attachment", "send_proposal"]
    );
    assert_eq!(saved[0].org_id, org);
    assert_eq!(saved[0].revision_id, revision);
    assert_eq!(saved[0].file_id, file);
    assert_eq!(saved[0].sha256, DOCUMENT_SHA);
    assert_eq!(saved[0].name, "proposal.pdf");
    assert_eq!(saved[0].created_at, 5_000);

    let found = documents
        .get(org, revision, "attachment")
        .expect("reads by revision and component");
    assert_eq!(found.fields_json, two_fields());
    assert_not_found(
        documents.get(org, revision, "missing").map(|_| ()),
        "flow revision document",
    );
    assert_not_found(
        documents.get(org, other_revision, "attachment").map(|_| ()),
        "flow revision document",
    );
    assert!(documents.list(other, revision).expect("lists").is_empty());
    assert!(
        documents
            .list(org, second_revision)
            .expect("lists")
            .is_empty()
    );

    assert_validation(
        documents.save(
            org,
            revision,
            vec![NewFlowRevisionDocument {
                component_id: "attachment".to_owned(),
                file_id: file,
                sha256: DOCUMENT_SHA.to_owned(),
                name: "proposal.pdf".to_owned(),
                fields_json: one_field(),
            }],
        ),
        "component_id",
    );
    assert_not_found(
        documents
            .save(
                other,
                revision,
                vec![NewFlowRevisionDocument {
                    component_id: "other_org".to_owned(),
                    file_id: other_file,
                    sha256: OTHER_SHA.to_owned(),
                    name: "other.pdf".to_owned(),
                    fields_json: one_field(),
                }],
            )
            .map(|_| ()),
        "flow revision",
    );
    assert_not_found(
        documents
            .save(
                org,
                revision,
                vec![NewFlowRevisionDocument {
                    component_id: "foreign_file".to_owned(),
                    file_id: other_file,
                    sha256: OTHER_SHA.to_owned(),
                    name: "other.pdf".to_owned(),
                    fields_json: one_field(),
                }],
            )
            .map(|_| ()),
        "agent library file",
    );
    assert_validation(
        documents.save(
            org,
            second_revision,
            vec![NewFlowRevisionDocument {
                component_id: "   ".to_owned(),
                file_id: file,
                sha256: DOCUMENT_SHA.to_owned(),
                name: "proposal.pdf".to_owned(),
                fields_json: one_field(),
            }],
        ),
        "component_id",
    );
    assert_validation(
        documents.save(
            org,
            second_revision,
            vec![NewFlowRevisionDocument {
                component_id: "send".to_owned(),
                file_id: file,
                sha256: "abc".to_owned(),
                name: "proposal.pdf".to_owned(),
                fields_json: one_field(),
            }],
        ),
        "sha256",
    );
    assert_validation(
        documents.save(
            org,
            second_revision,
            vec![NewFlowRevisionDocument {
                component_id: "send".to_owned(),
                file_id: file,
                sha256: DOCUMENT_SHA.to_owned(),
                name: " ".to_owned(),
                fields_json: one_field(),
            }],
        ),
        "name",
    );
    assert_validation(
        documents.save(
            org,
            second_revision,
            vec![NewFlowRevisionDocument {
                component_id: "send".to_owned(),
                file_id: file,
                sha256: DOCUMENT_SHA.to_owned(),
                name: "proposal.pdf".to_owned(),
                fields_json: "{}".to_owned(),
            }],
        ),
        "fields_json",
    );

    let cross_org_insert = scenario
        .connection()
        .execute(
            "INSERT INTO flow_revision_documents
                (org_id, revision_id, component_id, file_id, sha256, name, fields_json, created_at)
             VALUES (?1, ?2, 'cross', ?3, ?4, 'other.pdf', '[]', 1)",
            params![
                other.to_string(),
                revision.to_string(),
                other_file.to_string(),
                OTHER_SHA
            ],
        )
        .expect_err("the database refuses a revision of another org");
    assert!(
        cross_org_insert.to_string().contains("FOREIGN KEY"),
        "{cross_org_insert}"
    );

    store
        .flows()
        .delete(org, first.id, false)
        .expect("deletes the flow");
    assert!(documents.list(org, revision).expect("lists").is_empty());
    assert!(
        documents
            .list(org, second_revision)
            .expect("lists")
            .is_empty()
    );
}

#[test]
fn links_store_only_the_code_hash_and_respect_expiry_and_org() {
    let scenario = Scenario::new("links", 1_000);
    let store = scenario.store();
    let org_a = scenario.org("links-a");
    let org_b = scenario.org("links-b");
    let agent_a = scenario.agent(org_a, "assistant");
    let agent_b = scenario.agent(org_b, "assistant");
    let attachment_a = attachment(&scenario, org_a, agent_a, "doc-a");
    let attachment_a2 = attachment(&scenario, org_a, agent_a, "doc-a2");
    let attachment_b = attachment(&scenario, org_b, agent_b, "doc-b");
    let links = store.document_links();

    let token = "token-one-visible-only-to-the-caller";
    let hash_one = sha256_hex(token);
    assert_ne!(token, hash_one);
    let link = links
        .create(
            org_a,
            NewDocumentLink {
                attachment_id: attachment_a,
                code_hash: hash_one.clone(),
                expires_at: 2_000,
            },
        )
        .expect("creates the link");
    assert_eq!(link.org_id, org_a);
    assert_eq!(link.code_hash, hash_one);
    assert_eq!(link.attachment_id, attachment_a);
    assert_eq!(link.created_at, 1_000);
    assert_eq!(link.expires_at, 2_000);

    let stored: Vec<String> = scenario
        .connection()
        .prepare(
            "SELECT org_id || '|' || code_hash || '|' || attachment_id || '|' || created_at
                    || '|' || expires_at FROM document_links",
        )
        .expect("prepares")
        .query_map([], |row| row.get(0))
        .expect("queries")
        .collect::<rusqlite::Result<Vec<_>>>()
        .expect("collects");
    assert_eq!(stored.len(), 1);
    assert!(!stored[0].contains(token));
    assert!(stored[0].contains(&hash_one));
    let token_columns: i64 = scenario
        .connection()
        .query_row(
            "SELECT COUNT(*) FROM pragma_table_info('document_links')
              WHERE name IN ('code', 'token', 'secret')",
            [],
            |row| row.get(0),
        )
        .expect("counts columns");
    assert_eq!(token_columns, 0, "no plaintext code column exists");

    assert_eq!(
        links
            .get(org_a, &hash_one)
            .expect("reads")
            .map(|item| item.attachment_id),
        Some(attachment_a)
    );
    assert_eq!(links.get(org_b, &hash_one).expect("reads"), None);
    assert_eq!(
        links
            .resolve(&hash_one, 1_999)
            .expect("resolves")
            .map(|item| item.org_id),
        Some(org_a)
    );
    assert_eq!(links.resolve(&hash_one, 2_000).expect("resolves"), None);
    assert!(!links.revoke(org_b, &hash_one).expect("revokes"));
    assert!(links.revoke(org_a, &hash_one).expect("revokes"));
    assert_eq!(links.get(org_a, &hash_one).expect("reads"), None);
    assert_eq!(links.resolve(&hash_one, 1_500).expect("resolves"), None);
    assert!(!links.revoke(org_a, &hash_one).expect("revokes"));

    let hash_two = sha256_hex("token-two");
    links
        .create(
            org_a,
            NewDocumentLink {
                attachment_id: attachment_a2,
                code_hash: hash_two.clone(),
                expires_at: 1_500,
            },
        )
        .expect("creates the second link");
    let hash_three = sha256_hex("token-three");
    links
        .create(
            org_b,
            NewDocumentLink {
                attachment_id: attachment_b,
                code_hash: hash_three.clone(),
                expires_at: 2_500,
            },
        )
        .expect("creates the link of the other org");

    assert_validation(
        links.create(
            org_a,
            NewDocumentLink {
                attachment_id: attachment_a,
                code_hash: hash_two.clone(),
                expires_at: 5_000,
            },
        ),
        "code_hash",
    );
    assert_validation(
        links.create(
            org_b,
            NewDocumentLink {
                attachment_id: attachment_b,
                code_hash: hash_two.clone(),
                expires_at: 5_000,
            },
        ),
        "code_hash",
    );
    assert_validation(
        links.create(
            org_a,
            NewDocumentLink {
                attachment_id: attachment_a,
                code_hash: "short".to_owned(),
                expires_at: 5_000,
            },
        ),
        "code_hash",
    );
    assert_validation(
        links.create(
            org_a,
            NewDocumentLink {
                attachment_id: attachment_a,
                code_hash: sha256_hex("past"),
                expires_at: 1_000,
            },
        ),
        "expires_at",
    );
    assert_not_found(
        links
            .create(
                org_b,
                NewDocumentLink {
                    attachment_id: attachment_a,
                    code_hash: sha256_hex("foreign"),
                    expires_at: 5_000,
                },
            )
            .map(|_| ()),
        "attachment",
    );

    assert_eq!(links.purge_expired(org_b, 1_600).expect("purges"), 0);
    assert_eq!(links.purge_expired(org_a, 1_600).expect("purges"), 1);
    assert_eq!(links.get(org_a, &hash_two).expect("reads"), None);
    assert_eq!(
        links
            .resolve(&hash_three, 2_000)
            .expect("resolves")
            .map(|item| item.org_id),
        Some(org_b)
    );
    assert_eq!(links.resolve(&hash_three, 2_500).expect("resolves"), None);
    assert_eq!(links.purge_expired(org_a, 1_600).expect("purges"), 0);
    assert_eq!(links.purge_expired(org_b, 2_500).expect("purges"), 1);
    assert_eq!(links.get(org_b, &hash_three).expect("reads"), None);

    let cross_org_insert = scenario
        .connection()
        .execute(
            "INSERT INTO document_links
                (org_id, code_hash, attachment_id, created_at, expires_at)
             VALUES (?1, ?2, ?3, 1, 10)",
            params![
                org_b.to_string(),
                sha256_hex("cross"),
                attachment_a.to_string()
            ],
        )
        .expect_err("the database refuses an attachment of another org");
    assert!(
        cross_org_insert.to_string().contains("FOREIGN KEY"),
        "{cross_org_insert}"
    );
}

#[test]
fn usage_keeps_a_flow_visible_from_a_running_execution_until_it_ends() {
    let scenario = Scenario::new("usage-revision", 1_000);
    let store = scenario.store();
    let org = scenario.org("usage-revision");
    let agent = scenario.agent(org, "assistant");
    let file = scenario.file(org, agent, "proposal.pdf", DOCUMENT_SHA);

    let old = flow(&scenario, org, "old_revision", "Flow with old revision");
    let revision_one = publish(&scenario, org, &old);
    snapshot(
        &scenario,
        org,
        revision_one,
        "send_proposal",
        file,
        &one_field(),
    );
    store
        .flows()
        .release(org, agent, old.id)
        .expect("releases the old flow");
    let old_running = start_execution(&scenario, org, agent, &old, revision_one, "old-1");
    let after_first = store.flows().get(org, old.id).expect("reads the flow");
    let revision_two = publish(&scenario, org, &after_first);
    assert_ne!(revision_one, revision_two);
    assert!(
        store
            .flow_documents()
            .list(org, revision_two)
            .expect("lists")
            .is_empty()
    );

    let current = flow(
        &scenario,
        org,
        "current_revision",
        "Flow on current revision",
    );
    let current_revision = publish(&scenario, org, &current);
    snapshot(
        &scenario,
        org,
        current_revision,
        "send_proposal",
        file,
        &one_field(),
    );
    store
        .flows()
        .release(org, agent, current.id)
        .expect("releases the current flow");
    let _current_running = start_execution(
        &scenario,
        org,
        agent,
        &current,
        current_revision,
        "current-1",
    );

    let usage = store
        .document_templates()
        .usage(org, file)
        .expect("reads usage");
    assert!(usage.in_use());
    assert_eq!(usage.active_executions, 2);
    let mut ids: Vec<_> = usage.flows.iter().map(|entry| entry.flow_id).collect();
    ids.sort();
    let mut expected = vec![current.id, old.id];
    expected.sort();
    assert_eq!(ids, expected, "a flow used twice appears only once");
    let names: Vec<&str> = usage
        .flows
        .iter()
        .map(|entry| entry.name.as_str())
        .collect();
    assert_eq!(
        names,
        vec!["Flow on current revision", "Flow with old revision"]
    );

    scenario
        .connection()
        .execute(
            "UPDATE flow_executions SET status = 'completed', completed_at = 1
              WHERE org_id = ?1 AND id = ?2",
            params![org.to_string(), old_running.execution.id.to_string()],
        )
        .expect("finishes the old execution");

    let after = store
        .document_templates()
        .usage(org, file)
        .expect("reads usage");
    assert!(after.in_use());
    assert_eq!(after.active_executions, 1);
    assert_eq!(after.flows.len(), 1);
    assert_eq!(after.flows[0].flow_id, current.id);
    assert_eq!(after.flows[0].name, "Flow on current revision");
}
