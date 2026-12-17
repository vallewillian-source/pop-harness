use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

use poph_store::{
    AUTO_REOPEN_CHANNELS, Agent, Conversation, ConversationStatus, NewAgent, NewConversation,
    NewOrg, Org, ReopenOutcome, ReopenSource, Store, TransitionOutcome, reopen_conversation_conn,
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

    fn reopen_in_tx(
        &self,
        org: OrgId,
        id: ConversationId,
        source: ReopenSource<'_>,
        now: i64,
        publish: bool,
    ) -> TransitionOutcome<ReopenOutcome> {
        let mut conn = self.connection();
        let tx = conn.transaction().expect("starts the transaction");
        let outcome =
            reopen_conversation_conn(&tx, &org.to_string(), &id.to_string(), source, now, publish);
        match outcome {
            Ok(outcome) => {
                tx.commit().expect("commits the reopening");
                Ok(outcome)
            }
            Err(error) => Err(error),
        }
    }

    fn assignment(&self, org: OrgId, id: ConversationId) -> poph_store::ConversationAssignment {
        self.store()
            .conversations()
            .assignments(org, &[id])
            .expect("reads the assignment")
            .remove(&id)
            .expect("the conversation has an assignment row")
    }

    fn case_of(&self, org: OrgId, id: ConversationId) -> Option<poph_store::Case> {
        self.store()
            .cases()
            .by_conversation(org, id)
            .expect("reads the case")
    }

    fn audit_reopen_count(&self, org: OrgId, id: ConversationId) -> i64 {
        let conn = self.connection();
        conn.query_row(
            "SELECT COUNT(*) FROM audit_log
              WHERE org_id = ?1 AND action = 'reopen' AND entity = 'conversation' AND entity_id = ?2",
            rusqlite::params![org.to_string(), id.to_string()],
            |row| row.get(0),
        )
        .expect("counts the reopening audits")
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
fn customer_reopens_closed_conversation_to_open_without_assignee() {
    let scenario = Scenario::new("customer");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let closed = scenario.closed(&org, &agent, "whatsapp", Some("user:attendant"));
    let case_before = scenario.case_of(org.id, closed.id).expect("the case");
    assert_eq!(case_before.status, RecordStatus::Closed);

    let outcome = scenario
        .reopen_in_tx(
            org.id,
            closed.id,
            ReopenSource::Customer {
                message_id: Some("msg-1"),
            },
            scenario.advance(),
            true,
        )
        .expect("reopens for the customer");

    assert_eq!(
        outcome,
        ReopenOutcome::Reopened {
            status: ConversationStatus::Open,
            assignee_id: None,
        }
    );
    let reopened = scenario
        .store()
        .conversations()
        .get(org.id, closed.id)
        .expect("reads the conversation");
    assert_eq!(reopened.status, ConversationStatus::Open);
    assert_eq!(reopened.version, closed.version + 1);
    let assignment = scenario.assignment(org.id, closed.id);
    assert_eq!(assignment.assignee_id, None);
    assert_eq!(assignment.assigned_at, None);

    let audit = scenario.reopen_audit(org.id, closed.id);
    assert_eq!(audit.actor_kind, "system");
    assert_eq!(audit.actor_id.as_deref(), Some("auto_reopen"));
    let detail: serde_json::Value = serde_json::from_str(&audit.detail_json).expect("audit detail");
    assert_eq!(detail["trigger"], "customer");
    assert_eq!(detail["message_id"], "msg-1");
    assert_eq!(detail["previous_assignee_id"], "user:attendant");
    assert_eq!(
        detail["previous_closed_at"],
        case_before.closed_at.expect("closed at")
    );
}

#[test]
fn agent_reopens_closed_conversation_to_open_without_assignee() {
    let scenario = Scenario::new("agent");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let closed = scenario.closed(&org, &agent, "whatsapp", Some("user:attendant"));
    let agent_text = agent.id.to_string();

    let outcome = scenario
        .reopen_in_tx(
            org.id,
            closed.id,
            ReopenSource::Agent {
                agent: &agent_text,
                turn_id: Some("turn-1"),
                message_id: Some("msg-2"),
            },
            scenario.advance(),
            true,
        )
        .expect("reopens for the agent answer");

    assert_eq!(
        outcome,
        ReopenOutcome::Reopened {
            status: ConversationStatus::Open,
            assignee_id: None,
        }
    );
    let assignment = scenario.assignment(org.id, closed.id);
    assert_eq!(assignment.assignee_id, None);
    assert_eq!(assignment.assigned_at, None);

    let audit = scenario.reopen_audit(org.id, closed.id);
    assert_eq!(audit.actor_kind, "system");
    assert_eq!(audit.actor_id.as_deref(), Some(agent_text.as_str()));
    let detail: serde_json::Value = serde_json::from_str(&audit.detail_json).expect("audit detail");
    assert_eq!(detail["trigger"], "agent");
    assert_eq!(detail["message_id"], "msg-2");
}

#[test]
fn human_reopens_closed_conversation_to_transferred_with_actor() {
    let scenario = Scenario::new("human");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let closed = scenario.closed(&org, &agent, "whatsapp", None);
    let now = scenario.advance();

    let outcome = scenario
        .reopen_in_tx(
            org.id,
            closed.id,
            ReopenSource::Human {
                actor: "user:attendant",
                message_id: Some("msg-3"),
            },
            now,
            true,
        )
        .expect("reopens for the human sender");

    assert_eq!(
        outcome,
        ReopenOutcome::Reopened {
            status: ConversationStatus::Transferred,
            assignee_id: Some("user:attendant".to_owned()),
        }
    );
    let reopened = scenario
        .store()
        .conversations()
        .get(org.id, closed.id)
        .expect("reads the conversation");
    assert_eq!(reopened.status, ConversationStatus::Transferred);
    assert_eq!(reopened.version, closed.version + 1);
    let assignment = scenario.assignment(org.id, closed.id);
    assert_eq!(assignment.assignee_id.as_deref(), Some("user:attendant"));
    assert_eq!(assignment.assigned_at, Some(now));

    let audit = scenario.reopen_audit(org.id, closed.id);
    assert_eq!(audit.actor_kind, "human");
    assert_eq!(audit.actor_id.as_deref(), Some("user:attendant"));
    let detail: serde_json::Value = serde_json::from_str(&audit.detail_json).expect("audit detail");
    assert_eq!(detail["trigger"], "human");
    assert_eq!(detail["message_id"], "msg-3");
}

#[test]
fn device_reopens_closed_conversation_to_transferred_without_assignee() {
    let scenario = Scenario::new("device");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let closed = scenario.closed(&org, &agent, "whatsapp", Some("user:attendant"));

    let outcome = scenario
        .reopen_in_tx(
            org.id,
            closed.id,
            ReopenSource::Device {
                message_id: Some("msg-4"),
            },
            scenario.advance(),
            true,
        )
        .expect("reopens for the device message");

    assert_eq!(
        outcome,
        ReopenOutcome::Reopened {
            status: ConversationStatus::Transferred,
            assignee_id: None,
        }
    );
    let assignment = scenario.assignment(org.id, closed.id);
    assert_eq!(assignment.assignee_id, None);
    assert_eq!(assignment.assigned_at, None);

    let audit = scenario.reopen_audit(org.id, closed.id);
    assert_eq!(audit.actor_kind, "system");
    assert_eq!(audit.actor_id.as_deref(), Some("device"));
    let detail: serde_json::Value = serde_json::from_str(&audit.detail_json).expect("audit detail");
    assert_eq!(detail["trigger"], "device");
    assert_eq!(detail["message_id"], "msg-4");
}

#[test]
fn reopened_case_is_open_accepts_events_and_records_case_opened() {
    let scenario = Scenario::new("case-reopened");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let closed = scenario.closed(&org, &agent, "whatsapp", None);
    let case_before = scenario.case_of(org.id, closed.id).expect("the case");
    assert_eq!(case_before.status, RecordStatus::Closed);

    let refused_before = scenario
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
        .expect_err("a closed case refuses a new event");
    assert!(matches!(
        refused_before,
        poph_store::StoreError::Domain(DomainError::RecordClosed { .. })
    ));

    scenario
        .reopen_in_tx(
            org.id,
            closed.id,
            ReopenSource::Customer {
                message_id: Some("msg-case"),
            },
            scenario.advance(),
            true,
        )
        .expect("reopens the conversation and its case");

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

    let events = scenario
        .store()
        .cases()
        .events(org.id, case_before.id, None, 50)
        .expect("case events");
    let reopening = events
        .iter()
        .rev()
        .find(|event| {
            event.kind == RecordEventKind::RecordOpened
                && event.payload_json.contains("\"reopened\":true")
        })
        .expect("the reopening case_opened event");
    let payload: serde_json::Value =
        serde_json::from_str(&reopening.payload_json).expect("case event payload");
    assert_eq!(payload["reopened"], true);
    assert_eq!(payload["trigger"], "customer");
    assert_eq!(payload["message_id"], "msg-case");
    assert_eq!(reopening.actor_kind, EventActor::System);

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
fn manual_reopen_audited_reopens_closed_conversation_case_and_assignee() {
    let scenario = Scenario::new("manual");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let closed = scenario.closed(&org, &agent, "whatsapp", Some("user:attendant"));
    let case_before = scenario.case_of(org.id, closed.id).expect("the case");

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
    assert_eq!(case_after.version, case_before.version + 1);

    let audit = scenario.reopen_audit(org.id, closed.id);
    assert_eq!(audit.actor_kind, "admin_token");
    assert_eq!(audit.actor_id.as_deref(), Some("token-1"));
    let detail: serde_json::Value = serde_json::from_str(&audit.detail_json).expect("audit detail");
    assert_eq!(detail["trigger"], "manual");
    assert_eq!(detail["previous_assignee_id"], "user:attendant");
}

#[test]
fn site_conversation_without_case_reopens_without_error() {
    let scenario = Scenario::new("site");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let (id, created) = scenario
        .store()
        .site_chat()
        .create(org.id, agent.id, "visitor-1".to_owned())
        .expect("creates the site conversation");
    assert!(created);
    assert!(
        scenario.case_of(org.id, id).is_none(),
        "a site conversation has no case"
    );
    let closed_at = scenario.advance();
    {
        let conn = scenario.connection();
        conn.execute(
            "UPDATE conversations SET status = 'closed', version = version + 1, updated_at = ?3
              WHERE org_id = ?1 AND id = ?2",
            rusqlite::params![org.id.to_string(), id.to_string(), closed_at],
        )
        .expect("closes the site conversation");
    }

    let outcome = scenario
        .reopen_in_tx(
            org.id,
            id,
            ReopenSource::Customer {
                message_id: Some("msg-site"),
            },
            scenario.advance(),
            true,
        )
        .expect("reopens without a case");

    assert_eq!(
        outcome,
        ReopenOutcome::Reopened {
            status: ConversationStatus::Open,
            assignee_id: None,
        }
    );
    let reopened = scenario
        .store()
        .conversations()
        .get(org.id, id)
        .expect("reads the conversation");
    assert_eq!(reopened.status, ConversationStatus::Open);
    assert!(scenario.case_of(org.id, id).is_none());
    let audit = scenario.reopen_audit(org.id, id);
    let detail: serde_json::Value = serde_json::from_str(&audit.detail_json).expect("audit detail");
    assert_eq!(detail["trigger"], "customer");
    assert_eq!(detail["previous_closed_at"], closed_at);
}

#[test]
fn non_eligible_channels_do_not_reopen_and_leave_everything_untouched() {
    let scenario = Scenario::new("channels");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    for channel in ["internal", "assistant", "cli", "custom-adapter"] {
        let closed = scenario.closed(&org, &agent, channel, Some("user:attendant"));
        let case_before = scenario.case_of(org.id, closed.id).expect("the case");
        let updated_before = scenario.org_event_count(org.id, closed.id, "conversation.updated");

        let outcome = scenario
            .reopen_in_tx(
                org.id,
                closed.id,
                ReopenSource::Customer {
                    message_id: Some("msg-blocked"),
                },
                scenario.advance(),
                true,
            )
            .expect("the blocked reopening answers");

        assert_eq!(outcome, ReopenOutcome::NotReopened, "channel {channel}");
        let after = scenario
            .store()
            .conversations()
            .get(org.id, closed.id)
            .expect("reads the conversation");
        assert_eq!(
            after.status,
            ConversationStatus::Closed,
            "channel {channel}"
        );
        assert_eq!(after.version, closed.version, "channel {channel}");
        let assignment = scenario.assignment(org.id, closed.id);
        assert_eq!(
            assignment.assignee_id.as_deref(),
            Some("user:attendant"),
            "channel {channel}"
        );
        let case_after = scenario
            .store()
            .cases()
            .get(org.id, case_before.id)
            .expect("reads the case");
        assert_eq!(case_after.status, RecordStatus::Closed, "channel {channel}");
        assert_eq!(case_after.version, case_before.version, "channel {channel}");
        assert_eq!(
            scenario.audit_reopen_count(org.id, closed.id),
            0,
            "channel {channel}"
        );
        assert_eq!(
            scenario.org_event_count(org.id, closed.id, "conversation.updated"),
            updated_before,
            "channel {channel}"
        );
    }
}

#[test]
fn reopen_audited_on_non_eligible_closed_returns_conversation_closed() {
    let scenario = Scenario::new("audited-gate");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    for channel in ["internal", "assistant", "cli"] {
        let closed = scenario.closed(&org, &agent, channel, None);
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
        let after = scenario
            .store()
            .conversations()
            .get(org.id, closed.id)
            .expect("reads the conversation");
        assert_eq!(
            after.status,
            ConversationStatus::Closed,
            "channel {channel}"
        );
        assert_eq!(after.version, closed.version, "channel {channel}");
        assert_eq!(scenario.audit_reopen_count(org.id, closed.id), 0);
    }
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
    assert_eq!(after.status, ConversationStatus::Closed);
    assert_eq!(after.version, closed.version);
}

#[test]
fn open_and_transferred_conversations_are_not_reopened_by_automatic_sources() {
    let scenario = Scenario::new("not-closed");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let agent_text = agent.id.to_string();

    let open = scenario.conversation(&org, &agent, "whatsapp");
    for source in [
        ReopenSource::Customer {
            message_id: Some("msg-open"),
        },
        ReopenSource::Agent {
            agent: &agent_text,
            turn_id: None,
            message_id: Some("msg-open"),
        },
        ReopenSource::Device {
            message_id: Some("msg-open"),
        },
        ReopenSource::Human {
            actor: "user:attendant",
            message_id: Some("msg-open"),
        },
    ] {
        let outcome = scenario
            .reopen_in_tx(org.id, open.id, source, scenario.advance(), true)
            .expect("answers without reopening");
        assert_eq!(outcome, ReopenOutcome::NotReopened);
    }
    let open_after = scenario
        .store()
        .conversations()
        .get(org.id, open.id)
        .expect("reads the conversation");
    assert_eq!(open_after.status, ConversationStatus::Open);
    assert_eq!(open_after.version, open.version);
    assert_eq!(scenario.audit_reopen_count(org.id, open.id), 0);

    let transferred = scenario.conversation(&org, &agent, "whatsapp");
    let transferred = scenario
        .store()
        .conversations()
        .change_status(
            org.id,
            transferred.id,
            transferred.version,
            ConversationStatus::Transferred,
            None,
        )
        .expect("transfers the conversation");
    let outcome = scenario
        .reopen_in_tx(
            org.id,
            transferred.id,
            ReopenSource::Customer {
                message_id: Some("msg-transferred"),
            },
            scenario.advance(),
            true,
        )
        .expect("answers without reopening");
    assert_eq!(outcome, ReopenOutcome::NotReopened);
    let transferred_after = scenario
        .store()
        .conversations()
        .get(org.id, transferred.id)
        .expect("reads the conversation");
    assert_eq!(transferred_after.status, ConversationStatus::Transferred);
    assert_eq!(transferred_after.version, transferred.version);
    assert_eq!(scenario.audit_reopen_count(org.id, transferred.id), 0);
}

#[test]
fn second_reopen_returns_not_reopened_without_duplicate_audit_or_event() {
    let scenario = Scenario::new("twice");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let closed = scenario.closed(&org, &agent, "whatsapp", Some("user:attendant"));
    let case_id = scenario.case_of(org.id, closed.id).expect("the case").id;

    let first = scenario
        .reopen_in_tx(
            org.id,
            closed.id,
            ReopenSource::Customer {
                message_id: Some("msg-once"),
            },
            scenario.advance(),
            true,
        )
        .expect("the first reopening");
    assert!(matches!(first, ReopenOutcome::Reopened { .. }));
    let updated_after_first = scenario.org_event_count(org.id, closed.id, "conversation.updated");
    let assigned_after_first = scenario.org_event_count(org.id, closed.id, "assignment.changed");

    let second = scenario
        .reopen_in_tx(
            org.id,
            closed.id,
            ReopenSource::Customer {
                message_id: Some("msg-twice"),
            },
            scenario.advance(),
            true,
        )
        .expect("the second call answers");
    assert_eq!(second, ReopenOutcome::NotReopened);
    assert_eq!(scenario.audit_reopen_count(org.id, closed.id), 1);
    assert_eq!(
        scenario.org_event_count(org.id, closed.id, "conversation.updated"),
        updated_after_first
    );
    assert_eq!(
        scenario.org_event_count(org.id, closed.id, "assignment.changed"),
        assigned_after_first
    );
    let events = scenario
        .store()
        .cases()
        .events(org.id, case_id, None, 50)
        .expect("case events");
    assert_eq!(
        events
            .iter()
            .filter(|event| event.payload_json.contains("\"reopened\":true"))
            .count(),
        1
    );
}

#[test]
fn publish_true_emits_one_conversation_updated_and_assignment_changed_only_on_change() {
    let scenario = Scenario::new("publish");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");

    let assigned_closed = scenario.closed(&org, &agent, "whatsapp", Some("user:attendant"));
    let updated_before =
        scenario.org_event_count(org.id, assigned_closed.id, "conversation.updated");
    let assigned_before =
        scenario.org_event_count(org.id, assigned_closed.id, "assignment.changed");
    scenario
        .reopen_in_tx(
            org.id,
            assigned_closed.id,
            ReopenSource::Customer {
                message_id: Some("msg-pub-1"),
            },
            scenario.advance(),
            true,
        )
        .expect("reopens clearing the assignee");
    assert_eq!(
        scenario.org_event_count(org.id, assigned_closed.id, "conversation.updated"),
        updated_before + 1
    );
    assert_eq!(
        scenario.org_event_count(org.id, assigned_closed.id, "assignment.changed"),
        assigned_before + 1
    );
    let events = scenario
        .store()
        .org_events()
        .list_since(org.id, None, 1_000)
        .expect("lists the org events");
    let updated = events
        .iter()
        .filter(|event| {
            event.conversation_id == Some(assigned_closed.id)
                && event.kind == "conversation.updated"
        })
        .next_back()
        .expect("the reopening update event");
    let payload: serde_json::Value = serde_json::from_str(&updated.payload).expect("event payload");
    assert_eq!(payload["status"], "open");
    assert_eq!(payload["assignee_id"], serde_json::Value::Null);

    let unassigned_closed = scenario.closed(&org, &agent, "whatsapp", None);
    let updated_before =
        scenario.org_event_count(org.id, unassigned_closed.id, "conversation.updated");
    let assigned_before =
        scenario.org_event_count(org.id, unassigned_closed.id, "assignment.changed");
    scenario
        .reopen_in_tx(
            org.id,
            unassigned_closed.id,
            ReopenSource::Customer {
                message_id: Some("msg-pub-2"),
            },
            scenario.advance(),
            true,
        )
        .expect("reopens without an assignee change");
    assert_eq!(
        scenario.org_event_count(org.id, unassigned_closed.id, "conversation.updated"),
        updated_before + 1
    );
    assert_eq!(
        scenario.org_event_count(org.id, unassigned_closed.id, "assignment.changed"),
        assigned_before
    );

    let same_actor_closed = scenario.closed(&org, &agent, "whatsapp", Some("user:attendant"));
    let assigned_before =
        scenario.org_event_count(org.id, same_actor_closed.id, "assignment.changed");
    scenario
        .reopen_in_tx(
            org.id,
            same_actor_closed.id,
            ReopenSource::Human {
                actor: "user:attendant",
                message_id: Some("msg-pub-3"),
            },
            scenario.advance(),
            true,
        )
        .expect("reopens to the same actor");
    assert_eq!(
        scenario.org_event_count(org.id, same_actor_closed.id, "assignment.changed"),
        assigned_before
    );

    let human_closed = scenario.closed(&org, &agent, "whatsapp", None);
    let assigned_before = scenario.org_event_count(org.id, human_closed.id, "assignment.changed");
    scenario
        .reopen_in_tx(
            org.id,
            human_closed.id,
            ReopenSource::Human {
                actor: "user:colleague",
                message_id: Some("msg-pub-4"),
            },
            scenario.advance(),
            true,
        )
        .expect("reopens assigning the sender");
    assert_eq!(
        scenario.org_event_count(org.id, human_closed.id, "assignment.changed"),
        assigned_before + 1
    );
}

#[test]
fn publish_false_emits_no_org_events_but_still_audits_and_reopens() {
    let scenario = Scenario::new("no-publish");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let closed = scenario.closed(&org, &agent, "whatsapp", Some("user:attendant"));
    let updated_before = scenario.org_event_count(org.id, closed.id, "conversation.updated");
    let assigned_before = scenario.org_event_count(org.id, closed.id, "assignment.changed");

    let outcome = scenario
        .reopen_in_tx(
            org.id,
            closed.id,
            ReopenSource::Customer {
                message_id: Some("msg-quiet"),
            },
            scenario.advance(),
            false,
        )
        .expect("reopens without publishing");

    assert!(matches!(outcome, ReopenOutcome::Reopened { .. }));
    let reopened = scenario
        .store()
        .conversations()
        .get(org.id, closed.id)
        .expect("reads the conversation");
    assert_eq!(reopened.status, ConversationStatus::Open);
    assert_eq!(
        scenario.org_event_count(org.id, closed.id, "conversation.updated"),
        updated_before
    );
    assert_eq!(
        scenario.org_event_count(org.id, closed.id, "assignment.changed"),
        assigned_before
    );
    assert_eq!(scenario.audit_reopen_count(org.id, closed.id), 1);
}

#[test]
fn injected_failure_on_case_opened_insert_rolls_back_everything() {
    let scenario = Scenario::new("rollback");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let closed = scenario.closed(&org, &agent, "whatsapp", Some("user:attendant"));
    let case_before = scenario.case_of(org.id, closed.id).expect("the case");
    let events_before = scenario
        .store()
        .cases()
        .events(org.id, case_before.id, None, 50)
        .expect("case events");
    let updated_before = scenario.org_event_count(org.id, closed.id, "conversation.updated");

    {
        let conn = scenario.connection();
        conn.execute_batch(
            "CREATE TRIGGER injected_failure BEFORE INSERT ON case_events
             WHEN NEW.kind = 'case_opened'
             BEGIN SELECT RAISE(ABORT, 'injected failure in the test'); END;",
        )
        .expect("creates the failure trigger");
    }

    let error = scenario
        .reopen_in_tx(
            org.id,
            closed.id,
            ReopenSource::Customer {
                message_id: Some("msg-rollback"),
            },
            scenario.advance(),
            true,
        )
        .expect_err("the reopening fails in the middle");
    assert!(
        format!("{error}").contains("injected failure"),
        "the trigger error appears: {error}"
    );

    scenario
        .connection()
        .execute_batch("DROP TRIGGER injected_failure;")
        .expect("removes the trigger");

    let after = scenario
        .store()
        .conversations()
        .get(org.id, closed.id)
        .expect("reads the conversation");
    assert_eq!(after.status, ConversationStatus::Closed);
    assert_eq!(after.version, closed.version);
    let assignment = scenario.assignment(org.id, closed.id);
    assert_eq!(assignment.assignee_id.as_deref(), Some("user:attendant"));
    let case_after = scenario
        .store()
        .cases()
        .get(org.id, case_before.id)
        .expect("reads the case");
    assert_eq!(case_after.status, RecordStatus::Closed);
    assert_eq!(case_after.version, case_before.version);
    assert_eq!(case_after.closed_at, case_before.closed_at);
    assert_eq!(scenario.audit_reopen_count(org.id, closed.id), 0);
    assert_eq!(
        scenario.org_event_count(org.id, closed.id, "conversation.updated"),
        updated_before
    );
    let events_after = scenario
        .store()
        .cases()
        .events(org.id, case_before.id, None, 50)
        .expect("case events");
    assert_eq!(events_after.len(), events_before.len());
    assert!(
        events_after
            .iter()
            .all(|event| !event.payload_json.contains("\"reopened\":true"))
    );
}

#[test]
fn reopen_is_scoped_to_the_org() {
    let scenario = Scenario::new("org-scope");
    let org_a = scenario.org("a");
    let org_b = scenario.org("b");
    let agent_a = scenario.agent(&org_a, "a");
    let closed = scenario.closed(&org_a, &agent_a, "whatsapp", Some("user:attendant"));
    let case_before = scenario.case_of(org_a.id, closed.id).expect("the case");

    let outcome = scenario
        .reopen_in_tx(
            org_b.id,
            closed.id,
            ReopenSource::Customer {
                message_id: Some("msg-other-org"),
            },
            scenario.advance(),
            true,
        )
        .expect("answers without reopening in the other org");
    assert_eq!(outcome, ReopenOutcome::NotReopened);

    let after = scenario
        .store()
        .conversations()
        .get(org_a.id, closed.id)
        .expect("reads the conversation");
    assert_eq!(after.status, ConversationStatus::Closed);
    assert_eq!(after.version, closed.version);
    let case_after = scenario
        .store()
        .cases()
        .get(org_a.id, case_before.id)
        .expect("reads the case");
    assert_eq!(case_after.status, RecordStatus::Closed);
    assert_eq!(case_after.version, case_before.version);
    assert_eq!(scenario.audit_reopen_count(org_a.id, closed.id), 0);
    assert_eq!(scenario.audit_reopen_count(org_b.id, closed.id), 0);

    let outcome = scenario
        .reopen_in_tx(
            org_a.id,
            closed.id,
            ReopenSource::Customer {
                message_id: Some("msg-own-org"),
            },
            scenario.advance(),
            true,
        )
        .expect("reopens in the owning org");
    assert!(matches!(outcome, ReopenOutcome::Reopened { .. }));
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
    assert_eq!(case_after.status, RecordStatus::Open);
    assert_eq!(case_after.version, case.version);
}
