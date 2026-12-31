use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::time::Duration;

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use axum::http::StatusCode;
use poph_server::ServerState;
use poph_store::{
    Agent, Audience, Conversation, ConversationStatus, Direction, Level, NewAgent, NewConversation,
    NewDepartment, NewMessage, NewOrg, Org, Origin, Page, Role, Store,
};
use poph_types::{AgentId, ConversationId, HarnessConfig, OrgId};
use rand_core::OsRng;
use reqwest::{Client, Method};
use serde_json::{Value, json};
use tokio::sync::oneshot;

struct Scenario {
    dir: PathBuf,
    store: Arc<Store>,
    config: HarnessConfig,
}

impl Scenario {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "poph-conversas-transferencia-{label}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("dados")).expect("data folder");
        let mut config = HarnessConfig::default();
        config.data.directory = dir.join("dados");
        config.validate().expect("valid configuration");
        let clock = Arc::new(AtomicI64::new(1_000_000));
        let store = Store::open(&config)
            .expect("opens the database")
            .with_clock(Arc::new(move || clock.fetch_add(10, Ordering::SeqCst)));
        Self {
            dir,
            store: Arc::new(store),
            config,
        }
    }

    fn state(&self) -> ServerState {
        ServerState::new(Arc::clone(&self.store), self.config.clone()).expect("server state")
    }

    fn org(&self, slug: &str) -> Org {
        self.store
            .orgs()
            .create(NewOrg {
                name: format!("Org {slug}"),
                slug: slug.to_owned(),
                config_json: String::new(),
            })
            .expect("creates the org")
    }

    fn token(&self, org: OrgId, label: &str) -> String {
        let secret = format!("segredo-{label}");
        let salt = SaltString::generate(&mut OsRng);
        let hash = Argon2::default()
            .hash_password(secret.as_bytes(), &salt)
            .expect("hash argon2")
            .to_string();
        let created = self
            .store
            .tokens()
            .create(Some(org), label, &hash)
            .expect("creates the token");
        format!("poph_{}_{secret}", created.id)
    }

    fn agent(&self, org: &Org, slug: &str) -> Agent {
        self.store
            .agents()
            .create(
                org.id,
                NewAgent {
                    name: format!("Agente {slug}"),
                    slug: slug.to_owned(),
                    ..NewAgent::default()
                },
            )
            .expect("creates the agent")
    }

    fn department(&self, org: &Org, name: &str) -> poph_types::DepartmentId {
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

    fn token_with_level(&self, org: OrgId, label: &str, level: Level) -> String {
        let secret = format!("secret-{label}");
        let salt = SaltString::generate(&mut OsRng);
        let hash = Argon2::default()
            .hash_password(secret.as_bytes(), &salt)
            .expect("hash argon2")
            .to_string();
        let created = self
            .store
            .tokens()
            .create_with_access(Some(org), label, &hash, Some(level), Audience::Api)
            .expect("creates the token");
        format!("poph_{}_{secret}", created.id)
    }

    fn message(&self, org: OrgId, conversation: ConversationId, text: &str) {
        self.store
            .messages()
            .write(
                org,
                NewMessage {
                    conversation_id: conversation,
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
            .expect("writes the message");
    }

    fn message_texts(&self, org: OrgId, conversation: ConversationId) -> Vec<String> {
        self.store
            .messages()
            .list(org, conversation, Page::with_limit(100))
            .expect("lists the messages")
            .into_iter()
            .map(|message| message.text)
            .collect()
    }

    fn audit_count(&self, org: OrgId, action: &str) -> usize {
        self.store
            .audit()
            .list(org, Page::with_limit(100))
            .expect("lists the audit")
            .into_iter()
            .filter(|entry| entry.action == action && entry.entity == "conversation")
            .count()
    }

    fn event_count(&self, org: OrgId, conversation: ConversationId, kind: &str) -> usize {
        self.store
            .org_events()
            .list_since(org, None, 1_000)
            .expect("lists the events")
            .into_iter()
            .filter(|event| event.conversation_id == Some(conversation) && event.kind == kind)
            .count()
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
    status: StatusCode,
    json: Value,
    text: String,
}

async fn request_with_headers(
    base: &str,
    method: Method,
    path: &str,
    token: &str,
    headers: &[(&str, &str)],
    body: Option<Value>,
) -> Response {
    let client = Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .expect("HTTP client");
    let mut call = client
        .request(method, format!("{base}{path}"))
        .bearer_auth(token);
    for (name, value) in headers {
        call = call.header(*name, *value);
    }
    if let Some(payload) = body {
        call = call.json(&payload);
    }
    let response = call.send().await.expect("HTTP request");
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    let json = serde_json::from_str(&text).unwrap_or(Value::Null);
    Response { status, json, text }
}

async fn request(
    base: &str,
    method: Method,
    path: &str,
    token: &str,
    body: Option<Value>,
) -> Response {
    request_with_headers(base, method, path, token, &[], body).await
}

fn conversation(c: &Scenario, org: &Org, agent: AgentId, peer: &str) -> Conversation {
    c.store
        .conversations()
        .create(
            org.id,
            NewConversation {
                agent_id: agent,
                integration_id: None,
                channel: "whatsapp".to_owned(),
                external_peer: Some(peer.to_owned()),
                target_department: None,
            },
        )
        .expect("creates the conversation")
}

fn path_for(org: OrgId, conversation: impl std::fmt::Display, action: &str) -> String {
    format!("/admin/v1/orgs/{org}/conversations/{conversation}/{action}")
}

#[tokio::test]
async fn transfer_marks_conversation_and_audits_reason() {
    let c = Scenario::new("feliz");
    let org = c.org("a");
    let token = c.token(org.id, "a");
    let agent = c.agent(&org, "bia");
    let destination = c.department(&org, "Comercial");
    let target = conversation(&c, &org, agent.id, "5511");
    let (base, disable) = serve(c.state()).await;

    let response = request(
        &base,
        Method::POST,
        &path_for(org.id, target.id, "transfer"),
        &token,
        Some(json!({ "department_id": destination.to_string(), "reason": "rotina" })),
    )
    .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text);
    assert_eq!(response.json["id"], target.id.to_string());
    assert_eq!(response.json["status"], "transferred");
    assert_eq!(
        response.json["target_department_id"],
        destination.to_string()
    );

    let stored = c
        .store
        .conversations()
        .get(org.id, target.id)
        .expect("reads the conversation");
    assert_eq!(stored.status, poph_store::ConversationStatus::Transferred);
    assert_eq!(stored.target_department, Some(destination));
    assert_eq!(stored.version, target.version + 1);

    let audit = c
        .store
        .audit()
        .list(org.id, poph_store::Page::with_limit(10))
        .expect("reads the audit");
    let registration = audit
        .iter()
        .find(|registration| registration.action == "transfer")
        .expect("the transfer is audited");
    assert_eq!(registration.entity, "conversation");
    assert_eq!(
        registration.entity_id.as_deref(),
        Some(target.id.to_string().as_str())
    );
    assert_eq!(
        registration.detail_json,
        json!({
            "reason": "rotina",
            "actor": "administrador",
            "department_id": destination.to_string(),
        })
        .to_string()
    );

    let _ = disable.send(());
}

#[tokio::test]
async fn transfer_refuses_closed_conversation_from_other_org_and_invalid_body() {
    let c = Scenario::new("recusas");
    let org = c.org("a");
    let other_org = c.org("b");
    let token = c.token(org.id, "a");
    let token_b = c.token(other_org.id, "b");
    let agent = c.agent(&org, "bia");
    let agent_b = c.agent(&other_org, "leo");
    let destination = c.department(&org, "Comercial");
    let destination_b = c.department(&other_org, "Comercial");
    let target = conversation(&c, &org, agent.id, "5511");
    let from_other_org = conversation(&c, &other_org, agent_b.id, "5522");
    let closed_conversation = conversation(&c, &org, agent.id, "5533");
    c.store
        .conversations()
        .close_by_agent(org.id, closed_conversation.id, agent.id, "fim".to_owned())
        .expect("closes the conversation");
    let (base, disable) = serve(c.state()).await;

    let body = json!({ "department_id": destination.to_string(), "reason": "rotina" });
    let response = request(
        &base,
        Method::POST,
        &path_for(org.id, from_other_org.id, "transfer"),
        &token,
        Some(body.clone()),
    )
    .await;
    assert_eq!(response.status, StatusCode::NOT_FOUND, "{}", response.text);
    assert_eq!(response.json["code"], "not_found");

    let response = request(
        &base,
        Method::POST,
        &path_for(other_org.id, target.id, "transfer"),
        &token_b,
        Some(json!({ "department_id": destination_b.to_string(), "reason": "rotina" })),
    )
    .await;
    assert_eq!(response.status, StatusCode::NOT_FOUND, "{}", response.text);

    let response = request(
        &base,
        Method::POST,
        &path_for(org.id, closed_conversation.id, "transfer"),
        &token,
        Some(body.clone()),
    )
    .await;
    assert_eq!(response.status, StatusCode::CONFLICT, "{}", response.text);
    assert_eq!(response.json["code"], "conversation_closed");

    for (label, bad_body) in [
        (
            "without reason",
            json!({ "department_id": destination.to_string() }),
        ),
        (
            "motivo vazio",
            json!({ "department_id": destination.to_string(), "reason": "  " }),
        ),
        (
            "departamento malformado",
            json!({ "department_id": "nao-e-id", "reason": "rotina" }),
        ),
    ] {
        let response = request(
            &base,
            Method::POST,
            &path_for(org.id, target.id, "transfer"),
            &token,
            Some(bad_body),
        )
        .await;
        assert_eq!(
            response.status,
            StatusCode::BAD_REQUEST,
            "{label}: {}",
            response.text
        );
        assert_eq!(response.json["code"], "validation_error", "{label}");
    }

    let response = request(
        &base,
        Method::POST,
        &path_for(org.id, target.id, "transfer"),
        &token,
        Some(json!("nao-e-objeto")),
    )
    .await;
    assert_eq!(
        response.status,
        StatusCode::BAD_REQUEST,
        "{}",
        response.text
    );
    assert_eq!(response.json["code"], "invalid_request");

    let stored = c
        .store
        .conversations()
        .get(org.id, target.id)
        .expect("reads the conversation");
    assert_eq!(stored.status, poph_store::ConversationStatus::Open);
    assert_eq!(stored.version, target.version);

    let _ = disable.send(());
}

#[tokio::test]
async fn list_cuts_by_last_activity_and_refuses_invalid_value() {
    let c = Scenario::new("inatividade");
    let org = c.org("a");
    let other_org = c.org("b");
    let token = c.token(org.id, "a");
    let agent = c.agent(&org, "bia");
    let agent_b = c.agent(&other_org, "leo");
    let first = conversation(&c, &org, agent.id, "5511");
    let second = conversation(&c, &org, agent.id, "5522");
    let third = conversation(&c, &org, agent.id, "5533");
    let foreign = conversation(&c, &other_org, agent_b.id, "5511");
    let (base, disable) = serve(c.state()).await;

    let cutoff = second.created_at + 1;
    let list_url = format!(
        "/admin/v1/orgs/{}/conversations?sort=recent&limit=50&last_activity_before={cutoff}",
        org.id
    );
    let response = request(&base, Method::GET, &list_url, &token, None).await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text);
    let ids: Vec<&str> = response.json["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["id"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(ids, vec![second.id.to_string(), first.id.to_string()]);
    assert!(!ids.contains(&third.id.to_string().as_str()));
    assert!(!ids.contains(&foreign.id.to_string().as_str()));

    let response = request(
        &base,
        Method::GET,
        &format!(
            "/admin/v1/orgs/{}/conversations?last_activity_before=ontem",
            org.id
        ),
        &token,
        None,
    )
    .await;
    assert_eq!(
        response.status,
        StatusCode::BAD_REQUEST,
        "{}",
        response.text
    );
    assert_eq!(response.json["code"], "invalid_request");

    let _ = disable.send(());
}

#[tokio::test]
async fn transfer_honors_the_expected_version_and_keeps_the_history() {
    let c = Scenario::new("expected");
    let org = c.org("expected");
    let token = c.token(org.id, "admin");
    let agent = c.agent(&org, "bia");
    let support = c.department(&org, "Support");
    let sales = c.department(&org, "Sales");
    let target = conversation(&c, &org, agent.id, "5511");
    let stored_before = c
        .store
        .conversations()
        .get(org.id, target.id)
        .expect("reads the conversation");
    c.message(org.id, target.id, "first");
    c.message(org.id, target.id, "second");
    let (base, disable) = serve(c.state()).await;

    let transferred = request(
        &base,
        Method::POST,
        &path_for(org.id, target.id, "transfer"),
        &token,
        Some(json!({
            "department_id": sales.to_string(),
            "reason": "handoff",
            "expected_version": stored_before.version,
        })),
    )
    .await;
    assert_eq!(transferred.status, StatusCode::OK, "{}", transferred.text);
    assert_eq!(transferred.json["status"], "transferred");
    assert_eq!(transferred.json["target_department_id"], sales.to_string());
    assert_eq!(transferred.json["version"], stored_before.version + 1);
    assert_eq!(
        c.message_texts(org.id, target.id),
        vec!["first", "second"],
        "the history survives the transfer"
    );
    assert_eq!(c.audit_count(org.id, "transfer"), 1);
    assert_eq!(c.event_count(org.id, target.id, "assignment.changed"), 1);

    let stale = request(
        &base,
        Method::POST,
        &path_for(org.id, target.id, "transfer"),
        &token,
        Some(json!({
            "department_id": support.to_string(),
            "reason": "stale",
            "expected_version": stored_before.version,
        })),
    )
    .await;
    assert_eq!(stale.status, StatusCode::CONFLICT, "{}", stale.text);
    assert_eq!(stale.json["code"], "conversation_changed");
    assert_eq!(
        stale.json["details"]["expected_version"],
        stored_before.version
    );
    assert_eq!(
        stale.json["details"]["current_version"],
        stored_before.version + 1
    );
    assert_eq!(
        stale.json["details"]["existing"]["id"],
        target.id.to_string()
    );
    assert_eq!(
        stale.json["details"]["existing"]["target_department_id"],
        sales.to_string()
    );
    assert_eq!(
        stale.json["details"]["existing"]["version"],
        stored_before.version + 1
    );

    let stored_after = c
        .store
        .conversations()
        .get(org.id, target.id)
        .expect("reads the conversation");
    assert_eq!(stored_after.status, ConversationStatus::Transferred);
    assert_eq!(stored_after.target_department, Some(sales));
    assert_eq!(stored_after.version, stored_before.version + 1);
    assert_eq!(c.message_texts(org.id, target.id), vec!["first", "second"]);
    assert_eq!(c.audit_count(org.id, "transfer"), 1);
    assert_eq!(c.event_count(org.id, target.id, "assignment.changed"), 1);

    let _ = disable.send(());
}

#[tokio::test]
async fn transfer_accepts_if_match_and_refuses_a_stale_header() {
    let c = Scenario::new("if-match");
    let org = c.org("if-match");
    let token = c.token(org.id, "admin");
    let agent = c.agent(&org, "bia");
    let support = c.department(&org, "Support");
    let sales = c.department(&org, "Sales");
    let target = conversation(&c, &org, agent.id, "5511");
    let (base, disable) = serve(c.state()).await;

    let transferred = request_with_headers(
        &base,
        Method::POST,
        &path_for(org.id, target.id, "transfer"),
        &token,
        &[("if-match", &target.version.to_string())],
        Some(json!({
            "department_id": sales.to_string(),
            "reason": "handoff",
        })),
    )
    .await;
    assert_eq!(transferred.status, StatusCode::OK, "{}", transferred.text);
    assert_eq!(transferred.json["version"], target.version + 1);
    assert_eq!(transferred.json["target_department_id"], sales.to_string());

    let stale = request_with_headers(
        &base,
        Method::POST,
        &path_for(org.id, target.id, "transfer"),
        &token,
        &[("if-match", &target.version.to_string())],
        Some(json!({
            "department_id": support.to_string(),
            "reason": "stale",
        })),
    )
    .await;
    assert_eq!(stale.status, StatusCode::CONFLICT, "{}", stale.text);
    assert_eq!(stale.json["code"], "conversation_changed");
    assert_eq!(stale.json["details"]["current_version"], target.version + 1);

    let stored = c
        .store
        .conversations()
        .get(org.id, target.id)
        .expect("reads the conversation");
    assert_eq!(stored.target_department, Some(sales));
    assert_eq!(stored.version, target.version + 1);
    assert_eq!(c.audit_count(org.id, "transfer"), 1);

    let _ = disable.send(());
}

#[tokio::test]
async fn simultaneous_transfers_with_the_same_expected_version_let_one_win() {
    let c = Scenario::new("concurrent");
    let org = c.org("concurrent");
    let token = c.token(org.id, "admin");
    let agent = c.agent(&org, "bia");
    let sales = c.department(&org, "Sales");
    let billing = c.department(&org, "Billing");
    let target = conversation(&c, &org, agent.id, "5511");
    c.message(org.id, target.id, "keep");
    let before = c
        .store
        .conversations()
        .get(org.id, target.id)
        .expect("reads the conversation");
    let (base, disable) = serve(c.state()).await;
    let path = path_for(org.id, target.id, "transfer");

    let first = request(
        &base,
        Method::POST,
        &path,
        &token,
        Some(json!({
            "department_id": sales.to_string(),
            "reason": "first",
            "expected_version": before.version,
        })),
    );
    let second = request(
        &base,
        Method::POST,
        &path,
        &token,
        Some(json!({
            "department_id": billing.to_string(),
            "reason": "second",
            "expected_version": before.version,
        })),
    );
    let (first, second) = tokio::join!(first, second);
    let accepted = [(&first, &sales), (&second, &billing)]
        .into_iter()
        .any(|(response, _)| response.status == StatusCode::OK);
    assert!(
        accepted,
        "one transfer succeeds: {} / {}",
        first.text, second.text
    );
    for (response, department) in [(&first, &sales), (&second, &billing)] {
        if response.status == StatusCode::CONFLICT {
            assert_eq!(response.json["code"], "conversation_changed");
            assert_eq!(
                response.json["details"]["current_version"],
                before.version + 1
            );
        } else {
            assert_eq!(response.status, StatusCode::OK, "{}", response.text);
            assert_eq!(
                response.json["target_department_id"],
                department.to_string()
            );
        }
    }
    assert_eq!(
        [first.status, second.status]
            .into_iter()
            .filter(|status| *status == StatusCode::OK)
            .count(),
        1,
        "exactly one transfer wins"
    );
    assert_eq!(
        [first.status, second.status]
            .into_iter()
            .filter(|status| *status == StatusCode::CONFLICT)
            .count(),
        1,
        "the other transfer is refused"
    );
    let stored = c
        .store
        .conversations()
        .get(org.id, target.id)
        .expect("reads the conversation");
    let winner = if first.status == StatusCode::OK {
        sales
    } else {
        billing
    };
    assert_eq!(stored.status, ConversationStatus::Transferred);
    assert_eq!(stored.target_department, Some(winner));
    assert_eq!(stored.version, before.version + 1);
    assert_eq!(c.message_texts(org.id, target.id), vec!["keep"]);
    assert_eq!(c.audit_count(org.id, "transfer"), 1);
    assert_eq!(c.event_count(org.id, target.id, "assignment.changed"), 1);

    let _ = disable.send(());
}

#[tokio::test]
async fn reader_cannot_transfer_a_company_conversation() {
    let c = Scenario::new("reader");
    let org = c.org("reader");
    let reader = c.token_with_level(org.id, "reader", Level::Read);
    let agent = c.agent(&org, "bia");
    let support = c.department(&org, "Support");
    let target = conversation(&c, &org, agent.id, "5511");
    let (base, disable) = serve(c.state()).await;

    let response = request(
        &base,
        Method::POST,
        &path_for(org.id, target.id, "transfer"),
        &reader,
        Some(json!({
            "department_id": support.to_string(),
            "reason": "should fail",
        })),
    )
    .await;
    assert_eq!(response.status, StatusCode::FORBIDDEN, "{}", response.text);
    let stored = c
        .store
        .conversations()
        .get(org.id, target.id)
        .expect("reads the conversation");
    assert_eq!(stored.status, ConversationStatus::Open);
    assert_eq!(stored.target_department, None);
    assert_eq!(stored.version, target.version);
    assert_eq!(c.audit_count(org.id, "transfer"), 0);

    let _ = disable.send(());
}
