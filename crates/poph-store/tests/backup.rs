use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use poph_store::backup::{ImportTarget, OrgSnapshot};
use poph_store::{
    AdminIntegration, Direction, DocumentStatus, DocumentTemplateDraft, Flow, IntegrationOwner,
    NewAgent, NewConversation, NewFlow, NewFlowRevisionDocument, NewLibraryFile, NewMessage,
    NewOrg, Origin, RevisionPublication, Role, Store, StoreError, TransitionOutcome,
};
use poph_types::{
    AgentId, AttachmentId, ConversationId, DomainError, FileId, IntegrationId, OrgId, RevisionId,
};
use rusqlite::Connection;
use serde_json::{Value, json};

struct Scenario {
    folder: PathBuf,
    store: Option<Store>,
}

impl Scenario {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!(
            "poph-backup-owner-{label}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("creates the test folder");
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

    fn connection(&self) -> Connection {
        Connection::open(self.folder.join("harness.db")).expect("opens to check")
    }

    fn count(&self, sql: &str, parameters: &[String]) -> i64 {
        self.connection()
            .query_row(sql, rusqlite::params_from_iter(parameters.iter()), |row| {
                row.get(0)
            })
            .expect("counts the rows")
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

    fn member(&self, org: OrgId, actor: &str, configuration: Value) -> AdminIntegration {
        self.store()
            .create_org_integration(
                org,
                IntegrationOwner::Member(actor.to_owned()),
                "whatsapp".to_owned(),
                "active".to_owned(),
                configuration,
                None,
            )
            .expect("creates the member channel")
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        self.store = None;
        let _ = fs::remove_dir_all(&self.folder);
    }
}

struct Source {
    org: OrgId,
    agent: AgentId,
    integration: IntegrationId,
    snapshot: OrgSnapshot,
}

fn member_source(scenario: &Scenario, slug: &str, owner: &str) -> Source {
    let org = scenario.org(slug);
    let agent = scenario.agent(org, "seller");
    let channel = scenario.member(org, owner, json!({ "evolution_instance_name": "line" }));
    let snapshot = scenario.store().org_snapshot(org, false).expect("snapshot");
    Source {
        org,
        agent,
        integration: channel.id.parse().expect("integration id"),
        snapshot,
    }
}

fn assert_validation<T: std::fmt::Debug>(outcome: TransitionOutcome<T>, expected: &str) {
    match outcome {
        Err(StoreError::Domain(DomainError::Validation { field, reason })) => {
            assert_eq!(field, expected);
            assert!(!reason.trim().is_empty(), "empty reason");
        }
        other => panic!("expected validation on {expected}, got {other:?}"),
    }
}

fn assert_actor_conflict<T: std::fmt::Debug>(outcome: TransitionOutcome<T>, actor: &str) {
    match outcome {
        Err(StoreError::Domain(DomainError::Conflict { entity, id, reason })) => {
            assert_eq!(entity, "actor");
            assert_eq!(id, actor);
            assert!(!reason.trim().is_empty(), "empty reason");
        }
        other => panic!("expected conflict for {actor}, got {other:?}"),
    }
}

fn integration_row(snapshot: &mut OrgSnapshot) -> &mut serde_json::Map<String, Value> {
    snapshot
        .tables
        .get_mut("integrations")
        .expect("integrations table")
        .first_mut()
        .expect("integration row")
        .as_object_mut()
        .expect("integration object")
}

fn empty_database(scenario: &Scenario) -> bool {
    scenario.count("SELECT count(*) FROM orgs", &[]) == 0
        && scenario.count("SELECT count(*) FROM agents", &[]) == 0
        && scenario.count("SELECT count(*) FROM integrations", &[]) == 0
}

#[test]
fn member_owned_snapshot_round_trip_keeps_the_owner_and_anchor() {
    let origin = Scenario::new("round-trip-origin");
    let source = member_source(&origin, "origin", "user:alice");
    let anchor = origin
        .store()
        .agents()
        .no_assistant_anchor(source.org)
        .expect("reads anchor")
        .expect("anchor exists");

    let target = Scenario::new("round-trip-target");
    let report = target
        .store()
        .import_snapshot(source.snapshot, ImportTarget::Origin)
        .expect("imports the snapshot");
    assert!(report.created_org);
    let imported = target
        .store()
        .get_org_integration(source.org, source.integration)
        .expect("reads imported channel");
    assert_eq!(imported.owner_actor_id.as_deref(), Some("user:alice"));
    assert_eq!(imported.owner_kind(), "member");
    assert!(!imported.has_assistant);
    assert_eq!(imported.agent_id, anchor);
    assert_eq!(
        target
            .store()
            .agents()
            .no_assistant_anchor(source.org)
            .expect("reads anchor"),
        Some(anchor)
    );
    let read = target
        .store()
        .channel_integration(source.org, source.integration)
        .expect("reads channel")
        .expect("channel exists");
    assert_eq!(read.owner_actor_id.as_deref(), Some("user:alice"));
    assert_eq!(read.owner_kind(), "member");
    assert!(!read.has_assistant);
}

#[test]
fn import_rejects_an_ordinary_assistant_with_a_member_owner_and_rolls_back() {
    let origin = Scenario::new("ordinary-origin");
    let source = member_source(&origin, "origin", "user:alice");
    let mut snapshot = source.snapshot;
    let row = integration_row(&mut snapshot);
    row.insert(
        "agent_id".to_owned(),
        Value::String(source.agent.to_string()),
    );
    assert_eq!(
        row.get("owner_actor_id"),
        Some(&Value::String("user:alice".to_owned()))
    );

    let target = Scenario::new("ordinary-target");
    assert_validation(
        target
            .store()
            .import_snapshot(snapshot.clone(), ImportTarget::Origin),
        "agent_id",
    );
    assert!(
        empty_database(&target),
        "the rollback leaves no partial rows"
    );
    assert!(target.store().orgs().get(source.org).is_err());

    let protected = Scenario::new("ordinary-protected");
    assert_validation(
        protected
            .store()
            .import_protected_snapshot(snapshot, ImportTarget::Origin, true),
        "agent_id",
    );
    assert!(
        empty_database(&protected),
        "the protected import rolls back too"
    );
}

#[test]
fn older_snapshot_overwriting_a_member_channel_with_an_ordinary_agent_is_rejected() {
    let origin = Scenario::new("older-origin");
    let source = member_source(&origin, "origin", "user:alice");
    let target = Scenario::new("older-target");
    target
        .store()
        .import_snapshot(source.snapshot.clone(), ImportTarget::Origin)
        .expect("first import");
    let before = target
        .store()
        .org_snapshot(source.org, false)
        .expect("snapshot before")
        .tables;

    let mut old_snapshot = source.snapshot.clone();
    let row = integration_row(&mut old_snapshot);
    assert!(row.remove("owner_actor_id").is_some());
    row.insert(
        "agent_id".to_owned(),
        Value::String(source.agent.to_string()),
    );
    assert_validation(
        target
            .store()
            .import_snapshot(old_snapshot.clone(), ImportTarget::Origin),
        "agent_id",
    );
    let after = target
        .store()
        .org_snapshot(source.org, false)
        .expect("snapshot after")
        .tables;
    assert_eq!(after, before, "the refused overwrite changes nothing");
    let kept = target
        .store()
        .get_org_integration(source.org, source.integration)
        .expect("reads kept channel");
    assert_eq!(kept.owner_actor_id.as_deref(), Some("user:alice"));
    assert_eq!(kept.owner_kind(), "member");

    let clean = Scenario::new("older-clean");
    clean
        .store()
        .import_snapshot(old_snapshot, ImportTarget::Origin)
        .expect("imports an old snapshot into a clean org");
    let imported = clean
        .store()
        .get_org_integration(source.org, source.integration)
        .expect("reads imported channel");
    assert_eq!(imported.owner_actor_id, None);
    assert_eq!(imported.owner_kind(), "agent");
    assert_eq!(imported.agent_id, source.agent);
}

#[test]
fn import_rejects_an_offboarded_owner_and_rolls_back() {
    let origin = Scenario::new("offboarded-origin");
    let source = member_source(&origin, "origin", "user:bob");
    let target = Scenario::new("offboarded-target");
    let target_org = target.org("target");
    target
        .store()
        .actor_offboarding()
        .apply(target_org, "evt-offboard", "user:bob", 1_000)
        .expect("offboards bob");

    assert_actor_conflict(
        target
            .store()
            .import_snapshot(source.snapshot, ImportTarget::Existing(target_org)),
        "user:bob",
    );
    assert_eq!(
        target.count(
            "SELECT count(*) FROM agents WHERE org_id = ?1",
            &[target_org.to_string()]
        ),
        0,
        "the refused import leaves no agent"
    );
    assert_eq!(
        target.count(
            "SELECT count(*) FROM integrations WHERE org_id = ?1",
            &[target_org.to_string()]
        ),
        0,
        "the refused import leaves no integration"
    );
    assert!(target.store().orgs().get(target_org).is_ok());
}

#[test]
fn import_rejects_department_key_on_a_member_channel_including_null() {
    let origin = Scenario::new("department-origin");
    let source = member_source(&origin, "origin", "user:alice");
    for configuration in [
        "{\"department_id\":\"department-1\"}",
        "{\"department_id\":null}",
        "not-json",
    ] {
        let mut snapshot = source.snapshot.clone();
        let row = integration_row(&mut snapshot);
        row.insert(
            "config_json".to_owned(),
            Value::String(configuration.to_owned()),
        );
        let target = Scenario::new("department-target");
        let expected = if configuration == "not-json" {
            "config_json"
        } else {
            "department_id"
        };
        assert_validation(
            target
                .store()
                .import_snapshot(snapshot, ImportTarget::Origin),
            expected,
        );
        assert!(
            empty_database(&target),
            "the refused member configuration leaves no partial rows"
        );
    }
}

#[test]
fn import_rejects_invalid_stored_owner_actor() {
    let origin = Scenario::new("actor-origin");
    let source = member_source(&origin, "origin", "user:alice");
    let too_long = "u".repeat(201);
    for actor in ["", "   ", " user:alice ", too_long.as_str()] {
        let mut snapshot = source.snapshot.clone();
        let row = integration_row(&mut snapshot);
        row.insert("owner_actor_id".to_owned(), Value::String(actor.to_owned()));
        let target = Scenario::new("actor-target");
        assert_validation(
            target
                .store()
                .import_snapshot(snapshot, ImportTarget::Origin),
            "owner_actor_id",
        );
        assert!(
            empty_database(&target),
            "the refused owner actor leaves no partial rows"
        );
    }
}

#[test]
fn snapshot_carries_message_replies_only_with_conversations() {
    let origin = Scenario::new("replies-origin");
    let org = origin.org("replies");
    let with_conversations = origin.store().org_snapshot(org, true).expect("snapshot");
    assert!(with_conversations.tables.contains_key("message_replies"));
    let without_conversations = origin.store().org_snapshot(org, false).expect("snapshot");
    assert!(!without_conversations.tables.contains_key("message_replies"));
    let target = Scenario::new("replies-target");
    let report = target
        .store()
        .import_snapshot(with_conversations, ImportTarget::Origin)
        .expect("imports the snapshot");
    assert!(report.created_org);
    assert_eq!(target.count("SELECT count(*) FROM message_replies", &[]), 0);
}

const FILE_SHA: &str = "0d88730353705d4d4896c6fc2c36d46eca3b146aa069b51be7cdd2a0bceac2b6";
const REVISION_SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const ATTACHMENT_SHA: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

fn fields_json() -> String {
    json!([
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

fn pages_json() -> String {
    json!([{ "number": 1, "width": 595.0, "height": 842.0 }]).to_string()
}

fn library_file(scenario: &Scenario, org: OrgId, agent: AgentId, sha: &str) -> FileId {
    scenario
        .store()
        .library()
        .create(
            org,
            NewLibraryFile {
                agent_id: agent,
                name: "proposal.pdf".to_owned(),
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

fn publish_revision(scenario: &Scenario, org: OrgId, flow: &Flow) -> RevisionId {
    scenario
        .store()
        .revisions()
        .publish_revision(
            org,
            flow.id,
            RevisionPublication {
                expected: flow.version,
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

fn document_org(
    scenario: &Scenario,
    slug: &str,
    revision_sha: &str,
) -> (OrgId, AgentId, FileId, Flow, RevisionId) {
    let org = scenario.org(slug);
    let agent = scenario.agent(org, "seller");
    let file = library_file(scenario, org, agent, FILE_SHA);
    let flow = scenario
        .store()
        .flows()
        .create(
            org,
            NewFlow {
                slug: "proposal_flow".to_owned(),
                name: "Proposal flow".to_owned(),
                description: String::new(),
                draft_source: String::new(),
            },
        )
        .expect("creates the flow");
    let revision = publish_revision(scenario, org, &flow);
    scenario
        .store()
        .flow_documents()
        .save(
            org,
            revision,
            vec![NewFlowRevisionDocument {
                component_id: "send_proposal".to_owned(),
                file_id: file,
                sha256: revision_sha.to_owned(),
                name: "proposal.pdf".to_owned(),
                fields_json: fields_json(),
            }],
        )
        .expect("saves the revision document");
    (org, agent, file, flow, revision)
}

fn save_template(scenario: &Scenario, org: OrgId, file: FileId) -> poph_store::DocumentTemplate {
    scenario
        .store()
        .document_templates()
        .save(
            org,
            file,
            0,
            DocumentTemplateDraft {
                status: DocumentStatus::Ready,
                reason: None,
                signed: false,
                pages_json: pages_json(),
                fields_json: fields_json(),
                updated_by: "user:alice".to_owned(),
            },
        )
        .expect("saves the template");
    scenario
        .store()
        .document_templates()
        .save(
            org,
            file,
            1,
            DocumentTemplateDraft {
                status: DocumentStatus::Ready,
                reason: None,
                signed: true,
                pages_json: pages_json(),
                fields_json: fields_json(),
                updated_by: "user:alice".to_owned(),
            },
        )
        .expect("saves the template again")
}

fn seed_attachment(
    scenario: &Scenario,
    org: OrgId,
    agent: AgentId,
    label: &str,
) -> (AttachmentId, ConversationId) {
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
    scenario
        .connection()
        .execute(
            "INSERT INTO attachments
                (id, org_id, message_id, name, mime, size_bytes, sha256, blob_path, created_at)
             VALUES (?1, ?2, ?3, ?4, 'application/pdf', 10, ?5, ?6, 1)",
            rusqlite::params![
                id.to_string(),
                org.to_string(),
                message.id.to_string(),
                format!("{label}.pdf"),
                ATTACHMENT_SHA,
                format!("orgs/{org}/attachments/{ATTACHMENT_SHA}")
            ],
        )
        .expect("inserts the attachment");
    (id, conversation.id)
}

fn seed_link(
    scenario: &Scenario,
    org: OrgId,
    attachment: AttachmentId,
    code_hash: &str,
    expires_at: i64,
) {
    scenario
        .connection()
        .execute(
            "INSERT INTO document_links (org_id, code_hash, attachment_id, created_at, expires_at)
             VALUES (?1, ?2, ?3, 1, ?4)",
            rusqlite::params![
                org.to_string(),
                code_hash,
                attachment.to_string(),
                expires_at
            ],
        )
        .expect("inserts the document link");
}

#[test]
fn document_snapshot_round_trip_keeps_templates_and_revision_documents_but_not_links() {
    let origin = Scenario::new("documents-origin");
    let (org, agent, file, _flow, revision) = document_org(&origin, "documents", FILE_SHA);
    let template = save_template(&origin, org, file);
    assert_eq!(template.version, 2);
    let revision_documents = origin
        .store()
        .flow_documents()
        .list(org, revision)
        .expect("lists the revision documents");
    let (attachment, _conversation) = seed_attachment(&origin, org, agent, "backup-link");
    let code_hash = "c".repeat(64);
    seed_link(
        &origin,
        org,
        attachment,
        &code_hash,
        origin.store().now() + 60_000,
    );
    assert_eq!(
        origin.count("SELECT count(*) FROM document_links", &[]),
        1,
        "the link exists in the origin"
    );

    let snapshot = origin.store().org_snapshot(org, false).expect("snapshot");
    let templates = &snapshot.tables["document_templates"];
    assert_eq!(templates.len(), 1);
    assert_eq!(templates[0]["version"], json!(2));
    assert_eq!(templates[0]["signed"], json!(1));
    assert_eq!(templates[0]["updated_by"], json!("user:alice"));
    assert!(
        templates[0]["fields_json"]
            .as_str()
            .expect("fields text")
            .contains("\"accept\""),
        "the exported fields carry the second save"
    );
    assert!(
        templates[0]["pages_json"]
            .as_str()
            .expect("pages text")
            .contains("595"),
        "the exported pages are preserved"
    );
    let documents = &snapshot.tables["flow_revision_documents"];
    assert_eq!(documents.len(), 1);
    assert_eq!(documents[0]["sha256"], json!(FILE_SHA));
    assert_eq!(documents[0]["name"], json!("proposal.pdf"));
    assert_eq!(documents[0]["component_id"], json!("send_proposal"));
    assert!(
        documents[0]["fields_json"]
            .as_str()
            .expect("frozen fields text")
            .contains("\"accept\""),
        "the frozen fields copy travels"
    );
    assert!(
        !snapshot.tables.contains_key("document_links"),
        "links stay out of the backup"
    );

    let target = Scenario::new("documents-target");
    let report = target
        .store()
        .import_snapshot(snapshot, ImportTarget::Origin)
        .expect("imports the snapshot");
    assert!(report.created_org);
    assert_eq!(report.tables["document_templates"].inserted, 1);
    assert_eq!(report.tables["flow_revision_documents"].inserted, 1);
    assert_eq!(
        target
            .store()
            .document_templates()
            .get(org, file)
            .expect("reads the imported template"),
        Some(template),
        "version, pages, fields, author and dates survive"
    );
    assert_eq!(
        target
            .store()
            .flow_documents()
            .list(org, revision)
            .expect("lists the imported revision documents"),
        revision_documents,
        "hash, name and the frozen copy survive"
    );
    assert_eq!(
        target.count("SELECT count(*) FROM document_links", &[]),
        0,
        "no link is imported"
    );
    assert_eq!(
        target
            .store()
            .document_links()
            .get(org, &code_hash)
            .expect("reads the imported link"),
        None
    );
}

#[test]
fn older_snapshot_without_document_tables_imports_without_them() {
    let origin = Scenario::new("older-documents-origin");
    let (org, _agent, file, _flow, _revision) = document_org(&origin, "older-documents", FILE_SHA);
    save_template(&origin, org, file);
    let mut snapshot = origin.store().org_snapshot(org, false).expect("snapshot");
    assert!(snapshot.tables.remove("document_templates").is_some());
    assert!(snapshot.tables.remove("flow_revision_documents").is_some());

    let target = Scenario::new("older-documents-target");
    let report = target
        .store()
        .import_snapshot(snapshot, ImportTarget::Origin)
        .expect("imports the older snapshot");
    assert!(report.created_org);
    assert_eq!(target.count("SELECT count(*) FROM file_library", &[]), 1);
    assert_eq!(
        target.count("SELECT count(*) FROM document_templates", &[]),
        0,
        "the older backup carries no templates"
    );
    assert_eq!(
        target.count("SELECT count(*) FROM flow_revision_documents", &[]),
        0,
        "the older backup carries no revision documents"
    );
    assert_eq!(
        target
            .store()
            .document_templates()
            .get(org, file)
            .expect("reads the template"),
        None
    );
}

#[test]
fn retention_preserves_hashes_cited_by_active_revision_or_running_execution() {
    let scenario = Scenario::new("retention-documents");
    let (org, agent, _file, flow, revision) = document_org(&scenario, "retention", REVISION_SHA);
    let (_attachment, conversation) = seed_attachment(&scenario, org, agent, "retention-old");
    scenario
        .connection()
        .execute(
            "UPDATE messages SET created_at = 1000 WHERE org_id = ?1",
            rusqlite::params![org.to_string()],
        )
        .expect("ages the message");

    let active = scenario
        .store()
        .retention()
        .scan_table(org, 5_000, true)
        .expect("simulated sweep");
    assert!(
        active
            .hashes_referenciados
            .contains(&REVISION_SHA.to_owned()),
        "the active revision keeps its PDF"
    );
    assert!(active.hashes_referenciados.contains(&FILE_SHA.to_owned()));
    assert!(
        !active
            .hashes_referenciados
            .contains(&ATTACHMENT_SHA.to_owned()),
        "the expired attachment blob is not kept"
    );
    assert_eq!(
        scenario.count("SELECT count(*) FROM attachments", &[]),
        1,
        "the simulated sweep deletes nothing"
    );

    scenario
        .connection()
        .execute(
            "UPDATE flows SET status = 'inactive' WHERE org_id = ?1 AND id = ?2",
            rusqlite::params![org.to_string(), flow.id.to_string()],
        )
        .expect("inactivates the flow");
    let uncited = scenario
        .store()
        .retention()
        .scan_table(org, 5_000, true)
        .expect("simulated sweep");
    assert!(
        !uncited
            .hashes_referenciados
            .contains(&REVISION_SHA.to_owned()),
        "without active use the PDF hash is collected as before"
    );

    let case = scenario
        .store()
        .cases()
        .by_conversation(org, conversation)
        .expect("queries the case")
        .expect("the conversation has a case")
        .id;
    scenario
        .connection()
        .execute(
            "INSERT INTO flow_executions
                (id, org_id, case_id, flow_id, revision_id, status, current_node, data_json,
                 started_at, completed_at, version)
             VALUES ('11111111-1111-7111-8111-111111111111', ?1, ?2, ?3, ?4,
                     'active', 'start', '{}', 2000, NULL, 1)",
            rusqlite::params![
                org.to_string(),
                case.to_string(),
                flow.id.to_string(),
                revision.to_string()
            ],
        )
        .expect("seeds the running execution");
    let running = scenario
        .store()
        .retention()
        .scan_table(org, 5_000, true)
        .expect("simulated sweep");
    assert!(
        running
            .hashes_referenciados
            .contains(&REVISION_SHA.to_owned()),
        "the running execution keeps its PDF"
    );

    scenario
        .connection()
        .execute(
            "UPDATE flow_executions SET status = 'completed', completed_at = 3000
              WHERE org_id = ?1 AND id = '11111111-1111-7111-8111-111111111111'",
            rusqlite::params![org.to_string()],
        )
        .expect("finishes the execution");
    let finished = scenario
        .store()
        .retention()
        .scan_table(org, 5_000, true)
        .expect("simulated sweep");
    assert!(
        !finished
            .hashes_referenciados
            .contains(&REVISION_SHA.to_owned()),
        "a finished execution no longer keeps the PDF"
    );
    assert!(
        finished.hashes_referenciados.contains(&FILE_SHA.to_owned()),
        "the library file stays referenced as before"
    );
}

#[test]
fn retention_deletes_only_expired_document_links_of_the_swept_org() {
    let scenario = Scenario::new("retention-links");
    let (org, agent, _file, _flow, _revision) = document_org(&scenario, "links", FILE_SHA);
    let (attachment, _conversation) = seed_attachment(&scenario, org, agent, "retention-links");
    let now = scenario.store().now();
    let expired = "d".repeat(64);
    let boundary = "f".repeat(64);
    let valid = "e".repeat(64);
    seed_link(&scenario, org, attachment, &expired, now - 1_000);
    seed_link(&scenario, org, attachment, &boundary, now);
    seed_link(&scenario, org, attachment, &valid, now + 60_000);

    let other_org = scenario.org("links-other");
    let other_agent = scenario.agent(other_org, "seller");
    let (other_attachment, _other_conversation) =
        seed_attachment(&scenario, other_org, other_agent, "retention-links-other");
    let other_expired = "9".repeat(64);
    seed_link(
        &scenario,
        other_org,
        other_attachment,
        &other_expired,
        now - 1_000,
    );

    let simulated = scenario
        .store()
        .retention()
        .scan_table(org, 5_000, true)
        .expect("simulated sweep");
    assert_eq!(simulated.document_links, 2, "past expiry and the boundary");
    assert_eq!(
        scenario.count(
            "SELECT count(*) FROM document_links WHERE org_id = ?1",
            &[org.to_string()]
        ),
        3,
        "the simulated sweep deletes no link"
    );

    let swept = scenario
        .store()
        .retention()
        .scan_table(org, 5_000, false)
        .expect("sweep");
    assert_eq!(swept.document_links, 2);
    assert_eq!(
        scenario.count(
            "SELECT count(*) FROM document_links WHERE org_id = ?1",
            &[org.to_string()]
        ),
        1,
        "only the valid link remains"
    );
    assert_eq!(
        scenario
            .store()
            .document_links()
            .get(org, &valid)
            .expect("reads the link")
            .map(|link| link.code_hash),
        Some(valid)
    );
    assert_eq!(
        scenario
            .store()
            .document_links()
            .get(org, &expired)
            .expect("reads the link"),
        None
    );
    assert_eq!(
        scenario
            .store()
            .document_links()
            .get(other_org, &other_expired)
            .expect("reads the other link")
            .map(|link| link.code_hash),
        Some(other_expired),
        "the sweep touches only its own org"
    );
}

#[test]
fn conversation_active_contact_fields_round_trip_and_old_backup_imports() {
    let origin = Scenario::new("active-contact-origin");
    let org = origin.org("active-contact");
    let agent = origin.agent(org, "assistant");
    let conversation = origin
        .store()
        .conversations()
        .create(
            org,
            NewConversation {
                agent_id: agent,
                integration_id: None,
                channel: "whatsapp".to_owned(),
                external_peer: Some("5511000000000".to_owned()),
                target_department: None,
            },
        )
        .expect("creates the conversation");
    origin
        .connection()
        .execute(
            "UPDATE conversations
                SET personal_owner_id = ?3, last_outbound_at = ?4,
                    assistant_after_first_message = ?5
              WHERE org_id = ?1 AND id = ?2",
            rusqlite::params![
                org.to_string(),
                conversation.id.to_string(),
                "user:alice",
                12345_i64,
                1_i64
            ],
        )
        .expect("fills the active contact fields");
    let snapshot = origin.store().org_snapshot(org, true).expect("snapshot");
    let row = &snapshot.tables["conversations"][0];
    assert_eq!(row["personal_owner_id"], json!("user:alice"));
    assert_eq!(row["last_outbound_at"], json!(12345));
    assert_eq!(row["assistant_after_first_message"], json!(1));

    let target = Scenario::new("active-contact-target");
    target
        .store()
        .import_snapshot(snapshot.clone(), ImportTarget::Origin)
        .expect("imports the snapshot");
    let imported = target
        .store()
        .conversations()
        .get(org, conversation.id)
        .expect("reads the imported conversation");
    assert_eq!(imported.personal_owner_id.as_deref(), Some("user:alice"));
    assert_eq!(imported.last_outbound_at, Some(12345));
    assert!(imported.assistant_after_first_message);

    let mut old_snapshot = snapshot.clone();
    for row in old_snapshot
        .tables
        .get_mut("conversations")
        .expect("conversations")
    {
        for column in [
            "personal_owner_id",
            "last_outbound_at",
            "assistant_after_first_message",
        ] {
            row.as_object_mut().expect("object").remove(column);
        }
    }
    let clean = Scenario::new("active-contact-old-clean");
    clean
        .store()
        .import_snapshot(old_snapshot.clone(), ImportTarget::Origin)
        .expect("imports the old backup");
    let defaults = clean
        .store()
        .conversations()
        .get(org, conversation.id)
        .expect("reads the imported old conversation");
    assert_eq!(defaults.personal_owner_id, None);
    assert_eq!(defaults.last_outbound_at, None);
    assert!(!defaults.assistant_after_first_message);

    let existing = Scenario::new("active-contact-old-existing");
    existing
        .store()
        .import_snapshot(snapshot, ImportTarget::Origin)
        .expect("imports the first snapshot");
    existing
        .store()
        .import_snapshot(old_snapshot, ImportTarget::Origin)
        .expect("reimports the old backup");
    let kept = existing
        .store()
        .conversations()
        .get(org, conversation.id)
        .expect("reads the kept conversation");
    assert_eq!(kept.personal_owner_id.as_deref(), Some("user:alice"));
    assert_eq!(kept.last_outbound_at, Some(12345));
    assert!(kept.assistant_after_first_message);
}
