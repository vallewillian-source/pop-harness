use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use axum::body::Bytes;
use axum::http::{StatusCode, header};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use futures::{Stream, StreamExt};
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use poph_server::ServerState;
use poph_server::push_service::{PushService, PushSettings};
use poph_store::{
    Agent, Direction, FilterConversations, IntegrationOwner, Message, NewAgent, NewConversation,
    NewDepartment, NewMessage, NewOrg, NewOrgEvent, NewPushSubscription, Org, Origin, Page, Role,
    Store,
};
use poph_types::Sensitive;
use poph_types::config::{AuthLevel, AuthMode, ExternalAuthConfig, GlobalTokenConfig};
use poph_types::{ConversationId, DepartmentId, HarnessConfig, IntegrationId, OrgId};
use rand_core::OsRng;
use reqwest::Client;
use ring::signature::KeyPair as _;
use serde_json::{Value, json};
use tokio::sync::oneshot;

const ISSUER: &str = "https://auth.example.test";
const AUDIENCE: &str = "test-harness";
const TENANT_A: &str = "tenant-a";
const TENANT_B: &str = "tenant-b";
const PHONE: &str = "5511900000000";
const PERSONAL_SECRET: &str = "secret text only in Ana personal";
const GLOBAL_TOKEN: &str = "pophg_global-secret";
const VAPID_PRIVATE: &str = "IQ9Ur0ykXoHS9gzfYX0aBjy9lvdrjx_PFUXmie9YRcY";
const VAPID_PUBLIC: &str =
    "BMjQIp55pdbU8pfCBKyXcZjlmER_mXt5LqNrN1hrXbdBS5EnhIbMu3Au-RV53iIpztzNXkGI56BFB1udQ8Bq_H4";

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
        self.token_for(subject, Some(tenant), roles, &[])
    }

    fn platform_token(&self, subject: &str) -> String {
        self.token_for(subject, None, &["admin"], &["poph:platform"])
    }

    fn token_for(
        &self,
        subject: &str,
        tenant: Option<&str>,
        roles: &[&str],
        scopes: &[&str],
    ) -> String {
        let issued_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_secs() as i64;
        let mut claims = json!({
            "iss": ISSUER,
            "aud": [AUDIENCE],
            "sub": subject,
            "roles": roles,
            "scope": scopes,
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
}

fn external_config(jwks_file: PathBuf) -> ExternalAuthConfig {
    ExternalAuthConfig {
        issuer: ISSUER.to_owned(),
        audience: AUDIENCE.to_owned(),
        jwks_file: Some(jwks_file),
        clock_skew_seconds: 60,
        platform_scopes: BTreeSet::from(["poph:platform".to_owned()]),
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
        let dir = std::env::temp_dir().join(format!(
            "poph-personal-conversations-{label}-{}",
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
        config.admin.global_tokens = vec![GlobalTokenConfig {
            label: "global".to_owned(),
            hash: hash_argon2(GLOBAL_TOKEN),
        }];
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

    fn push_state(&self) -> ServerState {
        let mut state = self.state();
        state.push = Some(Arc::new(
            PushService::new(PushSettings {
                private_key: Sensitive::new(VAPID_PRIVATE.to_owned()),
                public_key: VAPID_PUBLIC.to_owned(),
                subject: "mailto:push@example.test".to_owned(),
                ttl_seconds: 60,
            })
            .expect("push service"),
        ));
        state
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

    fn token(&self, org: OrgId, label: &str) -> (String, String) {
        let secret = format!("secret-{label}");
        let hash = hash_argon2(&secret);
        let created = self
            .store
            .tokens()
            .create(Some(org), label, &hash)
            .expect("creates the token");
        (
            format!("poph_{}_{secret}", created.id),
            created.id.to_string(),
        )
    }

    fn external(&self, tenant: &str, subject: &str, roles: &[&str]) -> String {
        self.signer.token(subject, tenant, roles)
    }

    fn platform_token(&self, subject: &str) -> String {
        self.signer.platform_token(subject)
    }

    fn agent(&self, org: &Org, slug: &str, name: &str) -> Agent {
        self.store
            .agents()
            .create(
                org.id,
                NewAgent {
                    name: name.to_owned(),
                    slug: slug.to_owned(),
                    ..NewAgent::default()
                },
            )
            .expect("creates the agent")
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
            .expect("creates the department")
            .id
    }

    fn members(&self, org: &Org, department: DepartmentId, actors: &[&str]) {
        let actors: Vec<String> = actors.iter().map(|actor| (*actor).to_owned()).collect();
        self.store
            .department_memberships()
            .replace(org.id, department, &actors)
            .expect("replaces the members");
    }

    fn conversation(
        &self,
        org: &Org,
        agent: &Agent,
        department: Option<DepartmentId>,
    ) -> ConversationId {
        self.store
            .conversations()
            .create(
                org.id,
                NewConversation {
                    agent_id: agent.id,
                    integration_id: None,
                    channel: "whatsapp".to_owned(),
                    external_peer: Some(PHONE.to_owned()),
                    target_department: department,
                },
            )
            .expect("creates the conversation")
            .id
    }

    fn set_customer_name(&self, org: OrgId, conversation: ConversationId, name: &str) {
        self.store
            .conversations()
            .set_customer_name(org, conversation, name)
            .expect("sets the customer name");
    }

    fn set_personal_owner(&self, conversation: ConversationId, owner: &str) {
        let conn =
            rusqlite::Connection::open(self.store.harness_path()).expect("opens the database file");
        conn.execute_batch("PRAGMA busy_timeout = 5000;")
            .expect("sets the busy timeout");
        conn.execute(
            "UPDATE conversations SET personal_owner_id = ?1 WHERE id = ?2",
            rusqlite::params![owner, conversation.to_string()],
        )
        .expect("sets the personal owner");
    }

    fn inbound(
        &self,
        org: &Org,
        conversation: ConversationId,
        text: &str,
        external_id: &str,
    ) -> Message {
        self.store
            .messages()
            .write(
                org.id,
                NewMessage {
                    conversation_id: conversation,
                    direction: Direction::Inbound,
                    role: Role::User,
                    origin: Origin::Agent,
                    author_name: None,
                    text: text.to_owned(),
                    attachments_json: "[]".to_owned(),
                    external_id: Some(external_id.to_owned()),
                    turn_id: None,
                },
            )
            .expect("writes the inbound message")
    }

    fn assign(&self, org: &Org, conversation: ConversationId, actor: &str) {
        self.store
            .conversations()
            .assign_audited(
                org.id,
                conversation,
                Some(actor.to_owned()),
                "user:manager".to_owned(),
            )
            .expect("assigns the conversation");
    }

    fn subscribe(&self, org: &Org, actor: &str, endpoint: &str) {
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
            .expect("registers the subscription");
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

struct Response {
    status: reqwest::StatusCode,
    json: Value,
    text: String,
}

async fn send(
    base: &str,
    method: reqwest::Method,
    path: &str,
    token: &str,
    body: Option<Value>,
    if_match: Option<&str>,
) -> Response {
    let client = Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .expect("HTTP client");
    let mut call = client
        .request(method, format!("{base}{path}"))
        .bearer_auth(token);
    if let Some(payload) = body {
        call = call.json(&payload);
    }
    if let Some(version) = if_match {
        call = call.header("If-Match", version);
    }
    let response = call.send().await.expect("HTTP request");
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    let json = serde_json::from_str(&text).unwrap_or(Value::Null);
    Response { status, json, text }
}

async fn get(base: &str, path: &str, token: &str) -> Response {
    send(base, reqwest::Method::GET, path, token, None, None).await
}

async fn post(
    base: &str,
    path: &str,
    token: &str,
    body: Option<Value>,
    if_match: Option<&str>,
) -> Response {
    send(base, reqwest::Method::POST, path, token, body, if_match).await
}

fn list_path(org: OrgId, query: &str) -> String {
    if query.is_empty() {
        format!("/admin/v1/orgs/{org}/conversations")
    } else {
        format!("/admin/v1/orgs/{org}/conversations?{query}")
    }
}

fn conversation_path(org: OrgId, conversation: ConversationId) -> String {
    format!("/admin/v1/orgs/{org}/conversations/{conversation}")
}

fn item_of<'a>(response: &'a Response, id: &str) -> &'a Value {
    response.json["items"]
        .as_array()
        .unwrap_or_else(|| panic!("items: {}", response.text))
        .iter()
        .find(|item| item["id"].as_str() == Some(id))
        .unwrap_or_else(|| panic!("the conversation {id} is in the page: {}", response.text))
}

fn item_ids(response: &Response) -> Vec<String> {
    response.json["items"]
        .as_array()
        .unwrap_or_else(|| panic!("items: {}", response.text))
        .iter()
        .filter_map(|item| item["id"].as_str().map(str::to_owned))
        .collect()
}

fn assert_not_found_like(
    hidden: &Response,
    missing: &Response,
    hidden_id: &str,
    missing_id: &str,
    label: &str,
) {
    assert_eq!(
        hidden.status,
        StatusCode::NOT_FOUND,
        "hidden response for {label}: {}",
        hidden.text
    );
    assert_eq!(
        missing.status,
        StatusCode::NOT_FOUND,
        "missing response for {label}: {}",
        missing.text
    );
    let hidden_body = hidden.text.replace(hidden_id, "<id>");
    let missing_body = missing.text.replace(missing_id, "<id>");
    assert_eq!(
        hidden_body, missing_body,
        "the hidden conversation answers the same 404 body as a missing one for {label}"
    );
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
    let mut call = Client::new().get(&url).bearer_auth(token);
    if let Some(id) = last_event_id {
        call = call.header("Last-Event-ID", id.to_string());
    }
    let response = call.send().await.expect("opens the stream");
    let status = response.status();
    if status != StatusCode::OK {
        let body = response.text().await.unwrap_or_default();
        panic!("the stream answered {status}: {body}");
    }
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    assert!(
        content_type.starts_with("text/event-stream"),
        "unexpected content type: {content_type}"
    );
    SseClient::new(response)
}

#[tokio::test]
async fn personal_conversation_is_protected_across_conversations_events_and_push() {
    let c = Scenario::new("isolation");
    let org = c.org("a", TENANT_A);
    let agent = c.agent(&org, "bia", "Bia Attendant");
    let support = c.department(&org, "Support");
    c.members(&org, support, &["user:ana", "user:bruno"]);

    let company = c.conversation(&org, &agent, Some(support));
    let personal = c.conversation(&org, &agent, None);
    c.set_personal_owner(personal, "user:ana");
    c.set_customer_name(org.id, personal, "Private Contact");
    c.set_customer_name(org.id, company, "Company Contact");
    c.inbound(&org, company, "company hello", "MSG-COMPANY");
    c.inbound(&org, personal, PERSONAL_SECRET, "MSG-PERSONAL");
    c.assign(&org, company, "user:ana");

    let other_org = c.org("b", TENANT_B);
    let other_agent = c.agent(&other_org, "bia", "Bia Attendant");
    let other_company = c.conversation(&other_org, &other_agent, None);
    c.inbound(
        &other_org,
        other_company,
        "company hello in the other org",
        "MSG-OTHER-COMPANY",
    );

    let ana = c.external(TENANT_A, "ana", &["operator"]);
    let bruno = c.external(TENANT_A, "bruno", &["operator"]);
    let gerente = c.external(TENANT_A, "gerente", &["manager"]);
    let admin = c.external(TENANT_A, "admin", &["admin"]);
    let reader = c.external(TENANT_A, "reader", &["viewer"]);
    let (token, token_actor) = c.token(org.id, "console");
    let platform = c.platform_token("ana");
    let global_token = GLOBAL_TOKEN.to_owned();
    let carla = c.external(TENANT_B, "carla", &["operator"]);

    let personal_id = personal.to_string();
    let company_id = company.to_string();
    let other_company_id = other_company.to_string();
    let missing = ConversationId::generate();
    let missing_id = missing.to_string();

    let (base, disable) = serve(c.state()).await;

    let hidden_actors = [
        ("bruno", &bruno, org.id),
        ("gerente", &gerente, org.id),
        ("admin", &admin, org.id),
        ("reader", &reader, org.id),
        ("org token", &token, org.id),
        ("platform ana", &platform, org.id),
        ("global token", &global_token, org.id),
        ("carla", &carla, other_org.id),
    ];
    for (label, token, path_org) in hidden_actors {
        let hidden = get(
            &base,
            &conversation_path(path_org, personal),
            token.as_str(),
        )
        .await;
        let absent = get(&base, &conversation_path(path_org, missing), token.as_str()).await;
        assert_not_found_like(&hidden, &absent, &personal_id, &missing_id, label);

        let hidden_messages = get(
            &base,
            &format!("{}/messages", conversation_path(path_org, personal)),
            token.as_str(),
        )
        .await;
        let absent_messages = get(
            &base,
            &format!("{}/messages", conversation_path(path_org, missing)),
            token.as_str(),
        )
        .await;
        assert_not_found_like(
            &hidden_messages,
            &absent_messages,
            &personal_id,
            &missing_id,
            &format!("{label} messages"),
        );
    }

    for (label, token) in [
        ("bruno", &bruno),
        ("gerente", &gerente),
        ("admin", &admin),
        ("org token", &token),
        ("platform ana", &platform),
        ("global token", &global_token),
    ] {
        let actions: Vec<(&str, Option<Value>, Option<&str>)> = vec![
            (
                "transfer",
                Some(json!({"department_id": support.to_string(), "reason": "try"})),
                None,
            ),
            ("assign", Some(json!({"actor_id": "user:ana"})), None),
            ("takeover", None, None),
            ("handback", None, None),
            ("close", None, Some("1")),
            ("reopen", None, Some("1")),
            (
                "messages",
                Some(json!({
                    "text": "trying",
                    "client_message_id": "try-personal",
                    "attachment_ids": []
                })),
                None,
            ),
            ("read", None, None),
        ];
        for (action, body, if_match) in actions {
            let hidden = post(
                &base,
                &format!(
                    "/admin/v1/orgs/{}/conversations/{}/{}",
                    org.id, personal, action
                ),
                token.as_str(),
                body.clone(),
                if_match,
            )
            .await;
            let absent = post(
                &base,
                &format!(
                    "/admin/v1/orgs/{}/conversations/{}/{}",
                    org.id, missing, action
                ),
                token.as_str(),
                body,
                if_match,
            )
            .await;
            assert_not_found_like(
                &hidden,
                &absent,
                &personal_id,
                &missing_id,
                &format!("{label} {action}"),
            );
        }
    }

    let ana_personal = get(&base, &conversation_path(org.id, personal), &ana).await;
    assert_eq!(ana_personal.status, StatusCode::OK, "{}", ana_personal.text);
    assert_eq!(ana_personal.json["personal"], true);
    assert_eq!(ana_personal.json["id"], personal_id);
    let ana_messages = get(
        &base,
        &format!("{}/messages", conversation_path(org.id, personal)),
        &ana,
    )
    .await;
    assert_eq!(ana_messages.status, StatusCode::OK, "{}", ana_messages.text);
    assert!(
        ana_messages.json["items"]
            .as_array()
            .expect("messages")
            .iter()
            .any(|item| item["text"] == PERSONAL_SECRET)
    );
    let ana_company = get(&base, &conversation_path(org.id, company), &ana).await;
    assert_eq!(ana_company.status, StatusCode::OK, "{}", ana_company.text);
    assert_eq!(ana_company.json["personal"], false);

    let ana_list = get(&base, &list_path(org.id, ""), &ana).await;
    assert_eq!(ana_list.status, StatusCode::OK, "{}", ana_list.text);
    assert_eq!(item_of(&ana_list, &personal_id)["personal"], true);
    assert_eq!(item_of(&ana_list, &company_id)["personal"], false);
    assert_eq!(ana_list.json["counts"]["all"], 2);
    assert_eq!(ana_list.json["counts"]["unread"], 2);

    for (label, token) in [
        ("bruno", &bruno),
        ("gerente", &gerente),
        ("admin", &admin),
        ("reader", &reader),
        ("org token", &token),
        ("platform ana", &platform),
        ("global token", &global_token),
    ] {
        let listed = get(&base, &list_path(org.id, ""), token.as_str()).await;
        assert_eq!(listed.status, StatusCode::OK, "{}", listed.text);
        let ids = item_ids(&listed);
        assert_eq!(
            ids,
            vec![company_id.clone()],
            "list for {label} shows only the company conversation"
        );
        assert_eq!(item_of(&listed, &company_id)["personal"], false);
        assert_eq!(
            listed.json["counts"]["all"], 1,
            "counts for {label} exclude the personal conversation"
        );
        assert_eq!(
            listed.json["counts"]["unread"], 1,
            "unread counts for {label} exclude the personal conversation"
        );

        let searched = get(
            &base,
            &list_path(org.id, "q=Private%20Contact"),
            token.as_str(),
        )
        .await;
        assert!(
            item_ids(&searched).is_empty(),
            "search for {label}: {}",
            searched.text
        );
        assert_eq!(searched.json["counts"]["all"], 0);

        let by_phone = get(
            &base,
            &list_path(org.id, &format!("q={PHONE}")),
            token.as_str(),
        )
        .await;
        assert_eq!(
            item_ids(&by_phone),
            vec![company_id.clone()],
            "phone search for {label} skips the personal conversation"
        );

        let company_only = get(&base, &list_path(org.id, "line=company"), token.as_str()).await;
        assert_eq!(item_ids(&company_only), vec![company_id.clone()]);
        let mine_personal = get(
            &base,
            &list_path(org.id, "line=personal&line_owner=me"),
            token.as_str(),
        )
        .await;
        assert!(
            item_ids(&mine_personal).is_empty(),
            "my personal conversations for {label}: {}",
            mine_personal.text
        );
        let personal_only = get(&base, &list_path(org.id, "line=personal"), token.as_str()).await;
        assert!(
            item_ids(&personal_only).is_empty(),
            "personal line for {label}"
        );
    }

    let ana_search = get(&base, &list_path(org.id, "q=Private%20Contact"), &ana).await;
    assert_eq!(item_ids(&ana_search), vec![personal_id.clone()]);
    assert_eq!(ana_search.json["counts"]["all"], 1);
    let ana_phone = get(&base, &list_path(org.id, &format!("q={PHONE}")), &ana).await;
    assert_eq!(
        item_ids(&ana_phone),
        vec![company_id.clone(), personal_id.clone()]
    );
    let ana_company_only = get(&base, &list_path(org.id, "line=company"), &ana).await;
    assert_eq!(item_ids(&ana_company_only), vec![company_id.clone()]);
    let ana_mine_personal = get(
        &base,
        &list_path(org.id, "line=personal&line_owner=me"),
        &ana,
    )
    .await;
    assert_eq!(item_ids(&ana_mine_personal), vec![personal_id.clone()]);
    assert_eq!(item_of(&ana_mine_personal, &personal_id)["personal"], true);
    let ana_personal_only = get(&base, &list_path(org.id, "line=personal"), &ana).await;
    assert_eq!(item_ids(&ana_personal_only), vec![personal_id.clone()]);

    let carla_list = get(&base, &list_path(other_org.id, ""), &carla).await;
    assert_eq!(carla_list.status, StatusCode::OK, "{}", carla_list.text);
    assert_eq!(item_ids(&carla_list), vec![other_company_id.clone()]);

    for (label, token) in [
        ("ana", &ana),
        ("bruno", &bruno),
        ("gerente", &gerente),
        ("admin", &admin),
        ("reader", &reader),
        ("org token", &token),
        ("platform ana", &platform),
        ("global token", &global_token),
    ] {
        let operation = get(
            &base,
            &format!("/admin/v1/orgs/{}/operation", org.id),
            token.as_str(),
        )
        .await;
        assert_eq!(operation.status, StatusCode::OK, "{}", operation.text);
        assert_eq!(
            operation.json["ai"]["count"], 0,
            "operation AI count for {label} excludes the personal conversation"
        );
        assert_eq!(
            operation.json["team"]["count"], 1,
            "operation team count for {label} counts only the company conversation"
        );
        assert_eq!(
            operation.json["queue"]["count"], 0,
            "operation queue for {label}"
        );
    }

    let version = ana_personal.json["version"].as_u64().expect("version");
    for (path, body, if_match, expected) in [
        (
            "transfer",
            Some(json!({"department_id": support.to_string(), "reason": "owner try"})),
            None,
            StatusCode::CONFLICT,
        ),
        (
            "assign",
            Some(json!({"actor_id": null})),
            None,
            StatusCode::CONFLICT,
        ),
        ("handback", None, None, StatusCode::CONFLICT),
        ("takeover", None, None, StatusCode::CONFLICT),
    ] {
        let response = post(
            &base,
            &format!(
                "/admin/v1/orgs/{}/conversations/{}/{}",
                org.id, personal, path
            ),
            &ana,
            body,
            if_match,
        )
        .await;
        assert_eq!(
            response.status, expected,
            "the personal owner cannot {path}: {}",
            response.text
        );
        let current = get(&base, &conversation_path(org.id, personal), &ana).await;
        assert_eq!(current.json["version"], version);
        assert_eq!(current.json["status"], "open");
        assert!(current.json["target_department_id"].is_null());
    }

    let sent = post(
        &base,
        &format!(
            "/admin/v1/orgs/{}/conversations/{}/messages",
            org.id, personal
        ),
        &ana,
        Some(json!({
            "text": "owner reply",
            "client_message_id": "owner-personal-reply",
            "attachment_ids": []
        })),
        None,
    )
    .await;
    assert_eq!(sent.status, StatusCode::CREATED, "{}", sent.text);
    assert_eq!(sent.json["conversation"]["personal"], true);

    let current = get(&base, &conversation_path(org.id, personal), &ana).await;
    let current_version = current.json["version"].as_u64().expect("version");
    let closed = post(
        &base,
        &format!("/admin/v1/orgs/{}/conversations/{}/close", org.id, personal),
        &ana,
        None,
        Some(&current_version.to_string()),
    )
    .await;
    assert_eq!(closed.status, StatusCode::OK, "{}", closed.text);
    assert_eq!(closed.json["status"], "closed");
    assert_eq!(closed.json["personal"], true);
    let closed_version = closed.json["version"].as_u64().expect("version");
    let reopened = post(
        &base,
        &format!(
            "/admin/v1/orgs/{}/conversations/{}/reopen",
            org.id, personal
        ),
        &ana,
        None,
        Some(&closed_version.to_string()),
    )
    .await;
    assert_eq!(reopened.status, StatusCode::OK, "{}", reopened.text);
    assert_eq!(reopened.json["status"], "transferred");
    assert_eq!(reopened.json["assignee_id"], "user:ana");
    assert_eq!(reopened.json["personal"], true);
    let reopened_version = reopened.json["version"].as_u64().expect("version");
    let reopened_again = post(
        &base,
        &format!(
            "/admin/v1/orgs/{}/conversations/{}/reopen",
            org.id, personal
        ),
        &ana,
        None,
        Some(&reopened_version.to_string()),
    )
    .await;
    assert_eq!(
        reopened_again.status,
        StatusCode::OK,
        "{}",
        reopened_again.text
    );
    assert_eq!(reopened_again.json["status"], "transferred");
    assert_eq!(reopened_again.json["assignee_id"], "user:ana");

    let subscribed = [
        ("ana", "user:ana", &ana),
        ("bruno", "user:bruno", &bruno),
        ("gerente", "user:gerente", &gerente),
        ("admin", "user:admin", &admin),
        ("reader", "user:reader", &reader),
        ("token", token_actor.as_str(), &token),
    ];
    for (label, actor, _) in subscribed {
        c.subscribe(&org, actor, &format!("https://push.example.test/{label}"));
    }
    let targets: std::collections::BTreeSet<String> = c
        .store
        .push_subscriptions()
        .targets(org.id, personal)
        .expect("reads the push targets")
        .into_iter()
        .map(|target| target.subscription.actor_id)
        .collect();
    assert_eq!(
        targets,
        std::collections::BTreeSet::from(["user:ana".to_owned()]),
        "a personal conversation targets only its owner over Web Push"
    );
    for (label, actor, _) in subscribed {
        let target = c
            .store
            .push_subscriptions()
            .target_for_actor(
                org.id,
                personal,
                actor,
                (actor != token_actor.as_str()).then_some(actor),
            )
            .expect("reads the notification target");
        assert_eq!(
            target.is_some(),
            actor == "user:ana",
            "notification target for {label}"
        );
    }
    let platform_target = c
        .store
        .push_subscriptions()
        .target_for_actor(org.id, personal, "user:ana", None)
        .expect("reads the platform notification target");
    assert!(
        platform_target.is_none(),
        "a platform identity with the owner actor id is still not a person"
    );

    let head = c.store.org_events().head(org.id).expect("reads the head");
    let mut ana_feed = connect(&base, &ana, org.id, Some(head), None).await;
    let mut bruno_feed = connect(&base, &bruno, org.id, Some(head), None).await;
    let mut gerente_feed = connect(&base, &gerente, org.id, Some(head), None).await;
    let mut reader_feed = connect(&base, &reader, org.id, Some(head), None).await;
    let mut token_feed = connect(&base, &token, org.id, Some(head), None).await;
    let mut platform_feed = connect(&base, &platform, org.id, Some(head), None).await;
    let mut global_feed = connect(&base, &global_token, org.id, Some(head), None).await;

    c.inbound(&org, personal, "second personal secret", "MSG-PERSONAL-2");
    let personal_event = c
        .store
        .org_events()
        .list_since(org.id, Some(head), 100)
        .expect("reads the new events")
        .into_iter()
        .find(|event| event.conversation_id == Some(personal) && event.kind == "message.created")
        .expect("the personal message event");
    let delivered = ana_feed
        .event_within(Duration::from_secs(5))
        .await
        .expect("the owner receives the personal event");
    assert_eq!(delivered["seq"], personal_event.seq);
    assert_eq!(delivered["conversation_id"], personal_id);
    for (label, feed) in [
        ("bruno", &mut bruno_feed),
        ("gerente", &mut gerente_feed),
        ("reader", &mut reader_feed),
        ("org token", &mut token_feed),
        ("platform ana", &mut platform_feed),
        ("global token", &mut global_feed),
    ] {
        assert!(
            feed.event_within(Duration::from_millis(700))
                .await
                .is_none(),
            "the personal event does not reach {label}"
        );
    }

    let mut ana_resumed = connect(&base, &ana, org.id, Some(head), None).await;
    let replayed = ana_resumed
        .event_within(Duration::from_secs(5))
        .await
        .expect("the owner receives the missed personal event after reconnecting");
    assert_eq!(replayed["seq"], personal_event.seq);

    let mut bruno_resumed = connect(&base, &bruno, org.id, Some(head), None).await;
    assert!(
        bruno_resumed
            .event_within(Duration::from_millis(700))
            .await
            .is_none(),
        "reconnecting does not deliver the personal event to another operator"
    );
    let mut gerente_resumed = connect(&base, &gerente, org.id, None, Some(head)).await;
    assert!(
        gerente_resumed
            .event_within(Duration::from_millis(700))
            .await
            .is_none(),
        "resuming from the last event id does not deliver the personal event to a manager"
    );

    let notification_path = format!(
        "/admin/v1/orgs/{}/notifications/events/{}",
        org.id, personal_event.seq
    );
    let ana_notification = get(&base, &notification_path, &ana).await;
    assert_eq!(
        ana_notification.status,
        StatusCode::OK,
        "{}",
        ana_notification.text
    );
    assert_eq!(ana_notification.json["notify"], true);
    assert_eq!(
        ana_notification.json["notification"]["conversation_id"],
        personal_id
    );
    for (label, token) in [
        ("bruno", &bruno),
        ("gerente", &gerente),
        ("admin", &admin),
        ("reader", &reader),
        ("org token", &token),
        ("platform ana", &platform),
        ("global token", &global_token),
    ] {
        let response = get(&base, &notification_path, token.as_str()).await;
        assert_eq!(response.status, StatusCode::OK, "{}", response.text);
        assert_eq!(
            response.json,
            json!({"notify": false}),
            "the notification decision for {label} is negative"
        );
    }

    let _ = disable.send(());
}

#[test]
fn store_visibility_rule_keeps_personal_conversations_with_their_owner() {
    let c = Scenario::new("store-rule");
    let org = c.org("a", TENANT_A);
    let other_org = c.org("b", TENANT_B);
    let agent = c.agent(&org, "bia", "Bia Attendant");
    let company = c.conversation(&org, &agent, None);
    let personal = c.conversation(&org, &agent, None);
    c.set_personal_owner(personal, "user:ana");
    let other = c.conversation(&other_org, &c.agent(&other_org, "bia", "Bia"), None);
    let filter = |actor: &str| FilterConversations {
        viewer: Some(actor.to_owned()),
        person: (actor != "token:org").then(|| actor.to_owned()),
        ..FilterConversations::default()
    };
    let listed = |filter: &FilterConversations| -> Vec<ConversationId> {
        c.store
            .conversations()
            .list_filter(org.id, filter, Page::with_limit(50))
            .expect("lists the conversations")
            .into_iter()
            .map(|conversation| conversation.id)
            .collect()
    };
    assert_eq!(listed(&filter("user:ana")), vec![company, personal]);
    assert_eq!(listed(&filter("user:bruno")), vec![company]);
    assert_eq!(listed(&filter("user:manager")), vec![company]);
    assert_eq!(listed(&filter("token:org")), vec![company]);
    assert_eq!(
        c.store
            .conversations()
            .list_filter(other_org.id, &filter("user:carla"), Page::with_limit(50))
            .expect("lists the other org")
            .into_iter()
            .map(|conversation| conversation.id)
            .collect::<Vec<_>>(),
        vec![other]
    );
    assert!(
        c.store
            .conversations()
            .changed_since(None, 100)
            .expect("reads the changes")
            .iter()
            .all(|conversation| conversation.personal_owner_id.is_none())
    );
}

#[test]
fn personal_reopen_keeps_the_conversation_owner_on_a_reserved_agent_line() {
    let c = Scenario::new("reopen-reserved");
    let org = c.org("a", TENANT_A);
    let channel = c
        .store
        .create_org_integration(
            org.id,
            IntegrationOwner::Member("user:bob".to_owned()),
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({}),
            None,
        )
        .expect("creates the member channel");
    let integration: IntegrationId = channel.id.parse().expect("integration id");
    let anchor = c
        .store
        .agents()
        .no_assistant_anchor(org.id)
        .expect("reads the anchor")
        .expect("anchor exists");
    let conversation = c
        .store
        .conversations()
        .create(
            org.id,
            NewConversation {
                agent_id: anchor,
                integration_id: Some(integration),
                channel: "whatsapp".to_owned(),
                external_peer: Some(PHONE.to_owned()),
                target_department: None,
            },
        )
        .expect("creates the conversation");
    c.set_personal_owner(conversation.id, "user:ana");
    let current = c
        .store
        .conversations()
        .get(org.id, conversation.id)
        .expect("reads the conversation");
    let closed = c
        .store
        .conversations()
        .close_audited(
            org.id,
            conversation.id,
            current.version,
            "user:ana".to_owned(),
        )
        .expect("closes the conversation");
    let reopened = c
        .store
        .conversations()
        .reopen_audited(
            org.id,
            conversation.id,
            closed.version,
            "user:ana".to_owned(),
        )
        .expect("reopens the conversation");
    assert_eq!(reopened.status.as_text(), "transferred");
    let assignments = c
        .store
        .conversations()
        .assignments(org.id, std::slice::from_ref(&conversation.id))
        .expect("reads the assignment");
    assert_eq!(
        assignments
            .get(&conversation.id)
            .and_then(|assignment| assignment.assignee_id.as_deref()),
        Some("user:ana"),
        "a reserved-agent line reopens to the conversation owner, not the line owner"
    );
    assert_eq!(reopened.personal_owner_id.as_deref(), Some("user:ana"));
}

#[tokio::test]
async fn platform_identity_and_push_subscriptions_use_explicit_person_eligibility() {
    let c = Scenario::new("platform");
    let org = c.org("a", TENANT_A);
    let agent = c.agent(&org, "bia", "Bia Attendant");
    let company = c.conversation(&org, &agent, None);
    let personal = c.conversation(&org, &agent, None);
    c.set_personal_owner(personal, "user:ana");
    let inbound = c.inbound(&org, personal, PERSONAL_SECRET, "MSG-PLATFORM-SECRET");
    let ana = c.external(TENANT_A, "ana", &["operator"]);
    let platform = c.platform_token("ana");
    let global_token = GLOBAL_TOKEN.to_owned();
    let personal_id = personal.to_string();
    let company_id = company.to_string();
    let missing = ConversationId::generate();
    let missing_id = missing.to_string();
    let (base, disable) = serve(c.push_state()).await;

    for (label, token) in [("platform", &platform), ("global", &global_token)] {
        let hidden = get(&base, &conversation_path(org.id, personal), token.as_str()).await;
        let absent = get(&base, &conversation_path(org.id, missing), token.as_str()).await;
        assert_not_found_like(
            &hidden,
            &absent,
            &personal_id,
            &missing_id,
            &format!("{label} detail"),
        );
        let listed = get(&base, &list_path(org.id, ""), token.as_str()).await;
        assert_eq!(listed.status, StatusCode::OK, "{}", listed.text);
        assert_eq!(item_ids(&listed), vec![company_id.clone()]);
        assert_eq!(listed.json["counts"]["all"], 1);
        let searched = get(
            &base,
            &list_path(org.id, "line=personal&line_owner=me"),
            token.as_str(),
        )
        .await;
        assert!(item_ids(&searched).is_empty());
        let operation = get(
            &base,
            &format!("/admin/v1/orgs/{}/operation", org.id),
            token.as_str(),
        )
        .await;
        assert_eq!(operation.status, StatusCode::OK, "{}", operation.text);
    }

    for (label, token, actor_id) in [
        ("platform", &platform, "user:ana"),
        ("global", &global_token, "global:global"),
    ] {
        let response = post(
            &base,
            &format!("/admin/v1/orgs/{}/push/subscriptions", org.id),
            token.as_str(),
            Some(json!({
                "endpoint": format!("https://push.example.test/{label}"),
                "keys": {"p256dh": "p256dh", "auth": "auth"}
            })),
            None,
        )
        .await;
        assert_eq!(
            response.status,
            StatusCode::CREATED,
            "{label}: {}",
            response.text
        );
        assert_eq!(response.json["actor_id"], actor_id);
    }
    let ana_subscription = post(
        &base,
        &format!("/admin/v1/orgs/{}/push/subscriptions", org.id),
        &ana,
        Some(json!({
            "endpoint": "https://push.example.test/real-ana",
            "keys": {"p256dh": "p256dh", "auth": "auth"}
        })),
        None,
    )
    .await;
    assert_eq!(
        ana_subscription.status,
        StatusCode::CREATED,
        "{}",
        ana_subscription.text
    );

    let target_endpoints: Vec<String> = c
        .store
        .push_subscriptions()
        .targets(org.id, personal)
        .expect("reads the push targets")
        .into_iter()
        .map(|target| target.subscription.endpoint)
        .collect();
    assert_eq!(
        target_endpoints,
        vec!["https://push.example.test/real-ana".to_owned()],
        "only the person eligible subscription receives the personal push"
    );
    assert!(
        c.store
            .push_subscriptions()
            .target_for_actor(org.id, personal, "user:ana", None)
            .expect("reads the platform notification target")
            .is_none()
    );
    assert!(
        c.store
            .push_subscriptions()
            .target_for_actor(org.id, personal, "user:ana", Some("user:ana"))
            .expect("reads the person notification target")
            .is_some()
    );

    let event = c
        .store
        .org_events()
        .list_since(org.id, None, 100)
        .expect("reads events")
        .into_iter()
        .find(|event| {
            event.conversation_id == Some(personal)
                && event.kind == "message.created"
                && event.payload.contains(&inbound.id.to_string())
        })
        .expect("the personal message event");
    let page = get(
        &base,
        &format!("/admin/v1/orgs/{}/events/page?after=0", org.id),
        &platform,
    )
    .await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.text);
    assert!(
        page.json["events"].as_array().expect("events").is_empty(),
        "the platform feed does not disclose the personal event: {}",
        page.text
    );
    let page = get(
        &base,
        &format!("/admin/v1/orgs/{}/events/page?after=0", org.id),
        &global_token,
    )
    .await;
    assert!(
        page.json["events"].as_array().expect("events").is_empty(),
        "the global token feed does not disclose the personal event: {}",
        page.text
    );
    for (label, token) in [("platform", &platform), ("global", &global_token)] {
        let notification = get(
            &base,
            &format!(
                "/admin/v1/orgs/{}/notifications/events/{}",
                org.id, event.seq
            ),
            token.as_str(),
        )
        .await;
        assert_eq!(notification.json, json!({"notify": false}), "{label}");
    }
    let ana_page = get(
        &base,
        &format!("/admin/v1/orgs/{}/events/page?after=0", org.id),
        &ana,
    )
    .await;
    assert!(
        ana_page.json["events"]
            .as_array()
            .expect("events")
            .iter()
            .any(|item| item["seq"] == event.seq),
        "the person owner sees her event: {}",
        ana_page.text
    );
    let _ = disable.send(());
}

#[tokio::test]
async fn retention_orphaned_conversation_events_are_hidden_from_replay_and_paging() {
    let c = Scenario::new("retention");
    let org = c.org("a", TENANT_A);
    let agent = c.agent(&org, "bia", "Bia Attendant");
    let personal = c.conversation(&org, &agent, None);
    c.set_personal_owner(personal, "user:ana");
    let inbound = c.inbound(&org, personal, PERSONAL_SECRET, "MSG-RETENTION");
    let genuine = c
        .store
        .org_events()
        .record(
            org.id,
            NewOrgEvent {
                conversation_id: None,
                kind: "integration.updated",
                payload: json!({"integration_id": "line"}).to_string(),
            },
        )
        .expect("records a genuine organization event");
    let orphan = c
        .store
        .org_events()
        .list_since(org.id, None, 100)
        .expect("reads events")
        .into_iter()
        .find(|event| {
            event.conversation_id == Some(personal)
                && event.kind == "message.created"
                && event.payload.contains(&inbound.id.to_string())
        })
        .expect("the personal message event");
    let personal_id = personal.to_string();
    let message_id = inbound.id.to_string();
    let cutoff = c.store.now() + 1_000_000;
    let scan = c
        .store
        .retention()
        .scan_table(org.id, cutoff, false)
        .expect("runs retention");
    assert!(scan.conversations >= 1, "the empty conversation is deleted");
    assert!(c.store.conversations().get(org.id, personal).is_err());
    let raw = c
        .store
        .org_events()
        .list_since(org.id, None, 100)
        .expect("reads raw events")
        .into_iter()
        .find(|event| event.seq == orphan.seq)
        .expect("the event row survives with its conversation cleared");
    assert_eq!(raw.conversation_id, None);

    for (label, viewer, actor, person) in [
        ("manager", None, Some("user:manager"), Some("user:manager")),
        (
            "owner",
            Some("user:ana"),
            Some("user:ana"),
            Some("user:ana"),
        ),
        ("token", None, Some("token:org"), None),
        ("no person", None, None, None),
    ] {
        let visible = c
            .store
            .org_events()
            .list_visible_since_as(org.id, viewer, actor, person, None, 100)
            .expect("reads visible events");
        let seqs: Vec<u64> = visible.iter().map(|event| event.seq).collect();
        assert!(
            !seqs.contains(&orphan.seq),
            "the orphaned conversation event stays hidden for {label}"
        );
        assert!(
            seqs.contains(&genuine.seq),
            "the genuine organization event stays visible for {label}"
        );
    }

    let manager = c.external(TENANT_A, "manager", &["manager"]);
    let ana = c.external(TENANT_A, "ana", &["operator"]);
    let platform = c.platform_token("ana");
    let global_token = GLOBAL_TOKEN.to_owned();
    let (base, disable) = serve(c.state()).await;
    for (label, token) in [
        ("manager", &manager),
        ("owner", &ana),
        ("platform", &platform),
        ("global", &global_token),
    ] {
        let page = get(
            &base,
            &format!("/admin/v1/orgs/{}/events/page?after=0", org.id),
            token.as_str(),
        )
        .await;
        assert_eq!(page.status, StatusCode::OK, "{}", page.text);
        assert!(
            !page.text.contains(&personal_id),
            "the paged replay for {label} hides the conversation id: {}",
            page.text
        );
        assert!(
            !page.text.contains(&message_id),
            "the paged replay for {label} hides the message id: {}",
            page.text
        );
        assert!(
            page.json["events"]
                .as_array()
                .expect("events")
                .iter()
                .any(|event| event["seq"] == genuine.seq),
            "the genuine organization event reaches {label}: {}",
            page.text
        );
    }

    for (label, token) in [
        ("manager", &manager),
        ("platform", &platform),
        ("global", &global_token),
    ] {
        let mut feed = connect(&base, token, org.id, Some(0), None).await;
        let event = feed
            .event_within(Duration::from_secs(5))
            .await
            .expect("the genuine organization event is replayed");
        assert_eq!(event["seq"], genuine.seq, "replay for {label}");
        assert_eq!(event["kind"], "integration.updated");
        assert!(
            feed.event_within(Duration::from_millis(700))
                .await
                .is_none(),
            "no orphaned event is replayed for {label}"
        );
    }
    let _ = disable.send(());
}

#[tokio::test]
async fn hidden_personal_assignment_does_not_admit_a_department_row() {
    let c = Scenario::new("department-leak");
    let org = c.org("a", TENANT_A);
    let agent = c.agent(&org, "bia", "Bia Attendant");
    let support = c.department(&org, "Support");
    let personal = c.conversation(&org, &agent, Some(support));
    c.set_personal_owner(personal, "user:ana");
    let conn = rusqlite::Connection::open(c.store.harness_path()).expect("opens the database");
    conn.execute_batch("PRAGMA busy_timeout = 5000;")
        .expect("sets the busy timeout");
    conn.execute(
        "UPDATE conversations SET assignee_id = 'user:bob', assigned_at = 1 WHERE id = ?1",
        rusqlite::params![personal.to_string()],
    )
    .expect("assigns the hidden personal conversation to a nonmember");
    let bob = c.external(TENANT_A, "bob", &["operator"]);
    let (base, disable) = serve(c.state()).await;
    let response = get(
        &base,
        &format!("/admin/v1/orgs/{}/conversations/department-counts", org.id),
        &bob,
    )
    .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text);
    let departments = response.json["departments"]
        .as_array()
        .unwrap_or_else(|| panic!("departments: {}", response.text));
    assert!(
        !departments
            .iter()
            .any(|department| department["department_id"] == support.to_string()),
        "a hidden personal assignment alone must not admit the department row: {}",
        response.text
    );
    let _ = disable.send(());
}
