use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use poph_server::ServerState;
use poph_server::auto_close::{AutoCloseReport, run_cycle};
use poph_store::{
    Agent, Conversation, ConversationStatus, EVENT_CONVERSATION_UPDATED, NewAgent, NewConversation,
    NewOrg, Org, Store,
};
use poph_types::config::{AuthLevel, AuthMode, ExternalAuthConfig};
use poph_types::{AutoCloseConfig, HarnessConfig, OrgId, Registry};
use reqwest::Client;
use ring::signature::KeyPair as _;
use rusqlite::params;
use serde_json::{Value, json};
use tokio::sync::oneshot;

const ISSUER: &str = "https://auth.example.test";
const AUDIENCE: &str = "test-harness";
const TENANT_A: &str = "tenant-a";
const TENANT_B: &str = "tenant-b";
const NOW: i64 = 1_700_000_000_000;
const CUTOFF: i64 = NOW - 3_600_000;
const CUSTOMER_AT: i64 = CUTOFF - 120_000;
const REPLY_AT: i64 = CUTOFF - 60_000;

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
        let issued_at = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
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
            "iat": issued_at,
            "nbf": issued_at - 30,
            "exp": issued_at + 300,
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
            ("owner".to_owned(), AuthLevel::Admin),
        ]),
        ..ExternalAuthConfig::default()
    }
}

fn enabled_config(max_per_cycle: u32) -> AutoCloseConfig {
    AutoCloseConfig {
        enabled: true,
        interval_minutes: 1,
        inactivity_minutes: 60,
        max_per_cycle,
        channels: vec!["whatsapp".to_owned()],
    }
}

struct Scenario {
    dir: PathBuf,
    store: Arc<Store>,
    config: HarnessConfig,
    signer: Signer,
}

impl Scenario {
    fn new(label: &str, auto_close: AutoCloseConfig) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "poph-auto-close-{label}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("data")).expect("data folder");
        let signer = Signer::new("key-1");
        let jwks = dir.join("jwks.json");
        fs::write(&jwks, signer.jwks_document()).expect("jwks file");
        let mut config = HarnessConfig::default();
        config.data.directory = dir.join("data");
        config.auth.mode = AuthMode::TokenAndExternal;
        config.auth.external = external_config(jwks);
        config.auto_close = auto_close;
        config.validate().expect("valid configuration");
        let clock = Arc::new(AtomicI64::new(NOW));
        let store = Store::open(&config)
            .expect("opens the database")
            .with_clock(Arc::new(move || clock.load(Ordering::SeqCst)));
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

    fn org(&self, slug: &str, tenant: &str) -> Org {
        self.store
            .orgs()
            .create_with_external_tenant(
                NewOrg {
                    name: format!("Org {slug}"),
                    slug: slug.to_owned(),
                    config_json: String::new(),
                },
                Some(tenant.to_owned()),
            )
            .expect("creates the org")
    }

    fn agent(&self, org: &Org, slug: &str) -> Agent {
        self.store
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

    fn conversation(&self, org: &Org, agent: &Agent, peer: &str) -> Conversation {
        self.store
            .conversations()
            .create(
                org.id,
                NewConversation {
                    agent_id: agent.id,
                    integration_id: None,
                    channel: "whatsapp".to_owned(),
                    external_peer: Some(peer.to_owned()),
                    target_department: None,
                },
            )
            .expect("creates the conversation")
    }

    fn connection(&self) -> rusqlite::Connection {
        let conn = rusqlite::Connection::open(self.store.harness_path()).expect("opens the file");
        conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;")
            .expect("pragmas");
        conn
    }

    fn message(
        &self,
        org: OrgId,
        conversation: &Conversation,
        direction: &str,
        role: &str,
        origin: &str,
        at: i64,
    ) {
        self.connection()
            .execute(
                "INSERT INTO messages (id, org_id, conversation_id, direction, role, text,
                                       attachments_json, external_id, turn_id, created_at, origin,
                                       author_name)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'hello', '[]', NULL, NULL, ?6, ?7, NULL)",
                params![
                    uuid::Uuid::now_v7().to_string(),
                    org.to_string(),
                    conversation.id.to_string(),
                    direction,
                    role,
                    at,
                    origin,
                ],
            )
            .expect("inserts the message");
    }

    fn eligible(&self, org: &Org, agent: &Agent, peer: &str) -> Conversation {
        let conversation = self.conversation(org, agent, peer);
        self.message(org.id, &conversation, "in", "user", "agent", CUSTOMER_AT);
        self.message(org.id, &conversation, "out", "assistant", "agent", REPLY_AT);
        conversation
    }

    fn assign_old(&self, conversation: &Conversation, actor: &str) {
        self.connection()
            .execute(
                "UPDATE conversations
                    SET status = 'transferred', assignee_id = ?1, assigned_at = ?2
                  WHERE id = ?3",
                params![actor, CUTOFF - 1_000, conversation.id.to_string()],
            )
            .expect("assigns the conversation");
    }

    fn status_of(&self, org: OrgId, conversation: &Conversation) -> ConversationStatus {
        self.store
            .conversations()
            .get(org, conversation.id)
            .expect("reads the conversation")
            .status
    }

    fn outbox_count(&self) -> i64 {
        self.connection()
            .query_row("SELECT COUNT(*) FROM outbox", [], |row| row.get(0))
            .expect("counts outbox")
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn fresh_metrics() -> (Registry, poph_types::AutoCloseMetrics) {
    let registry = Registry::new();
    let metrics = poph_types::AutoCloseMetrics::register(&registry).expect("auto close metrics");
    (registry, metrics)
}

async fn serve_router(state: ServerState) -> (String, oneshot::Sender<()>) {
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

#[test]
fn cycle_closes_eligible_in_two_orgs_and_respects_max_per_cycle() {
    let c = Scenario::new("cap", enabled_config(3));
    let org_a = c.org("a", TENANT_A);
    let org_b = c.org("b", TENANT_B);
    let agent_a = c.agent(&org_a, "a");
    let agent_b = c.agent(&org_b, "b");
    let group_a: Vec<Conversation> = (0..2)
        .map(|index| c.eligible(&org_a, &agent_a, &format!("peer-a-{index}")))
        .collect();
    let group_b: Vec<Conversation> = (0..2)
        .map(|index| c.eligible(&org_b, &agent_b, &format!("peer-b-{index}")))
        .collect();
    let everyone: Vec<(&Org, &Conversation)> = group_a
        .iter()
        .map(|conversation| (&org_a, conversation))
        .chain(group_b.iter().map(|conversation| (&org_b, conversation)))
        .collect();
    let (_registry, metrics) = fresh_metrics();
    assert_eq!(c.outbox_count(), 0);

    let first: AutoCloseReport = run_cycle(&c.store, &c.config.auto_close, &metrics);
    assert_eq!(first.closed, 3, "{first:?}");
    assert_eq!(first.candidates, 3, "{first:?}");
    assert!(first.capped, "{first:?}");
    assert_eq!(first.failures, 0, "{first:?}");
    assert_eq!(first.orgs, 2, "{first:?}");
    let still_open = everyone
        .iter()
        .filter(|(org, conversation)| c.status_of(org.id, conversation) == ConversationStatus::Open)
        .count();
    assert_eq!(still_open, 1, "the remainder waits for the next cycle");
    assert_eq!(c.outbox_count(), 0);

    let second = run_cycle(&c.store, &c.config.auto_close, &metrics);
    assert_eq!(second.closed, 1, "{second:?}");
    assert!(!second.capped, "{second:?}");
    assert!(
        everyone
            .iter()
            .all(|(org, conversation)| c.status_of(org.id, conversation)
                == ConversationStatus::Closed)
    );

    let third = run_cycle(&c.store, &c.config.auto_close, &metrics);
    assert_eq!(third.closed, 0, "{third:?}");
    assert_eq!(third.candidates, 0, "{third:?}");
    assert_eq!(metrics.conversations_total.value(), 4);
    assert_eq!(metrics.cycles_total.value(), 3);
    assert_eq!(metrics.cycle_failures_total.value(), 0);
    assert_eq!(c.outbox_count(), 0);
}

#[test]
fn cycle_publishes_conversation_updated_and_creates_no_outbox() {
    let c = Scenario::new("events", enabled_config(500));
    let org = c.org("a", TENANT_A);
    let agent = c.agent(&org, "a");
    let conversation = c.eligible(&org, &agent, "peer-1");
    let (_registry, metrics) = fresh_metrics();

    let report = run_cycle(&c.store, &c.config.auto_close, &metrics);
    assert_eq!(report.closed, 1, "{report:?}");
    assert_eq!(
        c.status_of(org.id, &conversation),
        ConversationStatus::Closed
    );

    let events = c
        .store
        .org_events()
        .list_since(org.id, None, 100)
        .expect("reads the event feed");
    let updates: Vec<_> = events
        .iter()
        .filter(|event| {
            event.kind == EVENT_CONVERSATION_UPDATED
                && event.conversation_id == Some(conversation.id)
        })
        .collect();
    assert_eq!(updates.len(), 1, "exactly one conversation.updated");
    let payload: Value = serde_json::from_str(&updates[0].payload).expect("event payload");
    assert_eq!(payload["status"], "closed");
    assert!(!updates[0].payload.contains("hello"));
    assert_eq!(c.outbox_count(), 0);
}

#[test]
fn start_returns_none_when_disabled() {
    let c = Scenario::new("disabled", AutoCloseConfig::default());
    let state = c.state();
    assert!(!state.config.auto_close.enabled);
    assert!(poph_server::auto_close::start(&state).is_none());
}

#[tokio::test(start_paused = true)]
async fn first_cycle_does_not_run_before_one_interval() {
    let c = Scenario::new("paused", enabled_config(500));
    let org = c.org("a", TENANT_A);
    let agent = c.agent(&org, "a");
    let conversation = c.eligible(&org, &agent, "peer-1");
    let state = c.state();
    let metrics = state.metrics.auto_close.clone();

    let started = tokio::time::Instant::now();
    let handle = poph_server::auto_close::start(&state).expect("the loop starts");
    for _ in 0..59 {
        tokio::time::advance(Duration::from_secs(1)).await;
        tokio::task::yield_now().await;
    }
    settle().await;
    assert_eq!(
        metrics.cycles_total.value(),
        0,
        "no cycle runs before one interval"
    );
    assert_eq!(c.status_of(org.id, &conversation), ConversationStatus::Open);

    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    let observed = loop {
        if metrics.cycles_total.value() >= 1 {
            break tokio::time::Instant::now();
        }
        assert!(
            std::time::Instant::now() < deadline,
            "first cycle never ran: cycles={}, status={:?}, virtual_elapsed={:?}",
            metrics.cycles_total.value(),
            c.status_of(org.id, &conversation),
            started.elapsed(),
        );
        tokio::time::advance(Duration::from_secs(1)).await;
        tokio::task::yield_now().await;
    };
    assert!(
        observed.duration_since(started) >= Duration::from_secs(60),
        "first cycle observed after {:?}",
        observed.duration_since(started)
    );
    assert_eq!(
        c.status_of(org.id, &conversation),
        ConversationStatus::Closed
    );
    handle.abort();
}

async fn settle() {
    let deadline = std::time::Instant::now() + Duration::from_millis(250);
    while std::time::Instant::now() < deadline {
        tokio::task::yield_now().await;
    }
}

#[tokio::test]
async fn counts_mine_drops_in_list_api_after_cycle() {
    let c = Scenario::new("mine", enabled_config(500));
    let org = c.org("a", TENANT_A);
    let agent = c.agent(&org, "a");
    let conversation = c.eligible(&org, &agent, "peer-1");
    c.assign_old(&conversation, "user:ana");
    let token = c.signer.token("ana", TENANT_A, &["manager"]);
    let state = c.state();
    let metrics = state.metrics.auto_close.clone();
    let (base, disable) = serve_router(state).await;
    let path = format!("/admin/v1/orgs/{}/conversations?assignee=me", org.id);

    let before = Client::new()
        .get(format!("{base}{path}"))
        .bearer_auth(&token)
        .send()
        .await
        .expect("list request");
    assert_eq!(before.status(), reqwest::StatusCode::OK);
    let before_json: Value = before.json().await.expect("list body");
    assert_eq!(before_json["counts"]["mine"], 1, "{before_json}");

    let report = run_cycle(&c.store, &c.config.auto_close, &metrics);
    assert_eq!(report.closed, 1, "{report:?}");

    let after = Client::new()
        .get(format!("{base}{path}"))
        .bearer_auth(&token)
        .send()
        .await
        .expect("list request");
    assert_eq!(after.status(), reqwest::StatusCode::OK);
    let after_json: Value = after.json().await.expect("list body");
    assert_eq!(after_json["counts"]["mine"], 0, "{after_json}");
    let _ = disable.send(());
}

#[tokio::test]
async fn metrics_increment_on_metrics_endpoint() {
    let c = Scenario::new("metrics", enabled_config(500));
    let org = c.org("a", TENANT_A);
    let agent = c.agent(&org, "a");
    c.eligible(&org, &agent, "peer-1");
    let state = c.state();
    let metrics = state.metrics.auto_close.clone();
    let (base, disable) = serve_router(state).await;

    let first = run_cycle(&c.store, &c.config.auto_close, &metrics);
    assert_eq!(first.closed, 1, "{first:?}");
    let second = run_cycle(&c.store, &c.config.auto_close, &metrics);
    assert_eq!(second.closed, 0, "{second:?}");

    let response = Client::new()
        .get(format!("{base}/metrics"))
        .send()
        .await
        .expect("metrics request");
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    let text = response.text().await.expect("metrics body");
    assert!(
        text.contains("poph_auto_close_conversations_total 1\n"),
        "{text}"
    );
    assert!(text.contains("poph_auto_close_cycles_total 2\n"), "{text}");
    assert!(
        text.contains("poph_auto_close_cycle_failures_total 0\n"),
        "{text}"
    );
    assert!(
        text.contains("# TYPE poph_auto_close_last_cycle_duration_seconds gauge\n"),
        "{text}"
    );
    let _ = disable.send(());
}

#[tokio::test]
async fn serve_at_shuts_down_cleanly_with_loop_active() {
    let c = Scenario::new("shutdown", enabled_config(500));
    let org = c.org("a", TENANT_A);
    let agent = c.agent(&org, "a");
    let conversation = c.eligible(&org, &agent, "peer-1");
    let state = c.state();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("ephemeral port");
    let address = listener.local_addr().expect("address");
    let (shutdown, signal) = oneshot::channel();
    let join = tokio::spawn(async move {
        poph_server::serve_at(listener, state, async {
            let _ = signal.await;
        })
        .await
    });
    let base = format!("http://{address}");
    let mut up = false;
    for _ in 0..500 {
        if let Ok(response) = Client::new().get(format!("{base}/healthz")).send().await
            && response.status().is_success()
        {
            up = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(up, "server did not start");
    assert_eq!(
        c.status_of(org.id, &conversation),
        ConversationStatus::Open,
        "no cycle runs before the first interval"
    );

    let _ = shutdown.send(());
    let result = tokio::time::timeout(Duration::from_secs(5), join)
        .await
        .expect("serve_at stops after the signal")
        .expect("serve_at task");
    assert!(result.is_ok(), "{result:?}");
}
