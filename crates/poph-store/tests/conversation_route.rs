use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::thread;

use poph_store::{
    Agent, ConversationStatus, Direction, InboundReply, IntegrationOwner, Message, NewAgent,
    NewChannelAttachment, NewChannelInboxItem, NewConversation, NewDeviceMessage, NewMessage,
    NewOrg, NewOutboxItem, NewReaction, Org, Origin, PendingMediaMetadata, ReactionApplyOutcome,
    ReactionSource, ReactorKind, Received, ReceivedFromDevice, ReceivedWithMessage, ReplyScope,
    Role, Store, TimestampPrecision,
};
use poph_types::{AgentId, ConversationId, IntegrationId, MessageId, OrgId, RecordStatus};
use rusqlite::Connection;
use serde_json::{Value, json};

const NOW: i64 = 1_700_000_000_000;
const PEER: &str = "5511000000100";

struct Scenario {
    folder: PathBuf,
    store: Option<Arc<Store>>,
    now: Arc<AtomicI64>,
}

impl Scenario {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let folder =
            std::env::temp_dir().join(format!("poph-route-{label}-{}-{n}", std::process::id()));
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

    fn company_line(&self, org: &Org, agent: &Agent) -> IntegrationId {
        self.store()
            .create_org_integration(
                org.id,
                IntegrationOwner::Agent(agent.id),
                "whatsapp".to_owned(),
                "active".to_owned(),
                json!({}),
                None,
            )
            .expect("creates the company line")
            .id
            .parse()
            .expect("integration id")
    }

    fn member_line(&self, org: &Org, owner: &str) -> IntegrationId {
        self.store()
            .create_org_integration(
                org.id,
                IntegrationOwner::Member(owner.to_owned()),
                "whatsapp".to_owned(),
                "active".to_owned(),
                json!({}),
                None,
            )
            .expect("creates the member line")
            .id
            .parse()
            .expect("integration id")
    }

    fn anchor(&self, org: &Org) -> AgentId {
        if let Some(anchor) = self
            .store()
            .agents()
            .no_assistant_anchor(org.id)
            .expect("reads the anchor")
        {
            return anchor;
        }
        let channel = self
            .store()
            .create_org_integration(
                org.id,
                IntegrationOwner::None,
                "whatsapp".to_owned(),
                "active".to_owned(),
                json!({}),
                None,
            )
            .expect("creates a line without an assistant");
        channel.agent_id
    }

    #[allow(clippy::too_many_arguments)]
    fn conversation(
        &self,
        org: OrgId,
        integration: IntegrationId,
        agent: AgentId,
        peer: &str,
        status: &str,
        personal_owner: Option<&str>,
        last_outbound_at: Option<i64>,
        assignee: Option<&str>,
    ) -> ConversationId {
        self.advance();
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
                    target_department: None,
                },
            )
            .expect("seeds the conversation");
        self.connection()
            .execute(
                "UPDATE conversations
                    SET status = ?2, personal_owner_id = ?3, last_outbound_at = ?4,
                        assignee_id = ?5,
                        assigned_at = CASE WHEN ?5 IS NULL THEN NULL ELSE updated_at END
                  WHERE org_id = ?1 AND id = ?6",
                rusqlite::params![
                    org.to_string(),
                    status,
                    personal_owner,
                    last_outbound_at,
                    assignee,
                    conversation.id.to_string(),
                ],
            )
            .expect("seeds the conversation state");
        conversation.id
    }

    fn set_last_outbound(&self, org: OrgId, conversation: ConversationId, at: i64) {
        self.connection()
            .execute(
                "UPDATE conversations SET last_outbound_at = ?3
                  WHERE org_id = ?1 AND id = ?2",
                rusqlite::params![org.to_string(), conversation.to_string(), at],
            )
            .expect("sets last_outbound_at");
    }

    fn known_message(
        &self,
        org: OrgId,
        integration: IntegrationId,
        conversation: ConversationId,
        peer: &str,
        external_id: &str,
        text: &str,
    ) -> Message {
        let message = self
            .store()
            .messages()
            .write(
                org,
                NewMessage {
                    conversation_id: conversation,
                    direction: Direction::Outbound,
                    role: Role::Assistant,
                    origin: Origin::Human,
                    author_name: Some("Ana".to_owned()),
                    text: text.to_owned(),
                    attachments_json: "[]".to_owned(),
                    external_id: None,
                    turn_id: None,
                },
            )
            .expect("writes the known message");
        self.connection()
            .execute(
                "INSERT INTO message_channel_refs
                    (org_id, integration_id, chat_key, external_id, conversation_id, message_id,
                     from_me, part_seq, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1, 0, ?7)",
                rusqlite::params![
                    org.to_string(),
                    integration.to_string(),
                    peer,
                    external_id,
                    conversation.to_string(),
                    message.id.to_string(),
                    self.store().now(),
                ],
            )
            .expect("registers the known message reference");
        message
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        self.store = None;
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn event_json(
    integration: IntegrationId,
    external_id: &str,
    peer: &str,
    reply: Option<(&str, Option<&str>)>,
) -> String {
    let mut event = json!({
        "integration": integration.to_string(),
        "external_id": external_id,
        "peer": peer,
        "sender": null,
        "text": "customer message",
        "attachments": [],
        "occurred_at": NOW,
        "metadata": {
            "canal": "whatsapp",
            "remote_jid": format!("{peer}@s.whatsapp.net"),
            "from_me": false,
            "grupo": false,
            "instance": "fixture",
        },
    });
    if let Some((quoted, quoted_peer)) = reply {
        let mut reply_value = json!({
            "external_id": quoted,
            "from_account": false,
            "author_address": peer,
            "author_name": "Contact",
            "kind": "text",
            "text": "quoted snippet from wire",
        });
        if let Some(quoted_peer) = quoted_peer {
            reply_value["peer"] = Value::String(quoted_peer.to_owned());
        }
        event["reply"] = reply_value;
    }
    event.to_string()
}

fn receive(
    store: &Store,
    org: OrgId,
    integration: IntegrationId,
    peer: &str,
    external_id: &str,
    reply: Option<(&str, Option<&str>)>,
) -> ReceivedWithMessage {
    store
        .inbox()
        .receive_from_channel(
            org,
            NewChannelInboxItem {
                integration_id: integration,
                channel: "whatsapp".to_owned(),
                external_id: external_id.to_owned(),
                peer: peer.to_owned(),
                event_json: event_json(integration, external_id, peer, reply),
                text: "customer message".to_owned(),
                attachments: Vec::new(),
                customer_name: None,
            },
        )
        .expect("receives the customer message")
}

fn device(
    store: &Store,
    org: OrgId,
    integration: IntegrationId,
    peer: &str,
    external_id: &str,
    text: &str,
) -> ReceivedFromDevice {
    store
        .inbox()
        .receive_from_device(
            org,
            NewDeviceMessage {
                integration_id: integration,
                channel: "whatsapp".to_owned(),
                peer: peer.to_owned(),
                external_id: external_id.to_owned(),
                text: text.to_owned(),
                media: None,
                occurred_at: NOW,
            },
        )
        .expect("records the device message")
}

fn attachments_of(store: &Store, org: OrgId, message: MessageId) -> usize {
    store
        .messages()
        .attachments(org, message)
        .expect("reads attachments")
        .len()
}

fn message_count(store: &Store, org: OrgId, conversation: ConversationId) -> u64 {
    store
        .messages()
        .count_rows(org, conversation)
        .expect("counts messages")
}

#[test]
fn prd_6_4_table_routes_without_quote_to_the_last_writer_or_company() {
    let scenario = Scenario::new("table");
    let store = scenario.store();
    let org = scenario.org("table");
    let agent = scenario.agent(&org, "sales");
    let line = scenario.company_line(&org, &agent);
    let anchor = scenario.anchor(&org);
    let sales = scenario.conversation(
        org.id,
        line,
        agent.id,
        PEER,
        "transferred",
        None,
        Some(NOW + 1_000),
        None,
    );
    let ana = scenario.conversation(
        org.id,
        line,
        anchor,
        PEER,
        "transferred",
        Some("user:ana"),
        Some(NOW + 2_000),
        Some("user:ana"),
    );

    let first = receive(store, org.id, line, PEER, "MSG-A1", None);
    assert_eq!(first.message.conversation_id, ana);

    scenario.set_last_outbound(org.id, sales, NOW + 4_000);
    scenario.set_last_outbound(org.id, ana, NOW + 3_000);
    let second = receive(store, org.id, line, PEER, "MSG-A2", None);
    assert_eq!(second.message.conversation_id, sales);

    scenario.set_last_outbound(org.id, ana, NOW + 5_000);
    let bruno = scenario.conversation(
        org.id,
        line,
        anchor,
        PEER,
        "transferred",
        Some("user:bruno"),
        Some(NOW + 6_000),
        Some("user:bruno"),
    );
    let third = receive(store, org.id, line, PEER, "MSG-A3", None);
    assert_eq!(third.message.conversation_id, bruno);

    let fresh_peer = "5511000000101";
    let ana_opened = scenario.conversation(
        org.id,
        line,
        anchor,
        fresh_peer,
        "transferred",
        Some("user:ana"),
        None,
        Some("user:ana"),
    );
    let company = receive(store, org.id, line, fresh_peer, "MSG-A4", None);
    assert_ne!(company.message.conversation_id, ana_opened);
    let created = store
        .conversations()
        .get(org.id, company.message.conversation_id)
        .expect("reads the created conversation");
    assert_eq!(created.personal_owner_id, None);
    assert_eq!(created.agent_id, agent.id);
    assert_eq!(created.status, ConversationStatus::Open);
    assert_eq!(created.target_department, None);
    assert_eq!(message_count(store, org.id, ana_opened), 0);
}

#[test]
fn quote_routes_to_its_conversation_and_omits_offboarded_personal_text() {
    let scenario = Scenario::new("quote");
    let store = scenario.store();
    let org = scenario.org("quote");
    let agent = scenario.agent(&org, "sales");
    let line = scenario.company_line(&org, &agent);
    let anchor = scenario.anchor(&org);
    let company = scenario.conversation(
        org.id,
        line,
        agent.id,
        PEER,
        "transferred",
        None,
        Some(NOW + 5_000),
        None,
    );
    let ana = scenario.conversation(
        org.id,
        line,
        anchor,
        PEER,
        "transferred",
        Some("user:ana"),
        Some(NOW + 1_000),
        Some("user:ana"),
    );
    let bruno = scenario.conversation(
        org.id,
        line,
        anchor,
        PEER,
        "transferred",
        Some("user:bruno"),
        Some(NOW + 6_000),
        Some("user:bruno"),
    );
    scenario.known_message(org.id, line, ana, PEER, "ANA-QUOTED-1", "personal secret");

    let quoted = receive(
        store,
        org.id,
        line,
        PEER,
        "MSG-Q1",
        Some(("ANA-QUOTED-1", None)),
    );
    assert_eq!(quoted.message.conversation_id, ana);
    assert_ne!(quoted.message.conversation_id, bruno);
    let same_reply = store
        .replies()
        .load_for_messages(org.id, ana, &[quoted.message.id])
        .expect("loads the reply")
        .remove(&quoted.message.id)
        .expect("reply exists");
    assert_eq!(same_reply.summary.text, "personal secret");

    store
        .actor_offboarding()
        .apply(org.id, "offboard-ana", "user:ana", NOW + 100_000)
        .expect("offboards Ana");
    let ana_before = message_count(store, org.id, ana);
    let quoted_offboarded = receive(
        store,
        org.id,
        line,
        PEER,
        "MSG-Q2",
        Some(("ANA-QUOTED-1", None)),
    );
    assert_eq!(quoted_offboarded.message.conversation_id, company);
    assert_eq!(message_count(store, org.id, ana), ana_before);
    let hidden_reply = store
        .replies()
        .load_for_messages(org.id, company, &[quoted_offboarded.message.id])
        .expect("loads the reply")
        .remove(&quoted_offboarded.message.id)
        .expect("reply exists");
    assert_eq!(hidden_reply.summary.text, "");
    assert_eq!(hidden_reply.summary.thumbnail, None);
    assert_eq!(hidden_reply.quoted_message_id, None);
    assert_eq!(hidden_reply.scope, ReplyScope::Chat);

    scenario.set_last_outbound(org.id, ana, NOW + 9_000);
    let after_offboard = receive(store, org.id, line, PEER, "MSG-Q3", None);
    assert_eq!(after_offboard.message.conversation_id, company);
    assert_eq!(message_count(store, org.id, ana), ana_before);

    let other_peer = "5511000000104";
    let only_offboarded_personal = scenario.conversation(
        org.id,
        line,
        anchor,
        other_peer,
        "transferred",
        Some("user:ana"),
        Some(NOW + 10_000),
        Some("user:ana"),
    );
    scenario.known_message(
        org.id,
        line,
        only_offboarded_personal,
        other_peer,
        "ANA-QUOTED-OFFBOARDED-2",
        "another personal secret",
    );
    let created_company = receive(
        store,
        org.id,
        line,
        other_peer,
        "MSG-Q4",
        Some(("ANA-QUOTED-OFFBOARDED-2", None)),
    );
    assert_ne!(
        created_company.message.conversation_id,
        only_offboarded_personal
    );
    let created = store
        .conversations()
        .get(org.id, created_company.message.conversation_id)
        .expect("reads the new company conversation");
    assert_eq!(created.personal_owner_id, None);
    assert_eq!(created.agent_id, agent.id);
    let created_reply = store
        .replies()
        .load_for_messages(org.id, created.id, &[created_company.message.id])
        .expect("loads the reply")
        .remove(&created_company.message.id)
        .expect("reply exists");
    assert_eq!(created_reply.summary.text, "");
    assert_eq!(created_reply.scope, ReplyScope::Chat);
}

#[test]
fn closed_last_writer_reopens_in_place_as_customer_or_device() {
    let scenario = Scenario::new("reopen");
    let store = scenario.store();
    let org = scenario.org("reopen");
    let agent = scenario.agent(&org, "sales");
    let line = scenario.company_line(&org, &agent);
    let anchor = scenario.anchor(&org);
    let _sales = scenario.conversation(
        org.id,
        line,
        agent.id,
        PEER,
        "closed",
        None,
        Some(NOW + 1_000),
        None,
    );
    let ana = scenario.conversation(
        org.id,
        line,
        anchor,
        PEER,
        "closed",
        Some("user:ana"),
        Some(NOW + 2_000),
        Some("user:ana"),
    );
    let received = receive(store, org.id, line, PEER, "MSG-R1", None);
    assert_eq!(received.message.conversation_id, ana);
    let reopened = store
        .conversations()
        .get(org.id, ana)
        .expect("reads the reopened conversation");
    assert_eq!(reopened.status, ConversationStatus::Transferred);
    assert_eq!(reopened.personal_owner_id.as_deref(), Some("user:ana"));
    let assignment = store
        .conversations()
        .assignments(org.id, &[ana])
        .expect("reads the assignment")
        .remove(&ana)
        .expect("assignment exists");
    assert_eq!(assignment.assignee_id.as_deref(), Some("user:ana"));
    let case = store
        .cases()
        .by_conversation(org.id, ana)
        .expect("reads the case")
        .expect("case exists");
    assert_eq!(case.status, RecordStatus::Open);

    let second_peer = "5511000000102";
    let sales = scenario.conversation(
        org.id,
        line,
        agent.id,
        second_peer,
        "closed",
        None,
        Some(NOW + 3_000),
        None,
    );
    let sent = device(store, org.id, line, second_peer, "DEV-R2", "typed later");
    assert_eq!(sent.conversation, sales);
    let company = store
        .conversations()
        .get(org.id, sales)
        .expect("reads the reopened company conversation");
    assert_eq!(company.status, ConversationStatus::Transferred);
}

#[test]
fn echo_of_personal_sending_is_not_recorded_in_company_and_duplicate_is_ignored() {
    let scenario = Scenario::new("echo");
    let store = scenario.store();
    let org = scenario.org("echo");
    let agent = scenario.agent(&org, "sales");
    let line = scenario.company_line(&org, &agent);
    let anchor = scenario.anchor(&org);
    let company = scenario.conversation(org.id, line, agent.id, PEER, "open", None, None, None);
    let ana = scenario.conversation(
        org.id,
        line,
        anchor,
        PEER,
        "transferred",
        Some("user:ana"),
        None,
        Some("user:ana"),
    );
    let outbox_id = poph_types::OutboxId::generate().to_string();
    scenario
        .connection()
        .execute(
            "INSERT INTO outbox
                (id, org_id, conversation_id, turn_id, seq, kind, payload_json, state,
                 attempts, created_at)
             VALUES (?1, ?2, ?3, ?4, 0, 'text', ?5, 'pending', 0, ?6)",
            rusqlite::params![
                outbox_id,
                org.id.to_string(),
                ana.to_string(),
                format!("turn-{outbox_id}"),
                json!({ "text": "echo personal text" }).to_string(),
                NOW,
            ],
        )
        .expect("inserts the pending personal sending");

    let echo = device(
        store,
        org.id,
        line,
        PEER,
        "DEV-ECHO-1",
        "echo personal text",
    );
    assert_eq!(echo.situation, Received::Duplicate);
    assert!(echo.echo);
    assert_eq!(echo.conversation, ana);
    assert_eq!(message_count(store, org.id, company), 0);
    assert_eq!(message_count(store, org.id, ana), 0);

    let genuine = device(store, org.id, line, PEER, "DEV-2", "genuine phone message");
    assert_eq!(genuine.situation, Received::New);
    assert!(!genuine.echo);
    assert_eq!(genuine.conversation, company);
    assert_eq!(message_count(store, org.id, company), 1);

    let first = receive(store, org.id, line, PEER, "MSG-DUP-1", None);
    let second = receive(store, org.id, line, PEER, "MSG-DUP-1", None);
    assert_eq!(second.situation, Received::Duplicate);
    assert_eq!(second.message.id, first.message.id);
    assert_eq!(
        message_count(store, org.id, first.message.conversation_id),
        2
    );
    assert_eq!(
        store
            .conversations()
            .list(org.id, None, poph_store::Page::with_limit(50))
            .expect("lists conversations")
            .len(),
        2
    );
}

#[test]
fn simultaneous_inbound_messages_create_one_company_conversation() {
    let scenario = Scenario::new("concurrent");
    let store = scenario.shared();
    let org = scenario.org("concurrent");
    let agent = scenario.agent(&org, "sales");
    let line = scenario.company_line(&org, &agent);
    let mut handles = Vec::new();
    for index in 0..8u32 {
        let store = Arc::clone(&store);
        handles.push(thread::spawn(move || {
            store
                .inbox()
                .receive_from_channel(
                    org.id,
                    NewChannelInboxItem {
                        integration_id: line,
                        channel: "whatsapp".to_owned(),
                        external_id: format!("MSG-C-{index}"),
                        peer: PEER.to_owned(),
                        event_json: event_json(line, &format!("MSG-C-{index}"), PEER, None),
                        text: "customer message".to_owned(),
                        attachments: Vec::new(),
                        customer_name: None,
                    },
                )
                .expect("receives the message")
                .message
                .conversation_id
        }));
    }
    let ids: Vec<ConversationId> = handles
        .into_iter()
        .map(|handle| handle.join().expect("joins the thread"))
        .collect();
    assert!(ids.iter().all(|id| *id == ids[0]));
    let conversations = scenario
        .connection()
        .query_row(
            "SELECT COUNT(*) FROM conversations WHERE org_id = ?1 AND external_peer = ?2",
            rusqlite::params![org.id.to_string(), PEER],
            |row| row.get::<_, i64>(0),
        )
        .expect("counts conversations");
    assert_eq!(conversations, 1);
    assert_eq!(message_count(&store, org.id, ids[0]), 8);
    let conversation = store
        .conversations()
        .get(org.id, ids[0])
        .expect("reads the conversation");
    assert_eq!(conversation.personal_owner_id, None);
    assert_eq!(conversation.agent_id, agent.id);
}

#[test]
fn last_outbound_tracks_accepted_uncertain_and_device_but_not_draft_or_final_failure() {
    let scenario = Scenario::new("outbound");
    let store = scenario.store();
    let org = scenario.org("outbound");
    let agent = scenario.agent(&org, "sales");
    let line = scenario.company_line(&org, &agent);
    let inbound = receive(store, org.id, line, PEER, "MSG-OUT-IN", None);
    let conversation = inbound.message.conversation_id;
    let turn = store
        .turns()
        .start(org.id, conversation, Some(agent.id))
        .expect("starts the turn")
        .id;
    let last_outbound = || {
        store
            .conversations()
            .get(org.id, conversation)
            .expect("reads the conversation")
            .last_outbound_at
    };
    let draft = store
        .outbox()
        .enqueue(
            org.id,
            NewOutboxItem {
                conversation_id: conversation,
                turn_id: turn,
                seq: 0,
                kind: "text".to_owned(),
                content_json: json!({ "text": "draft" }).to_string(),
            },
        )
        .expect("enqueues the draft")
        .1;
    assert_eq!(last_outbound(), None);
    store
        .outbox()
        .start_send(org.id, draft.id)
        .expect("starts sending");
    assert_eq!(last_outbound(), None);
    store
        .outbox()
        .fail_send(org.id, draft.id, "definitive failure", true)
        .expect("fails for good");
    assert_eq!(last_outbound(), None);

    let accepted = store
        .outbox()
        .enqueue(
            org.id,
            NewOutboxItem {
                conversation_id: conversation,
                turn_id: turn,
                seq: 1,
                kind: "text".to_owned(),
                content_json: json!({ "text": "accepted" }).to_string(),
            },
        )
        .expect("enqueues the accepted item")
        .1;
    store
        .outbox()
        .start_send(org.id, accepted.id)
        .expect("starts sending");
    let accepted_at = scenario.advance();
    store
        .outbox()
        .confirm_send_with_id(org.id, accepted.id, Some("EXT-ACCEPTED"))
        .expect("confirms the sending");
    assert_eq!(last_outbound(), Some(accepted_at));

    let uncertain = store
        .outbox()
        .enqueue(
            org.id,
            NewOutboxItem {
                conversation_id: conversation,
                turn_id: turn,
                seq: 2,
                kind: "file".to_owned(),
                content_json: json!({ "mime": "image/png" }).to_string(),
            },
        )
        .expect("enqueues the uncertain item")
        .1;
    store
        .outbox()
        .start_send(org.id, uncertain.id)
        .expect("starts sending the media");
    let uncertain_at = scenario.advance();
    store
        .outbox()
        .mark_awaiting_confirmation(org.id, uncertain.id, uncertain_at + 60_000)
        .expect("marks the uncertain outcome");
    assert_eq!(last_outbound(), Some(uncertain_at));

    let presence = store
        .outbox()
        .enqueue(
            org.id,
            NewOutboxItem {
                conversation_id: conversation,
                turn_id: turn,
                seq: 3,
                kind: "presence".to_owned(),
                content_json: json!({ "state": "typing" }).to_string(),
            },
        )
        .expect("enqueues presence")
        .1;
    store
        .outbox()
        .start_send(org.id, presence.id)
        .expect("starts presence");
    scenario.advance();
    store
        .outbox()
        .confirm_send_with_id(org.id, presence.id, None)
        .expect("confirms presence");
    assert_eq!(last_outbound(), Some(uncertain_at));

    let device_at = scenario.advance();
    let recorded = device(store, org.id, line, PEER, "MSG-OUT-DEV", "phone text");
    assert_eq!(recorded.conversation, conversation);
    assert_eq!(last_outbound(), Some(device_at));
}

#[test]
fn media_and_reaction_follow_the_routed_conversation() {
    let scenario = Scenario::new("media");
    let store = scenario.store();
    let org = scenario.org("media");
    let agent = scenario.agent(&org, "sales");
    let line = scenario.company_line(&org, &agent);
    let anchor = scenario.anchor(&org);
    let _company = scenario.conversation(
        org.id,
        line,
        agent.id,
        PEER,
        "transferred",
        None,
        Some(NOW + 1_000),
        None,
    );
    let ana = scenario.conversation(
        org.id,
        line,
        anchor,
        PEER,
        "transferred",
        Some("user:ana"),
        Some(NOW + 2_000),
        Some("user:ana"),
    );
    let received = store
        .inbox()
        .receive_from_channel_with_media(
            org.id,
            NewChannelInboxItem {
                integration_id: line,
                channel: "whatsapp".to_owned(),
                external_id: "MSG-MEDIA-1".to_owned(),
                peer: PEER.to_owned(),
                event_json: event_json(line, "MSG-MEDIA-1", PEER, None),
                text: "photo".to_owned(),
                attachments: vec![NewChannelAttachment {
                    name: "photo.png".to_owned(),
                    mime: "image/png".to_owned(),
                    size_bytes: 128,
                    sha256: "a".repeat(64),
                    blob_path: format!("org/{}", "a".repeat(64)),
                    extracted_text: None,
                    extraction_status: "skipped",
                    stored_at: Some(NOW),
                }],
                customer_name: None,
            },
            Some(PendingMediaMetadata {
                kind: "image".to_owned(),
                voice: false,
                forwarded: false,
                duration_ms: None,
                declared_size: Some(128),
            }),
        )
        .expect("receives the media message");
    assert_eq!(received.message.conversation_id, ana);
    assert_eq!(attachments_of(store, org.id, received.message.id), 1);

    let target = scenario.known_message(
        org.id,
        line,
        ana,
        PEER,
        "ANA-REACTION-TARGET",
        "react to me",
    );
    let applied = store
        .reactions()
        .apply(
            org.id,
            NewReaction {
                integration_id: line,
                chat_key: PEER,
                chat_alias: None,
                target_external_id: "ANA-REACTION-TARGET",
                reactor_key: "contact",
                reactor_kind: ReactorKind::Contact,
                reactor_alias: None,
                reactor_name: Some("Contact"),
                emoji: "ok",
                source_ts_ms: 1_700_000_000,
                source_ts_precision: TimestampPrecision::Second,
                source_event_id: "EVT-REACTION-1",
                operator_actor_id: None,
                operator_name: None,
                source: ReactionSource::Webhook,
                requested_at_ms: None,
            },
        )
        .expect("applies the reaction");
    assert_eq!(applied.outcome, ReactionApplyOutcome::Applied);
    assert_eq!(applied.conversation_id, Some(ana));
    let reactions = store
        .reactions()
        .reactions_for(org.id, ana, &[target.id])
        .expect("reads the reactions");
    assert!(!reactions.is_empty());
}

#[test]
fn personal_conversation_does_not_trigger_the_line_assistant() {
    let scenario = Scenario::new("assistant");
    let store = scenario.store();
    let org = scenario.org("assistant");
    let agent = scenario.agent(&org, "sales");
    let line = scenario.company_line(&org, &agent);
    let anchor = scenario.anchor(&org);
    let ana = scenario.conversation(
        org.id,
        line,
        anchor,
        PEER,
        "transferred",
        Some("user:ana"),
        Some(NOW + 1_000),
        Some("user:ana"),
    );
    let at = store.now();
    let received = receive(store, org.id, line, PEER, "MSG-PERSONAL-1", None);
    assert_eq!(received.message.conversation_id, ana);
    assert_eq!(received.item.processed_at, Some(at));
    assert!(
        store
            .inbox()
            .list_pending(org.id, 50)
            .expect("lists pending")
            .is_empty()
    );
}

#[test]
fn new_conversation_on_an_owned_line_is_born_personal() {
    let scenario = Scenario::new("owned");
    let store = scenario.store();
    let org = scenario.org("owned");
    let line = scenario.member_line(&org, "user:ana");
    let channel = store
        .channel_integration(org.id, line)
        .expect("reads the channel")
        .expect("channel exists");
    let received = receive(store, org.id, line, PEER, "MSG-OWNED-1", None);
    let conversation = store
        .conversations()
        .get(org.id, received.message.conversation_id)
        .expect("reads the created conversation");
    assert_eq!(conversation.personal_owner_id.as_deref(), Some("user:ana"));
    assert_eq!(conversation.status, ConversationStatus::Transferred);
    assert_eq!(conversation.agent_id, channel.agent_id);
    assert_eq!(conversation.target_department, None);
    let assignment = store
        .conversations()
        .assignments(org.id, &[conversation.id])
        .expect("reads the assignment")
        .remove(&conversation.id)
        .expect("assignment exists");
    assert_eq!(assignment.assignee_id.as_deref(), Some("user:ana"));
    assert_eq!(received.item.processed_at, Some(store.now()));
}

#[test]
fn replies_accept_inbound_reply_struct_for_quote_routing() {
    let scenario = Scenario::new("reply-struct");
    let org = scenario.org("reply-struct");
    let agent = scenario.agent(&org, "sales");
    let line = scenario.company_line(&org, &agent);
    let anchor = scenario.anchor(&org);
    let ana = scenario.conversation(
        org.id,
        line,
        anchor,
        PEER,
        "transferred",
        Some("user:ana"),
        Some(NOW + 1_000),
        Some("user:ana"),
    );
    scenario.known_message(org.id, line, ana, PEER, "STRUCT-QUOTED", "quoted local");
    let event = event_json(line, "MSG-STRUCT-1", PEER, Some(("STRUCT-QUOTED", None)));
    let parsed: poph_types::InboundEvent =
        serde_json::from_str(&event).expect("parses the inbound event");
    let reply = parsed.reply.as_ref().expect("reply present");
    assert_eq!(reply.external_id, "STRUCT-QUOTED");
    let _ = InboundReply::from_wire(reply);
}

#[test]
fn device_message_uses_the_same_routing_rules() {
    let scenario = Scenario::new("device-route");
    let store = scenario.store();
    let org = scenario.org("device-route");
    let agent = scenario.agent(&org, "sales");
    let line = scenario.company_line(&org, &agent);
    let anchor = scenario.anchor(&org);
    let _company = scenario.conversation(
        org.id,
        line,
        agent.id,
        PEER,
        "open",
        None,
        Some(NOW + 1_000),
        None,
    );
    let ana = scenario.conversation(
        org.id,
        line,
        anchor,
        PEER,
        "transferred",
        Some("user:ana"),
        Some(NOW + 2_000),
        Some("user:ana"),
    );
    let recorded = device(
        store,
        org.id,
        line,
        PEER,
        "DEV-SAME-1",
        "typed on the phone",
    );
    assert_eq!(recorded.situation, Received::New);
    assert_eq!(recorded.conversation, ana);
    assert_eq!(message_count(store, org.id, ana), 1);

    let fresh_peer = "5511000000103";
    let ana_opened = scenario.conversation(
        org.id,
        line,
        anchor,
        fresh_peer,
        "transferred",
        Some("user:ana"),
        None,
        Some("user:ana"),
    );
    let fresh = device(store, org.id, line, fresh_peer, "DEV-SAME-2", "typed first");
    assert_ne!(fresh.conversation, ana_opened);
    let created = store
        .conversations()
        .get(org.id, fresh.conversation)
        .expect("reads the created conversation");
    assert_eq!(created.personal_owner_id, None);
    assert_eq!(created.agent_id, agent.id);
    assert_eq!(created.status, ConversationStatus::Transferred);
}
