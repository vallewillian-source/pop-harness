use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use axum::body::Bytes;
use axum::http::{StatusCode, header};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use futures::{Stream, StreamExt};
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use poph_server::ServerState;
use poph_store::{
    Agent, Conversation, Direction, IntegrationOwner, NewAgent, NewConversation, NewDepartment,
    NewMessage, NewOrg, NewOrgEvent, NewPushSubscription, Org, Origin, Role, Store,
};
use poph_types::config::{AuthLevel, AuthMode, ExternalAuthConfig};
use poph_types::{AgentId, DepartmentId, HarnessConfig, OrgId};
use rand_core::OsRng;
use reqwest::{Client, Method};
use ring::signature::KeyPair as _;
use serde_json::{Value, json};
use tokio::sync::oneshot;

const ISSUER: &str = "https://auth.example.test";
const AUDIENCE: &str = "test-harness";
const SCOPE: &str = "poph:actor-offboard";
const TENANT: &str = "tenant-offboard";
const OTHER_TENANT: &str = "tenant-other";
const ACTOR: &str = "user:usr_offboard";
const OTHER_ACTOR: &str = "user:usr_untouched";
const MANAGER: &str = "user:usr_manager";
const OFFBOARD_SUBJECT: &str = "svc_offboard";
const OWNER_SUBJECT: &str = "usr_offboard";
const MANAGER_SUBJECT: &str = "usr_manager";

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

    fn token_at(
        &self,
        subject: &str,
        tenant: Option<&str>,
        roles: &[&str],
        scope: &[&str],
        issued_at: i64,
    ) -> String {
        let mut claims = json!({
            "iss": ISSUER,
            "aud": [AUDIENCE],
            "sub": subject,
            "roles": roles,
            "scope": scope,
            "sid": "sid_01",
            "amr": ["pwd"],
            "jti": "jti_01",
            "iat": issued_at,
            "nbf": issued_at - 30,
            "exp": issued_at + 300,
        });
        if let Some(tenant) = tenant {
            claims["org_id"] = json!(tenant);
        }
        let mut header = Header::new(Algorithm::EdDSA);
        header.kid = Some(self.kid.clone());
        encode(&header, &claims, &self.key).expect("token")
    }

    fn token(&self, subject: &str, tenant: Option<&str>, roles: &[&str], scope: &[&str]) -> String {
        self.token_at(subject, tenant, roles, scope, now_seconds())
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

fn now_seconds() -> i64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .expect("clock")
        .as_secs() as i64
}

fn rfc3339(epoch: i64) -> String {
    let days = epoch.div_euclid(86_400);
    let seconds = epoch.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let hour = seconds / 3_600;
    let minute = (seconds % 3_600) / 60;
    let second = seconds % 60;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let days = days + 719_468;
    let era = if days >= 0 { days } else { days - 146_096 } / 146_097;
    let day_of_era = days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_of_year = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_of_year + 2) / 5 + 1) as u32;
    let month = if month_of_year < 10 {
        month_of_year + 3
    } else {
        month_of_year - 9
    };
    let month = month as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

struct Scenario {
    dir: PathBuf,
    store: Arc<Store>,
    signer: Signer,
    org: Org,
    other: Org,
    base: String,
    shutdown: Option<oneshot::Sender<()>>,
}

impl Scenario {
    async fn new(label: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "poph-offboarding-{label}-{}-{}",
            std::process::id(),
            OrgId::generate()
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
        config.validate().expect("valid configuration");
        let store = Arc::new(Store::open(&config).expect("opens the database"));
        let org = store
            .orgs()
            .create_with_external_tenant(
                NewOrg {
                    name: "Org offboarding".to_owned(),
                    slug: "org-offboarding".to_owned(),
                    config_json: String::new(),
                },
                Some(TENANT.to_owned()),
            )
            .expect("org");
        let other = store
            .orgs()
            .create_with_external_tenant(
                NewOrg {
                    name: "Org other".to_owned(),
                    slug: "org-other".to_owned(),
                    config_json: String::new(),
                },
                Some(OTHER_TENANT.to_owned()),
            )
            .expect("other org");
        let state = ServerState::new(Arc::clone(&store), config.clone()).expect("server state");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("ephemeral port");
        let base = format!("http://{}", listener.local_addr().expect("address"));
        let (shutdown, signal) = oneshot::channel();
        tokio::spawn(async move {
            let _ = axum::serve(listener, poph_server::router(state))
                .with_graceful_shutdown(async {
                    let _ = signal.await;
                })
                .await;
        });
        Self {
            dir,
            store,
            signer,
            org,
            other,
            base,
            shutdown: Some(shutdown),
        }
    }

    fn offboard_token(&self, iat: i64) -> String {
        self.signer
            .token_at(OFFBOARD_SUBJECT, Some(TENANT), &[], &[SCOPE], iat)
    }

    fn manager_token(&self) -> String {
        self.signer
            .token(MANAGER_SUBJECT, Some(TENANT), &["manager"], &[])
    }

    fn admin_token(&self) -> String {
        self.signer
            .token(MANAGER_SUBJECT, Some(TENANT), &["admin"], &[])
    }

    fn actor_token_at(&self, iat: i64) -> String {
        self.signer
            .token_at(OWNER_SUBJECT, Some(TENANT), &["operator"], &[], iat)
    }

    fn org_token(&self) -> String {
        let secret = "secret-offboarding";
        let hash = hash_argon2(secret);
        let created = self
            .store
            .tokens()
            .create(Some(self.org.id), "offboarding", &hash)
            .expect("org token");
        format!("poph_{}_{secret}", created.id)
    }

    fn department(&self, org: &Org, name: &str) -> DepartmentId {
        self.store
            .departments()
            .create(
                org.id,
                NewDepartment {
                    name: name.to_owned(),
                    description: String::new(),
                },
            )
            .expect("department")
            .id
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
            .expect("agent")
    }

    fn conversation(
        &self,
        org: &Org,
        agent: AgentId,
        peer: &str,
        department: Option<DepartmentId>,
    ) -> Conversation {
        self.store
            .conversations()
            .create(
                org.id,
                NewConversation {
                    agent_id: agent,
                    integration_id: None,
                    channel: "whatsapp".to_owned(),
                    external_peer: Some(peer.to_owned()),
                    target_department: department,
                },
            )
            .expect("conversation")
    }

    fn assignment(
        &self,
        org: &Org,
        conversation: &Conversation,
    ) -> poph_store::ConversationAssignment {
        self.store
            .conversations()
            .assignments(org.id, std::slice::from_ref(&conversation.id))
            .expect("assignment")
            .remove(&conversation.id)
            .expect("assignment")
    }

    fn assign(&self, org: &Org, conversation: &Conversation, actor: &str) {
        self.store
            .conversations()
            .assign_audited(
                org.id,
                conversation.id,
                Some(actor.to_owned()),
                MANAGER.to_owned(),
            )
            .expect("assigns");
    }

    fn message(&self, org: &Org, conversation: &Conversation, text: &str) {
        self.store
            .messages()
            .write(
                org.id,
                NewMessage {
                    conversation_id: conversation.id,
                    direction: Direction::Inbound,
                    role: Role::User,
                    origin: Origin::Agent,
                    author_name: None,
                    text: text.to_owned(),
                    attachments_json: "[]".to_owned(),
                    external_id: None,
                    turn_id: None,
                },
            )
            .expect("message");
    }

    fn membership(&self, org: &Org, department: DepartmentId, actors: &[&str]) -> i64 {
        let actors: Vec<String> = actors.iter().map(|actor| (*actor).to_owned()).collect();
        self.store
            .department_memberships()
            .replace(org.id, department, &actors)
            .expect("membership");
        actors.len() as i64
    }

    fn invite(&self, org: &Org, department: DepartmentId, actor: &str) {
        self.store
            .department_invites()
            .create(org.id, department, actor, MANAGER)
            .expect("invite");
    }

    fn push(&self, org: &Org, actor: &str, endpoint: &str) {
        self.store
            .push_subscriptions()
            .register(
                org.id,
                actor,
                NewPushSubscription {
                    endpoint: endpoint.to_owned(),
                    p256dh: "p256dh".to_owned(),
                    auth: "auth".to_owned(),
                },
            )
            .expect("push subscription");
    }

    fn count(&self, sql: &str, parameters: &[&str]) -> i64 {
        let conn = rusqlite::Connection::open(self.store.harness_path()).expect("database");
        let parameters: Vec<String> = parameters.iter().map(|value| (*value).to_owned()).collect();
        conn.query_row(sql, rusqlite::params_from_iter(parameters), |row| {
            row.get(0)
        })
        .expect("count")
    }

    async fn request(
        &self,
        method: Method,
        path: &str,
        token: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let client = Client::builder()
            .timeout(Duration::from_secs(20))
            .build()
            .expect("client");
        let mut call = client.request(method, format!("{}{path}", self.base));
        if !token.is_empty() {
            call = call.bearer_auth(token);
        }
        if let Some(body) = body {
            call = call.json(&body);
        }
        let response = call.send().await.expect("http request");
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        let body = if text.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text).unwrap_or(Value::String(text))
        };
        (status, body)
    }

    async fn offboard(
        &self,
        token: &str,
        event: &str,
        actor: &str,
        cutoff: &str,
    ) -> (StatusCode, Value) {
        self.request(
            Method::POST,
            "/v1/internal/actors/offboard",
            token,
            Some(json!({ "event_id": event, "actor_id": actor, "cutoff": cutoff })),
        )
        .await
    }

    fn events(&self, conversation: &Conversation) -> Vec<(String, String)> {
        let conn = rusqlite::Connection::open(self.store.harness_path()).expect("database");
        let mut statement = conn
            .prepare(
                "SELECT kind, payload FROM org_events
                  WHERE org_id = ?1 AND conversation_id = ?2 ORDER BY seq",
            )
            .expect("query");
        let rows = statement
            .query_map(
                rusqlite::params![conversation.org_id.to_string(), conversation.id.to_string()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("events");
        rows.map(|row| row.expect("event")).collect()
    }

    fn latest_event(&self) -> u64 {
        let conn = rusqlite::Connection::open(self.store.harness_path()).expect("database");
        let seq: i64 = conn
            .query_row("SELECT COALESCE(MAX(seq), 0) FROM org_events", [], |row| {
                row.get(0)
            })
            .expect("latest event");
        u64::try_from(seq).unwrap_or(0)
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
        let _ = fs::remove_dir_all(&self.dir);
    }
}

struct SseClient {
    stream: Pin<Box<dyn Stream<Item = reqwest::Result<Bytes>> + Send>>,
    buffer: Vec<u8>,
}

impl SseClient {
    fn new(response: reqwest::Response) -> Self {
        Self {
            stream: Box::pin(response.bytes_stream()),
            buffer: Vec::new(),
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
                return serde_json::from_str(data).expect("event JSON");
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

    async fn ends_within(&mut self, limit: Duration) -> bool {
        let wait = async {
            loop {
                if self.buffer.windows(2).any(|pair| pair == b"\n\n") {
                    return false;
                }
                match self.stream.next().await {
                    Some(Ok(chunk)) => self.buffer.extend_from_slice(&chunk),
                    Some(Err(_)) | None => return true,
                }
            }
        };
        tokio::time::timeout(limit, wait).await.unwrap_or(false)
    }
}

async fn connect(base: &str, token: &str, org: OrgId, after: u64) -> SseClient {
    let response = Client::new()
        .get(format!("{base}/admin/v1/orgs/{org}/events?after={after}"))
        .bearer_auth(token)
        .send()
        .await
        .expect("opens the stream");
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(|value| value.starts_with("text/event-stream")),
        Some(true)
    );
    SseClient::new(response)
}

#[tokio::test]
async fn offboarding_removes_the_actor_records_in_one_tenant_and_replays_idempotently() {
    let scenario = Scenario::new("removes").await;
    let org = scenario.org.clone();
    let department = scenario.department(&org, "Support");
    scenario.membership(&org, department, &[ACTOR, OTHER_ACTOR]);
    let pending = scenario.department(&org, "Sales");
    scenario.invite(&org, pending, ACTOR);
    scenario.push(&org, ACTOR, "https://push.example/actor");
    let agent = scenario.agent(&org, "support");
    let conversation = scenario.conversation(&org, agent.id, "5511", Some(department));
    scenario.assign(&org, &conversation, ACTOR);
    scenario.message(&org, &conversation, "first");
    let cutoff = now_seconds() - 100;
    let cutoff_text = rfc3339(cutoff);
    let token = scenario.offboard_token(now_seconds());

    let (status, body) = scenario
        .offboard(&token, "event-1", ACTOR, &cutoff_text)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["applied"], json!(true));
    assert_eq!(body["org_id"], json!(org.id.to_string()));
    assert_eq!(body["actor_id"], json!(ACTOR));
    assert_eq!(body["cutoff_at"], json!(cutoff));
    assert_eq!(body["removed"]["department_memberships"], json!(1));
    assert_eq!(body["removed"]["department_invites"], json!(1));
    assert_eq!(body["removed"]["push_subscriptions"], json!(1));
    assert_eq!(body["removed"]["conversation_assignments"], json!(1));

    assert_eq!(
        scenario.count(
            "SELECT COUNT(*) FROM department_memberships WHERE org_id = ?1 AND actor_id = ?2",
            &[&org.id.to_string(), ACTOR]
        ),
        0
    );
    assert_eq!(
        scenario.count(
            "SELECT COUNT(*) FROM department_memberships WHERE org_id = ?1 AND actor_id = ?2",
            &[&org.id.to_string(), OTHER_ACTOR]
        ),
        1
    );
    assert_eq!(
        scenario.count(
            "SELECT COUNT(*) FROM department_invites WHERE org_id = ?1 AND actor_id = ?2",
            &[&org.id.to_string(), ACTOR]
        ),
        0
    );
    assert_eq!(
        scenario.count(
            "SELECT COUNT(*) FROM push_subscriptions WHERE org_id = ?1 AND actor_id = ?2",
            &[&org.id.to_string(), ACTOR]
        ),
        0
    );
    let stored = scenario
        .store
        .conversations()
        .get(org.id, conversation.id)
        .expect("conversation");
    let assignment = scenario.assignment(&org, &stored);
    assert_eq!(assignment.assignee_id, None);
    assert_eq!(assignment.assigned_at, None);
    assert_eq!(stored.status.as_text(), "open");

    let audits = scenario.count(
        "SELECT COUNT(*) FROM audit_log WHERE org_id = ?1 AND entity_id = ?2 AND action = 'assign'",
        &[&org.id.to_string(), &conversation.id.to_string()],
    );
    let events = scenario.count(
        "SELECT COUNT(*) FROM org_events WHERE org_id = ?1 AND conversation_id = ?2",
        &[&org.id.to_string(), &conversation.id.to_string()],
    );
    let (status, replay) = scenario
        .offboard(&token, "event-1", ACTOR, &cutoff_text)
        .await;
    assert_eq!(status, StatusCode::OK, "{replay}");
    assert_eq!(replay["applied"], json!(false));
    assert_eq!(replay["removed"], body["removed"]);
    assert_eq!(
        scenario.count(
            "SELECT COUNT(*) FROM audit_log WHERE org_id = ?1 AND entity_id = ?2 AND action = 'assign'",
            &[&org.id.to_string(), &conversation.id.to_string()],
        ),
        audits
    );
    assert_eq!(
        scenario.count(
            "SELECT COUNT(*) FROM org_events WHERE org_id = ?1 AND conversation_id = ?2",
            &[&org.id.to_string(), &conversation.id.to_string()],
        ),
        events
    );

    let (status, conflict) = scenario
        .offboard(&token, "event-1", ACTOR, &rfc3339(cutoff - 10))
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{conflict}");
    let (status, stale) = scenario
        .offboard(&token, "event-old", ACTOR, &rfc3339(cutoff - 10))
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{stale}");
}

#[tokio::test]
async fn offboarding_takes_the_tenant_from_the_claim_only() {
    let scenario = Scenario::new("tenant").await;
    let department = scenario.department(&scenario.org, "Support");
    scenario.membership(&scenario.org, department, &[ACTOR]);
    let pending = scenario.department(&scenario.org, "Sales");
    scenario.invite(&scenario.org, pending, ACTOR);
    let other_department = scenario.department(&scenario.other, "Support");
    scenario.membership(&scenario.other, other_department, &[ACTOR]);
    let cutoff = now_seconds() - 100;
    let token = scenario.signer.token_at(
        OFFBOARD_SUBJECT,
        Some(OTHER_TENANT),
        &[],
        &[SCOPE],
        now_seconds(),
    );

    let (status, body) = scenario
        .offboard(&token, "event-tenant", ACTOR, &rfc3339(cutoff))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["org_id"], json!(scenario.other.id.to_string()));
    assert_eq!(
        scenario.count(
            "SELECT COUNT(*) FROM department_memberships WHERE org_id = ?1 AND actor_id = ?2",
            &[&scenario.org.id.to_string(), ACTOR]
        ),
        1
    );
    assert_eq!(
        scenario.count(
            "SELECT COUNT(*) FROM department_invites WHERE org_id = ?1 AND actor_id = ?2",
            &[&scenario.org.id.to_string(), ACTOR]
        ),
        1
    );
    assert_eq!(
        scenario.count(
            "SELECT COUNT(*) FROM department_memberships WHERE org_id = ?1 AND actor_id = ?2",
            &[&scenario.other.id.to_string(), ACTOR]
        ),
        0
    );

    let (status, _) = scenario
        .request(
            Method::POST,
            "/v1/internal/actors/offboard",
            &scenario.offboard_token(now_seconds()),
            Some(json!({
                "event_id": "event-tenant-2",
                "actor_id": ACTOR,
                "cutoff": rfc3339(cutoff + 1),
                "org_id": scenario.other.id.to_string(),
            })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn client_tokens_roles_and_wrong_scope_are_denied() {
    let scenario = Scenario::new("denied").await;
    let cutoff = rfc3339(now_seconds() - 100);
    let body = json!({ "event_id": "event-denied", "actor_id": ACTOR, "cutoff": cutoff });

    let (status, _) = scenario
        .request(
            Method::POST,
            "/v1/internal/actors/offboard",
            "",
            Some(body.clone()),
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, _) = scenario
        .request(
            Method::POST,
            "/v1/internal/actors/offboard",
            &scenario.org_token(),
            Some(body.clone()),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let admin = scenario
        .signer
        .token(MANAGER_SUBJECT, Some(TENANT), &["admin"], &[]);
    let (status, _) = scenario
        .request(
            Method::POST,
            "/v1/internal/actors/offboard",
            &admin,
            Some(body.clone()),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let wrong_scope = scenario
        .signer
        .token(MANAGER_SUBJECT, Some(TENANT), &[], &["poph:platform"]);
    let (status, _) = scenario
        .request(
            Method::POST,
            "/v1/internal/actors/offboard",
            &wrong_scope,
            Some(body.clone()),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let with_role = scenario.signer.token_at(
        OFFBOARD_SUBJECT,
        Some(TENANT),
        &["admin"],
        &[SCOPE],
        now_seconds(),
    );
    let (status, _) = scenario
        .request(
            Method::POST,
            "/v1/internal/actors/offboard",
            &with_role,
            Some(body.clone()),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let platform_identity = scenario.signer.token(OFFBOARD_SUBJECT, None, &[], &[SCOPE]);
    let (status, _) = scenario
        .request(
            Method::POST,
            "/v1/internal/actors/offboard",
            &platform_identity,
            Some(body),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn writes_for_the_removed_actor_are_refused_until_a_new_session() {
    let scenario = Scenario::new("writes").await;
    let org = scenario.org.clone();
    let department = scenario.department(&org, "Support");
    let agent = scenario.agent(&org, "support");
    let conversation = scenario.conversation(&org, agent.id, "5511", Some(department));
    let cutoff = now_seconds() - 100;
    let (status, body) = scenario
        .offboard(
            &scenario.offboard_token(now_seconds()),
            "event-writes",
            ACTOR,
            &rfc3339(cutoff),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let manager = scenario.manager_token();

    let (status, denied) = scenario
        .request(
            Method::POST,
            &format!(
                "/admin/v1/orgs/{}/departments/{}/invites",
                org.id, department
            ),
            &manager,
            Some(json!({ "actor_id": ACTOR })),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{denied}");

    let (status, denied) = scenario
        .request(
            Method::PUT,
            &format!(
                "/admin/v1/orgs/{}/departments/{}/members",
                org.id, department
            ),
            &manager,
            Some(json!({ "actor_ids": [ACTOR] })),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{denied}");

    let (status, denied) = scenario
        .request(
            Method::POST,
            &format!(
                "/admin/v1/orgs/{}/conversations/{}/assign",
                org.id, conversation.id
            ),
            &manager,
            Some(json!({ "actor_id": ACTOR })),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{denied}");

    let reactivate = scenario.actor_token_at(cutoff + 10);
    let (status, body) = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{}/agents", org.id),
            &reactivate,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (status, body) = scenario
        .request(
            Method::POST,
            &format!(
                "/admin/v1/orgs/{}/departments/{}/invites",
                org.id, department
            ),
            &manager,
            Some(json!({ "actor_id": ACTOR })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let (status, body) = scenario
        .request(
            Method::PUT,
            &format!(
                "/admin/v1/orgs/{}/departments/{}/members",
                org.id, department
            ),
            &manager,
            Some(json!({ "actor_ids": [ACTOR] })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = scenario
        .request(
            Method::POST,
            &format!(
                "/admin/v1/orgs/{}/conversations/{}/assign",
                org.id, conversation.id
            ),
            &manager,
            Some(json!({ "actor_id": ACTOR })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let stored = scenario
        .store
        .conversations()
        .get(org.id, conversation.id)
        .expect("conversation");
    assert_eq!(
        scenario.assignment(&org, &stored).assignee_id.as_deref(),
        Some(ACTOR)
    );
}

#[tokio::test]
async fn old_tokens_are_denied_and_a_new_session_clears_the_inactive_marker() {
    let scenario = Scenario::new("tokens").await;
    let org = scenario.org.clone();
    let cutoff = now_seconds() - 100;
    let old = now_seconds() - 200;
    let (status, body) = scenario
        .offboard(
            &scenario.offboard_token(now_seconds()),
            "event-tokens",
            ACTOR,
            &rfc3339(cutoff),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let old_token = scenario.actor_token_at(old);
    let (status, body) = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{}/agents", org.id),
            &old_token,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");

    let (status, _) = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{}/events", org.id),
            &old_token,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, _) = scenario
        .request(
            Method::POST,
            &format!(
                "/admin/v1/orgs/{}/departments/{}/invites",
                org.id, "019c0000-0000-7000-8000-000000000000"
            ),
            &old_token,
            Some(json!({ "actor_id": OTHER_ACTOR })),
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let fresh = scenario.actor_token_at(cutoff + 10);
    let (status, body) = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{}/agents", org.id),
            &fresh,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let state = scenario
        .store
        .actor_offboarding()
        .state(org.id, ACTOR)
        .expect("state")
        .expect("offboarding state");
    assert_eq!(state.cutoff_at, cutoff);
    assert_eq!(state.inactive_at, None);

    let (status, _) = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{}/agents", org.id),
            &old_token,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn fractional_cutoff_rounds_up_and_denies_the_floor_second() {
    let scenario = Scenario::new("fraction").await;
    let org = scenario.org.clone();
    let floor = now_seconds() - 100;
    let cutoff = format!("{}.500Z", rfc3339(floor).trim_end_matches('Z'));
    let (status, body) = scenario
        .offboard(
            &scenario.offboard_token(now_seconds()),
            "event-fraction",
            ACTOR,
            &cutoff,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["cutoff_at"], json!(floor + 1));

    let floor_token = scenario.actor_token_at(floor);
    let (status, body) = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{}/agents", org.id),
            &floor_token,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
    let state = scenario
        .store
        .actor_offboarding()
        .state(org.id, ACTOR)
        .expect("state")
        .expect("offboarding state");
    assert_eq!(state.cutoff_at, floor + 1);
    assert!(state.inactive_at.is_some());

    let fresh = scenario.actor_token_at(floor + 1);
    let (status, body) = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{}/agents", org.id),
            &fresh,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let state = scenario
        .store
        .actor_offboarding()
        .state(org.id, ACTOR)
        .expect("state")
        .expect("offboarding state");
    assert_eq!(state.cutoff_at, floor + 1);
    assert_eq!(state.inactive_at, None);
}

#[tokio::test]
async fn a_stale_event_never_removes_a_new_association() {
    let scenario = Scenario::new("stale").await;
    let org = scenario.org.clone();
    let department = scenario.department(&org, "Support");
    let cutoff = now_seconds() - 100;
    let (status, body) = scenario
        .offboard(
            &scenario.offboard_token(now_seconds()),
            "event-current",
            ACTOR,
            &rfc3339(cutoff),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let fresh = scenario.actor_token_at(cutoff + 10);
    let (status, body) = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{}/agents", org.id),
            &fresh,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let manager = scenario.manager_token();
    let (status, body) = scenario
        .request(
            Method::PUT,
            &format!(
                "/admin/v1/orgs/{}/departments/{}/members",
                org.id, department
            ),
            &manager,
            Some(json!({ "actor_ids": [ACTOR] })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (status, stale) = scenario
        .offboard(
            &scenario.offboard_token(now_seconds()),
            "event-late",
            ACTOR,
            &rfc3339(cutoff - 50),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{stale}");
    assert_eq!(
        scenario.count(
            "SELECT COUNT(*) FROM department_memberships WHERE org_id = ?1 AND actor_id = ?2",
            &[&org.id.to_string(), ACTOR]
        ),
        1
    );
    let state = scenario
        .store
        .actor_offboarding()
        .state(org.id, ACTOR)
        .expect("state")
        .expect("offboarding state");
    assert_eq!(state.cutoff_at, cutoff);
    assert_eq!(state.inactive_at, None);

    let newer = now_seconds() - 10;
    let (status, body) = scenario
        .offboard(
            &scenario.offboard_token(now_seconds()),
            "event-newer",
            ACTOR,
            &rfc3339(newer),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        scenario.count(
            "SELECT COUNT(*) FROM department_memberships WHERE org_id = ?1 AND actor_id = ?2",
            &[&org.id.to_string(), ACTOR]
        ),
        0
    );
}

#[tokio::test]
async fn concurrent_assignment_and_offboarding_leave_the_conversation_unassigned() {
    let scenario = Scenario::new("concurrent").await;
    let org = scenario.org.clone();
    let department = scenario.department(&org, "Support");
    let agent = scenario.agent(&org, "support");
    let conversation = scenario.conversation(&org, agent.id, "5511", Some(department));
    let manager = scenario.manager_token();
    let token = scenario.offboard_token(now_seconds());
    let (status, body) = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{}/agents", org.id),
            &manager,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let cutoff = rfc3339(now_seconds() - 10);
    let assign_path = format!(
        "/admin/v1/orgs/{}/conversations/{}/assign",
        org.id, conversation.id
    );
    let offboard_body =
        json!({ "event_id": "event-concurrent", "actor_id": ACTOR, "cutoff": cutoff });
    let assignment = scenario.request(
        Method::POST,
        &assign_path,
        &manager,
        Some(json!({ "actor_id": ACTOR })),
    );
    let offboarding = scenario.request(
        Method::POST,
        "/v1/internal/actors/offboard",
        &token,
        Some(offboard_body),
    );
    let (assignment, offboarding) = tokio::join!(assignment, offboarding);
    assert_eq!(offboarding.0, StatusCode::OK, "{}", offboarding.1);
    assert!(
        assignment.0 == StatusCode::OK || assignment.0 == StatusCode::CONFLICT,
        "unexpected assignment answer: {} {}",
        assignment.0,
        assignment.1
    );
    let stored = scenario
        .store
        .conversations()
        .get(org.id, conversation.id)
        .expect("conversation");
    let assignment = scenario.assignment(&org, &stored);
    assert_eq!(assignment.assignee_id, None);
    assert_eq!(assignment.assigned_at, None);
}

#[tokio::test]
async fn offboarding_preserves_conversation_status_department_and_history() {
    let scenario = Scenario::new("preserves").await;
    let org = scenario.org.clone();
    let department = scenario.department(&org, "Support");
    let agent = scenario.agent(&org, "support");
    let open = scenario.conversation(&org, agent.id, "5511", Some(department));
    scenario.assign(&org, &open, ACTOR);
    scenario.message(&org, &open, "first");
    scenario.message(&org, &open, "second");
    let transferred = scenario.conversation(&org, agent.id, "5522", Some(department));
    scenario
        .store
        .conversations()
        .transfer(org.id, transferred.id, None, None, "{}".to_owned())
        .expect("transfers");
    scenario.assign(&org, &transferred, ACTOR);
    let closed = scenario.conversation(&org, agent.id, "5533", Some(department));
    scenario.assign(&org, &closed, ACTOR);
    scenario
        .store
        .conversations()
        .close_audited(org.id, closed.id, 2, MANAGER.to_owned())
        .expect("closes");

    let cutoff = now_seconds() - 100;
    let (status, body) = scenario
        .offboard(
            &scenario.offboard_token(now_seconds()),
            "event-preserves",
            ACTOR,
            &rfc3339(cutoff),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["removed"]["conversation_assignments"], json!(2));

    let open = scenario
        .store
        .conversations()
        .get(org.id, open.id)
        .expect("open conversation");
    assert_eq!(open.status.as_text(), "open");
    assert_eq!(scenario.assignment(&org, &open).assignee_id, None);
    assert_eq!(open.target_department, Some(department));
    assert_eq!(
        scenario.count(
            "SELECT COUNT(*) FROM messages WHERE org_id = ?1 AND conversation_id = ?2",
            &[&org.id.to_string(), &open.id.to_string()]
        ),
        2
    );
    let transferred = scenario
        .store
        .conversations()
        .get(org.id, transferred.id)
        .expect("transferred conversation");
    assert_eq!(transferred.status.as_text(), "transferred");
    assert_eq!(scenario.assignment(&org, &transferred).assignee_id, None);
    assert_eq!(transferred.target_department, Some(department));
    let closed = scenario
        .store
        .conversations()
        .get(org.id, closed.id)
        .expect("closed conversation");
    assert_eq!(closed.status.as_text(), "closed");
    assert_eq!(
        scenario.assignment(&org, &closed).assignee_id.as_deref(),
        Some(ACTOR)
    );

    let events = scenario.events(&open);
    let assignment: Vec<&(String, String)> = events
        .iter()
        .filter(|(kind, _)| kind == "assignment.changed")
        .collect();
    let last = assignment.last().expect("unassignment event");
    let payload: Value = serde_json::from_str(&last.1).expect("payload");
    assert_eq!(payload["status"], json!("open"));
    assert_eq!(payload["assignee_id"], Value::Null);
    let audits = scenario.count(
        "SELECT COUNT(*) FROM audit_log WHERE org_id = ?1 AND entity_id = ?2 AND action = 'assign' AND actor_kind = 'system'",
        &[&org.id.to_string(), &open.id.to_string()],
    );
    assert_eq!(audits, 1);
}

#[tokio::test]
async fn connected_event_stream_receives_the_system_unassignment() {
    let scenario = Scenario::new("stream").await;
    let org = scenario.org.clone();
    let department = scenario.department(&org, "Support");
    let agent = scenario.agent(&org, "support");
    let conversation = scenario.conversation(&org, agent.id, "5511", Some(department));
    scenario.assign(&org, &conversation, ACTOR);
    let mut feed = connect(
        &scenario.base,
        &scenario.admin_token(),
        org.id,
        scenario.latest_event(),
    )
    .await;

    let (status, body) = scenario
        .offboard(
            &scenario.offboard_token(now_seconds()),
            "event-stream",
            ACTOR,
            &rfc3339(now_seconds() - 100),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let first = feed.next_event().await;
    let second = feed.next_event().await;
    assert_eq!(first["kind"], json!("conversation.updated"));
    assert_eq!(second["kind"], json!("assignment.changed"));
    for event in [&first, &second] {
        assert_eq!(event["conversation_id"], json!(conversation.id.to_string()));
        assert_eq!(event["payload"]["status"], json!("open"));
        assert_eq!(event["payload"]["assignee_id"], Value::Null);
    }
}

#[tokio::test]
async fn an_open_event_stream_ends_when_the_actor_is_offboarded() {
    let scenario = Scenario::new("open-stream").await;
    let org = scenario.org.clone();
    let department = scenario.department(&org, "Support");
    let agent = scenario.agent(&org, "support");
    let conversation = scenario.conversation(&org, agent.id, "5511", Some(department));
    scenario.assign(&org, &conversation, ACTOR);
    let issued_at = now_seconds() - 10;
    let token = scenario.actor_token_at(issued_at);
    let delivered = scenario.latest_event();
    let mut feed = connect(&scenario.base, &token, org.id, delivered).await;

    let (status, body) = scenario
        .offboard(
            &scenario.offboard_token(now_seconds()),
            "event-open-stream",
            ACTOR,
            &rfc3339(issued_at + 5),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let late = scenario
        .store
        .org_events()
        .record(
            org.id,
            NewOrgEvent {
                conversation_id: None,
                kind: "read.updated",
                payload: json!({ "marker": "after-the-cut" }).to_string(),
            },
        )
        .expect("records the event after the cutoff");
    assert!(
        late.seq > delivered,
        "the recorded event is newer than the stream cursor"
    );
    assert!(
        feed.ends_within(Duration::from_secs(2)).await,
        "the server ends the stream without delivering the event after the cutoff"
    );

    let reopened = Client::new()
        .get(format!(
            "{}/admin/v1/orgs/{}/events?after={}",
            scenario.base, org.id, late.seq
        ))
        .bearer_auth(&token)
        .send()
        .await
        .expect("reconnect");
    assert_eq!(reopened.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn offboarding_keeps_personal_conversations_with_the_previous_owner() {
    let scenario = Scenario::new("personal").await;
    let org = scenario.org.clone();
    let department = scenario.department(&org, "Support");
    let agent = scenario.agent(&org, "support");
    let channel = scenario
        .store
        .create_org_integration(
            org.id,
            IntegrationOwner::Member(ACTOR.to_owned()),
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({}),
            None,
        )
        .expect("creates the member line");
    let integration: poph_types::IntegrationId = channel.id.parse().expect("integration id");
    let personal = scenario.conversation(&org, agent.id, "5511", None);
    let connection =
        rusqlite::Connection::open(scenario.store.harness_path()).expect("opens the database");
    connection
        .execute(
            "UPDATE conversations
                SET integration_id = ?2, personal_owner_id = ?3,
                    status = 'transferred', assignee_id = ?3, assigned_at = ?4
              WHERE id = ?1",
            rusqlite::params![
                personal.id.to_string(),
                integration.to_string(),
                ACTOR,
                1_700_000_000_i64
            ],
        )
        .expect("sets the personal conversation");
    drop(connection);
    let company = scenario.conversation(&org, agent.id, "5522", Some(department));
    scenario.assign(&org, &company, ACTOR);
    let personal_before = scenario
        .store
        .conversations()
        .get(org.id, personal.id)
        .expect("reads the personal conversation");
    let actor_token = scenario.actor_token_at(now_seconds() - 200);
    let manager_token = scenario.manager_token();
    let org_token = scenario.org_token();
    let other_token = scenario
        .signer
        .token("usr_untouched", Some(TENANT), &["operator"], &[]);

    let visible = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{}/conversations/{}", org.id, personal.id),
            &actor_token,
            None,
        )
        .await;
    assert_eq!(visible.0, StatusCode::OK, "{}", visible.1);
    assert_eq!(visible.1["personal"], json!(true));
    for (label, token) in [
        ("manager", &manager_token),
        ("org token", &org_token),
        ("another operator", &other_token),
    ] {
        let hidden = scenario
            .request(
                Method::GET,
                &format!("/admin/v1/orgs/{}/conversations/{}", org.id, personal.id),
                token,
                None,
            )
            .await;
        assert_eq!(
            hidden.0,
            StatusCode::NOT_FOUND,
            "{label} does not see the personal conversation before offboarding"
        );
    }

    let cutoff = now_seconds() - 100;
    let (status, body) = scenario
        .offboard(
            &scenario.offboard_token(now_seconds()),
            "event-personal",
            ACTOR,
            &rfc3339(cutoff),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["removed"]["conversation_assignments"], json!(1));

    let personal_after = scenario
        .store
        .conversations()
        .get(org.id, personal.id)
        .expect("reads the personal conversation");
    assert_eq!(personal_after, personal_before);
    assert_eq!(personal_after.personal_owner_id.as_deref(), Some(ACTOR));
    let personal_assignment = scenario.assignment(&org, &personal_after);
    assert_eq!(personal_assignment.assignee_id.as_deref(), Some(ACTOR));
    assert_eq!(personal_assignment.assigned_at, Some(1_700_000_000));
    assert_eq!(
        scenario
            .store
            .conversations()
            .get(org.id, company.id)
            .expect("reads the company conversation")
            .status
            .as_text(),
        "open"
    );
    let company_assignment = scenario.assignment(
        &org,
        &scenario
            .store
            .conversations()
            .get(org.id, company.id)
            .expect("reads the company conversation"),
    );
    assert_eq!(company_assignment.assignee_id, None);

    let old_token = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{}/conversations/{}", org.id, personal.id),
            &actor_token,
            None,
        )
        .await;
    assert_ne!(
        old_token.0,
        StatusCode::OK,
        "the offboarded owner cannot read the personal conversation"
    );
    for (label, token) in [
        ("manager", &manager_token),
        ("org token", &org_token),
        ("another operator", &other_token),
    ] {
        let hidden = scenario
            .request(
                Method::GET,
                &format!("/admin/v1/orgs/{}/conversations/{}", org.id, personal.id),
                token,
                None,
            )
            .await;
        assert_eq!(
            hidden.0,
            StatusCode::NOT_FOUND,
            "{label} does not receive the personal conversation after offboarding"
        );
    }
}
