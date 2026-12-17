use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

use poph_store::{
    AUTO_REOPEN_CHANNELS, Agent, Case, Conversation, ConversationStatus, NewAgent, NewConversation,
    NewOrg, Org, Store,
};
use poph_types::{ConversationId, DomainError, EventActor, OrgId, RecordEventKind, RecordStatus};
use rusqlite::Connection;

struct Scenario {
    folder: PathBuf,
    store: Option<Store>,
    now: Arc<AtomicI64>,
}

impl Scenario {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!(
            "poph-auto-reopen-{label}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("creates the test folder");
        let now = Arc::new(AtomicI64::new(1_700_000_000_000));
        let tick = now.clone();
        let store = Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
            .expect("opens the database")
            .with_clock(Arc::new(move || tick.load(Ordering::SeqCst)));
        Self {
            folder,
            store: Some(store),
            now,
        }
    }

    fn store(&self) -> &Store {
        self.store.as_ref().expect("live store")
    }

    fn advance(&self) -> i64 {
        self.now.fetch_add(1_000, Ordering::SeqCst) + 1_000
    }

    fn connection(&self) -> Connection {
        let conn = Connection::open(self.folder.join("harness.db")).expect("opens to check");
        conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;")
            .expect("pragmas");
        conn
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

    fn agent(&self, org: &Org, slug: &str) -> Agent {
        self.store()
            .agents()
            .create(
                org.id,
                NewAgent {
                    name: format!("Agent {slug}"),
                    slug: slug.to_owned(),
                    ..NewAgent::default()
                },
            )
            .expect("creates the agent")
    }

    fn conversation(&self, org: &Org, agent: &Agent, channel: &str) -> Conversation {
        self.store()
            .conversations()
            .create(
                org.id,
                NewConversation {
                    agent_id: agent.id,
                    integration_id: None,
                    channel: channel.to_owned(),
                    external_peer: Some(format!("peer-{channel}")),
                    target_department: None,
                },
            )
            .expect("creates the conversation")
    }

    fn assign(&self, org: &Org, conversation: &Conversation, assignee: &str) {
        self.store()
            .conversations()
            .assign_audited(
                org.id,
                conversation.id,
                Some(assignee.to_owned()),
                "user:manager".to_owned(),
            )
            .expect("assigns the conversation");
    }

    fn closed(
        &self,
        org: &Org,
        agent: &Agent,
        channel: &str,
        assignee: Option<&str>,
    ) -> Conversation {
        let conversation = self.conversation(org, agent, channel);
        if let Some(assignee) = assignee {
            self.assign(org, &conversation, assignee);
        }
        let current = self
            .store()
            .conversations()
            .get(org.id, conversation.id)
            .expect("reads the conversation");
        self.advance();
        self.store()
            .conversations()
            .close_audited(org.id, conversation.id, current.version, "token".to_owned())
            .expect("closes the conversation")
    }

    fn assignment(&self, org: OrgId, id: ConversationId) -> poph_store::ConversationAssignment {
        self.store()
            .conversations()
            .assignments(org, &[id])
            .expect("reads the assignment")
            .remove(&id)
            .expect("the conversation has an assignment row")
    }

    fn case_of(&self, org: OrgId, id: ConversationId) -> Option<Case> {
        self.store()
            .cases()
            .by_conversation(org, id)
            .expect("reads the case")
    }

    fn audit_count(&self, org: OrgId, id: ConversationId, action: &str) -> i64 {
        let conn = self.connection();
        conn.query_row(
            "SELECT COUNT(*) FROM audit_log
              WHERE org_id = ?1 AND action = ?2 AND entity = 'conversation' AND entity_id = ?3",
            rusqlite::params![org.to_string(), action, id.to_string()],
            |row| row.get(0),
        )
        .expect("counts the audit rows")
    }

    fn org_event_count(&self, org: OrgId, id: ConversationId, kind: &str) -> i64 {
        let conn = self.connection();
        conn.query_row(
            "SELECT COUNT(*) FROM org_events
              WHERE org_id = ?1 AND conversation_id = ?2 AND kind = ?3",
            rusqlite::params![org.to_string(), id.to_string(), kind],
            |row| row.get(0),
        )
        .expect("counts the org events")
    }

    fn reopen_audit(&self, org: OrgId, id: ConversationId) -> poph_store::AuditEntry {
        let records = self
            .store()
            .audit()
            .list(org, poph_store::Page::default())
            .expect("lists the audit");
        records
            .into_iter()
            .find(|record| {
                record.action == "reopen"
                    && record.entity_id.as_deref() == Some(id.to_string().as_str())
            })
            .expect("the reopening audit row")
    }

    fn snapshot(&self, org: OrgId, id: ConversationId) -> Untouched {
        let conversation = self
            .store()
            .conversations()
            .get(org, id)
            .expect("reads the conversation");
        let case = self.case_of(org, id);
        let case_events = match &case {
            Some(case) => self
                .store()
                .cases()
                .events(org, case.id, None, 50)
                .expect("case events"),
            None => Vec::new(),
        };
        Untouched {
            conversation,
            case,
            case_events,
            audit_close: self.audit_count(org, id, "close"),
            updated: self.org_event_count(org, id, "conversation.updated"),
            assigned: self.org_event_count(org, id, "assignment.changed"),
        }
    }

    fn assert_untouched(&self, org: OrgId, id: ConversationId, before: &Untouched) {
        let after = self
            .store()
            .conversations()
            .get(org, id)
            .expect("reads the conversation");
        assert_eq!(after, before.conversation);
        let case_after = self.case_of(org, id);
        assert_eq!(case_after, before.case);
        if let Some(case) = &case_after {
            let events_after = self
                .store()
                .cases()
                .events(org, case.id, None, 50)
                .expect("case events");
            assert_eq!(events_after, before.case_events);
        } else {
            assert!(before.case_events.is_empty());
        }
        assert_eq!(self.audit_count(org, id, "reopen"), 0);
        assert_eq!(self.audit_count(org, id, "close"), before.audit_close);
        assert_eq!(
            self.org_event_count(org, id, "conversation.updated"),
            before.updated
        );
        assert_eq!(
            self.org_event_count(org, id, "assignment.changed"),
            before.assigned
        );
    }
}

struct Untouched {
    conversation: Conversation,
    case: Option<Case>,
    case_events: Vec<poph_store::RecordEvent>,
    audit_close: i64,
    updated: i64,
    assigned: i64,
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = self.store.take();
        let _ = fs::remove_dir_all(&self.folder);
    }
}

#[test]
fn auto_reopen_channels_are_the_closed_list() {
    assert_eq!(AUTO_REOPEN_CHANNELS, ["whatsapp", "site", "test"]);
}

#[test]
fn manual_reopen_audited_reopens_closed_conversation_case_and_assignee() {
    let scenario = Scenario::new("manual");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let closed = scenario.closed(&org, &agent, "whatsapp", Some("user:attendant"));
    let case_before = scenario.case_of(org.id, closed.id).expect("the case");
    assert_eq!(case_before.status, RecordStatus::Closed);
    let updated_before = scenario.org_event_count(org.id, closed.id, "conversation.updated");
    let assigned_before = scenario.org_event_count(org.id, closed.id, "assignment.changed");

    let reopened = scenario
        .store()
        .conversations()
        .reopen_audited(org.id, closed.id, closed.version, "token-1".to_owned())
        .expect("the manual reopening");

    assert_eq!(reopened.status, ConversationStatus::Open);
    assert_eq!(reopened.version, closed.version + 1);
    let assignment = scenario.assignment(org.id, closed.id);
    assert_eq!(assignment.assignee_id, None);
    assert_eq!(assignment.assigned_at, None);
    let case_after = scenario
        .store()
        .cases()
        .get(org.id, case_before.id)
        .expect("reads the case");
    assert_eq!(case_after.status, RecordStatus::Open);
    assert_eq!(case_after.closed_at, None);
    assert_eq!(case_after.closed_by, None);
    assert_eq!(case_after.closed_reason, None);
    assert_eq!(case_after.version, case_before.version + 1);

    let case_events = scenario
        .store()
        .cases()
        .events(org.id, case_before.id, None, 50)
        .expect("case events");
    let reopening = case_events
        .iter()
        .rev()
        .find(|event| {
            event.kind == RecordEventKind::RecordOpened
                && event.payload_json.contains("\"reopened\":true")
        })
        .expect("the reopening case_opened event");
    assert_eq!(reopening.actor_kind, EventActor::Admin);
    let payload: serde_json::Value =
        serde_json::from_str(&reopening.payload_json).expect("case event payload");
    assert_eq!(payload["trigger"], "manual");

    let audit = scenario.reopen_audit(org.id, closed.id);
    assert_eq!(audit.actor_kind, "admin_token");
    assert_eq!(audit.actor_id.as_deref(), Some("token-1"));
    let detail: serde_json::Value = serde_json::from_str(&audit.detail_json).expect("audit detail");
    assert_eq!(detail["trigger"], "manual");
    assert_eq!(detail["previous_assignee_id"], "user:attendant");
    assert_eq!(
        detail["previous_closed_at"],
        case_before.closed_at.expect("closed at")
    );

    assert_eq!(
        scenario.org_event_count(org.id, closed.id, "conversation.updated"),
        updated_before + 1
    );
    assert_eq!(
        scenario.org_event_count(org.id, closed.id, "assignment.changed"),
        assigned_before + 1
    );
    let feed = scenario
        .store()
        .org_events()
        .list_since(org.id, None, 1_000)
        .expect("lists the org events");
    let updated = feed
        .iter()
        .rev()
        .find(|event| {
            event.conversation_id == Some(closed.id) && event.kind == "conversation.updated"
        })
        .expect("the reopening update event");
    let event_payload: serde_json::Value =
        serde_json::from_str(&updated.payload).expect("event payload");
    assert_eq!(event_payload["status"], "open");
    assert_eq!(event_payload["assignee_id"], serde_json::Value::Null);

    scenario
        .store()
        .cases()
        .register_event(
            org.id,
            case_before.id,
            poph_store::NewRecordEvent {
                execution_id: None,
                kind: RecordEventKind::StepEntered,
                actor_kind: EventActor::Agent,
                actor_ref: None,
                payload_json: "{}".to_owned(),
                idempotency_key: None,
            },
        )
        .expect("the reopened case accepts a new event");
}

#[test]
fn reopen_audited_on_non_eligible_closed_returns_conversation_closed_and_untouched() {
    let scenario = Scenario::new("audited-gate");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    for channel in ["internal", "assistant", "cli", "custom-adapter"] {
        let closed = scenario.closed(&org, &agent, channel, Some("user:attendant"));
        let before = scenario.snapshot(org.id, closed.id);

        let error = scenario
            .store()
            .conversations()
            .reopen_audited(org.id, closed.id, closed.version, "token".to_owned())
            .expect_err("a channel outside the list does not reopen manually");
        assert!(
            matches!(
                error,
                poph_store::StoreError::Domain(DomainError::ConversationClosed { .. })
            ),
            "channel {channel}: {error}"
        );
        scenario.assert_untouched(org.id, closed.id, &before);
        let assignment = scenario.assignment(org.id, closed.id);
        assert_eq!(
            assignment.assignee_id.as_deref(),
            Some("user:attendant"),
            "channel {channel}"
        );
    }
}

#[test]
fn reopen_audited_on_born_closed_internal_conversation_is_refused_and_untouched() {
    let scenario = Scenario::new("internal-born-closed");
    let org = scenario.org("a");
    let participants = vec!["user:bob".to_owned()];
    let internal = scenario
        .store()
        .internal_chat()
        .create(
            org.id,
            poph_store::NewInternalConversation {
                title: None,
                created_by: "user:alice",
                participant_ids: &participants,
            },
        )
        .expect("creates the internal conversation");
    let before = scenario
        .store()
        .conversations()
        .get(org.id, internal.id)
        .expect("reads the conversation");
    assert_eq!(before.status, ConversationStatus::Closed);
    assert!(scenario.case_of(org.id, internal.id).is_none());
    let snapshot = scenario.snapshot(org.id, internal.id);

    let error = scenario
        .store()
        .conversations()
        .reopen_audited(org.id, internal.id, before.version, "token".to_owned())
        .expect_err("an internal conversation does not reopen manually");
    assert!(matches!(
        error,
        poph_store::StoreError::Domain(DomainError::ConversationClosed { .. })
    ));
    scenario.assert_untouched(org.id, internal.id, &snapshot);
}

#[test]
fn reopen_audited_closed_with_old_version_returns_version_conflict() {
    let scenario = Scenario::new("audited-version");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let closed = scenario.closed(&org, &agent, "whatsapp", None);

    let error = scenario
        .store()
        .conversations()
        .reopen_audited(org.id, closed.id, closed.version + 7, "token".to_owned())
        .expect_err("an old version does not reopen");
    assert!(matches!(
        error,
        poph_store::StoreError::Domain(DomainError::VersionConflict { .. })
    ));
    let after = scenario
        .store()
        .conversations()
        .get(org.id, closed.id)
        .expect("reads the conversation");
    assert_eq!(after, closed);
    assert_eq!(scenario.audit_count(org.id, closed.id, "reopen"), 0);
}

#[test]
fn reopen_audited_transferred_publishes_conversation_updated() {
    let scenario = Scenario::new("transferred-publish");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let conversation = scenario.conversation(&org, &agent, "whatsapp");
    let transferred = scenario
        .store()
        .conversations()
        .change_status(
            org.id,
            conversation.id,
            conversation.version,
            ConversationStatus::Transferred,
            None,
        )
        .expect("transfers the conversation");
    let case = scenario.case_of(org.id, conversation.id).expect("the case");
    assert_eq!(case.status, RecordStatus::Open);
    let updated_before = scenario.org_event_count(org.id, conversation.id, "conversation.updated");

    let reopened = scenario
        .store()
        .conversations()
        .reopen_audited(
            org.id,
            conversation.id,
            transferred.version,
            "token".to_owned(),
        )
        .expect("a transferred conversation reopens");

    assert_eq!(reopened.status, ConversationStatus::Open);
    assert_eq!(
        scenario.org_event_count(org.id, conversation.id, "conversation.updated"),
        updated_before + 1
    );
    let case_after = scenario
        .store()
        .cases()
        .get(org.id, case.id)
        .expect("reads the case");
    assert_eq!(case_after, case);
}
