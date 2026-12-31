use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::thread;

use poph_store::{
    ActiveContactDestination, ActiveContactExistingChoice, ActiveContactOpenRequest,
    ActiveContactOutcome, ActiveContactPreview, ActiveContactPreviewRequest, ActiveContactScope,
    ActiveContactSuggestion, ActiveContactTarget, AddressBookName, Agent, ContactObservation,
    ConversationStatus, Direction, IntegrationOwner, Message, NewAgent, NewChannelInboxItem,
    NewConversation, NewDepartment, NewMessage, NewOrg, ObservationSource, Org, Origin, Role,
    StartConversationOutcome, StartConversationRequest, Store, StoreError,
};
use poph_types::{AgentId, ConversationId, DepartmentId, DomainError, IntegrationId, OrgId};
use rusqlite::Connection;
use serde_json::json;

const NOW: i64 = 1_800_000_000_000;

struct Scenario {
    folder: PathBuf,
    store: Option<Arc<Store>>,
    now: Arc<AtomicI64>,
}

impl Scenario {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!(
            "poph-active-contact-{label}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("creates the test folder");
        let now = Arc::new(AtomicI64::new(NOW));
        let tick = Arc::clone(&now);
        let store = Arc::new(
            Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
                .expect("opens the database")
                .with_clock(Arc::new(move || tick.load(Ordering::SeqCst))),
        );
        Self {
            folder,
            store: Some(store),
            now,
        }
    }

    fn store(&self) -> &Store {
        self.store.as_ref().expect("live store")
    }

    fn shared(&self) -> Arc<Store> {
        Arc::clone(self.store.as_ref().expect("live store"))
    }

    fn connection(&self) -> Connection {
        let conn = Connection::open(self.folder.join("harness.db")).expect("opens to check");
        conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;")
            .expect("pragmas");
        conn
    }

    fn advance(&self) -> i64 {
        self.now.fetch_add(1_000, Ordering::SeqCst) + 1_000
    }

    fn org(&self, slug: &str) -> Org {
        self.store()
            .orgs()
            .create(NewOrg {
                name: format!("Org {slug}"),
                slug: slug.to_owned(),
                config_json: String::new(),
            })
            .expect("creates the org")
    }

    fn agent(&self, org: &Org, slug: &str, default_department: Option<DepartmentId>) -> Agent {
        self.store()
            .agents()
            .create(
                org.id,
                NewAgent {
                    name: format!("Agent {slug}"),
                    slug: slug.to_owned(),
                    default_department,
                    ..NewAgent::default()
                },
            )
            .expect("creates the agent")
    }

    fn department(&self, org: &Org, name: &str) -> DepartmentId {
        self.store()
            .departments()
            .create(
                org.id,
                NewDepartment {
                    name: name.to_owned(),
                    description: String::new(),
                },
            )
            .expect("creates the department")
            .id
    }

    fn company_line(&self, org: &Org, agent: &Agent) -> IntegrationId {
        let integration = self
            .store()
            .create_org_integration(
                org.id,
                IntegrationOwner::Agent(agent.id),
                "whatsapp".to_owned(),
                "active".to_owned(),
                json!({ "label": "Company Line" }),
                None,
            )
            .expect("creates the company line")
            .id
            .parse()
            .expect("integration id");
        self.store()
            .set_integration_connection_state(org.id, integration, "connected")
            .expect("connects the company line");
        integration
    }

    fn personal_line(&self, org: &Org, owner: &str) -> IntegrationId {
        let integration = self
            .store()
            .create_org_integration(
                org.id,
                IntegrationOwner::Member(owner.to_owned()),
                "whatsapp".to_owned(),
                "active".to_owned(),
                json!({ "label": "Private Line" }),
                None,
            )
            .expect("creates the personal line")
            .id
            .parse()
            .expect("integration id");
        self.store()
            .set_integration_connection_state(org.id, integration, "connected")
            .expect("connects the personal line");
        integration
    }

    #[allow(clippy::too_many_arguments)]
    fn seed_conversation(
        &self,
        org: OrgId,
        agent: AgentId,
        integration: IntegrationId,
        peer: &str,
        status: &str,
        personal_owner: Option<&str>,
        assignee: Option<&str>,
        department: Option<DepartmentId>,
    ) -> ConversationId {
        let conversation = self
            .store()
            .conversations()
            .create(
                org,
                NewConversation {
                    agent_id: agent,
                    integration_id: Some(integration),
                    channel: "whatsapp".to_owned(),
                    external_peer: Some(peer.to_owned()),
                    target_department: department,
                },
            )
            .expect("seeds the conversation");
        let now = self.now.load(Ordering::SeqCst);
        self.connection()
            .execute(
                "UPDATE conversations
                    SET status = ?3, personal_owner_id = ?4, assignee_id = ?5,
                        assigned_at = CASE WHEN ?5 IS NULL THEN NULL ELSE ?6 END,
                        target_department_id = ?7
                  WHERE org_id = ?1 AND id = ?2",
                rusqlite::params![
                    org.to_string(),
                    conversation.id.to_string(),
                    status,
                    personal_owner,
                    assignee,
                    now,
                    department.map(|value| value.to_string()),
                ],
            )
            .expect("seeds the conversation state");
        conversation.id
    }

    fn seed_message(&self, org: OrgId, conversation: ConversationId, text: &str) -> Message {
        self.store()
            .messages()
            .write(
                org,
                NewMessage {
                    conversation_id: conversation,
                    direction: Direction::Inbound,
                    role: Role::User,
                    origin: Origin::Agent,
                    author_name: Some("Customer".to_owned()),
                    text: text.to_owned(),
                    attachments_json: "[]".to_owned(),
                    external_id: None,
                    turn_id: None,
                },
            )
            .expect("seeds the message")
    }

    fn count(&self, sql: &str, values: &[&str]) -> i64 {
        let owned: Vec<String> = values.iter().map(|value| (*value).to_owned()).collect();
        self.connection()
            .query_row(sql, rusqlite::params_from_iter(owned.iter()), |row| {
                row.get(0)
            })
            .expect("counts the rows")
    }

    fn scalar(&self, sql: &str) -> i64 {
        self.connection()
            .query_row(sql, [], |row| row.get(0))
            .expect("reads the scalar")
    }

    fn conversation(&self, org: OrgId, id: ConversationId) -> poph_store::Conversation {
        self.store()
            .conversations()
            .get(org, id)
            .expect("reads the conversation")
    }

    fn assignee_of(&self, org: OrgId, id: ConversationId) -> Option<String> {
        self.connection()
            .query_row(
                "SELECT assignee_id FROM conversations WHERE org_id = ?1 AND id = ?2",
                rusqlite::params![org.to_string(), id.to_string()],
                |row| row.get(0),
            )
            .expect("reads the assignee")
    }

    fn preview(
        &self,
        org: OrgId,
        actor: &str,
        target: ActiveContactTarget,
        integration: Option<IntegrationId>,
        destination: ActiveContactDestination,
    ) -> ActiveContactPreview {
        self.store()
            .active_contact()
            .preview(
                org,
                ActiveContactPreviewRequest {
                    actor_id: actor.to_owned(),
                    target,
                    integration_id: integration,
                    destination,
                },
            )
            .expect("previews the active contact")
    }

    #[allow(clippy::too_many_arguments)]
    fn open(
        &self,
        org: OrgId,
        actor: &str,
        target: ActiveContactTarget,
        integration: IntegrationId,
        destination: ActiveContactDestination,
        existing: ActiveContactExistingChoice,
        expected_version: Option<u64>,
        with_assistant: bool,
    ) -> Result<poph_store::ActiveContactOpened, StoreError> {
        self.store().active_contact().open(
            org,
            ActiveContactOpenRequest {
                actor_id: actor.to_owned(),
                target,
                integration_id: integration,
                destination,
                existing,
                expected_version,
                with_assistant,
            },
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn open_phone(
        &self,
        org: OrgId,
        actor: &str,
        phone: &str,
        integration: IntegrationId,
        destination: ActiveContactDestination,
        existing: ActiveContactExistingChoice,
        expected_version: Option<u64>,
        with_assistant: bool,
    ) -> Result<poph_store::ActiveContactOpened, StoreError> {
        self.open(
            org,
            actor,
            ActiveContactTarget::Phone(phone.to_owned()),
            integration,
            destination,
            existing,
            expected_version,
            with_assistant,
        )
    }

    fn active_contact_audits(&self, org: OrgId) -> Vec<String> {
        let conn = self.connection();
        let mut statement = conn
            .prepare(
                "SELECT detail_json FROM audit_log
                  WHERE org_id = ?1 AND action = 'active_contact'
                  ORDER BY created_at, id",
            )
            .expect("prepares the audit query");
        let rows = statement
            .query_map(rusqlite::params![org.to_string()], |row| row.get(0))
            .expect("queries the audit rows");
        rows.collect::<rusqlite::Result<Vec<String>>>()
            .expect("collects the audit rows")
    }

    fn case_status(&self, org: OrgId, conversation: ConversationId) -> String {
        self.connection()
            .query_row(
                "SELECT status FROM cases WHERE org_id = ?1 AND conversation_id = ?2",
                rusqlite::params![org.to_string(), conversation.to_string()],
                |row| row.get(0),
            )
            .expect("reads the case status")
    }

    fn message_texts(&self, org: OrgId, conversation: ConversationId) -> Vec<String> {
        let conn = self.connection();
        let mut statement = conn
            .prepare(
                "SELECT text FROM messages
                  WHERE org_id = ?1 AND conversation_id = ?2
                  ORDER BY created_at, id",
            )
            .expect("prepares the message query");
        let rows = statement
            .query_map(
                rusqlite::params![org.to_string(), conversation.to_string()],
                |row| row.get(0),
            )
            .expect("queries the messages");
        rows.collect::<rusqlite::Result<Vec<String>>>()
            .expect("collects the messages")
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        self.store = None;
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn phone_target(phone: &str) -> ActiveContactTarget {
    ActiveContactTarget::Phone(phone.to_owned())
}

#[test]
fn active_contact_matrix_row_1_department_reuses_active_company_conversation_from_any_department() {
    let scenario = Scenario::new("row-1-active");
    let org = scenario.org("row-1-active");
    let sales = scenario.department(&org, "Sales");
    let support = scenario.department(&org, "Support");
    let agent = scenario.agent(&org, "bot", None);
    let line = scenario.company_line(&org, &agent);
    let phone = "5511999000001";
    let conversation = scenario.seed_conversation(
        org.id,
        agent.id,
        line,
        phone,
        "transferred",
        None,
        Some("user:bruno"),
        Some(sales),
    );
    scenario.seed_message(org.id, conversation, "earlier history");
    let preview = scenario.preview(
        org.id,
        "user:ana",
        phone_target(phone),
        Some(line),
        ActiveContactDestination::Department(support),
    );
    let existing = preview.existing.expect("existing company conversation");
    assert_eq!(existing.scope, ActiveContactScope::Company);
    assert_eq!(existing.conversation_id, conversation);
    assert_eq!(existing.status, ConversationStatus::Transferred);
    assert_eq!(existing.department.expect("department").id, sales);
    assert_eq!(preview.suggested, ActiveContactSuggestion::Reopen);
    let opened = scenario
        .open_phone(
            org.id,
            "user:ana",
            phone,
            line,
            ActiveContactDestination::Department(support),
            ActiveContactExistingChoice::Reopen,
            Some(existing.version),
            false,
        )
        .expect("takes over the company conversation");
    assert_eq!(opened.conversation_id, conversation);
    assert_eq!(opened.outcome, ActiveContactOutcome::TakenOver);
    assert!(!opened.personal);
    let stored = scenario.conversation(org.id, conversation);
    assert_eq!(stored.status, ConversationStatus::Transferred);
    assert_eq!(stored.target_department, Some(support));
    assert_eq!(stored.personal_owner_id, None);
    assert_eq!(
        scenario.assignee_of(org.id, conversation).as_deref(),
        Some("user:ana")
    );
    assert_eq!(
        scenario.message_texts(org.id, conversation),
        vec!["earlier history".to_owned()]
    );
    let audits = scenario.active_contact_audits(org.id);
    assert_eq!(audits.len(), 1);
    assert!(audits[0].contains("\"outcome\":\"taken_over\""));
    assert!(!audits[0].contains(phone));
    assert!(audits[0].contains("****0001"));
}

#[test]
fn active_contact_matrix_row_1_department_reopens_closed_company_conversation_with_history() {
    let scenario = Scenario::new("row-1-closed");
    let org = scenario.org("row-1-closed");
    let sales = scenario.department(&org, "Sales");
    let support = scenario.department(&org, "Support");
    let agent = scenario.agent(&org, "bot", None);
    let line = scenario.company_line(&org, &agent);
    let phone = "5511999000002";
    let conversation = scenario.seed_conversation(
        org.id,
        agent.id,
        line,
        phone,
        "transferred",
        None,
        Some("user:bruno"),
        Some(sales),
    );
    scenario.seed_message(org.id, conversation, "closed history");
    let current = scenario.conversation(org.id, conversation);
    scenario
        .store()
        .conversations()
        .close_audited(org.id, conversation, current.version, "token".to_owned())
        .expect("closes the conversation");
    assert_eq!(scenario.case_status(org.id, conversation), "closed");
    let preview = scenario.preview(
        org.id,
        "user:ana",
        phone_target(phone),
        Some(line),
        ActiveContactDestination::Department(support),
    );
    let existing = preview
        .existing
        .expect("existing closed company conversation");
    assert_eq!(existing.status, ConversationStatus::Closed);
    assert_eq!(existing.scope, ActiveContactScope::Company);
    assert_eq!(preview.suggested, ActiveContactSuggestion::Reopen);
    let opened = scenario
        .open_phone(
            org.id,
            "user:ana",
            phone,
            line,
            ActiveContactDestination::Department(support),
            ActiveContactExistingChoice::Reopen,
            Some(existing.version),
            false,
        )
        .expect("reopens the company conversation");
    assert_eq!(opened.conversation_id, conversation);
    assert_eq!(opened.outcome, ActiveContactOutcome::Reopened);
    assert!(!opened.personal);
    let stored = scenario.conversation(org.id, conversation);
    assert_eq!(stored.status, ConversationStatus::Transferred);
    assert_eq!(stored.target_department, Some(support));
    assert_eq!(stored.personal_owner_id, None);
    assert_eq!(
        scenario.assignee_of(org.id, conversation).as_deref(),
        Some("user:ana")
    );
    assert_eq!(scenario.case_status(org.id, conversation), "open");
    assert_eq!(
        scenario.message_texts(org.id, conversation),
        vec!["closed history".to_owned()]
    );
    let audits = scenario.active_contact_audits(org.id);
    assert_eq!(audits.len(), 1);
    assert!(audits[0].contains("\"outcome\":\"reopened\""));
    assert!(!audits[0].contains(phone));
}

#[test]
fn active_contact_matrix_row_2_department_with_only_my_personal_creates_company_conversation() {
    let scenario = Scenario::new("row-2");
    let org = scenario.org("row-2");
    let support = scenario.department(&org, "Support");
    let agent = scenario.agent(&org, "bot", None);
    let line = scenario.company_line(&org, &agent);
    let phone = "5511999000003";
    let personal = scenario.seed_conversation(
        org.id,
        agent.id,
        line,
        phone,
        "transferred",
        Some("user:ana"),
        Some("user:ana"),
        None,
    );
    scenario.seed_message(org.id, personal, "personal only");
    let preview = scenario.preview(
        org.id,
        "user:ana",
        phone_target(phone),
        Some(line),
        ActiveContactDestination::Department(support),
    );
    assert!(preview.existing.is_none());
    assert_eq!(preview.suggested, ActiveContactSuggestion::Create);
    let opened = scenario
        .open_phone(
            org.id,
            "user:ana",
            phone,
            line,
            ActiveContactDestination::Department(support),
            ActiveContactExistingChoice::Reopen,
            None,
            false,
        )
        .expect("creates a department conversation");
    assert_eq!(opened.outcome, ActiveContactOutcome::Created);
    assert!(!opened.personal);
    assert_ne!(opened.conversation_id, personal);
    let created = scenario.conversation(org.id, opened.conversation_id);
    assert_eq!(created.target_department, Some(support));
    assert_eq!(created.personal_owner_id, None);
    assert_eq!(
        scenario.assignee_of(org.id, personal).as_deref(),
        Some("user:ana")
    );
    assert_eq!(
        scenario.message_texts(org.id, personal),
        vec!["personal only".to_owned()]
    );
    assert!(
        scenario
            .message_texts(org.id, opened.conversation_id)
            .is_empty()
    );
    assert_eq!(scenario.case_status(org.id, opened.conversation_id), "open");
    assert_eq!(scenario.count("SELECT COUNT(*) FROM org_contacts", &[]), 1);
}

#[test]
fn active_contact_matrix_row_3_department_with_only_another_personal_creates_company_without_trace()
{
    let scenario = Scenario::new("row-3");
    let org = scenario.org("row-3");
    let support = scenario.department(&org, "Support");
    let agent = scenario.agent(&org, "bot", None);
    let line = scenario.company_line(&org, &agent);
    let phone = "5511999000004";
    let other = scenario.seed_conversation(
        org.id,
        agent.id,
        line,
        phone,
        "transferred",
        Some("user:bruno"),
        Some("user:bruno"),
        None,
    );
    scenario.seed_message(org.id, other, "bruno private");
    let preview = scenario.preview(
        org.id,
        "user:ana",
        phone_target(phone),
        Some(line),
        ActiveContactDestination::Department(support),
    );
    assert!(preview.existing.is_none());
    assert_eq!(preview.suggested, ActiveContactSuggestion::Create);
    let opened = scenario
        .open_phone(
            org.id,
            "user:ana",
            phone,
            line,
            ActiveContactDestination::Department(support),
            ActiveContactExistingChoice::Reopen,
            None,
            false,
        )
        .expect("creates the company conversation");
    assert_eq!(opened.outcome, ActiveContactOutcome::Created);
    assert!(!opened.personal);
    assert_ne!(opened.conversation_id, other);
    assert_eq!(
        scenario
            .conversation(org.id, other)
            .personal_owner_id
            .as_deref(),
        Some("user:bruno")
    );
    assert_eq!(
        scenario.message_texts(org.id, other),
        vec!["bruno private".to_owned()]
    );
    assert!(
        scenario
            .message_texts(org.id, opened.conversation_id)
            .is_empty()
    );
}

#[test]
fn active_contact_matrix_row_4_personal_reopens_my_own_personal_conversation() {
    let scenario = Scenario::new("row-4");
    let org = scenario.org("row-4");
    let agent = scenario.agent(&org, "bot", None);
    let line = scenario.company_line(&org, &agent);
    let phone = "5511999000005";
    let personal = scenario.seed_conversation(
        org.id,
        agent.id,
        line,
        phone,
        "transferred",
        Some("user:ana"),
        Some("user:ana"),
        None,
    );
    scenario.seed_message(org.id, personal, "mine");
    let preview = scenario.preview(
        org.id,
        "user:ana",
        phone_target(phone),
        Some(line),
        ActiveContactDestination::Personal,
    );
    let existing = preview.existing.expect("my personal conversation");
    assert_eq!(existing.scope, ActiveContactScope::Personal);
    assert_eq!(existing.conversation_id, personal);
    assert_eq!(preview.suggested, ActiveContactSuggestion::Reopen);
    let unchanged = scenario
        .open_phone(
            org.id,
            "user:ana",
            phone,
            line,
            ActiveContactDestination::Personal,
            ActiveContactExistingChoice::Reopen,
            Some(existing.version),
            false,
        )
        .expect("reuses my personal conversation");
    assert_eq!(unchanged.conversation_id, personal);
    assert_eq!(unchanged.outcome, ActiveContactOutcome::Unchanged);
    assert!(unchanged.personal);
    assert_eq!(
        scenario.message_texts(org.id, personal),
        vec!["mine".to_owned()]
    );
    let current = scenario.conversation(org.id, personal);
    scenario
        .store()
        .conversations()
        .close_audited(org.id, personal, current.version, "token".to_owned())
        .expect("closes my personal conversation");
    let preview = scenario.preview(
        org.id,
        "user:ana",
        phone_target(phone),
        Some(line),
        ActiveContactDestination::Personal,
    );
    let existing = preview.existing.expect("my closed personal conversation");
    assert_eq!(existing.status, ConversationStatus::Closed);
    let reopened = scenario
        .open_phone(
            org.id,
            "user:ana",
            phone,
            line,
            ActiveContactDestination::Personal,
            ActiveContactExistingChoice::Reopen,
            Some(existing.version),
            false,
        )
        .expect("reopens my personal conversation");
    assert_eq!(reopened.conversation_id, personal);
    assert_eq!(reopened.outcome, ActiveContactOutcome::Reopened);
    assert!(reopened.personal);
    let stored = scenario.conversation(org.id, personal);
    assert_eq!(stored.status, ConversationStatus::Transferred);
    assert_eq!(stored.personal_owner_id.as_deref(), Some("user:ana"));
    assert_eq!(
        scenario.assignee_of(org.id, personal).as_deref(),
        Some("user:ana")
    );
    assert_eq!(scenario.case_status(org.id, personal), "open");
    assert_eq!(
        scenario.message_texts(org.id, personal),
        vec!["mine".to_owned()]
    );
}

#[test]
fn active_contact_matrix_row_5_personal_with_only_another_personal_creates_my_personal_without_trace()
 {
    let scenario = Scenario::new("row-5");
    let org = scenario.org("row-5");
    let agent = scenario.agent(&org, "bot", None);
    let line = scenario.company_line(&org, &agent);
    let phone = "5511999000006";
    let other = scenario.seed_conversation(
        org.id,
        agent.id,
        line,
        phone,
        "transferred",
        Some("user:bruno"),
        Some("user:bruno"),
        None,
    );
    scenario.seed_message(org.id, other, "bruno private");
    let preview = scenario.preview(
        org.id,
        "user:ana",
        phone_target(phone),
        Some(line),
        ActiveContactDestination::Personal,
    );
    assert!(preview.existing.is_none());
    assert_eq!(preview.suggested, ActiveContactSuggestion::Create);
    let opened = scenario
        .open_phone(
            org.id,
            "user:ana",
            phone,
            line,
            ActiveContactDestination::Personal,
            ActiveContactExistingChoice::Reopen,
            None,
            false,
        )
        .expect("creates my personal conversation");
    assert_eq!(opened.outcome, ActiveContactOutcome::Created);
    assert!(opened.personal);
    assert_ne!(opened.conversation_id, other);
    let created = scenario.conversation(org.id, opened.conversation_id);
    assert_eq!(created.personal_owner_id.as_deref(), Some("user:ana"));
    assert_eq!(created.target_department, None);
    assert_eq!(created.status, ConversationStatus::Transferred);
    assert_eq!(
        scenario
            .assignee_of(org.id, opened.conversation_id)
            .as_deref(),
        Some("user:ana")
    );
    assert_eq!(
        scenario
            .conversation(org.id, other)
            .personal_owner_id
            .as_deref(),
        Some("user:bruno")
    );
    assert_eq!(
        scenario.message_texts(org.id, other),
        vec!["bruno private".to_owned()]
    );
    assert!(
        scenario
            .message_texts(org.id, opened.conversation_id)
            .is_empty()
    );
}

#[test]
fn active_contact_matrix_row_6_personal_with_company_conversation_offers_reopen_or_separate() {
    let scenario = Scenario::new("row-6");
    let org = scenario.org("row-6");
    let support = scenario.department(&org, "Support");
    let agent = scenario.agent(&org, "bot", None);
    let line = scenario.company_line(&org, &agent);
    let phone = "5511999000007";
    let company = scenario.seed_conversation(
        org.id,
        agent.id,
        line,
        phone,
        "transferred",
        None,
        Some("user:bruno"),
        Some(support),
    );
    scenario.seed_message(org.id, company, "company history");
    let preview = scenario.preview(
        org.id,
        "user:ana",
        phone_target(phone),
        Some(line),
        ActiveContactDestination::Personal,
    );
    let existing = preview.existing.expect("company conversation choice");
    assert_eq!(existing.scope, ActiveContactScope::Company);
    assert_eq!(existing.conversation_id, company);
    assert_eq!(preview.suggested, ActiveContactSuggestion::Reopen);
    let separate = scenario
        .open_phone(
            org.id,
            "user:ana",
            phone,
            line,
            ActiveContactDestination::Personal,
            ActiveContactExistingChoice::Separate,
            Some(existing.version),
            false,
        )
        .expect("creates a separate personal conversation");
    assert_eq!(separate.outcome, ActiveContactOutcome::Created);
    assert!(separate.personal);
    assert_ne!(separate.conversation_id, company);
    let separate_again = scenario
        .open_phone(
            org.id,
            "user:ana",
            phone,
            line,
            ActiveContactDestination::Personal,
            ActiveContactExistingChoice::Separate,
            Some(existing.version),
            false,
        )
        .expect("reopens my existing personal conversation");
    assert_eq!(separate_again.conversation_id, separate.conversation_id);
    assert_eq!(separate_again.outcome, ActiveContactOutcome::Unchanged);
    assert!(separate_again.personal);
    assert_eq!(
        scenario.conversation(org.id, company).personal_owner_id,
        None
    );
    assert_eq!(
        scenario.assignee_of(org.id, company).as_deref(),
        Some("user:bruno")
    );
    assert_eq!(
        scenario.message_texts(org.id, company),
        vec!["company history".to_owned()]
    );
    let reused = scenario
        .open_phone(
            org.id,
            "user:ana",
            phone,
            line,
            ActiveContactDestination::Personal,
            ActiveContactExistingChoice::Reopen,
            Some(existing.version),
            false,
        )
        .expect("reopens the department conversation and takes over");
    assert_eq!(reused.conversation_id, company);
    assert_eq!(reused.outcome, ActiveContactOutcome::TakenOver);
    assert!(!reused.personal);
    let stored = scenario.conversation(org.id, company);
    assert_eq!(stored.status, ConversationStatus::Transferred);
    assert_eq!(stored.target_department, Some(support));
    assert_eq!(stored.personal_owner_id, None);
    assert_eq!(
        scenario.assignee_of(org.id, company).as_deref(),
        Some("user:ana")
    );
    assert_eq!(
        scenario.message_texts(org.id, company),
        vec!["company history".to_owned()]
    );
    let repeated = scenario
        .open_phone(
            org.id,
            "user:ana",
            phone,
            line,
            ActiveContactDestination::Personal,
            ActiveContactExistingChoice::Reopen,
            Some(existing.version),
            false,
        )
        .expect("repeats the takeover as unchanged");
    assert_eq!(repeated.conversation_id, company);
    assert_eq!(repeated.outcome, ActiveContactOutcome::Unchanged);
    assert!(!repeated.personal);
}

#[test]
fn active_contact_matrix_row_7_nothing_creates_department_conversation_assigned_and_unsent() {
    let scenario = Scenario::new("row-7-department");
    let org = scenario.org("row-7-department");
    let support = scenario.department(&org, "Support");
    let agent = scenario.agent(&org, "bot", None);
    let line = scenario.company_line(&org, &agent);
    let phone = "5511999000008";
    let preview = scenario.preview(
        org.id,
        "user:ana",
        phone_target(phone),
        Some(line),
        ActiveContactDestination::Department(support),
    );
    assert!(preview.existing.is_none());
    assert_eq!(preview.suggested, ActiveContactSuggestion::Create);
    assert_eq!(preview.contact.name, None);
    assert_eq!(preview.contact.phone.as_deref(), Some("+5511999000008"));
    assert_eq!(preview.channels.len(), 1);
    assert!(preview.channels[0].selected);
    assert_eq!(preview.channels[0].integration_id, line);
    let opened = scenario
        .open_phone(
            org.id,
            "user:ana",
            phone,
            line,
            ActiveContactDestination::Department(support),
            ActiveContactExistingChoice::Reopen,
            None,
            false,
        )
        .expect("creates the department conversation");
    assert_eq!(opened.outcome, ActiveContactOutcome::Created);
    assert!(!opened.personal);
    let stored = scenario.conversation(org.id, opened.conversation_id);
    assert_eq!(stored.status, ConversationStatus::Transferred);
    assert_eq!(stored.target_department, Some(support));
    assert_eq!(stored.personal_owner_id, None);
    assert_eq!(
        scenario
            .assignee_of(org.id, opened.conversation_id)
            .as_deref(),
        Some("user:ana")
    );
    assert_eq!(scenario.case_status(org.id, opened.conversation_id), "open");
    assert_eq!(scenario.scalar("SELECT COUNT(*) FROM messages"), 0);
    assert_eq!(scenario.scalar("SELECT COUNT(*) FROM outbox"), 0);
    assert_eq!(scenario.count("SELECT COUNT(*) FROM org_contacts", &[]), 1);
    let identity: String = scenario
        .connection()
        .query_row(
            "SELECT identity FROM org_contacts WHERE org_id = ?1",
            rusqlite::params![org.id.to_string()],
            |row| row.get(0),
        )
        .expect("reads the contact identity");
    assert_eq!(identity, format!("phone:{phone}"));
    let audits = scenario.active_contact_audits(org.id);
    assert_eq!(audits.len(), 1);
    assert!(audits[0].contains("\"outcome\":\"created\""));
    assert!(!audits[0].contains(phone));
    assert!(audits[0].contains("****0008"));
}

#[test]
fn active_contact_matrix_row_7_nothing_creates_personal_conversation() {
    let scenario = Scenario::new("row-7-personal");
    let org = scenario.org("row-7-personal");
    let agent = scenario.agent(&org, "bot", None);
    let line = scenario.company_line(&org, &agent);
    let phone = "5511999000009";
    let preview = scenario.preview(
        org.id,
        "user:ana",
        phone_target(phone),
        None,
        ActiveContactDestination::Personal,
    );
    assert!(preview.existing.is_none());
    assert_eq!(preview.suggested, ActiveContactSuggestion::Create);
    assert_eq!(preview.channels.len(), 1);
    assert!(preview.channels[0].selected);
    assert_eq!(preview.channels[0].integration_id, line);
    let opened = scenario
        .open_phone(
            org.id,
            "user:ana",
            phone,
            line,
            ActiveContactDestination::Personal,
            ActiveContactExistingChoice::Reopen,
            None,
            false,
        )
        .expect("creates the personal conversation");
    assert_eq!(opened.outcome, ActiveContactOutcome::Created);
    assert!(opened.personal);
    let stored = scenario.conversation(org.id, opened.conversation_id);
    assert_eq!(stored.status, ConversationStatus::Transferred);
    assert_eq!(stored.personal_owner_id.as_deref(), Some("user:ana"));
    assert_eq!(stored.target_department, None);
    assert_eq!(
        scenario
            .assignee_of(org.id, opened.conversation_id)
            .as_deref(),
        Some("user:ana")
    );
    assert_eq!(scenario.case_status(org.id, opened.conversation_id), "open");
    assert_eq!(scenario.scalar("SELECT COUNT(*) FROM messages"), 0);
    assert_eq!(scenario.scalar("SELECT COUNT(*) FROM outbox"), 0);
    assert_eq!(scenario.count("SELECT COUNT(*) FROM org_contacts", &[]), 1);
}

#[test]
fn active_contact_my_whatsapp_creates_personal_conversation_without_company_contact() {
    let scenario = Scenario::new("my-whatsapp");
    let org = scenario.org("my-whatsapp");
    let line = scenario.personal_line(&org, "user:ana");
    let phone = "5511999000010";
    let preview = scenario.preview(
        org.id,
        "user:ana",
        phone_target(phone),
        None,
        ActiveContactDestination::Personal,
    );
    assert_eq!(preview.channels.len(), 1);
    assert!(preview.channels[0].personal_line);
    assert!(preview.channels[0].selected);
    assert!(preview.assistant.is_none());
    let opened = scenario
        .open_phone(
            org.id,
            "user:ana",
            phone,
            line,
            ActiveContactDestination::Personal,
            ActiveContactExistingChoice::Reopen,
            None,
            false,
        )
        .expect("creates the personal conversation on my WhatsApp");
    assert_eq!(opened.outcome, ActiveContactOutcome::Created);
    assert!(opened.personal);
    let stored = scenario.conversation(org.id, opened.conversation_id);
    assert_eq!(stored.personal_owner_id.as_deref(), Some("user:ana"));
    assert_eq!(stored.status, ConversationStatus::Transferred);
    assert_eq!(
        scenario
            .assignee_of(org.id, opened.conversation_id)
            .as_deref(),
        Some("user:ana")
    );
    assert_eq!(scenario.scalar("SELECT COUNT(*) FROM org_contacts"), 0);
    assert_eq!(
        scenario.scalar("SELECT COUNT(*) FROM org_contact_origins"),
        0
    );
    assert_eq!(scenario.scalar("SELECT COUNT(*) FROM channel_contacts"), 0);
    let rejected = scenario
        .open_phone(
            org.id,
            "user:ana",
            phone,
            line,
            ActiveContactDestination::Department(scenario.department(&org, "Support")),
            ActiveContactExistingChoice::Reopen,
            None,
            false,
        )
        .expect_err("my WhatsApp cannot open a department conversation");
    assert!(matches!(
        rejected,
        StoreError::Domain(DomainError::Conflict { .. })
    ));
    assert_eq!(scenario.scalar("SELECT COUNT(*) FROM conversations"), 1);
    let old_phone = "5511999000029";
    let keys = vec![old_phone.to_owned()];
    let started = scenario
        .store()
        .conversation_start()
        .start(
            org.id,
            StartConversationRequest {
                integration_id: line,
                peer: old_phone,
                keys: &keys,
                client_message_id: "personal-start-1",
                raw_text: "hello",
                sent_text: "hello",
                author_id: "user:ana",
                author_name: "Ana",
            },
        )
        .expect("starts through the old contacts flow");
    assert!(matches!(started, StartConversationOutcome::Created { .. }));
    assert_eq!(scenario.scalar("SELECT COUNT(*) FROM org_contacts"), 0);
    assert_eq!(
        scenario.scalar("SELECT COUNT(*) FROM org_contact_origins"),
        0
    );
}

#[test]
fn active_contact_another_members_line_is_hidden_from_the_actor() {
    let scenario = Scenario::new("other-line");
    let org = scenario.org("other-line");
    let line = scenario.personal_line(&org, "user:bruno");
    let phone = "5511999000011";
    let preview = scenario.preview(
        org.id,
        "user:ana",
        phone_target(phone),
        None,
        ActiveContactDestination::Personal,
    );
    assert!(preview.channels.is_empty());
    let error = scenario
        .open_phone(
            org.id,
            "user:ana",
            phone,
            line,
            ActiveContactDestination::Personal,
            ActiveContactExistingChoice::Reopen,
            None,
            false,
        )
        .expect_err("another member line is hidden");
    assert!(matches!(
        error,
        StoreError::Domain(DomainError::NotFound { .. })
    ));
    assert_eq!(scenario.scalar("SELECT COUNT(*) FROM conversations"), 0);
    assert_eq!(scenario.scalar("SELECT COUNT(*) FROM org_contacts"), 0);
}

#[test]
fn active_contact_personal_contact_has_no_author_or_conversation_date_or_link() {
    let scenario = Scenario::new("personal-contact");
    let org = scenario.org("personal-contact");
    let agent = scenario.agent(&org, "bot", None);
    let line = scenario.company_line(&org, &agent);
    let phone = "5511999000012";
    let conversation = scenario.seed_conversation(
        org.id,
        agent.id,
        line,
        phone,
        "transferred",
        Some("user:ana"),
        Some("user:ana"),
        None,
    );
    scenario.seed_message(org.id, conversation, "personal message");
    let current = scenario.conversation(org.id, conversation);
    let created_at = current.created_at;
    scenario
        .store()
        .conversations()
        .close_audited(org.id, conversation, current.version, "token".to_owned())
        .expect("closes the personal conversation");
    let later = scenario.advance();
    assert!(later > created_at);
    let preview = scenario.preview(
        org.id,
        "user:ana",
        phone_target(phone),
        Some(line),
        ActiveContactDestination::Personal,
    );
    let existing = preview.existing.expect("my personal conversation");
    let reopened = scenario
        .open_phone(
            org.id,
            "user:ana",
            phone,
            line,
            ActiveContactDestination::Personal,
            ActiveContactExistingChoice::Reopen,
            Some(existing.version),
            false,
        )
        .expect("reopens the personal conversation");
    assert_eq!(reopened.outcome, ActiveContactOutcome::Reopened);
    assert!(reopened.personal);
    assert_eq!(
        scenario.conversation(org.id, conversation).created_at,
        created_at
    );
    let conn = scenario.connection();
    let contact: (String, Option<String>, String, String, i64, i64, i64, i64) = conn
        .query_row(
            "SELECT identity, phone, name, sort_key, first_contact_at, last_contact_at,
                    created_at, updated_at
               FROM org_contacts WHERE org_id = ?1",
            rusqlite::params![org.id.to_string()],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                ))
            },
        )
        .expect("reads the contact");
    assert_eq!(contact.0, format!("phone:{phone}"));
    assert_eq!(contact.1.as_deref(), Some(phone));
    assert_eq!(contact.2, format!("+{phone}"));
    assert_eq!(contact.4, later);
    assert_eq!(contact.5, later);
    assert_eq!(contact.6, later);
    assert_eq!(contact.7, later);
    let origin: (String, String, String, i64, i64) = conn
        .query_row(
            "SELECT integration_id, external_key, label, first_contact_at, last_contact_at
               FROM org_contact_origins WHERE org_id = ?1",
            rusqlite::params![org.id.to_string()],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )
        .expect("reads the origin");
    assert_eq!(origin.0, line.to_string());
    assert_eq!(origin.1, phone);
    assert_eq!(origin.2, "Company Line");
    assert_eq!(origin.3, later);
    assert_eq!(origin.4, later);
    let contact_dump: String = conn
        .query_row(
            "SELECT id || identity || COALESCE(phone, '') || name || letter || sort_key
               FROM org_contacts WHERE org_id = ?1",
            rusqlite::params![org.id.to_string()],
            |row| row.get(0),
        )
        .expect("dumps the contact");
    assert!(!contact_dump.contains("user:ana"));
    assert!(!contact_dump.contains(&conversation.to_string()));
    let origin_dump: String = conn
        .query_row(
            "SELECT id || org_contact_id || integration_id || external_key || label || kind
               FROM org_contact_origins WHERE org_id = ?1",
            rusqlite::params![org.id.to_string()],
            |row| row.get(0),
        )
        .expect("dumps the origin");
    assert!(!origin_dump.contains("user:ana"));
    assert!(!origin_dump.contains(&conversation.to_string()));
    let audits = scenario.active_contact_audits(org.id);
    assert_eq!(audits.len(), 1);
    assert!(!audits[0].contains(phone));
    assert!(!audits[0].contains("user:ana"));
    assert_eq!(
        scenario.message_texts(org.id, conversation),
        vec!["personal message".to_owned()]
    );
}

#[test]
fn active_contact_twenty_parallel_opens_create_one_conversation() {
    let scenario = Scenario::new("twenty-parallel");
    let org = scenario.org("twenty-parallel");
    let support = scenario.department(&org, "Support");
    let agent = scenario.agent(&org, "bot", None);
    let line = scenario.company_line(&org, &agent);
    let phone = "5511999000013";
    let shared = scenario.shared();
    let barrier = Arc::new(Barrier::new(20));
    let mut handles = Vec::new();
    for _ in 0..20 {
        let store = Arc::clone(&shared);
        let barrier = Arc::clone(&barrier);
        handles.push(thread::spawn(move || {
            barrier.wait();
            store.active_contact().open(
                org.id,
                ActiveContactOpenRequest {
                    actor_id: "user:ana".to_owned(),
                    target: ActiveContactTarget::Phone(phone.to_owned()),
                    integration_id: line,
                    destination: ActiveContactDestination::Department(support),
                    existing: ActiveContactExistingChoice::Reopen,
                    expected_version: None,
                    with_assistant: false,
                },
            )
        }));
    }
    let results: Vec<_> = handles
        .into_iter()
        .map(|handle| handle.join().expect("join").expect("opens"))
        .collect();
    let created = results
        .iter()
        .filter(|result| result.outcome == ActiveContactOutcome::Created)
        .count();
    let unchanged = results
        .iter()
        .filter(|result| result.outcome == ActiveContactOutcome::Unchanged)
        .count();
    assert_eq!(created, 1);
    assert_eq!(unchanged, 19);
    let first = results[0].conversation_id;
    assert!(results.iter().all(|result| result.conversation_id == first));
    assert_eq!(scenario.scalar("SELECT COUNT(*) FROM conversations"), 1);
    assert_eq!(scenario.scalar("SELECT COUNT(*) FROM cases"), 1);
    assert_eq!(scenario.scalar("SELECT COUNT(*) FROM org_contacts"), 1);
    assert_eq!(
        scenario.scalar("SELECT COUNT(*) FROM org_contact_origins"),
        1
    );
    assert_eq!(scenario.scalar("SELECT COUNT(*) FROM messages"), 0);
    assert_eq!(scenario.scalar("SELECT COUNT(*) FROM outbox"), 0);
    let audit_count: i64 = scenario
        .connection()
        .query_row(
            "SELECT COUNT(*) FROM audit_log
              WHERE org_id = ?1 AND action = 'active_contact'",
            rusqlite::params![org.id.to_string()],
            |row| row.get(0),
        )
        .expect("counts audits");
    assert_eq!(audit_count, 1);
    let stored = scenario.conversation(org.id, first);
    assert_eq!(stored.target_department, Some(support));
    assert_eq!(stored.personal_owner_id, None);
    assert_eq!(
        scenario.assignee_of(org.id, first).as_deref(),
        Some("user:ana")
    );
    assert_eq!(stored.status, ConversationStatus::Transferred);
}

#[test]
fn active_contact_received_message_during_creation_keeps_one_company_conversation() {
    let scenario = Scenario::new("inbound-race");
    let org = scenario.org("inbound-race");
    let support = scenario.department(&org, "Support");
    let agent = scenario.agent(&org, "bot", None);
    let line = scenario.company_line(&org, &agent);
    let phone = "5511999000014";
    let shared = scenario.shared();
    let barrier = Arc::new(Barrier::new(2));
    let opener = {
        let store = Arc::clone(&shared);
        let barrier = Arc::clone(&barrier);
        thread::spawn(move || {
            barrier.wait();
            store.active_contact().open(
                org.id,
                ActiveContactOpenRequest {
                    actor_id: "user:ana".to_owned(),
                    target: ActiveContactTarget::Phone(phone.to_owned()),
                    integration_id: line,
                    destination: ActiveContactDestination::Department(support),
                    existing: ActiveContactExistingChoice::Reopen,
                    expected_version: None,
                    with_assistant: false,
                },
            )
        })
    };
    let receiver = {
        let store = Arc::clone(&shared);
        let barrier = Arc::clone(&barrier);
        thread::spawn(move || {
            barrier.wait();
            store.inbox().receive_from_channel(
                org.id,
                NewChannelInboxItem {
                    integration_id: line,
                    channel: "whatsapp".to_owned(),
                    external_id: "IN-RACE-1".to_owned(),
                    peer: phone.to_owned(),
                    event_json: "{}".to_owned(),
                    text: "customer first".to_owned(),
                    attachments: Vec::new(),
                    customer_name: None,
                },
            )
        })
    };
    let opened = opener
        .join()
        .expect("join")
        .expect("opens during inbound race");
    let received = receiver
        .join()
        .expect("join")
        .expect("receives during open race");
    assert_eq!(received.message.conversation_id, opened.conversation_id);
    assert!(matches!(
        opened.outcome,
        ActiveContactOutcome::Created | ActiveContactOutcome::TakenOver
    ));
    assert_eq!(
        scenario.scalar("SELECT COUNT(*) FROM conversations WHERE personal_owner_id IS NULL"),
        1
    );
    assert_eq!(scenario.scalar("SELECT COUNT(*) FROM conversations"), 1);
    assert_eq!(scenario.scalar("SELECT COUNT(*) FROM cases"), 1);
    assert_eq!(
        scenario.message_texts(org.id, opened.conversation_id),
        vec!["customer first".to_owned()]
    );
    assert_eq!(scenario.scalar("SELECT COUNT(*) FROM outbox"), 0);
}

#[test]
fn active_contact_stale_version_conflicts_without_writing() {
    let scenario = Scenario::new("stale-version");
    let org = scenario.org("stale-version");
    let sales = scenario.department(&org, "Sales");
    let support = scenario.department(&org, "Support");
    let agent = scenario.agent(&org, "bot", None);
    let line = scenario.company_line(&org, &agent);
    let phone = "5511999000015";
    let conversation = scenario.seed_conversation(
        org.id,
        agent.id,
        line,
        phone,
        "transferred",
        None,
        Some("user:bruno"),
        Some(sales),
    );
    let before = scenario.conversation(org.id, conversation);
    let error = scenario
        .open_phone(
            org.id,
            "user:ana",
            phone,
            line,
            ActiveContactDestination::Department(support),
            ActiveContactExistingChoice::Reopen,
            Some(before.version + 5),
            false,
        )
        .expect_err("stale version conflicts");
    assert!(matches!(
        error,
        StoreError::Domain(DomainError::VersionConflict { .. })
    ));
    let after = scenario.conversation(org.id, conversation);
    assert_eq!(after.version, before.version);
    assert_eq!(after.target_department, Some(sales));
    assert_eq!(after.updated_at, before.updated_at);
    assert_eq!(
        scenario.assignee_of(org.id, conversation).as_deref(),
        Some("user:bruno")
    );
    assert_eq!(scenario.scalar("SELECT COUNT(*) FROM org_contacts"), 0);
    assert_eq!(scenario.active_contact_audits(org.id).len(), 0);
    let missing = scenario
        .open_phone(
            org.id,
            "user:ana",
            phone,
            line,
            ActiveContactDestination::Department(support),
            ActiveContactExistingChoice::Reopen,
            None,
            false,
        )
        .expect_err("active attendance requires the seen version");
    assert!(matches!(
        missing,
        StoreError::Domain(DomainError::VersionConflict { .. })
    ));
    assert_eq!(scenario.scalar("SELECT COUNT(*) FROM org_contacts"), 0);
    let opened = scenario
        .open_phone(
            org.id,
            "user:ana",
            phone,
            line,
            ActiveContactDestination::Department(support),
            ActiveContactExistingChoice::Reopen,
            Some(before.version),
            false,
        )
        .expect("takes over with the seen version");
    assert_eq!(opened.outcome, ActiveContactOutcome::TakenOver);
    assert_eq!(
        scenario.conversation(org.id, conversation).version,
        before.version + 1
    );
    assert_eq!(scenario.scalar("SELECT COUNT(*) FROM org_contacts"), 1);
    assert_eq!(scenario.active_contact_audits(org.id).len(), 1);
    let repeated = scenario
        .open_phone(
            org.id,
            "user:ana",
            phone,
            line,
            ActiveContactDestination::Department(support),
            ActiveContactExistingChoice::Reopen,
            Some(before.version),
            false,
        )
        .expect("repetition ignores the old version when unchanged");
    assert_eq!(repeated.outcome, ActiveContactOutcome::Unchanged);
    assert_eq!(
        scenario.conversation(org.id, conversation).version,
        before.version + 1
    );
    assert_eq!(scenario.active_contact_audits(org.id).len(), 1);
}

#[test]
fn active_contact_failure_in_any_step_writes_nothing() {
    let scenario = Scenario::new("atomic-failure");
    let org = scenario.org("atomic-failure");
    let support = scenario.department(&org, "Support");
    let agent = scenario.agent(&org, "bot", None);
    let line = scenario.company_line(&org, &agent);
    let phone = "5511999000016";
    scenario
        .connection()
        .execute_batch(
            "CREATE TRIGGER fail_active_contact_case
             BEFORE INSERT ON cases
             BEGIN
                 SELECT RAISE(ABORT, 'forced case failure');
             END;",
        )
        .expect("creates the failing trigger");
    let tables = [
        "agents",
        "conversations",
        "cases",
        "messages",
        "outbox",
        "org_contacts",
        "org_contact_origins",
        "channel_contact_sync",
        "org_events",
        "audit_log",
    ];
    let before: Vec<i64> = tables
        .iter()
        .map(|table| scenario.scalar(&format!("SELECT COUNT(*) FROM {table}")))
        .collect();
    let error = scenario
        .open_phone(
            org.id,
            "user:ana",
            phone,
            line,
            ActiveContactDestination::Department(support),
            ActiveContactExistingChoice::Reopen,
            None,
            false,
        )
        .expect_err("the forced failure aborts the open");
    assert!(matches!(error, StoreError::Sqlite(_)));
    let after: Vec<i64> = tables
        .iter()
        .map(|table| scenario.scalar(&format!("SELECT COUNT(*) FROM {table}")))
        .collect();
    assert_eq!(after, before);
    scenario
        .connection()
        .execute_batch("DROP TRIGGER fail_active_contact_case;")
        .expect("drops the failing trigger");
    let opened = scenario
        .open_phone(
            org.id,
            "user:ana",
            phone,
            line,
            ActiveContactDestination::Department(support),
            ActiveContactExistingChoice::Reopen,
            None,
            false,
        )
        .expect("the open works after the trigger is gone");
    assert_eq!(opened.outcome, ActiveContactOutcome::Created);
}

#[test]
fn active_contact_preview_selects_lines_following_the_contract() {
    let scenario = Scenario::new("selection");
    let org = scenario.org("selection");
    let support = scenario.department(&org, "Support");
    let agent_first = scenario.agent(&org, "first", None);
    let agent_second = scenario.agent(&org, "second", None);
    let first = scenario.company_line(&org, &agent_first);
    let second = scenario.company_line(&org, &agent_second);
    let personal = scenario.personal_line(&org, "user:ana");
    let phone = "5511999000017";
    let personal_preview = scenario.preview(
        org.id,
        "user:ana",
        phone_target(phone),
        None,
        ActiveContactDestination::Personal,
    );
    assert_eq!(personal_preview.channels.len(), 3);
    let selected: Vec<IntegrationId> = personal_preview
        .channels
        .iter()
        .filter(|channel| channel.selected)
        .map(|channel| channel.integration_id)
        .collect();
    assert_eq!(selected, vec![personal]);
    let department_preview = scenario.preview(
        org.id,
        "user:ana",
        phone_target(phone),
        None,
        ActiveContactDestination::Department(support),
    );
    assert_eq!(department_preview.channels.len(), 2);
    assert!(
        department_preview
            .channels
            .iter()
            .all(|channel| !channel.selected)
    );
    let conversation = scenario.seed_conversation(
        org.id,
        agent_first.id,
        first,
        phone,
        "transferred",
        None,
        Some("user:bruno"),
        Some(support),
    );
    let company_preview = scenario.preview(
        org.id,
        "user:ana",
        phone_target(phone),
        None,
        ActiveContactDestination::Personal,
    );
    let selected: Vec<IntegrationId> = company_preview
        .channels
        .iter()
        .filter(|channel| channel.selected)
        .map(|channel| channel.integration_id)
        .collect();
    assert_eq!(selected, vec![first]);
    assert_eq!(
        company_preview
            .existing
            .expect("existing company")
            .conversation_id,
        conversation
    );
    scenario
        .store()
        .set_integration_connection_state(org.id, second, "disconnected")
        .expect("disconnects the second line");
    let department_preview = scenario.preview(
        org.id,
        "user:ana",
        phone_target(phone),
        None,
        ActiveContactDestination::Department(support),
    );
    assert_eq!(department_preview.channels.len(), 1);
    assert_eq!(department_preview.channels[0].integration_id, first);
    assert!(department_preview.channels[0].selected);
}

#[test]
fn active_contact_preview_and_open_resolve_contact_and_channel_contact_targets() {
    let scenario = Scenario::new("targets");
    let org = scenario.org("targets");
    let agent = scenario.agent(&org, "bot", None);
    let line = scenario.company_line(&org, &agent);
    let phone = "5511999000018";
    scenario
        .store()
        .contacts()
        .apply_observations(
            org.id,
            line,
            &[ContactObservation {
                external_key: phone.to_owned(),
                phone: Some(phone.to_owned()),
                alias: None,
                address_book_name: AddressBookName::Keep,
                business_name: None,
                profile_name: Some("Fictional Person".to_owned()),
                details: None,
                source: ObservationSource::Message,
                line_phone: None,
                observed_at: scenario.now.load(Ordering::SeqCst),
            }],
        )
        .expect("creates the contact");
    let (org_contact_id, channel_contact_id): (String, String) = {
        let conn = scenario.connection();
        let org_contact: String = conn
            .query_row(
                "SELECT id FROM org_contacts WHERE org_id = ?1",
                rusqlite::params![org.id.to_string()],
                |row| row.get(0),
            )
            .expect("reads org contact");
        let channel_contact: String = conn
            .query_row(
                "SELECT id FROM channel_contacts WHERE org_id = ?1",
                rusqlite::params![org.id.to_string()],
                |row| row.get(0),
            )
            .expect("reads channel contact");
        (org_contact, channel_contact)
    };
    let through_contact = scenario.preview(
        org.id,
        "user:ana",
        ActiveContactTarget::Contact(org_contact_id.clone()),
        Some(line),
        ActiveContactDestination::Personal,
    );
    assert_eq!(
        through_contact.contact.name.as_deref(),
        Some("Fictional Person")
    );
    assert_eq!(
        through_contact.contact.phone.as_deref(),
        Some("+5511999000018")
    );
    assert_eq!(through_contact.suggested, ActiveContactSuggestion::Create);
    let opened = scenario
        .open(
            org.id,
            "user:ana",
            ActiveContactTarget::Contact(org_contact_id),
            line,
            ActiveContactDestination::Personal,
            ActiveContactExistingChoice::Reopen,
            None,
            false,
        )
        .expect("opens through the org contact");
    assert_eq!(opened.outcome, ActiveContactOutcome::Created);
    assert!(opened.personal);
    let through_channel = scenario.preview(
        org.id,
        "user:ana",
        ActiveContactTarget::ChannelContact(channel_contact_id.clone()),
        Some(line),
        ActiveContactDestination::Personal,
    );
    assert_eq!(
        through_channel.contact.name.as_deref(),
        Some("Fictional Person")
    );
    let existing = through_channel.existing.expect("existing personal");
    assert_eq!(existing.conversation_id, opened.conversation_id);
    let again = scenario
        .open(
            org.id,
            "user:ana",
            ActiveContactTarget::ChannelContact(channel_contact_id),
            line,
            ActiveContactDestination::Personal,
            ActiveContactExistingChoice::Reopen,
            Some(existing.version),
            false,
        )
        .expect("reuses the conversation through the channel contact");
    assert_eq!(again.outcome, ActiveContactOutcome::Unchanged);
    assert_eq!(again.conversation_id, opened.conversation_id);
}

#[test]
fn active_contact_assistant_is_optional_only_for_a_department_with_an_active_assistant() {
    let scenario = Scenario::new("assistant");
    let org = scenario.org("assistant");
    let supported = scenario.department(&org, "Supported");
    let plain = scenario.department(&org, "Plain");
    let assistant = scenario.agent(&org, "assistant-a", Some(supported));
    let line_agent = scenario.agent(&org, "line-bot", None);
    let line = scenario.company_line(&org, &line_agent);
    let phone = "5511999000019";
    let with_assistant = scenario.preview(
        org.id,
        "user:ana",
        phone_target(phone),
        Some(line),
        ActiveContactDestination::Department(supported),
    );
    let found = with_assistant.assistant.expect("department assistant");
    assert_eq!(found.agent_id, assistant.id);
    assert_eq!(found.name, "Agent assistant-a");
    let without_assistant = scenario.preview(
        org.id,
        "user:ana",
        phone_target(phone),
        Some(line),
        ActiveContactDestination::Department(plain),
    );
    assert!(without_assistant.assistant.is_none());
    let opened = scenario
        .open_phone(
            org.id,
            "user:ana",
            phone,
            line,
            ActiveContactDestination::Department(supported),
            ActiveContactExistingChoice::Reopen,
            None,
            true,
        )
        .expect("opens with the department assistant");
    assert_eq!(opened.outcome, ActiveContactOutcome::Created);
    let stored = scenario.conversation(org.id, opened.conversation_id);
    assert_eq!(stored.agent_id, assistant.id);
    assert!(stored.assistant_after_first_message);
    assert_eq!(stored.target_department, Some(supported));
    let unavailable = scenario
        .open_phone(
            org.id,
            "user:ana",
            "5511999000020",
            line,
            ActiveContactDestination::Department(plain),
            ActiveContactExistingChoice::Reopen,
            None,
            true,
        )
        .expect_err("department without assistant refuses the option");
    assert!(matches!(
        unavailable,
        StoreError::Domain(DomainError::Conflict { .. })
    ));
    let conversations_before = scenario.scalar("SELECT COUNT(*) FROM conversations");
    assert_eq!(conversations_before, 1);
    let contacts_before = scenario.scalar("SELECT COUNT(*) FROM org_contacts");
    assert_eq!(contacts_before, 1);
    let human = scenario
        .open_phone(
            org.id,
            "user:ana",
            "5511999000021",
            line,
            ActiveContactDestination::Department(plain),
            ActiveContactExistingChoice::Reopen,
            None,
            false,
        )
        .expect("opens without the assistant");
    let human_conversation = scenario.conversation(org.id, human.conversation_id);
    assert_ne!(human_conversation.agent_id, assistant.id);
    assert!(!human_conversation.assistant_after_first_message);
    let personal = scenario
        .open_phone(
            org.id,
            "user:ana",
            "5511999000022",
            line,
            ActiveContactDestination::Personal,
            ActiveContactExistingChoice::Reopen,
            None,
            true,
        )
        .expect("personal conversation ignores the assistant option");
    let personal_conversation = scenario.conversation(org.id, personal.conversation_id);
    assert_eq!(
        personal_conversation.personal_owner_id.as_deref(),
        Some("user:ana")
    );
    assert_ne!(personal_conversation.agent_id, assistant.id);
    assert!(!personal_conversation.assistant_after_first_message);
}

#[test]
fn active_contact_old_contacts_flow_uses_company_ownership_and_creates_company_contact() {
    let scenario = Scenario::new("old-flow");
    let org = scenario.org("old-flow");
    let agent = scenario.agent(&org, "bot", None);
    let line = scenario.company_line(&org, &agent);
    let phone = "5511999000023";
    let personal = scenario.seed_conversation(
        org.id,
        agent.id,
        line,
        phone,
        "transferred",
        Some("user:ana"),
        Some("user:ana"),
        None,
    );
    scenario.seed_message(org.id, personal, "private history");
    let keys = vec![phone.to_owned()];
    let prior = scenario
        .store()
        .conversation_start()
        .prior_conversation(org.id, line, &keys)
        .expect("reads prior conversation");
    assert!(prior.is_none());
    let started = scenario
        .store()
        .conversation_start()
        .start(
            org.id,
            StartConversationRequest {
                integration_id: line,
                peer: phone,
                keys: &keys,
                client_message_id: "old-flow-1",
                raw_text: "hello from contacts",
                sent_text: "hello from contacts",
                author_id: "user:ana",
                author_name: "Ana",
            },
        )
        .expect("starts through the old contacts flow");
    let StartConversationOutcome::Created {
        conversation_id, ..
    } = started
    else {
        panic!("expected a created conversation, got {started:?}");
    };
    assert_ne!(conversation_id, personal);
    let created = scenario.conversation(org.id, conversation_id);
    assert_eq!(created.personal_owner_id, None);
    assert_eq!(created.status, ConversationStatus::Transferred);
    assert_eq!(
        scenario.assignee_of(org.id, conversation_id).as_deref(),
        Some("user:ana")
    );
    assert_eq!(
        scenario
            .conversation(org.id, personal)
            .personal_owner_id
            .as_deref(),
        Some("user:ana")
    );
    assert_eq!(
        scenario.message_texts(org.id, personal),
        vec!["private history".to_owned()]
    );
    assert_eq!(scenario.scalar("SELECT COUNT(*) FROM org_contacts"), 1);
    let identity: String = scenario
        .connection()
        .query_row(
            "SELECT identity FROM org_contacts WHERE org_id = ?1",
            rusqlite::params![org.id.to_string()],
            |row| row.get(0),
        )
        .expect("reads the contact identity");
    assert_eq!(identity, format!("phone:{phone}"));
    let prior = scenario
        .store()
        .conversation_start()
        .prior_conversation(org.id, line, &keys)
        .expect("reads prior conversation");
    assert!(
        matches!(prior, Some(poph_store::PriorConversation::Active(id)) if id == conversation_id)
    );
    let repeated = scenario
        .store()
        .conversation_start()
        .start(
            org.id,
            StartConversationRequest {
                integration_id: line,
                peer: phone,
                keys: &keys,
                client_message_id: "old-flow-2",
                raw_text: "blocked",
                sent_text: "blocked",
                author_id: "user:ana",
                author_name: "Ana",
            },
        )
        .expect("starts again");
    assert!(matches!(
        repeated,
        StartConversationOutcome::ConversationExists { conversation_id: id } if id == conversation_id
    ));
    assert_eq!(scenario.scalar("SELECT COUNT(*) FROM conversations"), 2);
}
