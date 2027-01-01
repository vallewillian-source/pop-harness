use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use poph_agent::actors::{ActorOptions, Actors, BoxFuture, Processor, Task};
use poph_agent::config_hot::{ConfigHot, HotConfigOptions};
use poph_agent::entry_output::{Flow, FlowOptions};
use poph_agent::limits::{LimitOptions, Limiter};
use poph_agent::metrics::{MetricsFlow, MetricsMemory, MetricsTurn};
use poph_agent::queue_integration::{ConversationChannel, InboxChannel};
use poph_agent::turn::{TurnEngine, TurnOptions, TurnProcessor};
use poph_core::llm::{FakeProvider, FinishReason, LlmEvent, LlmProvider, Script, Usage};
use poph_evolution::ATTACHMENT_CAP;
use poph_evolution::webhook::SECRET_HEADER;
use poph_server::ServerState;
use poph_server::evolution::EvolutionChannel;
use poph_store::{
    ConversationStatus, Direction, IntegrationOwner, NewAgent, NewConversation, NewDepartment,
    NewMessage, NewOrg, Origin, Received, Role, Store,
};
use poph_types::{
    AgentId, ConversationId, HarnessConfig, InboundEvent, InboundReply, IntegrationId, OrgId,
    ReplyKind, Secret,
};
use reqwest::Client;
use rusqlite::OptionalExtension;
use serde_json::{Value, json};
use tokio::sync::oneshot;

const WEBHOOK_SECRET: &str = "webhook-secret-rpl10-test";
const PHONE: &str = "5511999990000";
const JID: &str = "5511999990000@s.whatsapp.net";
const OTHER_PHONE: &str = "5511999990009";
const OTHER_JID: &str = "5511999990009@s.whatsapp.net";
const GROUP_JID: &str = "120363000000000001@g.us";
const MEMBER_ACTOR: &str = "user:alice";
const TS_SECS: i64 = 1_795_177_000;
const THUMBNAIL_B64: &str = "/9j/4AAQSkZJRgAB";

struct NoTurn;

impl Processor for NoTurn {
    fn process(&self, _task: Task) -> BoxFuture {
        Box::pin(async { Ok(()) })
    }
}

fn response(text: &str) -> Script {
    Script::Events(vec![
        LlmEvent::Text(text.to_owned()),
        LlmEvent::Usage(Usage {
            input: 120,
            output: 30,
        }),
        LlmEvent::End(FinishReason::Completed),
    ])
}

fn build_flow(
    store: &Arc<Store>,
    registry: &poph_types::Registry,
    scripts: Vec<Script>,
) -> (Flow, Arc<FakeProvider>) {
    let fake = Arc::new(FakeProvider::with_scripts(scripts));
    let provider: Arc<dyn LlmProvider> = fake.clone();
    let config = ConfigHot::new(
        Arc::clone(store),
        HotConfigOptions::default(),
        MetricsMemory::own(),
    );
    let limiter = Arc::new(Limiter::new(LimitOptions::default(), MetricsMemory::own()));
    let engine = TurnEngine::new(
        Arc::clone(store),
        config,
        limiter,
        provider,
        TurnOptions::default(),
        MetricsTurn::register(registry).expect("turn metrics"),
    );
    let processor = Arc::new(TurnProcessor::new(Arc::new(engine)));
    let actors = Actors::new(
        processor.clone(),
        ActorOptions::default(),
        MetricsMemory::own(),
    );
    let flow = Flow::with_metrics(
        Arc::clone(store),
        actors,
        FlowOptions::default(),
        MetricsFlow::register(registry).expect("queue metrics"),
    );
    processor.attach_io(flow.clone());
    (flow, fake)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct StoredReply {
    message_id: String,
    conversation_id: String,
    quoted_message_id: Option<String>,
    integration_id: Option<String>,
    chat_key: Option<String>,
    quoted_external_id: Option<String>,
    scope: String,
    author_kind: String,
    author_id: Option<String>,
    author_name: Option<String>,
    kind: String,
    text: String,
    duration_ms: Option<i64>,
    file_name: Option<String>,
    mime: Option<String>,
    protected: bool,
    thumb_mime: Option<String>,
    thumb_data: Option<String>,
    delivery: Option<String>,
}

struct Harness {
    base: String,
    client: Client,
    folder: PathBuf,
    store: Arc<Store>,
    org: OrgId,
    agent: AgentId,
    integration: IntegrationId,
    no_assistant_integration: IntegrationId,
    member_integration: IntegrationId,
    llm: Option<Arc<FakeProvider>>,
    shutdown: Option<oneshot::Sender<()>>,
}

impl Drop for Harness {
    fn drop(&mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
        let _ = fs::remove_dir_all(&self.folder);
    }
}

impl Harness {
    async fn build(label: &str, scripts: Vec<Script>) -> Self {
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let folder =
            std::env::temp_dir().join(format!("poph-rpl10-{label}-{}-{stamp}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("data")).expect("data folder");

        let mut config = HarnessConfig::default();
        config.data.directory = folder.join("data");
        config.server.port = 7480;
        config.validate().expect("valid configuration");

        let store = Arc::new(Store::open(&config).expect("opens the database"));
        let org = store
            .orgs()
            .create(NewOrg {
                name: format!("Org {label}"),
                slug: format!("org-{label}"),
                config_json: String::new(),
            })
            .expect("creates the org")
            .id;
        let agent = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: format!("Attendant {label}"),
                    slug: format!("attendant-{label}"),
                    model: "gemini-3.8-flash-tiered".to_owned(),
                    ..NewAgent::default()
                },
            )
            .expect("creates the agent")
            .id;
        store
            .instructions()
            .save(
                org,
                agent,
                0,
                "{}",
                "# Attendant\n\nYou serve the store.",
                true,
            )
            .expect("writes the instructions");
        let integration: IntegrationId = store
            .create_integration(org, agent, "whatsapp".to_owned(), "active".to_owned())
            .expect("creates the integration")
            .id
            .parse()
            .expect("integration id");
        let department = store
            .departments()
            .create(
                org,
                NewDepartment {
                    name: "Support".to_owned(),
                    description: String::new(),
                },
            )
            .expect("creates the department")
            .id;
        let no_assistant_integration: IntegrationId = store
            .create_org_integration(
                org,
                IntegrationOwner::None,
                "whatsapp".to_owned(),
                "active".to_owned(),
                json!({"department_id": department.to_string()}),
                None,
            )
            .expect("creates the channel without an assistant")
            .id
            .parse()
            .expect("no assistant integration id");
        let member_integration: IntegrationId = store
            .create_org_integration(
                org,
                IntegrationOwner::Member(MEMBER_ACTOR.to_owned()),
                "whatsapp".to_owned(),
                "active".to_owned(),
                json!({}),
                None,
            )
            .expect("creates the member-owned channel")
            .id
            .parse()
            .expect("member integration id");
        let channels = vec![
            EvolutionChannel {
                org,
                instance: "loja".to_owned(),
                integration,
                secret: Some(Secret::new(WEBHOOK_SECRET.to_owned())),
                client: None,
                attachment_limit: ATTACHMENT_CAP,
            },
            EvolutionChannel {
                org,
                instance: "without-assistant".to_owned(),
                integration: no_assistant_integration,
                secret: Some(Secret::new(WEBHOOK_SECRET.to_owned())),
                client: None,
                attachment_limit: ATTACHMENT_CAP,
            },
            EvolutionChannel {
                org,
                instance: "member-line".to_owned(),
                integration: member_integration,
                secret: Some(Secret::new(WEBHOOK_SECRET.to_owned())),
                client: None,
                attachment_limit: ATTACHMENT_CAP,
            },
        ];
        let mut state = ServerState::new(Arc::clone(&store), config)
            .expect("server state")
            .with_evolution_channels(channels);
        let mut llm = None;
        if !scripts.is_empty() {
            let (flow, fake) = build_flow(&store, &state.registry, scripts);
            llm = Some(fake);
            state = state.with_turn(flow, Duration::from_millis(20));
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("ephemeral port");
        let address = listener.local_addr().expect("local address");
        let (shutdown, signal) = oneshot::channel();
        tokio::spawn(async move {
            let _ = poph_server::serve_at(listener, state, async {
                let _ = signal.await;
            })
            .await;
        });
        let base = format!("http://{address}");
        let client = Client::builder()
            .timeout(Duration::from_secs(20))
            .build()
            .expect("HTTP client");
        let harness = Self {
            base,
            client,
            folder,
            store,
            org,
            agent,
            integration,
            no_assistant_integration,
            member_integration,
            llm,
            shutdown: Some(shutdown),
        };
        for _ in 0..500 {
            if let Ok(response) = harness
                .client
                .get(format!("{}/healthz", harness.base))
                .send()
                .await
                && response.status().is_success()
            {
                return harness;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("server did not start");
    }

    async fn webhook(&self, instance: &str, body: Value) -> (reqwest::StatusCode, Value) {
        let response = self
            .client
            .post(format!(
                "{}/webhook/evolution/{}/{}",
                self.base, self.org, instance
            ))
            .header(SECRET_HEADER, WEBHOOK_SECRET)
            .json(&body)
            .send()
            .await
            .expect("webhook response");
        let status = response.status();
        let value = response.json::<Value>().await.unwrap_or(Value::Null);
        (status, value)
    }

    async fn deliver(&self, body: Value) -> Value {
        let (status, value) = self.webhook("loja", body).await;
        assert_eq!(status, reqwest::StatusCode::OK, "{value}");
        value
    }

    fn connection(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.store.harness_path()).expect("opens the database")
    }

    fn count(&self, sql: &str) -> i64 {
        self.connection()
            .query_row(sql, [], |row| row.get(0))
            .expect("counts")
    }

    fn message_id(&self, external_id: &str) -> String {
        self.connection()
            .query_row(
                "SELECT id FROM messages
                  WHERE org_id = ?1 AND external_id = ?2 AND direction = 'in'
                  LIMIT 1",
                rusqlite::params![self.org.to_string(), external_id],
                |row| row.get(0),
            )
            .expect("message id")
    }

    fn stored_reply(&self, external_id: &str) -> Option<StoredReply> {
        self.connection()
            .query_row(
                "SELECT r.message_id, r.conversation_id, r.quoted_message_id, r.integration_id,
                        r.chat_key, r.quoted_external_id, r.scope, r.author_kind, r.author_id,
                        r.author_name, r.kind, r.text, r.duration_ms, r.file_name, r.mime,
                        r.protected, r.thumb_mime, r.thumb_data, r.delivery
                   FROM message_replies r
                   JOIN messages m ON m.org_id = r.org_id AND m.id = r.message_id
                  WHERE r.org_id = ?1 AND m.external_id = ?2
                  LIMIT 1",
                rusqlite::params![self.org.to_string(), external_id],
                |row| {
                    Ok(StoredReply {
                        message_id: row.get(0)?,
                        conversation_id: row.get(1)?,
                        quoted_message_id: row.get(2)?,
                        integration_id: row.get(3)?,
                        chat_key: row.get(4)?,
                        quoted_external_id: row.get(5)?,
                        scope: row.get(6)?,
                        author_kind: row.get(7)?,
                        author_id: row.get(8)?,
                        author_name: row.get(9)?,
                        kind: row.get(10)?,
                        text: row.get(11)?,
                        duration_ms: row.get(12)?,
                        file_name: row.get(13)?,
                        mime: row.get(14)?,
                        protected: row.get::<_, i64>(15)? != 0,
                        thumb_mime: row.get(16)?,
                        thumb_data: row.get(17)?,
                        delivery: row.get(18)?,
                    })
                },
            )
            .optional()
            .expect("reply row")
    }

    fn llm_received(&self) -> usize {
        self.llm.as_ref().map_or(0, |llm| llm.received().len())
    }
}

fn text_event_for(instance: &str, phone: &str, id: &str, text: &str) -> Value {
    json!({
        "event": "messages.upsert",
        "instance": instance,
        "data": {
            "key": {
                "id": id,
                "remoteJid": format!("{phone}@s.whatsapp.net"),
                "fromMe": false
            },
            "pushName": "Fixture Customer",
            "messageType": "conversation",
            "message": {"conversation": text},
            "messageTimestamp": TS_SECS
        }
    })
}

fn text_event(id: &str, text: &str) -> Value {
    text_event_for("loja", PHONE, id, text)
}

fn reply_event_for(instance: &str, phone: &str, id: &str, text: &str, quote: Value) -> Value {
    json!({
        "event": "messages.upsert",
        "instance": instance,
        "data": {
            "key": {
                "id": id,
                "remoteJid": format!("{phone}@s.whatsapp.net"),
                "fromMe": false
            },
            "pushName": "Fixture Customer",
            "messageType": "conversation",
            "message": {"conversation": text},
            "messageTimestamp": TS_SECS,
            "contextInfo": quote
        }
    })
}

fn text_quote(stanza_id: &str, participant: &str, quoted_text: &str) -> Value {
    json!({
        "stanzaId": stanza_id,
        "participant": participant,
        "quotedMessage": {"conversation": quoted_text}
    })
}

fn reply_event(id: &str, text: &str, stanza_id: &str, quoted_text: &str) -> Value {
    reply_event_for(
        "loja",
        PHONE,
        id,
        text,
        text_quote(stanza_id, JID, quoted_text),
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn webhook_text_reply_is_stored_with_received_summary_and_duplicate_does_not_duplicate() {
    let h = Harness::build("text", Vec::new()).await;
    let event = reply_event(
        "MSG-RPL-TXT-1",
        "Yes, that works",
        "EXT-QUOTED-TXT-1",
        "Is Tuesday morning fine for the visit?",
    );
    let first = h.deliver(event.clone()).await;
    assert_eq!(first["situation"], "new", "{first}");
    let stored = h
        .stored_reply("MSG-RPL-TXT-1")
        .expect("reply row for the received message");
    assert_eq!(stored.quoted_message_id, None);
    assert_eq!(
        stored.quoted_external_id.as_deref(),
        Some("EXT-QUOTED-TXT-1")
    );
    assert_eq!(stored.integration_id, Some(h.integration.to_string()));
    assert_eq!(stored.chat_key.as_deref(), Some(PHONE));
    assert_eq!(stored.scope, "conversation");
    assert_eq!(stored.author_kind, "contact");
    assert_eq!(stored.author_id.as_deref(), Some(PHONE));
    assert_eq!(stored.author_name.as_deref(), Some("Fixture Customer"));
    assert_eq!(stored.kind, "text");
    assert_eq!(stored.text, "Is Tuesday morning fine for the visit?");
    assert_eq!(stored.delivery, None);
    assert_eq!(h.count("SELECT COUNT(*) FROM conversations"), 1);
    assert_eq!(h.count("SELECT COUNT(*) FROM messages"), 1);
    assert_eq!(
        h.store
            .inbox()
            .count_pending(h.org)
            .expect("pending inbox count"),
        1
    );

    let repeated = h.deliver(event).await;
    assert_eq!(repeated["situation"], "duplicate", "{repeated}");
    assert_eq!(h.count("SELECT COUNT(*) FROM messages"), 1);
    assert_eq!(h.count("SELECT COUNT(*) FROM message_replies"), 1);
    let again = h.stored_reply("MSG-RPL-TXT-1").expect("reply row stays");
    assert_eq!(again, stored);
}

#[tokio::test(flavor = "multi_thread")]
async fn webhook_linked_reply_uses_local_record_ignoring_forged_summary() {
    let h = Harness::build("linked", Vec::new()).await;
    let original = h
        .deliver(text_event("MSG-RPL-ORIG-1", "Original local text"))
        .await;
    assert_eq!(original["situation"], "new", "{original}");
    let original_id = h.message_id("MSG-RPL-ORIG-1");
    let reply = h
        .deliver(reply_event(
            "MSG-RPL-FORGED-1",
            "Answering the original",
            "MSG-RPL-ORIG-1",
            "Forged words that the customer sent",
        ))
        .await;
    assert_eq!(reply["situation"], "new", "{reply}");
    let stored = h
        .stored_reply("MSG-RPL-FORGED-1")
        .expect("linked reply row");
    assert_eq!(
        stored.quoted_message_id.as_deref(),
        Some(original_id.as_str())
    );
    assert_eq!(stored.scope, "conversation");
    assert_eq!(stored.author_kind, "contact");
    assert_eq!(stored.author_name.as_deref(), Some("Fixture Customer"));
    assert_eq!(stored.kind, "text");
    assert_eq!(stored.text, "Original local text");
    assert_eq!(stored.quoted_external_id.as_deref(), Some("MSG-RPL-ORIG-1"));
}

#[tokio::test(flavor = "multi_thread")]
async fn webhook_reply_before_original_links_late_and_publishes_once() {
    let h = Harness::build("late", Vec::new()).await;
    let early = reply_event(
        "MSG-RPL-EARLY-1",
        "Replying before the original arrives",
        "EXT-RPL-LATE-1",
        "Early snippet",
    );
    let received = h.deliver(early).await;
    assert_eq!(received["situation"], "new", "{received}");
    let pending = h
        .stored_reply("MSG-RPL-EARLY-1")
        .expect("pending reply row");
    assert_eq!(pending.quoted_message_id, None);
    assert_eq!(pending.scope, "conversation");
    assert_eq!(pending.text, "Early snippet");
    assert_eq!(
        pending.quoted_external_id.as_deref(),
        Some("EXT-RPL-LATE-1")
    );
    let conversation_id: ConversationId = pending.conversation_id.parse().expect("conversation id");

    let original = h
        .deliver(text_event("EXT-RPL-LATE-1", "Original arrived later"))
        .await;
    assert_eq!(original["situation"], "new", "{original}");
    let original_id = h.message_id("EXT-RPL-LATE-1");
    let linked = h.stored_reply("MSG-RPL-EARLY-1").expect("linked reply row");
    assert_eq!(
        linked.quoted_message_id.as_deref(),
        Some(original_id.as_str())
    );
    assert_eq!(linked.scope, "conversation");
    assert_eq!(linked.author_kind, "contact");
    assert_eq!(linked.text, "Original arrived later");
    let events: i64 = h
        .connection()
        .query_row(
            "SELECT COUNT(*) FROM org_events
              WHERE org_id = ?1 AND conversation_id = ?2 AND kind = 'message.updated'",
            rusqlite::params![h.org.to_string(), conversation_id.to_string()],
            |row| row.get(0),
        )
        .expect("counts updated events");
    assert_eq!(events, 1, "late link publishes message.updated once");

    let repeated = h
        .deliver(text_event("EXT-RPL-LATE-1", "Original arrived later"))
        .await;
    assert_eq!(repeated["situation"], "duplicate", "{repeated}");
    let events_after: i64 = h
        .connection()
        .query_row(
            "SELECT COUNT(*) FROM org_events
              WHERE org_id = ?1 AND conversation_id = ?2 AND kind = 'message.updated'",
            rusqlite::params![h.org.to_string(), conversation_id.to_string()],
            |row| row.get(0),
        )
        .expect("counts updated events after duplicate");
    assert_eq!(events_after, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn webhook_reply_with_other_remote_jid_is_elsewhere() {
    let h = Harness::build("elsewhere", Vec::new()).await;
    let other_conversation = h
        .store
        .conversations()
        .create(
            h.org,
            NewConversation {
                agent_id: h.agent,
                integration_id: Some(h.integration),
                channel: "whatsapp".to_owned(),
                external_peer: Some(OTHER_PHONE.to_owned()),
                target_department: None,
            },
        )
        .expect("creates the other number conversation");
    let other_message = h
        .store
        .messages()
        .write(
            h.org,
            NewMessage {
                conversation_id: other_conversation.id,
                direction: Direction::Outbound,
                role: Role::Assistant,
                origin: Origin::Agent,
                author_name: None,
                text: "Other number message".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: None,
            },
        )
        .expect("writes the other number message");
    h.connection()
        .execute(
            "INSERT INTO message_channel_refs
                (org_id, integration_id, chat_key, external_id, conversation_id, message_id,
                 from_me, part_seq, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1, 0, ?7)",
            rusqlite::params![
                h.org.to_string(),
                h.integration.to_string(),
                OTHER_PHONE,
                "EXT-RPL-ELSEWHERE-1",
                other_conversation.id.to_string(),
                other_message.id.to_string(),
                TS_SECS,
            ],
        )
        .expect("registers the other number reference");
    let quote = json!({
        "stanzaId": "EXT-RPL-ELSEWHERE-1",
        "participant": JID,
        "remoteJid": OTHER_JID,
        "quotedMessage": {"conversation": "Status snippet"}
    });
    let event = reply_event_for(
        "loja",
        PHONE,
        "MSG-RPL-ELSEWHERE-1",
        "About that status",
        quote,
    );
    let received = h.deliver(event).await;
    assert_eq!(received["situation"], "new", "{received}");
    let stored = h
        .stored_reply("MSG-RPL-ELSEWHERE-1")
        .expect("elsewhere reply row");
    assert_eq!(stored.scope, "elsewhere");
    assert_eq!(stored.quoted_message_id, None);
    assert_eq!(stored.chat_key.as_deref(), Some(OTHER_PHONE));
    assert_eq!(
        stored.quoted_external_id.as_deref(),
        Some("EXT-RPL-ELSEWHERE-1")
    );
    assert_eq!(stored.author_kind, "contact");
    assert_eq!(stored.text, "Status snippet");
    assert_ne!(
        stored.conversation_id,
        other_conversation.id.to_string(),
        "the event from A must not land in the conversation of number B"
    );
    assert_eq!(
        h.store
            .messages()
            .count_rows(h.org, other_conversation.id)
            .expect("counts other number messages"),
        1
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn webhook_reply_quoting_old_conversation_reopens_its_owner_and_links_local_text() {
    let h = Harness::build("chat-scope", Vec::new()).await;
    let original = h
        .deliver(text_event(
            "MSG-RPL-OLD-CONV-1",
            "Earlier conversation message",
        ))
        .await;
    assert_eq!(original["situation"], "new", "{original}");
    let old_conversation = h
        .store
        .conversations()
        .list(h.org, None, poph_store::Page::with_limit(10))
        .expect("lists conversations")[0]
        .clone();
    h.store
        .conversations()
        .close_audited(
            h.org,
            old_conversation.id,
            old_conversation.version,
            "token".to_owned(),
        )
        .expect("closes the first conversation");
    let current = h
        .store
        .conversations()
        .create(
            h.org,
            NewConversation {
                agent_id: h.agent,
                integration_id: Some(h.integration),
                channel: "whatsapp".to_owned(),
                external_peer: Some(PHONE.to_owned()),
                target_department: None,
            },
        )
        .expect("creates the active conversation");

    let received = h
        .deliver(reply_event(
            "MSG-RPL-CHAT-1",
            "Answering from the new conversation",
            "MSG-RPL-OLD-CONV-1",
            "Forged snippet",
        ))
        .await;
    assert_eq!(received["situation"], "new", "{received}");
    let reopened = h
        .store
        .conversations()
        .get(h.org, old_conversation.id)
        .expect("reads the reopened conversation");
    assert_eq!(reopened.status, ConversationStatus::Open);
    let current_after = h
        .store
        .conversations()
        .get(h.org, current.id)
        .expect("reads the displaced conversation");
    assert_eq!(current_after.status, ConversationStatus::Closed);
    let active_company: i64 = h
        .connection()
        .query_row(
            "SELECT COUNT(*) FROM conversations
              WHERE org_id = ?1 AND integration_id = ?2 AND external_peer = ?3
                AND personal_owner_id IS NULL AND status IN ('open', 'transferred')",
            rusqlite::params![h.org.to_string(), h.integration.to_string(), PHONE,],
            |row| row.get(0),
        )
        .expect("counts active company conversations");
    assert_eq!(active_company, 1);
    assert_eq!(
        h.store
            .messages()
            .count_rows(h.org, current.id)
            .expect("counts current messages"),
        0
    );
    let old_message_id = h.message_id("MSG-RPL-OLD-CONV-1");
    let stored = h.stored_reply("MSG-RPL-CHAT-1").expect("linked reply row");
    assert_eq!(stored.conversation_id, old_conversation.id.to_string());
    assert_eq!(stored.scope, "conversation");
    assert_eq!(
        stored.quoted_message_id.as_deref(),
        Some(old_message_id.as_str())
    );
    assert_eq!(stored.chat_key.as_deref(), Some(PHONE));
    assert_eq!(
        stored.quoted_external_id.as_deref(),
        Some("MSG-RPL-OLD-CONV-1")
    );
    assert_eq!(stored.author_kind, "contact");
    assert_eq!(stored.text, "Earlier conversation message");
}

#[tokio::test(flavor = "multi_thread")]
async fn webhook_reply_on_reopened_conversation_is_stored() {
    let h = Harness::build("reopen", Vec::new()).await;
    let original = h
        .deliver(text_event("MSG-RPL-CLOSED-1", "Original before closing"))
        .await;
    assert_eq!(original["situation"], "new", "{original}");
    let conversation = h
        .store
        .conversations()
        .list(h.org, None, poph_store::Page::with_limit(10))
        .expect("lists conversations")[0]
        .clone();
    h.store
        .conversations()
        .close_audited(
            h.org,
            conversation.id,
            conversation.version,
            "token".to_owned(),
        )
        .expect("closes the conversation");
    let original_id = h.message_id("MSG-RPL-CLOSED-1");

    let received = h
        .deliver(reply_event(
            "MSG-RPL-REOPEN-1",
            "Reopening the conversation",
            "MSG-RPL-CLOSED-1",
            "Forged on reopen",
        ))
        .await;
    assert_eq!(received["situation"], "new", "{received}");
    let reopened = h
        .store
        .conversations()
        .get(h.org, conversation.id)
        .expect("reads the reopened conversation");
    assert_eq!(reopened.status, ConversationStatus::Open);
    let stored = h
        .stored_reply("MSG-RPL-REOPEN-1")
        .expect("reopened reply row");
    assert_eq!(stored.conversation_id, conversation.id.to_string());
    assert_eq!(stored.scope, "conversation");
    assert_eq!(
        stored.quoted_message_id.as_deref(),
        Some(original_id.as_str())
    );
    assert_eq!(stored.text, "Original before closing");
}

#[tokio::test(flavor = "multi_thread")]
async fn webhook_reply_on_no_assistant_channel_is_stored() {
    let h = Harness::build("no-assistant", Vec::new()).await;
    let event = reply_event_for(
        "without-assistant",
        PHONE,
        "MSG-RPL-NOASSIST-1",
        "Reply through the no assistant channel",
        text_quote("EXT-RPL-NOASSIST-1", JID, "No assistant quoted text"),
    );
    let (status, body) = h.webhook("without-assistant", event).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    assert_eq!(body["situation"], "new", "{body}");
    let stored = h
        .stored_reply("MSG-RPL-NOASSIST-1")
        .expect("no assistant reply row");
    assert_eq!(
        stored.integration_id,
        Some(h.no_assistant_integration.to_string())
    );
    assert_eq!(stored.scope, "conversation");
    assert_eq!(stored.author_kind, "contact");
    assert_eq!(stored.text, "No assistant quoted text");
    let conversation = h
        .store
        .conversations()
        .get(
            h.org,
            stored.conversation_id.parse().expect("conversation id"),
        )
        .expect("reads the conversation");
    assert_eq!(
        conversation.integration_id,
        Some(h.no_assistant_integration)
    );
    assert_eq!(conversation.status, ConversationStatus::Transferred);
    assert!(conversation.target_department.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn webhook_reply_on_personal_line_is_stored() {
    let h = Harness::build("personal", Vec::new()).await;
    let event = reply_event_for(
        "member-line",
        PHONE,
        "MSG-RPL-MEMBER-1",
        "Reply through the personal line",
        text_quote("EXT-RPL-MEMBER-1", JID, "Personal line quoted text"),
    );
    let (status, body) = h.webhook("member-line", event).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    assert_eq!(body["situation"], "new", "{body}");
    let stored = h
        .stored_reply("MSG-RPL-MEMBER-1")
        .expect("personal line reply row");
    assert_eq!(
        stored.integration_id,
        Some(h.member_integration.to_string())
    );
    assert_eq!(stored.scope, "conversation");
    assert_eq!(stored.author_kind, "contact");
    assert_eq!(stored.text, "");
    let conversation_id: ConversationId = stored.conversation_id.parse().expect("conversation id");
    assert_eq!(
        h.count("SELECT COUNT(*) FROM turns"),
        0,
        "the personal line does not trigger the assistant"
    );
    let assignment = h
        .store
        .conversations()
        .assignments(h.org, &[conversation_id])
        .expect("reads the assignment")
        .remove(&conversation_id)
        .expect("the conversation has an assignment row");
    assert_eq!(assignment.assignee_id.as_deref(), Some(MEMBER_ACTOR));
}

#[tokio::test(flavor = "multi_thread")]
async fn webhook_group_reply_uses_participant_author() {
    let h = Harness::build("group", Vec::new()).await;
    let event = json!({
        "event": "messages.upsert",
        "instance": "loja",
        "data": {
            "key": {
                "id": "MSG-RPL-GROUP-1",
                "remoteJid": GROUP_JID,
                "fromMe": false,
                "participant": "5511999990003@s.whatsapp.net"
            },
            "pushName": "Participant Three",
            "messageType": "conversation",
            "message": {"conversation": "This one is the roof"},
            "messageTimestamp": TS_SECS,
            "contextInfo": text_quote(
                "EXT-RPL-GROUP-1",
                "5511999990002@s.whatsapp.net",
                "Group original"
            )
        }
    });
    let received = h.deliver(event).await;
    assert_eq!(received["situation"], "new", "{received}");
    let stored = h.stored_reply("MSG-RPL-GROUP-1").expect("group reply row");
    assert_eq!(stored.scope, "conversation");
    assert_eq!(stored.chat_key.as_deref(), Some(GROUP_JID));
    assert_eq!(stored.author_kind, "participant");
    assert_eq!(stored.author_id.as_deref(), Some("5511999990002"));
    assert_eq!(stored.author_name, None);
    assert_eq!(stored.kind, "text");
    assert_eq!(stored.text, "Group original");
}

#[tokio::test(flavor = "multi_thread")]
async fn webhook_image_reply_stores_fields_and_thumbnail() {
    let h = Harness::build("image", Vec::new()).await;
    let event = reply_event_for(
        "loja",
        PHONE,
        "MSG-RPL-IMAGE-1",
        "About the gate",
        json!({
            "stanzaId": "EXT-RPL-IMAGE-1",
            "participant": JID,
            "quotedMessage": {
                "imageMessage": {
                    "mimetype": "image/jpeg",
                    "caption": "This is the gate",
                    "fileName": "gate.jpg",
                    "fileLength": "153600",
                    "width": 640,
                    "height": 480,
                    "jpegThumbnail": THUMBNAIL_B64
                }
            }
        }),
    );
    let received = h.deliver(event).await;
    assert_eq!(received["situation"], "new", "{received}");
    let stored = h.stored_reply("MSG-RPL-IMAGE-1").expect("image reply row");
    assert_eq!(stored.kind, "image");
    assert_eq!(stored.text, "This is the gate");
    assert_eq!(stored.file_name.as_deref(), Some("gate.jpg"));
    assert_eq!(stored.mime.as_deref(), Some("image/jpeg"));
    assert_eq!(stored.thumb_mime.as_deref(), Some("image/jpeg"));
    assert!(
        stored
            .thumb_data
            .as_deref()
            .is_some_and(|data| !data.is_empty())
    );
    assert!(!stored.protected);
}

#[tokio::test(flavor = "multi_thread")]
async fn webhook_invalid_reply_still_records_message_and_triggers_ai() {
    let h = Harness::build(
        "invalid",
        vec![response("first answer"), response("second answer")],
    )
    .await;
    h.connection()
        .execute_batch(
            "CREATE TRIGGER fail_inbound_reply
             BEFORE INSERT ON message_replies
             BEGIN SELECT RAISE(ABORT, 'forced reply failure'); END;",
        )
        .expect("creates the failure trigger");
    let received = h
        .deliver(reply_event(
            "MSG-RPL-INVALID-1",
            "Question with a failing quote",
            "EXT-RPL-INVALID-1",
            "Quoted text",
        ))
        .await;
    assert_eq!(received["situation"], "new", "{received}");
    assert_eq!(
        h.count(
            "SELECT COUNT(*) FROM messages
              WHERE external_id = 'MSG-RPL-INVALID-1' AND direction = 'in'"
        ),
        1,
        "the message is stored despite the reply failure"
    );
    assert_eq!(h.count("SELECT COUNT(*) FROM message_replies"), 0);
    for _ in 0..400 {
        if h.llm_received() >= 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(h.llm_received() >= 1, "the AI was triggered");
    assert!(h.count("SELECT COUNT(*) FROM turns") >= 1);
    assert_eq!(
        h.count("SELECT COUNT(*) FROM message_replies"),
        0,
        "the failed reply stays rolled back"
    );

    h.connection()
        .execute_batch("DROP TRIGGER fail_inbound_reply;")
        .expect("drops the failure trigger");
    let later = h
        .deliver(reply_event(
            "MSG-RPL-VALID-1",
            "Question with a working quote",
            "EXT-RPL-VALID-1",
            "Later quoted text",
        ))
        .await;
    assert_eq!(later["situation"], "new", "{later}");
    let stored = h
        .stored_reply("MSG-RPL-VALID-1")
        .expect("reply stored after the failure is gone");
    assert_eq!(stored.text, "Later quoted text");
    assert_eq!(h.count("SELECT COUNT(*) FROM message_replies"), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn plugin_inbound_event_with_reply_stores_citation() {
    let h = Harness::build("plugin", Vec::new()).await;
    let actors = Actors::new(
        Arc::new(NoTurn),
        ActorOptions::default(),
        MetricsMemory::own(),
    );
    let flow = Flow::new(Arc::clone(&h.store), actors, FlowOptions::default());
    let resolver = Arc::new(ConversationChannel::new(
        Arc::clone(&h.store),
        h.agent,
        "eco",
        Some(h.integration),
    ));
    let inbox = InboxChannel::start(flow, h.org, resolver);
    let event = InboundEvent {
        integration: h.integration,
        external_id: "MSG-RPL-PLUGIN-1".to_owned(),
        peer: "5511999990777".to_owned(),
        sender: None,
        text: "Reply from the plugin".to_owned(),
        attachments: Vec::new(),
        occurred_at: TS_SECS * 1000,
        metadata: json!({"canal": "eco"}),
        reply: Some(InboundReply {
            external_id: "EXT-RPL-PLUGIN-1".to_owned(),
            peer: None,
            from_account: false,
            author_address: Some("5511999990777".to_owned()),
            author_name: Some("Plugin Contact".to_owned()),
            kind: ReplyKind::Text,
            text: Some("Quoted through the plugin".to_owned()),
            duration_ms: None,
            file_name: None,
            mime: None,
            thumbnail: None,
        }),
    };
    assert_eq!(inbox.write(event), Some(Received::New));
    let stored = h
        .stored_reply("MSG-RPL-PLUGIN-1")
        .expect("plugin reply row");
    assert_eq!(stored.integration_id, Some(h.integration.to_string()));
    assert_eq!(stored.chat_key.as_deref(), Some("5511999990777"));
    assert_eq!(stored.scope, "conversation");
    assert_eq!(stored.author_kind, "contact");
    assert_eq!(stored.author_id.as_deref(), Some("5511999990777"));
    assert_eq!(stored.author_name.as_deref(), Some("Plugin Contact"));
    assert_eq!(stored.kind, "text");
    assert_eq!(stored.text, "Quoted through the plugin");
    assert_eq!(
        stored.quoted_external_id.as_deref(),
        Some("EXT-RPL-PLUGIN-1")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn webhook_device_reply_is_stored_and_duplicate_does_not_duplicate_citation() {
    let h = Harness::build("device-reply", Vec::new()).await;
    let event = json!({
        "event": "messages.upsert",
        "instance": "loja",
        "data": {
            "key": {"id": "MSG-RPL-DEV-1", "remoteJid": JID, "fromMe": true},
            "messageType": "conversation",
            "message": {"conversation": "Replied from the phone"},
            "messageTimestamp": TS_SECS,
            "contextInfo": text_quote("EXT-RPL-DEV-QUOTED-1", JID, "Quoted customer text")
        }
    });
    let first = h.deliver(event.clone()).await;
    assert_eq!(first["effect"], "device", "{first}");
    assert_eq!(first["situation"], "new", "{first}");
    let stored = h.stored_reply("MSG-RPL-DEV-1").expect("device reply row");
    assert_eq!(stored.scope, "conversation");
    assert_eq!(
        stored.quoted_external_id.as_deref(),
        Some("EXT-RPL-DEV-QUOTED-1")
    );
    assert_eq!(stored.author_kind, "contact");
    assert_eq!(stored.kind, "text");
    assert_eq!(stored.text, "Quoted customer text");
    assert_eq!(h.count("SELECT COUNT(*) FROM messages"), 1);
    assert_eq!(h.count("SELECT COUNT(*) FROM message_replies"), 1);

    let repeated = h.deliver(event).await;
    assert_eq!(repeated["effect"], "device", "{repeated}");
    assert_eq!(repeated["situation"], "duplicate", "{repeated}");
    assert_eq!(h.count("SELECT COUNT(*) FROM messages"), 1);
    assert_eq!(h.count("SELECT COUNT(*) FROM message_replies"), 1);
    assert_eq!(h.stored_reply("MSG-RPL-DEV-1"), Some(stored));
}

#[tokio::test(flavor = "multi_thread")]
async fn webhook_echo_of_own_send_with_reply_creates_no_citation() {
    let h = Harness::build("echo-text", Vec::new()).await;
    let received = h
        .deliver(text_event("MSG-RPL-CUSTOMER-1", "Hello from the customer"))
        .await;
    assert_eq!(received["situation"], "new", "{received}");
    let conversation_id = h
        .store
        .conversations()
        .list(h.org, None, poph_store::Page::with_limit(10))
        .expect("lists conversations")[0]
        .id
        .to_string();
    h.connection()
        .execute(
            "INSERT INTO outbox
                (id, org_id, conversation_id, turn_id, seq, kind, payload_json, state,
                 attempts, created_at, sent_at, external_message_id)
             VALUES ('out-rpl-echo-1', ?1, ?2, 'turn-rpl-echo-1', 0, 'text',
                 '{\"text\":\"echo text\"}', 'sent', 1, ?3, ?3, 'EVO-RPL-ECHO-1')",
            rusqlite::params![h.org.to_string(), conversation_id, TS_SECS * 1000],
        )
        .expect("seeds the confirmed outbox item");
    let event = json!({
        "event": "messages.upsert",
        "instance": "loja",
        "data": {
            "key": {"id": "EVO-RPL-ECHO-1", "remoteJid": JID, "fromMe": true},
            "messageType": "conversation",
            "message": {"conversation": "echo text"},
            "messageTimestamp": TS_SECS,
            "contextInfo": text_quote("EXT-RPL-ECHO-QUOTED-1", JID, "Echoed quote")
        }
    });
    let echo = h.deliver(event).await;
    assert_eq!(echo["effect"], "echo", "{echo}");
    assert_eq!(h.count("SELECT COUNT(*) FROM messages"), 1);
    assert_eq!(h.count("SELECT COUNT(*) FROM message_replies"), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn webhook_linked_reply_to_agent_message_uses_agent_author() {
    let h = Harness::build("linked-agent", Vec::new()).await;
    let received = h
        .deliver(text_event("MSG-RPL-CUST-AGENT-1", "Hello agent"))
        .await;
    assert_eq!(received["situation"], "new", "{received}");
    let conversation = h
        .store
        .conversations()
        .list(h.org, None, poph_store::Page::with_limit(10))
        .expect("lists conversations")[0]
        .clone();
    let agent_message = h
        .store
        .messages()
        .write(
            h.org,
            NewMessage {
                conversation_id: conversation.id,
                direction: Direction::Outbound,
                role: Role::Assistant,
                origin: Origin::Agent,
                author_name: None,
                text: "Agent answer".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: None,
            },
        )
        .expect("writes the agent message");
    h.connection()
        .execute(
            "INSERT INTO message_channel_refs
                (org_id, integration_id, chat_key, chat_alias, external_id, conversation_id,
                 message_id, remote_jid, from_me, participant, part_seq, created_at)
             VALUES (?1, ?2, ?3, NULL, 'EXT-RPL-AGENT-1', ?4, ?5, NULL, 0, NULL, 0, ?6)",
            rusqlite::params![
                h.org.to_string(),
                h.integration.to_string(),
                PHONE,
                conversation.id.to_string(),
                agent_message.id.to_string(),
                TS_SECS * 1000
            ],
        )
        .expect("seeds the agent channel reference");
    let reply = h
        .deliver(reply_event(
            "MSG-RPL-AGENT-REPLY-1",
            "Thanks for the answer",
            "EXT-RPL-AGENT-1",
            "Forged agent text",
        ))
        .await;
    assert_eq!(reply["situation"], "new", "{reply}");
    let stored = h
        .stored_reply("MSG-RPL-AGENT-REPLY-1")
        .expect("agent linked reply row");
    assert_eq!(stored.quoted_message_id, Some(agent_message.id.to_string()));
    assert_eq!(stored.scope, "conversation");
    assert_eq!(stored.author_kind, "agent");
    assert_eq!(stored.author_id, Some(h.agent.to_string()));
    assert_eq!(
        stored.author_name.as_deref(),
        Some("Attendant linked-agent")
    );
    assert_eq!(stored.kind, "text");
    assert_eq!(stored.text, "Agent answer");
}
