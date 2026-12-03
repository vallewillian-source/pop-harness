use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::time::Duration;

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use axum::http::StatusCode;
use poph_server::ServerState;
use poph_store::{Agent, Conversation, NewAgent, NewConversation, NewDepartment, NewOrg, Org, Store};
use poph_types::{AgentId, HarnessConfig, OrgId};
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

async fn request(
    base: &str,
    method: Method,
    path: &str,
    token: &str,
    body: Option<Value>,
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
    let response = call.send().await.expect("HTTP request");
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    let json = serde_json::from_str(&text).unwrap_or(Value::Null);
    Response {
        status,
        json,
        text,
    }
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
