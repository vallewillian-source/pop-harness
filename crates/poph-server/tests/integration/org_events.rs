use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use axum::body::Bytes;
use axum::http::{HeaderMap, StatusCode, header};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use futures::{Stream, StreamExt};
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use poph_server::ServerState;
use poph_store::{
    Agent, AvatarAges, AvatarChange, AvatarImage, AvatarKey, AvatarSource, Conversation,
    ConversationVisibility, Direction, EVENT_CONVERSATION_AVATAR, FilterConversations,
    IntegrationAgentChange, IntegrationOwner, NewAdapterMessage, NewAdapterTurn, NewAgent,
    NewChannelInboxItem, NewConversation, NewDepartment, NewDeviceMessage, NewInboxItemWithMessage,
    NewInternalConversation, NewMessage, NewOrg, NewOrgEvent, NewOutboxItem, Origin, Page,
    ParticipantRemoval, Role, SiteOutcome, SiteReply, SiteSubmission, SiteTurnKey, Store,
};
use poph_types::config::{AuthLevel, AuthMode, ExternalAuthConfig};
use poph_types::{AgentId, DepartmentId, HarnessConfig, IntegrationId, MessageId, OrgId};
use rand_core::OsRng;
use reqwest::Client;
use ring::signature::KeyPair as _;
use serde_json::{Value, json};
use tokio::sync::oneshot;

const ISSUER: &str = "https://auth.example.test";
const AUDIENCE: &str = "test-harness";
const TENANT_A: &str = "tenant-a";
const TENANT_B: &str = "tenant-b";

fn hash_argon2(value: &str) -> String {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(value.as_bytes(), &salt)
        .expect("argon2 hash")
        .to_string()
}

struct Signer {
    key: EncodingKey,
    kid: String,
    public: String,
}

impl Signer {
    fn new(kid: &str) -> Self {
        let random = ring::rand::SystemRandom::new();
        let document = ring::signature::Ed25519KeyPair::generate_pkcs8(&random).expect("keypair");
        let pair =
            ring::signature::Ed25519KeyPair::from_pkcs8(document.as_ref()).expect("ed25519 pair");
        Self {
            key: EncodingKey::from_ed_der(document.as_ref()),
            kid: kid.to_owned(),
            public: URL_SAFE_NO_PAD.encode(pair.public_key().as_ref()),
        }
    }

    fn jwks_document(&self) -> Vec<u8> {
        serde_json::to_vec(&json!({
            "keys": [{
                "kty": "OKP",
                "crv": "Ed25519",
                "alg": "EdDSA",
                "kid": self.kid,
                "x": self.public,
            }]
        }))
        .expect("jwks")
    }

    fn token(&self, subject: &str, tenant: &str, roles: &[&str]) -> String {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_secs() as i64;
        let claims = json!({
            "iss": ISSUER,
            "aud": [AUDIENCE],
            "sub": subject,
            "org_id": tenant,
            "roles": roles,
            "scope": [],
            "sid": "sid_01",
            "amr": ["pwd"],
            "jti": "jti_01",
            "iat": now,
            "nbf": now - 30,
            "exp": now + 300,
        });
        let mut header = Header::new(Algorithm::EdDSA);
        header.kid = Some(self.kid.clone());
        encode(&header, &claims, &self.key).expect("token")
    }
}

fn external_config(jwks_file: PathBuf) -> ExternalAuthConfig {
    ExternalAuthConfig {
        issuer: ISSUER.to_owned(),
        audience: AUDIENCE.to_owned(),
        jwks_file: Some(jwks_file),
        clock_skew_seconds: 60,
        levels: BTreeMap::from([
            ("viewer".to_owned(), AuthLevel::Read),
            ("operator".to_owned(), AuthLevel::Write),
            ("manager".to_owned(), AuthLevel::Write),
            ("admin".to_owned(), AuthLevel::Admin),
        ]),
        ..ExternalAuthConfig::default()
    }
}

struct Scenario {
    dir: PathBuf,
    store: Arc<Store>,
    config: HarnessConfig,
    signer: Signer,
}

impl Scenario {
    fn new(label: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("poph-org-events-{label}-{}", OrgId::generate()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("data")).expect("data folder");
        let signer = Signer::new("key-1");
        let jwks = dir.join("jwks.json");
        fs::write(&jwks, signer.jwks_document()).expect("jwks file");
        let mut config = HarnessConfig::default();
        config.data.directory = dir.join("data");
        config.auth.mode = AuthMode::TokenAndExternal;
        config.auth.external = external_config(jwks);
        config.validate().expect("valid configuration");
        let store = Store::open(&config).expect("opens the database");
        Self {
            dir,
            store: Arc::new(store),
            config,
            signer,
        }
    }

    fn state(&self) -> ServerState {
        ServerState::new(Arc::clone(&self.store), self.config.clone()).expect("server state")
    }

    fn org(&self, slug: &str, tenant: Option<&str>) -> OrgId {
        self.store
            .orgs()
            .create_with_external_tenant(
                NewOrg {
                    name: format!("Org {slug}"),
                    slug: slug.to_owned(),
                    config_json: String::new(),
                },
                tenant.map(str::to_owned),
            )
            .expect("creates the org")
            .id
    }

    fn token(&self, org: OrgId, label: &str) -> String {
        let secret = format!("secret-{label}");
        let hash = hash_argon2(&secret);
        let created = self
            .store
            .tokens()
            .create(Some(org), label, &hash)
            .expect("creates the token");
        format!("poph_{}_{secret}", created.id)
    }

    fn external(&self, tenant: &str, subject: &str, roles: &[&str]) -> String {
        self.signer.token(subject, tenant, roles)
    }

    fn agent(&self, org: OrgId, slug: &str) -> Agent {
        self.store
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
    }

    fn department(&self, org: OrgId, name: &str) -> DepartmentId {
        self.store
            .departments()
            .create(
                org,
                NewDepartment {
                    name: name.to_owned(),
                    description: String::new(),
                },
            )
            .expect("creates the department")
            .id
    }

    fn conversation(
        &self,
        org: OrgId,
        agent: AgentId,
        peer: &str,
        department: Option<DepartmentId>,
    ) -> Conversation {
        self.store
            .conversations()
            .create(
                org,
                NewConversation {
                    agent_id: agent,
                    integration_id: None,
                    channel: "whatsapp".to_owned(),
                    external_peer: Some(peer.to_owned()),
                    target_department: department,
                },
            )
            .expect("creates the conversation")
    }

    fn member(&self, org: OrgId, department: DepartmentId, actor: &str) {
        let conn = rusqlite::Connection::open(self.store.harness_path()).expect("opens the file");
        conn.execute(
            "INSERT INTO department_memberships (org_id, department_id, actor_id)
             VALUES (?1, ?2, ?3)",
            rusqlite::params![org.to_string(), department.to_string(), actor],
        )
        .expect("adds the member");
    }

    fn integration(&self, org: OrgId, agent: AgentId) -> IntegrationId {
        self.store
            .create_integration(org, agent, "whatsapp".to_owned(), "active".to_owned())
            .expect("creates the integration")
            .id
            .parse()
            .expect("integration id")
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

async fn serve(state: ServerState) -> (String, oneshot::Sender<()>) {
    let app = poph_server::router(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("ephemeral port");
    let address = format!("http://{}", listener.local_addr().expect("address"));
    let (disable, signal) = oneshot::channel();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async {
                let _ = signal.await;
            })
            .await;
    });
    (address, disable)
}

struct SseClient {
    stream: Pin<Box<dyn Stream<Item = reqwest::Result<Bytes>> + Send>>,
    buffer: Vec<u8>,
    cursor: u64,
}

impl SseClient {
    fn new(response: reqwest::Response) -> Self {
        let cursor = response
            .headers()
            .get("x-org-events-cursor")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<u64>().ok())
            .expect("the response carries the starting cursor header");
        Self {
            stream: Box::pin(response.bytes_stream()),
            buffer: Vec::new(),
            cursor,
        }
    }

    async fn next_event(&mut self) -> Value {
        loop {
            if let Some(end) = self.buffer.windows(2).position(|pair| pair == b"\n\n") {
                let frame =
                    String::from_utf8(self.buffer.drain(..end + 2).collect()).expect("event utf8");
                let Some(data) = frame.lines().find_map(|line| line.strip_prefix("data: ")) else {
                    continue;
                };
                let item: Value = serde_json::from_str(data).expect("event JSON");
                assert!(
                    frame
                        .lines()
                        .any(|line| line == format!("id: {}", item["seq"])),
                    "the frame carries the sequence as its id: {frame}"
                );
                return item;
            }
            let chunk = self
                .stream
                .next()
                .await
                .expect("stream still open")
                .expect("stream data");
            self.buffer.extend_from_slice(&chunk);
        }
    }

    async fn event_within(&mut self, limit: Duration) -> Option<Value> {
        tokio::time::timeout(limit, self.next_event()).await.ok()
    }
}

async fn connect(
    base: &str,
    token: &str,
    org: OrgId,
    after: Option<u64>,
    last_event_id: Option<u64>,
) -> SseClient {
    let mut url = format!("{base}/admin/v1/orgs/{org}/events");
    if let Some(after) = after {
        url.push_str(&format!("?after={after}"));
    }
    connect_url(&url, token, last_event_id).await
}

async fn connect_from(
    base: &str,
    token: &str,
    org: OrgId,
    from: Option<&str>,
    last_event_id: Option<u64>,
) -> SseClient {
    let mut url = format!("{base}/admin/v1/orgs/{org}/events");
    if let Some(from) = from {
        url.push_str(&format!("?from={from}"));
    }
    connect_url(&url, token, last_event_id).await
}

async fn connect_url(url: &str, token: &str, last_event_id: Option<u64>) -> SseClient {
    let mut call = Client::new().get(url).bearer_auth(token);
    if let Some(id) = last_event_id {
        call = call.header("Last-Event-ID", id.to_string());
    }
    let response = call.send().await.expect("opens the stream");
    let status = response.status();
    if status != StatusCode::OK {
        let body = response.text().await.unwrap_or_default();
        panic!("the stream answered {status}: {body}");
    }
    assert_headers(response.headers());
    SseClient::new(response)
}

fn assert_headers(headers: &HeaderMap) {
    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .expect("content type");
    assert!(
        content_type.starts_with("text/event-stream"),
        "unexpected content type: {content_type}"
    );
    assert_eq!(
        headers
            .get(header::CACHE_CONTROL)
            .and_then(|value| value.to_str().ok()),
        Some("no-store")
    );
    assert_eq!(
        headers
            .get("x-accel-buffering")
            .and_then(|value| value.to_str().ok()),
        Some("no")
    );
}

fn read_conversation(scenario: &Scenario, org: OrgId, conversation: Conversation, actor: &str) {
    scenario
        .store
        .conversations()
        .mark_read(org, conversation.id, actor.to_owned(), None)
        .expect("marks the conversation as read");
}

fn kinds(events: &[Value]) -> Vec<String> {
    events
        .iter()
        .map(|event| event["kind"].as_str().expect("event kind").to_owned())
        .collect()
}

#[tokio::test]
async fn streams_sequential_ids_and_resumes_without_duplicates() {
    let c = Scenario::new("stream");
    let org = c.org("a", None);
    let token = c.token(org, "inbox");
    let agent = c.agent(org, "bia");
    let conversation = c.conversation(org, agent.id, "5511", None);

    read_conversation(&c, org, conversation.clone(), "user:ana");
    c.store
        .conversations()
        .takeover_audited(org, conversation.id, "user:ana".to_owned())
        .expect("takes the conversation");

    let (base, disable) = serve(c.state()).await;
    let mut feed = connect(&base, &token, org, None, None).await;
    let mut received = Vec::new();
    for _ in 0..3 {
        received.push(feed.next_event().await);
    }
    assert_eq!(
        kinds(&received),
        ["read.updated", "conversation.updated", "assignment.changed"]
    );
    let sequences: Vec<u64> = received
        .iter()
        .map(|event| event["seq"].as_u64().expect("sequence"))
        .collect();
    assert!(
        sequences.windows(2).all(|pair| pair[0] < pair[1]),
        "the identifiers are sequential: {sequences:?}"
    );
    for event in &received {
        assert_eq!(event["org_id"], org.to_string());
        assert_eq!(event["conversation_id"], conversation.id.to_string());
        assert!(event["payload"].is_object());
    }

    read_conversation(&c, org, conversation.clone(), "user:bia");
    let live = feed.next_event().await;
    let live_seq = live["seq"].as_u64().expect("sequence");
    assert_eq!(live["kind"], "read.updated");
    assert!(live_seq > *sequences.last().expect("last sequence"));

    let mut replayed = connect(&base, &token, org, Some(live_seq), None).await;
    assert!(
        replayed
            .event_within(Duration::from_millis(700))
            .await
            .is_none(),
        "the query cursor skips the delivered event"
    );
    read_conversation(&c, org, conversation.clone(), "user:caio");
    let resumed = replayed.next_event().await;
    assert_eq!(resumed["kind"], "read.updated");
    assert!(resumed["seq"].as_u64().expect("sequence") > live_seq);

    drop(feed);
    let resumed_seq = resumed["seq"].as_u64().expect("sequence");
    let mut reopened = connect(&base, &token, org, None, Some(live_seq)).await;
    let header_replay = reopened.next_event().await;
    assert_eq!(
        header_replay, resumed,
        "Last-Event-ID delivers the event the client had not confirmed"
    );
    drop(reopened);

    let mut quiet = connect(&base, &token, org, None, Some(resumed_seq)).await;
    assert!(
        quiet
            .event_within(Duration::from_millis(700))
            .await
            .is_none(),
        "the header cursor never repeats a delivered event"
    );
    read_conversation(&c, org, conversation.clone(), "user:duda");
    let after_header = quiet.next_event().await;
    assert!(after_header["seq"].as_u64().expect("sequence") > resumed_seq);
    drop(quiet);
    let _ = disable.send(());
}

#[tokio::test]
async fn feed_is_scoped_to_the_org_in_the_path() {
    let c = Scenario::new("isolation");
    let org_a = c.org("a", None);
    let org_b = c.org("b", None);
    let token_a = c.token(org_a, "a");
    let agent_a = c.agent(org_a, "a");
    let agent_b = c.agent(org_b, "b");
    let conversation_a = c.conversation(org_a, agent_a.id, "5511", None);
    let conversation_b = c.conversation(org_b, agent_b.id, "5522", None);
    read_conversation(&c, org_a, conversation_a.clone(), "user:ana");
    read_conversation(&c, org_b, conversation_b.clone(), "user:ana");

    let (base, disable) = serve(c.state()).await;
    let mut feed = connect(&base, &token_a, org_a, None, None).await;
    let event = feed.next_event().await;
    assert_eq!(event["org_id"], org_a.to_string());
    assert_eq!(event["conversation_id"], conversation_a.id.to_string());
    assert!(
        feed.event_within(Duration::from_millis(700))
            .await
            .is_none(),
        "the feed never delivers an event of another org"
    );

    let response = Client::new()
        .get(format!("{base}/admin/v1/orgs/{org_b}/events"))
        .bearer_auth(&token_a)
        .send()
        .await
        .expect("request");
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let _ = disable.send(());
}

#[tokio::test]
async fn feed_filters_events_by_the_visibility_of_the_actor() {
    let c = Scenario::new("visibility");
    let org = c.org("a", Some(TENANT_A));
    let agent = c.agent(org, "bia");
    let first = c.department(org, "first");
    let second = c.department(org, "second");
    let in_first = c.conversation(org, agent.id, "5501", Some(first));
    let in_second = c.conversation(org, agent.id, "5502", Some(second));
    let assigned = c.conversation(org, agent.id, "5503", Some(second));
    c.member(org, first, "user:ana");
    c.store
        .conversations()
        .takeover_audited(org, assigned.id, "user:ana".to_owned())
        .expect("assigns the conversation to the operator");
    read_conversation(&c, org, in_first.clone(), "user:ana");
    read_conversation(&c, org, in_second.clone(), "user:ana");
    read_conversation(&c, org, assigned.clone(), "user:ana");

    let (base, disable) = serve(c.state()).await;
    let operator = c.external(TENANT_A, "ana", &["operator"]);
    let mut feed = connect(&base, &operator, org, None, None).await;
    let mut visible = Vec::new();
    for _ in 0..4 {
        visible.push(feed.next_event().await);
    }
    let conversations: Vec<String> = visible
        .iter()
        .map(|event| {
            event["conversation_id"]
                .as_str()
                .expect("conversation")
                .to_owned()
        })
        .collect();
    assert!(
        !conversations.contains(&in_second.id.to_string()),
        "another department is invisible: {conversations:?}"
    );
    assert!(conversations.contains(&in_first.id.to_string()));
    assert!(conversations.contains(&assigned.id.to_string()));
    assert!(
        feed.event_within(Duration::from_millis(700))
            .await
            .is_none()
    );

    let admin = c.external(TENANT_A, "bia", &["admin"]);
    let manager = c.external(TENANT_A, "caio", &["manager"]);
    for token in [&admin, &manager] {
        let mut wide = connect(&base, token.as_str(), org, None, None).await;
        let mut everything = Vec::new();
        for _ in 0..5 {
            everything.push(wide.next_event().await);
        }
        let all: Vec<String> = everything
            .iter()
            .map(|event| {
                event["conversation_id"]
                    .as_str()
                    .expect("conversation")
                    .to_owned()
            })
            .collect();
        assert!(all.contains(&in_first.id.to_string()));
        assert!(all.contains(&in_second.id.to_string()));
        assert!(all.contains(&assigned.id.to_string()));
        assert!(
            wide.event_within(Duration::from_millis(700))
                .await
                .is_none()
        );
    }
    let _ = disable.send(());
}

#[tokio::test]
async fn reaction_events_follow_conversation_visibility() {
    let c = Scenario::new("reactions");
    let org = c.org("a", Some(TENANT_A));
    let agent = c.agent(org, "bia");
    let integration = c.integration(org, agent.id);
    let first = c.department(org, "first");
    let second = c.department(org, "second");
    c.member(org, first, "user:ana");
    c.member(org, second, "user:zoe");

    let peer = "5511998887777";
    let event = json!({
        "integration": integration.to_string(),
        "external_id": "MSG-SSE-1",
        "peer": peer,
        "sender": null,
        "text": "hello",
        "attachments": [],
        "occurred_at": 1,
        "metadata": {
            "canal": "whatsapp",
            "remote_jid": "5511998887777@s.whatsapp.net",
            "from_me": false,
            "grupo": false,
            "instance": "loja",
        }
    });
    let received = c
        .store
        .inbox()
        .receive_from_channel(
            org,
            NewChannelInboxItem {
                integration_id: integration,
                channel: "whatsapp".to_owned(),
                external_id: "MSG-SSE-1".to_owned(),
                peer: peer.to_owned(),
                event_json: event.to_string(),
                text: "hello".to_owned(),
                attachments: Vec::new(),
                customer_name: None,
            },
        )
        .expect("seeds the inbound message");
    let conversation = received.message.conversation_id;
    let message = received.message.id;
    c.store
        .conversations()
        .transfer(org, conversation, Some(first), None, "{}".to_owned())
        .expect("moves the conversation to the first department");

    let mut after = 0u64;
    for stored in c
        .store
        .org_events()
        .list_visible_since(org, None, Some(0), 200)
        .expect("reads the stored events")
    {
        after = after.max(stored.seq);
    }

    let apply = |emoji: &str, ts: i64, envelope: &str| {
        c.store
            .reactions()
            .apply(
                org,
                poph_store::NewReaction {
                    integration_id: integration,
                    chat_key: peer,
                    chat_alias: None,
                    target_external_id: "MSG-SSE-1",
                    reactor_key: poph_store::REACTOR_KEY_ACCOUNT,
                    reactor_kind: poph_store::ReactorKind::Account,
                    reactor_alias: None,
                    reactor_name: None,
                    emoji,
                    source_ts_ms: ts,
                    source_ts_precision: poph_store::TimestampPrecision::Millisecond,
                    source_event_id: envelope,
                    operator_actor_id: None,
                    operator_name: None,
                    source: poph_store::ReactionSource::Webhook,
                    requested_at_ms: None,
                },
            )
            .expect("applies the reaction")
    };

    let (base, disable) = serve(c.state()).await;
    let operator = c.external(TENANT_A, "ana", &["operator"]);
    let foreign = c.external(TENANT_A, "zoe", &["operator"]);
    let mut ana_feed = connect(&base, &operator, org, Some(after), None).await;
    let mut zoe_feed = connect(&base, &foreign, org, Some(after), None).await;

    let applied = apply("👍", 1_700_000_000_000, "env-sse-1");
    assert!(applied.visible_changed);

    let mut reaction_event = None;
    for _ in 0..5 {
        let item = ana_feed
            .event_within(Duration::from_secs(5))
            .await
            .expect("the department operator receives the reaction event");
        if item["kind"] == "message.reactions" {
            reaction_event = Some(item);
            break;
        }
    }
    let reaction_event = reaction_event.expect("a message.reactions event for the operator");
    assert_eq!(reaction_event["conversation_id"], conversation.to_string());
    let payload = reaction_event["payload"]
        .as_object()
        .expect("the event payload");
    let keys: Vec<&str> = payload.keys().map(String::as_str).collect();
    assert_eq!(keys, vec!["conversation_id", "message_id", "revision"]);
    assert_eq!(payload["message_id"], message.to_string());
    assert_eq!(payload["revision"], 1);
    let payload_text = serde_json::to_string(&payload).expect("serializes the payload");
    assert!(
        !payload_text.contains("👍"),
        "no emoji in the payload: {payload_text}"
    );
    assert!(
        !payload_text.contains(peer),
        "no peer in the payload: {payload_text}"
    );
    assert!(
        !payload_text.contains('@'),
        "no address in the payload: {payload_text}"
    );

    assert!(
        zoe_feed
            .event_within(Duration::from_millis(1000))
            .await
            .is_none(),
        "the foreign department operator receives no reaction event"
    );

    c.store
        .conversations()
        .takeover_audited(org, conversation, "user:zoe".to_owned())
        .expect("assigns the conversation to the foreign operator");
    let applied = apply("❤️", 1_700_000_001_000, "env-sse-2");
    assert!(applied.visible_changed);

    let mut assigned_event = None;
    for _ in 0..6 {
        let item = zoe_feed
            .event_within(Duration::from_secs(5))
            .await
            .expect("the assignee receives the reaction events");
        if item["kind"] == "message.reactions" && item["payload"]["revision"] == 2 {
            assigned_event = Some(item);
            break;
        }
    }
    assert!(
        assigned_event.is_some(),
        "the assignee receives the revision 2 event"
    );

    let _ = disable.send(());
}

#[tokio::test]
async fn every_inbox_writer_publishes_its_events() {
    let c = Scenario::new("writers");
    let org = c.org("a", None);
    let token = c.token(org, "inbox");
    let agent = c.agent(org, "bia");
    let integration = c.integration(org, agent.id);

    let received = c
        .store
        .inbox()
        .receive_from_channel(
            org,
            NewChannelInboxItem {
                integration_id: integration,
                channel: "whatsapp".to_owned(),
                external_id: "channel-1".to_owned(),
                peer: "5511".to_owned(),
                event_json: "{}".to_owned(),
                text: "hello".to_owned(),
                attachments: Vec::new(),
                customer_name: None,
            },
        )
        .expect("receives the channel message");

    let (adapter, _) = c
        .store
        .adapter_chat()
        .create_or_resume(
            org,
            agent.id,
            "api".to_owned(),
            "adapter-ref".to_owned(),
            false,
        )
        .expect("creates the adapter conversation");
    c.store
        .adapter_chat()
        .submit_turn(
            org,
            adapter,
            NewAdapterTurn {
                idempotency_key: "adapter-key".to_owned(),
                text: "hello from the adapter".to_owned(),
                author_name: None,
                external_message_id: None,
            },
        )
        .expect("submits the adapter turn");

    let (site, _) = c
        .store
        .site_chat()
        .create(org, agent.id, "site-ref".to_owned())
        .expect("creates the site conversation");
    let submitted = c
        .store
        .site_chat()
        .submit(
            org,
            site,
            "site-key".to_owned(),
            "hello from the site".to_owned(),
        )
        .expect("submits the site message");
    let SiteSubmission::Accepted(_, turn) = submitted else {
        panic!("the site message is accepted");
    };
    let key = SiteTurnKey {
        org,
        conversation: site,
        turn,
    };
    let _ = c
        .store
        .site_chat()
        .claim(key)
        .expect("claims the site turn");
    c.store
        .site_chat()
        .finish(
            key,
            SiteOutcome::Success(SiteReply {
                text: "the reply".to_owned(),
                input_tokens: 1,
                output_tokens: 2,
            }),
        )
        .expect("finishes the site turn");

    let device = c
        .store
        .inbox()
        .receive_from_device(
            org,
            NewDeviceMessage {
                integration_id: integration,
                channel: "whatsapp".to_owned(),
                peer: "5512".to_owned(),
                external_id: "device-1".to_owned(),
                text: "from the phone".to_owned(),
                media: None,
                occurred_at: 1_795_177_000_000,
            },
        )
        .expect("receives the device message");

    let delivered = c.conversation(org, agent.id, "5513", None);
    c.store
        .inbox()
        .receive_with_message(
            org,
            NewInboxItemWithMessage {
                integration_id: integration,
                external_id: "delivery-1".to_owned(),
                event_json: "{}".to_owned(),
                conversation_id: delivered.id,
                message_id: MessageId::generate(),
                text: "from the delivery queue".to_owned(),
                attachments_json: "[]".to_owned(),
            },
        )
        .expect("receives the delivered message");

    c.store
        .adapter_chat()
        .write_message(
            org,
            adapter,
            NewAdapterMessage {
                text: "a direct adapter message".to_owned(),
                direction: Direction::Inbound,
                role: Role::User,
                origin: Origin::Human,
                author_name: Some("ana".to_owned()),
                external_message_id: None,
                idempotency_key: "adapter-direct".to_owned(),
            },
        )
        .expect("writes the adapter message");

    let agent_conversation = c.conversation(org, agent.id, "5515", None);
    let turn = c
        .store
        .turns()
        .start(org, agent_conversation.id, Some(agent.id))
        .expect("starts the turn");
    let (reply, _item) = c
        .store
        .messages()
        .write_with_output(
            org,
            NewMessage {
                conversation_id: agent_conversation.id,
                direction: Direction::Outbound,
                role: Role::Assistant,
                origin: Origin::Agent,
                author_name: None,
                text: "the answer".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: Some(turn.id),
            },
            NewOutboxItem {
                conversation_id: agent_conversation.id,
                turn_id: turn.id,
                seq: 0,
                kind: "text".to_owned(),
                content_json: json!({"text": "the answer"}).to_string(),
            },
        )
        .expect("writes the agent reply");

    let target = c.department(org, "transfer target");
    let transferred = c.conversation(org, agent.id, "5514", None);
    c.store
        .conversations()
        .transfer(
            org,
            transferred.id,
            Some(target),
            Some("user:ana".to_owned()),
            "{}".to_owned(),
        )
        .expect("transfers the conversation");

    let events = c
        .store
        .org_events()
        .list_since(org, None, 100)
        .expect("reads the events");
    for conversation in [
        received.message.conversation_id,
        adapter,
        site,
        device.conversation,
        delivered.id,
        agent_conversation.id,
    ] {
        assert!(
            events.iter().any(|event| {
                event.kind == poph_store::EVENT_MESSAGE_CREATED
                    && event.conversation_id == Some(conversation)
            }),
            "the writer publishes message.created for {conversation}"
        );
    }
    for conversation in [
        received.message.conversation_id,
        adapter,
        site,
        device.conversation,
        agent_conversation.id,
    ] {
        assert!(
            events.iter().any(|event| {
                event.kind == poph_store::EVENT_CONVERSATION_UPDATED
                    && event.conversation_id == Some(conversation)
            }),
            "the writer publishes conversation.updated for {conversation}"
        );
    }
    assert!(
        events
            .iter()
            .filter(|event| event.kind == poph_store::EVENT_MESSAGE_CREATED
                && event.conversation_id == Some(site))
            .count()
            >= 2,
        "the site writer publishes the customer message and the assistant reply"
    );
    let agent_messages: Vec<_> = events
        .iter()
        .filter(|event| {
            event.kind == poph_store::EVENT_MESSAGE_CREATED
                && event.conversation_id == Some(agent_conversation.id)
        })
        .collect();
    assert_eq!(
        agent_messages.len(),
        1,
        "the whatsapp agent reply publishes exactly one message.created"
    );
    assert_eq!(
        serde_json::from_str::<Value>(&agent_messages[0].payload).expect("reply payload")["message_id"],
        reply.id.to_string()
    );
    assert!(
        events.iter().any(|event| {
            event.kind == poph_store::EVENT_MESSAGE_CREATED
                && event.conversation_id == Some(adapter)
                && event.payload.contains("\"origin\":\"human\"")
        }),
        "the adapter writer keeps the origin of the direct message"
    );
    let transfer_events: Vec<_> = events
        .iter()
        .filter(|event| event.conversation_id == Some(transferred.id))
        .collect();
    let transfer_kinds: Vec<&str> = transfer_events
        .iter()
        .map(|event| event.kind.as_str())
        .collect();
    assert_eq!(
        transfer_kinds,
        vec![
            poph_store::EVENT_CONVERSATION_UPDATED,
            poph_store::EVENT_ASSIGNMENT_CHANGED
        ],
        "the transfer publishes conversation.updated and assignment.changed"
    );
    let changed: Value =
        serde_json::from_str(&transfer_events[1].payload).expect("transfer event payload");
    assert_eq!(changed["conversation_id"], transferred.id.to_string());
    assert_eq!(changed["status"], "transferred");
    assert!(changed["assignee_id"].is_null());
    assert!(changed["previous_assignee_id"].is_null());
    assert_eq!(changed["target_department_id"], target.to_string());
    assert_eq!(changed["actor_id"], "user:ana");

    let (base, disable) = serve(c.state()).await;
    let mut feed = connect(&base, &token, org, None, None).await;
    let first = feed.next_event().await;
    assert_eq!(first["org_id"], org.to_string());
    assert_eq!(first["kind"], "message.created");
    let _ = disable.send(());
}

#[tokio::test]
async fn conversation_avatar_events_follow_visibility_and_carry_no_contact_data() {
    let c = Scenario::new("avatar-events");
    let org = c.org("a", Some(TENANT_A));
    let agent = c.agent(org, "bia");
    let integration = c.integration(org, agent.id);
    let second_integration = c.integration(org, agent.id);
    let first = c.department(org, "first");
    let second = c.department(org, "second");
    let third = c.department(org, "third");
    c.member(org, first, "user:alice");
    c.member(org, second, "user:zoe");
    let peer = "5511000000100";
    let other_peer = "5511000000101";
    let make = |integration_id: IntegrationId, peer: &str, department: DepartmentId| {
        c.store
            .conversations()
            .create(
                org,
                NewConversation {
                    agent_id: agent.id,
                    integration_id: Some(integration_id),
                    channel: "whatsapp".to_owned(),
                    external_peer: Some(peer.to_owned()),
                    target_department: Some(department),
                },
            )
            .expect("creates the conversation")
    };
    let in_first = make(integration, peer, first);
    let in_second = make(integration, peer, second);
    let assigned_alice = make(integration, peer, third);
    c.store
        .conversations()
        .takeover_audited(org, assigned_alice.id, "user:alice".to_owned())
        .expect("assigns to alice");
    let other_peer_conversation = make(integration, other_peer, first);
    let second_integration_conversation = make(second_integration, peer, first);
    let other_org = c.org("b", Some(TENANT_B));
    let other_agent = c.agent(other_org, "caio");
    let other_integration = c.integration(other_org, other_agent.id);
    let foreign_conversation = c
        .store
        .conversations()
        .create(
            other_org,
            NewConversation {
                agent_id: other_agent.id,
                integration_id: Some(other_integration),
                channel: "whatsapp".to_owned(),
                external_peer: Some(peer.to_owned()),
                target_department: None,
            },
        )
        .expect("creates the foreign conversation");
    let now = c.store.now();
    let after = c
        .store
        .org_events()
        .list_since(org, None, 1000)
        .expect("reads the events")
        .last()
        .map(|event| event.seq)
        .unwrap_or(0);
    let (base, disable) = serve(c.state()).await;
    let alice = c.external(TENANT_A, "alice", &["operator"]);
    let zoe = c.external(TENANT_A, "zoe", &["operator"]);
    let foreign = c.external(TENANT_B, "bia", &["admin"]);
    let mut alice_feed = connect(&base, &alice, org, Some(after), None).await;
    let mut zoe_feed = connect(&base, &zoe, org, Some(after), None).await;

    let bytes = b"fictitious-avatar-bytes-ava05";
    let sha = poph_files::blob::sha256_hex(bytes);
    let version = sha[..16].to_owned();
    let image = AvatarImage {
        sha256: &sha,
        mime: "image/jpeg",
        size_bytes: bytes.len() as u64,
        width: 2,
        height: 2,
        source: AvatarSource::Stored,
    };
    let key = AvatarKey::contact(integration, peer);
    assert_eq!(
        c.store
            .avatars()
            .record_ready(org, &key, &image, AvatarAges::default(), now)
            .expect("records ready"),
        AvatarChange::Changed
    );

    let mut alice_events = Vec::new();
    for _ in 0..2 {
        alice_events.push(alice_feed.next_event().await);
    }
    let mut alice_ids: Vec<String> = alice_events
        .iter()
        .map(|event| {
            event["conversation_id"]
                .as_str()
                .expect("conversation")
                .to_owned()
        })
        .collect();
    alice_ids.sort();
    let mut expected_alice = vec![in_first.id.to_string(), assigned_alice.id.to_string()];
    expected_alice.sort();
    assert_eq!(alice_ids, expected_alice);
    for event in &alice_events {
        assert_eq!(event["kind"], "conversation.avatar");
        let payload = event["payload"].as_object().expect("payload object");
        let keys: Vec<&str> = payload.keys().map(String::as_str).collect();
        assert_eq!(keys, vec!["kind", "version"]);
        assert_eq!(payload["kind"], "contact");
        assert_eq!(payload["version"], version);
        let text = serde_json::to_string(event).expect("event json");
        for forbidden in [
            peer,
            other_peer,
            "@",
            "http",
            "pps.whatsapp.net",
            "Fixture",
            "5511",
        ] {
            assert!(
                !text.contains(forbidden),
                "event leaked {forbidden}: {text}"
            );
        }
    }
    assert!(
        alice_feed
            .event_within(Duration::from_millis(700))
            .await
            .is_none(),
        "alice receives no invisible event"
    );

    let zoe_event = zoe_feed.next_event().await;
    assert_eq!(zoe_event["kind"], "conversation.avatar");
    assert_eq!(zoe_event["conversation_id"], in_second.id.to_string());
    assert_eq!(
        zoe_event["payload"],
        json!({"kind": "contact", "version": version})
    );
    assert!(
        zoe_feed
            .event_within(Duration::from_millis(700))
            .await
            .is_none(),
        "zoe receives no invisible event"
    );

    let response = Client::new()
        .get(format!("{base}/admin/v1/orgs/{org}/events"))
        .bearer_auth(&foreign)
        .send()
        .await
        .expect("foreign stream");
    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    let all = c
        .store
        .org_events()
        .list_since(org, None, 1000)
        .expect("reads the events");
    let mut ids: Vec<String> = all
        .iter()
        .filter(|event| event.kind == EVENT_CONVERSATION_AVATAR)
        .map(|event| event.conversation_id.expect("conversation").to_string())
        .collect();
    ids.sort();
    let mut expected_all = vec![
        in_first.id.to_string(),
        in_second.id.to_string(),
        assigned_alice.id.to_string(),
    ];
    expected_all.sort();
    assert_eq!(ids, expected_all);
    assert!(!ids.contains(&other_peer_conversation.id.to_string()));
    assert!(!ids.contains(&second_integration_conversation.id.to_string()));
    assert!(!ids.contains(&foreign_conversation.id.to_string()));
    assert!(
        c.store
            .org_events()
            .list_since(other_org, None, 1000)
            .expect("reads the foreign events")
            .iter()
            .all(|event| event.kind != EVENT_CONVERSATION_AVATAR)
    );

    let second_sha = poph_files::blob::sha256_hex(b"other-integration-avatar");
    let second_version = second_sha[..16].to_owned();
    let second_image = AvatarImage {
        sha256: &second_sha,
        mime: "image/png",
        size_bytes: 10,
        width: 1,
        height: 1,
        source: AvatarSource::Stored,
    };
    c.store
        .avatars()
        .record_ready(
            org,
            &AvatarKey::contact(second_integration, peer),
            &second_image,
            AvatarAges::default(),
            now + 1,
        )
        .expect("records the second integration");
    let all = c
        .store
        .org_events()
        .list_since(org, None, 1000)
        .expect("reads the events");
    let latest: Vec<_> = all
        .iter()
        .filter(|event| {
            event.kind == EVENT_CONVERSATION_AVATAR && event.payload.contains(&second_version)
        })
        .collect();
    assert_eq!(latest.len(), 1);
    assert_eq!(
        latest[0].conversation_id,
        Some(second_integration_conversation.id)
    );

    let before_account = c
        .store
        .org_events()
        .list_since(org, None, 1000)
        .expect("reads the events")
        .last()
        .map(|event| event.seq)
        .unwrap_or(0);
    let account_sha = poph_files::blob::sha256_hex(b"account-avatar-bytes");
    let account_image = AvatarImage {
        sha256: &account_sha,
        mime: "image/jpeg",
        size_bytes: 10,
        width: 1,
        height: 1,
        source: AvatarSource::Stored,
    };
    c.store
        .avatars()
        .record_ready(
            org,
            &AvatarKey::account(integration, "5511000000001"),
            &account_image,
            AvatarAges::default(),
            now + 2,
        )
        .expect("records the account");
    assert_eq!(
        c.store
            .org_events()
            .list_since(org, Some(before_account), 1000)
            .expect("reads the events")
            .len(),
        0
    );

    let after_absent = c
        .store
        .org_events()
        .list_since(org, None, 1000)
        .expect("reads the events")
        .last()
        .map(|event| event.seq)
        .unwrap_or(0);
    let mut alice_absent = connect(&base, &alice, org, Some(after_absent), None).await;
    assert_eq!(
        c.store
            .avatars()
            .record_absent(org, &key, AvatarAges::default(), now + 3)
            .expect("records absent"),
        AvatarChange::Changed
    );
    let mut absent_events = Vec::new();
    for _ in 0..2 {
        absent_events.push(alice_absent.next_event().await);
    }
    for event in absent_events {
        assert_eq!(event["kind"], "conversation.avatar");
        assert_eq!(
            event["payload"],
            json!({"kind": "contact", "version": null})
        );
    }
    assert!(
        alice_absent
            .event_within(Duration::from_millis(700))
            .await
            .is_none()
    );
    let _ = disable.send(());
}

#[tokio::test]
async fn personal_member_line_events_reach_only_the_personal_owner() {
    let c = Scenario::new("member-visibility");
    let org = c.org("a", Some(TENANT_A));
    let channel = c
        .store
        .create_org_integration(
            org,
            IntegrationOwner::Member("user:alice".to_owned()),
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({}),
            None,
        )
        .expect("creates the member-owned channel");
    let integration: IntegrationId = channel.id.parse().expect("integration id");
    let received = c
        .store
        .inbox()
        .receive_from_channel(
            org,
            NewChannelInboxItem {
                integration_id: integration,
                channel: "whatsapp".to_owned(),
                external_id: "MSG-MEMBER-1".to_owned(),
                peer: "5511999990001".to_owned(),
                event_json: "{}".to_owned(),
                text: "hello".to_owned(),
                attachments: Vec::new(),
                customer_name: None,
            },
        )
        .expect("receives the inbound message");
    let conversation = received.message.conversation_id;
    let conn = rusqlite::Connection::open(c.store.harness_path()).expect("opens the database");
    conn.execute_batch("PRAGMA busy_timeout = 5000;")
        .expect("sets the busy timeout");
    conn.execute(
        "UPDATE conversations SET assignee_id = 'user:bob', assigned_at = 1 WHERE id = ?1",
        rusqlite::params![conversation.to_string()],
    )
    .expect("reassigns to another operator");
    let (base, disable) = serve(c.state()).await;
    let alice = c.external(TENANT_A, "alice", &["operator"]);
    let bob = c.external(TENANT_A, "bob", &["operator"]);
    let carol = c.external(TENANT_A, "carol", &["operator"]);
    let admin = c.external(TENANT_A, "admin", &["admin"]);
    let manager = c.external(TENANT_A, "manager", &["manager"]);
    let org_token = c.token(org, "org");
    let mut alice_feed = connect(&base, &alice, org, None, None).await;
    let mut events = Vec::new();
    let mut contacts = 0;
    while events.len() < 2 || contacts < 1 {
        let event = alice_feed
            .event_within(Duration::from_secs(5))
            .await
            .expect("the personal owner receives the member-line events");
        if event["kind"] == poph_store::EVENT_CONTACTS_CHANGED {
            contacts += 1;
            continue;
        }
        events.push(event);
    }
    assert_eq!(
        contacts, 1,
        "contacts.changed of a member line reaches only the owner"
    );
    assert!(
        events
            .iter()
            .all(|event| event["conversation_id"] == conversation.to_string()),
        "member-line events of the conversation: {events:?}"
    );
    assert_eq!(kinds(&events), ["message.created", "conversation.updated"]);
    assert!(
        alice_feed
            .event_within(Duration::from_millis(700))
            .await
            .is_none()
    );
    for (label, token) in [
        ("bob", &bob),
        ("carol", &carol),
        ("admin", &admin),
        ("manager", &manager),
        ("org token", &org_token),
    ] {
        let mut feed = connect(&base, token.as_str(), org, None, None).await;
        assert!(
            feed.event_within(Duration::from_millis(700))
                .await
                .is_none(),
            "the personal member-line events do not reach {label}"
        );
    }
    let _ = disable.send(());
}

#[tokio::test]
async fn transfer_to_another_department_reaches_the_previous_assignee_only() {
    let c = Scenario::new("transfer-visibility-loss");
    let org = c.org("a", Some(TENANT_A));
    let agent = c.agent(org, "bia");
    let first = c.department(org, "first");
    let second = c.department(org, "second");
    c.member(org, first, "user:bia");
    let conversation = c.conversation(org, agent.id, "5511", Some(first));
    c.store
        .conversations()
        .takeover_audited(org, conversation.id, "user:bia".to_owned())
        .expect("takes the conversation");
    let filter = FilterConversations {
        visibility: Some(ConversationVisibility {
            actor_id: "user:bia".to_owned(),
            departments: vec![first],
        }),
        ..FilterConversations::default()
    };
    let visible_before = c
        .store
        .conversations()
        .list_filter(org, &filter, Page::with_limit(50))
        .expect("lists the conversations");
    assert_eq!(visible_before.len(), 1);
    let after = c
        .store
        .org_events()
        .list_since(org, None, 1000)
        .expect("reads the events")
        .last()
        .map(|event| event.seq)
        .unwrap_or(0);
    let (base, disable) = serve(c.state()).await;
    let bia = c.external(TENANT_A, "bia", &["operator"]);
    let caio = c.external(TENANT_A, "caio", &["operator"]);
    let mut bia_feed = connect(&base, &bia, org, Some(after), None).await;
    let mut caio_feed = connect(&base, &caio, org, Some(after), None).await;
    c.store
        .conversations()
        .transfer(
            org,
            conversation.id,
            Some(second),
            Some("user:manager".to_owned()),
            "{}".to_owned(),
        )
        .expect("transfers the conversation");
    let mut events = Vec::new();
    for _ in 0..2 {
        events.push(
            bia_feed
                .event_within(Duration::from_secs(5))
                .await
                .expect("the previous assignee receives the transfer events"),
        );
    }
    assert_eq!(
        kinds(&events),
        ["conversation.updated", "assignment.changed"]
    );
    for event in &events {
        assert_eq!(event["conversation_id"], conversation.id.to_string());
        assert_eq!(event["payload"]["target_department_id"], second.to_string());
        assert_eq!(
            event["payload"]["previous_target_department_id"],
            first.to_string()
        );
    }
    assert_eq!(events[1]["payload"]["previous_assignee_id"], "user:bia");
    assert!(events[1]["payload"]["assignee_id"].is_null());
    assert!(
        caio_feed
            .event_within(Duration::from_millis(700))
            .await
            .is_none(),
        "an unrelated operator receives nothing"
    );
    assert!(
        bia_feed
            .event_within(Duration::from_millis(700))
            .await
            .is_none(),
        "the previous assignee and department member receives nothing else"
    );
    let visible_after = c
        .store
        .conversations()
        .list_filter(org, &filter, Page::with_limit(50))
        .expect("lists the conversations");
    assert!(
        visible_after.is_empty(),
        "the previous assignee no longer sees the conversation"
    );
    let _ = disable.send(());
}

#[tokio::test]
async fn transfer_to_another_department_reaches_previous_department_members() {
    let c = Scenario::new("transfer-department-members");
    let org = c.org("a", Some(TENANT_A));
    let agent = c.agent(org, "bia");
    let first = c.department(org, "first");
    let second = c.department(org, "second");
    let third = c.department(org, "third");
    c.member(org, first, "user:ana");
    c.member(org, second, "user:diego");
    c.member(org, third, "user:caio");
    let conversation = c.conversation(org, agent.id, "5512", Some(first));
    c.store
        .conversations()
        .assign_audited(
            org,
            conversation.id,
            Some("user:bia".to_owned()),
            "user:manager".to_owned(),
        )
        .expect("assigns the conversation");
    let after = c
        .store
        .org_events()
        .list_since(org, None, 1000)
        .expect("reads the events")
        .last()
        .map(|event| event.seq)
        .unwrap_or(0);
    let (base, disable) = serve(c.state()).await;
    let ana = c.external(TENANT_A, "ana", &["operator"]);
    let caio = c.external(TENANT_A, "caio", &["operator"]);
    let bia = c.external(TENANT_A, "bia", &["operator"]);
    let manager = c.external(TENANT_A, "manager", &["manager"]);
    let mut ana_feed = connect(&base, &ana, org, Some(after), None).await;
    let mut caio_feed = connect(&base, &caio, org, Some(after), None).await;
    let mut bia_feed = connect(&base, &bia, org, Some(after), None).await;
    let mut manager_feed = connect(&base, &manager, org, Some(after), None).await;
    c.store
        .conversations()
        .transfer(
            org,
            conversation.id,
            Some(second),
            Some("user:manager".to_owned()),
            "{}".to_owned(),
        )
        .expect("transfers the conversation");
    let mut ana_events = Vec::new();
    for _ in 0..2 {
        ana_events.push(
            ana_feed
                .event_within(Duration::from_secs(5))
                .await
                .expect("the previous department member receives the transfer events"),
        );
    }
    assert_eq!(
        kinds(&ana_events),
        ["conversation.updated", "assignment.changed"]
    );
    for event in &ana_events {
        assert_eq!(event["conversation_id"], conversation.id.to_string());
        assert_eq!(
            event["payload"]["previous_target_department_id"],
            first.to_string()
        );
        assert_eq!(event["payload"]["target_department_id"], second.to_string());
    }
    let bia_event = bia_feed
        .event_within(Duration::from_secs(5))
        .await
        .expect("the previous assignee receives the removal event");
    assert_eq!(bia_event["kind"], "assignment.changed");
    assert_eq!(bia_event["conversation_id"], conversation.id.to_string());
    assert_eq!(bia_event["payload"]["previous_assignee_id"], "user:bia");
    assert_eq!(
        bia_event["payload"]["target_department_id"],
        second.to_string()
    );
    let mut manager_events = Vec::new();
    for _ in 0..2 {
        manager_events.push(
            manager_feed
                .event_within(Duration::from_secs(5))
                .await
                .expect("the manager receives the transfer events"),
        );
    }
    assert_eq!(
        kinds(&manager_events),
        ["conversation.updated", "assignment.changed"]
    );
    assert!(
        caio_feed
            .event_within(Duration::from_millis(700))
            .await
            .is_none(),
        "an operator in another department receives nothing"
    );
    c.store
        .org_events()
        .record(
            org,
            NewOrgEvent {
                conversation_id: Some(conversation.id),
                kind: "message.created",
                payload: json!({
                    "conversation_id": conversation.id.to_string(),
                    "message_id": "message-1",
                    "direction": "in",
                    "role": "customer",
                    "origin": "customer",
                    "author_id": null,
                })
                .to_string(),
            },
        )
        .expect("records a message event");
    let manager_message = manager_feed
        .event_within(Duration::from_secs(5))
        .await
        .expect("the manager receives the message event");
    assert_eq!(manager_message["kind"], "message.created");
    assert!(
        ana_feed
            .event_within(Duration::from_millis(700))
            .await
            .is_none(),
        "the previous department member receives no message event"
    );
    assert!(
        bia_feed
            .event_within(Duration::from_millis(700))
            .await
            .is_none(),
        "the previous assignee receives no message event"
    );
    assert!(
        caio_feed
            .event_within(Duration::from_millis(700))
            .await
            .is_none(),
        "the unrelated operator receives no message event"
    );
    let _ = disable.send(());
}

#[tokio::test]
async fn internal_removal_and_leave_reach_the_actor_who_left() {
    let c = Scenario::new("internal-visibility-loss");
    let org = c.org("a", Some(TENANT_A));
    let participants = vec!["user:bob".to_owned(), "user:carol".to_owned()];
    let group = c
        .store
        .internal_chat()
        .create(
            org,
            NewInternalConversation {
                title: Some("Team"),
                created_by: "user:alice",
                participant_ids: &participants,
            },
        )
        .expect("creates the internal group");
    let conversation = group.id;
    let after = c
        .store
        .org_events()
        .list_since(org, None, 1000)
        .expect("reads the events")
        .last()
        .map(|event| event.seq)
        .unwrap_or(0);
    let (base, disable) = serve(c.state()).await;
    let bob = c.external(TENANT_A, "bob", &["operator"]);
    let carol = c.external(TENANT_A, "carol", &["operator"]);
    let dave = c.external(TENANT_A, "dave", &["operator"]);
    let mut bob_feed = connect(&base, &bob, org, Some(after), None).await;
    let mut carol_feed = connect(&base, &carol, org, Some(after), None).await;
    let mut dave_feed = connect(&base, &dave, org, Some(after), None).await;

    let removal = c
        .store
        .internal_chat()
        .remove_participant(org, conversation, "user:alice", false, "user:carol")
        .expect("removes the participant");
    assert_eq!(removal, ParticipantRemoval::Removed);
    let removed = carol_feed
        .event_within(Duration::from_secs(5))
        .await
        .expect("the removed participant receives the removal event");
    assert_eq!(removed["kind"], "conversation.updated");
    assert_eq!(removed["conversation_id"], conversation.to_string());
    assert_eq!(removed["payload"]["channel"], "internal");
    assert_eq!(removed["payload"]["actor_id"], "user:alice");
    assert_eq!(removed["payload"]["removed_id"], "user:carol");
    let remaining = bob_feed
        .event_within(Duration::from_secs(5))
        .await
        .expect("a remaining participant receives the removal event");
    assert_eq!(remaining["payload"]["removed_id"], "user:carol");
    assert!(
        dave_feed
            .event_within(Duration::from_millis(700))
            .await
            .is_none(),
        "a third non-participant receives nothing"
    );

    c.store
        .internal_chat()
        .leave(org, conversation, "user:bob")
        .expect("leaves the internal group");
    let left = bob_feed
        .event_within(Duration::from_secs(5))
        .await
        .expect("the participant who left receives their own leave event");
    assert_eq!(left["kind"], "conversation.updated");
    assert_eq!(left["conversation_id"], conversation.to_string());
    assert_eq!(left["payload"]["actor_id"], "user:bob");
    assert!(left["payload"].get("removed_id").is_none());
    assert_eq!(left["payload"]["participants"], json!(["user:alice"]));
    assert!(
        dave_feed
            .event_within(Duration::from_millis(700))
            .await
            .is_none(),
        "a third non-participant receives nothing"
    );
    let _ = disable.send(());
}

#[tokio::test]
async fn member_line_visibility_loss_reaches_the_previous_assignee_only() {
    let c = Scenario::new("member-visibility-loss");
    let org = c.org("a", Some(TENANT_A));
    let agent = c.agent(org, "bia");
    let channel = c
        .store
        .create_org_integration(
            org,
            IntegrationOwner::Member("user:alice".to_owned()),
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({}),
            None,
        )
        .expect("creates the member-owned channel");
    let integration: IntegrationId = channel.id.parse().expect("integration id");
    let support = c.department(org, "support");
    c.member(org, support, "user:carol");
    let conversation = c
        .store
        .conversations()
        .create(
            org,
            NewConversation {
                agent_id: agent.id,
                integration_id: Some(integration),
                channel: "whatsapp".to_owned(),
                external_peer: Some("5511999990100".to_owned()),
                target_department: Some(support),
            },
        )
        .expect("creates the member-line conversation");
    c.store
        .conversations()
        .assign_audited(
            org,
            conversation.id,
            Some("user:bob".to_owned()),
            "user:manager".to_owned(),
        )
        .expect("assigns the conversation");
    let after = c
        .store
        .org_events()
        .list_since(org, None, 1000)
        .expect("reads the events")
        .last()
        .map(|event| event.seq)
        .unwrap_or(0);
    let (base, disable) = serve(c.state()).await;
    let bob = c.external(TENANT_A, "bob", &["operator"]);
    let carol = c.external(TENANT_A, "carol", &["operator"]);
    let mut bob_feed = connect(&base, &bob, org, Some(after), None).await;
    let mut carol_feed = connect(&base, &carol, org, Some(after), None).await;
    c.store
        .conversations()
        .assign_audited(
            org,
            conversation.id,
            Some("user:dave".to_owned()),
            "user:manager".to_owned(),
        )
        .expect("reassigns the conversation");
    let mut events = Vec::new();
    for _ in 0..2 {
        events.push(
            bob_feed
                .event_within(Duration::from_secs(5))
                .await
                .expect("the previous assignee receives the reassignment events"),
        );
    }
    assert_eq!(
        kinds(&events),
        ["conversation.updated", "assignment.changed"]
    );
    for event in &events {
        assert_eq!(event["conversation_id"], conversation.id.to_string());
        assert_eq!(event["payload"]["previous_assignee_id"], "user:bob");
        assert_eq!(event["payload"]["assignee_id"], "user:dave");
    }
    assert!(
        carol_feed
            .event_within(Duration::from_millis(700))
            .await
            .is_none(),
        "a third operator in the department receives nothing"
    );
    let _ = disable.send(());
}

#[tokio::test]
async fn head_start_skips_history_and_reconnect_still_replays_after_last_event_id() {
    let c = Scenario::new("head-start");
    let org = c.org("a", None);
    let token = c.token(org, "inbox");
    let agent = c.agent(org, "bia");
    let conversation = c.conversation(org, agent.id, "5511", None);
    for actor in ["user:1", "user:2", "user:3", "user:4", "user:5"] {
        read_conversation(&c, org, conversation.clone(), actor);
    }
    let history = c
        .store
        .org_events()
        .list_since(org, None, 100)
        .expect("reads the history");
    let history_seqs: Vec<u64> = history.iter().map(|event| event.seq).collect();
    assert_eq!(history_seqs.len(), 5);
    let fifth = *history_seqs.last().expect("fifth event");

    let (base, disable) = serve(c.state()).await;
    let mut head = connect_from(&base, &token, org, Some("head"), None).await;
    assert!(
        head.event_within(Duration::from_millis(700))
            .await
            .is_none(),
        "the head option skips the stored history"
    );

    let mut replay = connect_from(&base, &token, org, None, None).await;
    let mut replayed = Vec::new();
    for _ in 0..5 {
        replayed.push(replay.next_event().await);
    }
    let replayed_seqs: Vec<u64> = replayed
        .iter()
        .map(|event| event["seq"].as_u64().expect("sequence"))
        .collect();
    assert_eq!(
        replayed_seqs, history_seqs,
        "without the option and without a cursor the feed replays the whole history"
    );
    drop(replay);

    read_conversation(&c, org, conversation.clone(), "user:6");
    let first = head.next_event().await;
    let sixth = first["seq"].as_u64().expect("sequence");
    assert!(
        sixth > fifth,
        "the first frame after a head start is the next new event: {first}"
    );
    assert_eq!(first["kind"], "read.updated");
    drop(head);

    let mut resumed = connect_from(&base, &token, org, Some("head"), Some(fifth)).await;
    let missed = resumed.next_event().await;
    assert_eq!(
        missed["seq"].as_u64().expect("sequence"),
        sixth,
        "Last-Event-ID replays the events after the cursor even with the head option"
    );
    assert!(
        resumed
            .event_within(Duration::from_millis(700))
            .await
            .is_none()
    );
    drop(resumed);

    let invalid = Client::new()
        .get(format!("{base}/admin/v1/orgs/{org}/events?from=beginning"))
        .bearer_auth(&token)
        .send()
        .await
        .expect("request");
    assert_eq!(invalid.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let _ = disable.send(());
}

#[tokio::test]
async fn head_start_exposes_its_cursor_and_reconnect_replays_after_it() {
    let c = Scenario::new("head-cursor");
    let org = c.org("a", None);
    let token = c.token(org, "inbox");
    let agent = c.agent(org, "bia");
    let conversation = c.conversation(org, agent.id, "5511", None);
    read_conversation(&c, org, conversation.clone(), "user:1");
    read_conversation(&c, org, conversation.clone(), "user:2");
    let history_seqs: Vec<u64> = c
        .store
        .org_events()
        .list_since(org, None, 100)
        .expect("reads the history")
        .iter()
        .map(|event| event.seq)
        .collect();
    assert_eq!(history_seqs.len(), 2);

    let (base, disable) = serve(c.state()).await;
    let mut head = connect_from(&base, &token, org, Some("head"), None).await;
    let head_cursor = head.cursor;
    assert_eq!(
        head_cursor,
        *history_seqs.last().expect("second history event"),
        "the head start advertises the current head as its starting cursor"
    );
    assert!(
        head.event_within(Duration::from_millis(700))
            .await
            .is_none(),
        "the head start delivers no stored event"
    );
    drop(head);

    read_conversation(&c, org, conversation.clone(), "user:3");
    read_conversation(&c, org, conversation.clone(), "user:4");
    let missed: Vec<u64> = c
        .store
        .org_events()
        .list_since(org, Some(head_cursor), 100)
        .expect("reads the missed events")
        .iter()
        .map(|event| event.seq)
        .collect();
    assert_eq!(missed.len(), 2);

    let mut resumed = connect_from(&base, &token, org, None, Some(head_cursor)).await;
    assert_eq!(
        resumed.cursor, head_cursor,
        "the resumed stream advertises the last event identifier it resumes after"
    );
    let first = resumed.next_event().await;
    let second = resumed.next_event().await;
    assert_eq!(first["seq"].as_u64(), Some(missed[0]));
    assert_eq!(second["seq"].as_u64(), Some(missed[1]));
    assert!(
        resumed
            .event_within(Duration::from_millis(700))
            .await
            .is_none(),
        "the replay stops at the last missed event"
    );
    drop(resumed);

    let mut full = connect_from(&base, &token, org, None, None).await;
    assert_eq!(
        full.cursor, 0,
        "a stream without cursors advertises zero as its starting cursor"
    );
    let mut replayed = Vec::new();
    for _ in 0..history_seqs.len() {
        replayed.push(full.next_event().await);
    }
    let replayed_seqs: Vec<u64> = replayed
        .iter()
        .map(|event| event["seq"].as_u64().expect("sequence"))
        .collect();
    assert_eq!(
        replayed_seqs, history_seqs,
        "without the head option and without a cursor the feed still replays the whole history"
    );
    drop(full);

    let mut after = connect(&base, &token, org, Some(head_cursor), None).await;
    assert_eq!(
        after.cursor, head_cursor,
        "an explicit after cursor is advertised as the starting cursor"
    );
    let first_after = after.next_event().await;
    assert_eq!(first_after["seq"].as_u64(), Some(missed[0]));
    drop(after);
    let _ = disable.send(());
}

#[tokio::test]
async fn repointing_member_line_owner_reaches_the_previous_owner_only() {
    let c = Scenario::new("repoint-owner");
    let org = c.org("a", Some(TENANT_A));
    let integration = c
        .store
        .create_org_integration(
            org,
            IntegrationOwner::Member("user:alice".to_owned()),
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({}),
            None,
        )
        .expect("creates the member-owned channel");
    let integration_id: IntegrationId = integration.id.parse().expect("integration id");
    let conversation = c
        .store
        .conversations()
        .create(
            org,
            NewConversation {
                agent_id: integration.agent_id,
                integration_id: Some(integration_id),
                channel: "whatsapp".to_owned(),
                external_peer: Some("5511999990300".to_owned()),
                target_department: None,
            },
        )
        .expect("creates the member-line conversation");
    let after = c
        .store
        .org_events()
        .list_since(org, None, 1000)
        .expect("reads the events")
        .last()
        .map(|event| event.seq)
        .unwrap_or(0);
    let (base, disable) = serve(c.state()).await;
    let alice = c.external(TENANT_A, "alice", &["operator"]);
    let carol = c.external(TENANT_A, "carol", &["operator"]);
    let mut alice_feed = connect(&base, &alice, org, Some(after), None).await;
    let mut carol_feed = connect(&base, &carol, org, Some(after), None).await;
    c.store
        .change_integration_agent(
            org,
            integration_id,
            IntegrationAgentChange {
                target: None,
                owner_target: Some(IntegrationOwner::Member("user:bob".to_owned())),
                department: None,
                expected_version: integration.version,
                require_disconnected: false,
                status: None,
                configuration: None,
                secrets: None,
                actor_kind: "admin_token",
                actor_id: "user:manager",
            },
        )
        .expect("changes the member owner");
    let mut events = Vec::new();
    for _ in 0..2 {
        events.push(
            alice_feed
                .event_within(Duration::from_secs(5))
                .await
                .expect("the previous owner receives the repoint events"),
        );
    }
    assert_eq!(
        kinds(&events),
        ["conversation.updated", "assignment.changed"]
    );
    for event in &events {
        assert_eq!(event["conversation_id"], conversation.id.to_string());
        assert_eq!(event["payload"]["previous_assignee_id"], "user:alice");
        assert_eq!(event["payload"]["assignee_id"], "user:bob");
        assert_eq!(event["payload"]["status"], "transferred");
    }
    assert_eq!(events[1]["payload"]["actor_id"], "user:manager");
    while let Some(event) = carol_feed.event_within(Duration::from_millis(700)).await {
        assert_ne!(
            event["conversation_id"],
            conversation.id.to_string(),
            "an unrelated operator receives nothing about the conversation"
        );
    }
    let _ = disable.send(());
}

#[tokio::test]
async fn message_updated_is_delivered_with_only_the_message_id_to_visible_actors() {
    let c = Scenario::new("message-updated");
    let org = c.org("message-updated", Some(TENANT_A));
    let agent = c.agent(org, "bia");
    let conversation = c.conversation(org, agent.id, "5511999990000", None);
    let after = c.store.org_events().head(org).expect("head");
    let (base, disable) = serve(c.state()).await;
    let org_token = c.token(org, "org");
    let operator = c.external(TENANT_A, "alice", &["operator"]);
    let manager = c.external(TENANT_A, "manager", &["manager"]);
    let mut org_feed = connect(&base, &org_token, org, Some(after), None).await;
    let mut manager_feed = connect(&base, &manager, org, Some(after), None).await;
    let mut operator_feed = connect(&base, &operator, org, Some(after), None).await;
    let message_id = MessageId::generate();
    c.store
        .org_events()
        .record(
            org,
            NewOrgEvent {
                conversation_id: Some(conversation.id),
                kind: "message.updated",
                payload: json!({ "message_id": message_id.to_string() }).to_string(),
            },
        )
        .expect("records message.updated");
    for feed in [&mut org_feed, &mut manager_feed] {
        let event = feed
            .event_within(Duration::from_secs(5))
            .await
            .expect("message.updated reaches the visible actors");
        assert_eq!(event["kind"], "message.updated");
        assert_eq!(event["conversation_id"], conversation.id.to_string());
        assert_eq!(
            event["payload"],
            json!({ "message_id": message_id.to_string() })
        );
        assert_eq!(
            event["payload"].as_object().expect("payload").len(),
            1,
            "message.updated carries only message_id"
        );
    }
    assert!(
        operator_feed
            .event_within(Duration::from_millis(700))
            .await
            .is_none(),
        "an operator without visibility does not receive the event"
    );
    let _ = disable.send(());
}
