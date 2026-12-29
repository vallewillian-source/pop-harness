use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use poph_server::ServerState;
use poph_store::{
    Conversation, ExecutionStart, ExecutionState, FlowTransition, NewConversation, NewRecord,
    Store, StoredExecution, TransitionEffect, TransitionEvent, TransitionExtras,
};
use poph_types::config::GlobalTokenConfig;
use poph_types::{
    ActionActor, AgentId, EventActor, ExecutionStatus, FlowId, HarnessConfig, OrgId,
    RecordEventKind, RecordId, RevisionId,
};
use rand_core::OsRng;
use reqwest::{Client, Method, StatusCode};
use serde_json::{Value, json};
use tokio::sync::oneshot;

const TOKEN_GLOBAL: &str = "pophg_teste-global-fx29";

fn hash_argon2(value: &str) -> String {
    let sal = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(value.as_bytes(), &sal)
        .expect("hash argon2")
        .to_string()
}

struct Scenario {
    base: String,
    client: Client,
    directory: PathBuf,
    store: Arc<Store>,
    disable: Option<oneshot::Sender<()>>,
}

impl Scenario {
    async fn new(label: &str) -> Self {
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let directory = std::env::temp_dir().join(format!(
            "poph-fichas-{label}-{}-{stamp}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(directory.join("dados")).expect("data folder");

        let mut config = HarnessConfig::default();
        config.data.directory = directory.join("dados");
        config.server.port = 7482;
        config.admin.global_tokens = vec![GlobalTokenConfig {
            label: "teste".to_owned(),
            hash: hash_argon2(TOKEN_GLOBAL),
        }];
        config.validate().expect("valid configuration");

        let store = Arc::new(Store::open(&config).expect("opens the database"));
        let state = ServerState::new(Arc::clone(&store), config).expect("server state");

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("ephemeral port");
        let address = listener.local_addr().expect("local address");
        let (disable, signal) = oneshot::channel();
        tokio::spawn(async move {
            let _ = poph_server::serve_at(listener, state, async {
                let _ = signal.await;
            })
            .await;
        });

        let scenario = Self {
            base: format!("http://{address}"),
            client: Client::builder()
                .timeout(Duration::from_secs(20))
                .build()
                .expect("HTTP client"),
            directory,
            store,
            disable: Some(disable),
        };
        scenario.wait_until_up().await;
        scenario
    }

    async fn wait_until_up(&self) {
        let start = Instant::now();
        loop {
            match self
                .client
                .get(format!("{}/healthz", self.base))
                .send()
                .await
            {
                Ok(response) if response.status().is_success() => return,
                _ if start.elapsed() < Duration::from_secs(10) => {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                other => panic!("server did not start: {other:?}"),
            }
        }
    }

    async fn send_request(
        &self,
        method: Method,
        path: &str,
        token: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut request = self
            .client
            .request(method, format!("{}{path}", self.base))
            .bearer_auth(token);
        if let Some(value) = body {
            request = request.json(&value);
        }
        let response = request.send().await.expect("HTTP request");
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        let json = if text.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text).unwrap_or(Value::String(text))
        };
        (status, json)
    }

    async fn get(&self, path: &str, token: &str) -> (StatusCode, Value) {
        self.send_request(Method::GET, path, token, None).await
    }

    async fn create_org(&self, slug: &str) -> String {
        let (status, body) = self
            .send_request(
                Method::POST,
                "/admin/v1/orgs",
                TOKEN_GLOBAL,
                Some(json!({ "name": format!("Org {slug}"), "slug": slug })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "create org: {body}");
        body["id"].as_str().expect("id da org").to_owned()
    }

    async fn create_token(&self, org: &str) -> String {
        let (status, body) = self
            .send_request(
                Method::POST,
                &format!("/admin/v1/orgs/{org}/tokens"),
                TOKEN_GLOBAL,
                Some(json!({ "label": "token de teste" })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "create token: {body}");
        body["value"].as_str().expect("token value").to_owned()
    }

    async fn create_agent(&self, org: &str, token: &str, slug: &str) -> String {
        let (status, body) = self
            .send_request(
                Method::POST,
                &format!("/admin/v1/orgs/{org}/agents"),
                token,
                Some(json!({ "name": format!("Agente {slug}"), "slug": slug })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "create agent: {body}");
        body["id"].as_str().expect("agent id").to_owned()
    }

    fn connection(&self) -> rusqlite::Connection {
        let conn =
            rusqlite::Connection::open(self.store.harness_path()).expect("abre o banco do teste");
        conn.busy_timeout(Duration::from_secs(10))
            .expect("tempo de espera do banco");
        conn
    }

    fn published_flow(&self, org: &str, slug: &str) -> (FlowId, RevisionId) {
        let conn = self.connection();
        let flow = uuid::Uuid::now_v7().to_string();
        let revision = uuid::Uuid::now_v7().to_string();
        conn.execute(
            "INSERT INTO flows (id, org_id, slug, name, description, status, draft_source,
                                 current_revision, version)
             VALUES (?1, ?2, ?3, ?4, '', 'active', '', 1, 1)",
            rusqlite::params![flow, org, slug, format!("Fluxo {slug}")],
        )
        .expect("grava o fluxo");
        conn.execute(
            "INSERT INTO flow_revisions (id, org_id, flow_id, number, source, source_sha256,
                                        definition_json, schema_version, published_at, published_by,
                                        resolutions_json)
             VALUES (?1, ?2, ?3, 1, 'flow()', 'sha', '{}', 1, 1, 'admin_token', '{}')",
            rusqlite::params![revision, org, flow],
        )
        .expect("writes the revision");
        (
            flow.parse().expect("flow id"),
            revision.parse().expect("revision id"),
        )
    }

    fn release(&self, org: &str, agent: &str, flow: FlowId) {
        self.store
            .flows()
            .release(parse_org(org), parse_agent(agent), flow)
            .expect("grants the flow to the agent");
    }

    fn standalone_case(&self, org: &str, agent: &str, channel: &str) -> RecordId {
        self.store
            .cases()
            .create(
                parse_org(org),
                NewRecord {
                    conversation_id: None,
                    agent_id: parse_agent(agent),
                    channel: channel.to_owned(),
                    external_peer: Some(format!("cliente-ficticio-{}", uuid::Uuid::now_v7())),
                },
            )
            .expect("creates the Case")
            .id
    }

    fn conversation(&self, org: &str, agent: &str, channel: &str) -> (Conversation, RecordId) {
        let conversation = self
            .store
            .conversations()
            .create(
                parse_org(org),
                NewConversation {
                    agent_id: parse_agent(agent),
                    integration_id: None,
                    channel: channel.to_owned(),
                    external_peer: Some(format!("cliente-ficticio-{}", uuid::Uuid::now_v7())),
                    target_department: None,
                },
            )
            .expect("creates the conversation");
        let case = self
            .store
            .cases()
            .by_conversation(parse_org(org), conversation.id)
            .expect("reads the Case")
            .expect("the conversation has a Case")
            .id;
        (conversation, case)
    }

    fn close_conversation(&self, org: &str, conversation: &Conversation) {
        self.store
            .conversations()
            .close_audited(
                parse_org(org),
                conversation.id,
                conversation.version,
                "teste-fx29".to_owned(),
            )
            .expect("closes the conversation");
    }

    fn start_execution(
        &self,
        org: &str,
        agent: &str,
        case: RecordId,
        flow: FlowId,
        revision: RevisionId,
    ) -> StoredExecution {
        self.release(org, agent, flow);
        self.store
            .executions()
            .start_execution(
                parse_org(org),
                ExecutionStart {
                    idempotency_key: None,
                    case,
                    flow,
                    revision,
                    actor: EventActor::Agent,
                    actor_ref: Some("agente-de-teste"),
                    jev_decision: None,
                    initial_state: ExecutionState {
                        status: ExecutionStatus::Active,
                        current_node: "collect".to_owned(),
                        data_json: "{}".to_owned(),
                        acting_actors: Vec::new(),
                        result: None,
                        reason: None,
                    },
                    inbound_effects: Vec::new(),
                },
            )
            .expect("opens the execution")
    }

    fn answer_name(&self, org: &str, stored: &StoredExecution, name: &str) {
        let transition = FlowTransition {
            new_state: ExecutionState {
                status: ExecutionStatus::Active,
                current_node: "collect".to_owned(),
                data_json: json!({ "collect": { "name": name } }).to_string(),
                acting_actors: vec![ActionActor::Agent],
                result: None,
                reason: None,
            },
            events: vec![TransitionEvent {
                kind: RecordEventKind::FieldsFilled,
                actor_kind: EventActor::Agent,
                payload_json: json!({ "step": "collect", "fields": ["name"] }).to_string(),
            }],
            effects: Vec::new(),
            closes_service: false,
            repeated: false,
            rule_error: false,
        };
        self.store
            .executions()
            .apply_transition(
                parse_org(org),
                stored.execution.id,
                stored.execution.version,
                &transition,
                &format!("collect-{}", uuid::Uuid::now_v7()),
                TransitionExtras {
                    actor_ref: None,
                    closed_by: None,
                    close_reason: None,
                },
            )
            .expect("registra o campo respondido");
    }

    async fn paginate(&self, org: &str, token: &str, filters: &str, limit: u32) -> Vec<String> {
        let mut ids = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..100 {
            let mut path = format!("/admin/v1/orgs/{org}/cases?limit={limit}{filters}");
            if let Some(current) = &cursor {
                path.push_str(&format!("&cursor={current}"));
            }
            let (status, body) = self.get(&path, token).await;
            assert_eq!(status, StatusCode::OK, "listar: {body}");
            let items = body["items"].as_array().expect("items");
            assert!(
                items.len() <= limit as usize,
                "page larger than the limit: {} items",
                items.len()
            );
            ids.extend(items.iter().map(item_id));
            cursor = body["next_cursor"].as_str().map(str::to_owned);
            if cursor.is_none() {
                return ids;
            }
        }
        panic!("pagination did not finish in 100 pages");
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        if let Some(disable) = self.disable.take() {
            let _ = disable.send(());
        }
        let _ = fs::remove_dir_all(&self.directory);
    }
}

fn parse_org(id: &str) -> OrgId {
    id.parse().expect("id de org")
}

fn parse_agent(id: &str) -> AgentId {
    id.parse().expect("agent id")
}

fn item_id(item: &Value) -> String {
    item["id"].as_str().expect("id no item").to_owned()
}

fn code(body: &Value) -> &str {
    body["code"].as_str().unwrap_or("")
}

fn id_set(ids: &[String]) -> BTreeSet<String> {
    ids.iter().cloned().collect()
}

#[tokio::test]
async fn isolated_and_combined_filters() {
    let c = Scenario::new("filtros").await;
    let org = c.create_org("filtros-a").await;
    let token = c.create_token(&org).await;
    let x = c.create_agent(&org, &token, "agente-x").await;
    let y = c.create_agent(&org, &token, "agente-y").await;

    let f1 = c.standalone_case(&org, &x, "whatsapp");
    let (conversation2, f2) = c.conversation(&org, &x, "console");
    c.close_conversation(&org, &conversation2);
    let f3 = c.standalone_case(&org, &y, "whatsapp");
    let (conversation4, f4) = c.conversation(&org, &y, "whatsapp");
    c.close_conversation(&org, &conversation4);

    let org_b = c.create_org("filtros-b").await;
    let token_b = c.create_token(&org_b).await;
    let xb = c.create_agent(&org_b, &token_b, "agente-b").await;
    c.standalone_case(&org_b, &xb, "whatsapp");

    let (f1, f2, f3, f4) = (
        f1.to_string(),
        f2.to_string(),
        f3.to_string(),
        f4.to_string(),
    );
    let cases: Vec<(&str, String, Vec<String>)> = vec![
        (
            "without filter",
            String::new(),
            vec![f1.clone(), f2.clone(), f3.clone(), f4.clone()],
        ),
        (
            "status=open",
            "&status=open".to_owned(),
            vec![f1.clone(), f3.clone()],
        ),
        (
            "status=closed",
            "&status=closed".to_owned(),
            vec![f2.clone(), f4.clone()],
        ),
        (
            "agente X",
            format!("&agent={x}"),
            vec![f1.clone(), f2.clone()],
        ),
        (
            "agente Y",
            format!("&agent={y}"),
            vec![f3.clone(), f4.clone()],
        ),
        (
            "channel=whatsapp",
            "&channel=whatsapp".to_owned(),
            vec![f1.clone(), f3.clone(), f4.clone()],
        ),
        (
            "channel=console",
            "&channel=console".to_owned(),
            vec![f2.clone()],
        ),
        (
            "status=closed + agente Y + channel=whatsapp",
            format!("&status=closed&agent={y}&channel=whatsapp"),
            vec![f4.clone()],
        ),
        (
            "status=open + channel=console",
            "&status=open&channel=console".to_owned(),
            vec![],
        ),
        (
            "since=0",
            "&since=0".to_owned(),
            vec![f1.clone(), f2.clone(), f3.clone(), f4.clone()],
        ),
        (
            "since no futuro",
            "&since=9223372036854775807".to_owned(),
            vec![],
        ),
    ];
    for (name, filters, expected) in &cases {
        let (status, body) = c
            .get(
                &format!("/admin/v1/orgs/{org}/cases?limit=200{filters}"),
                &token,
            )
            .await;
        assert_eq!(status, StatusCode::OK, "caso {name}: {body}");
        let seen: Vec<String> = body["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(item_id)
            .collect();
        assert_eq!(
            id_set(&seen),
            id_set(expected),
            "case `{name}` returned a different set"
        );
        assert_eq!(seen.len(), expected.len(), "caso `{name}` repetiu item");
    }

    for (filter, field) in [
        ("status=aberta", "status"),
        ("agent=nao-e-um-id", ""),
        ("channel=", "channel"),
        ("since=ontem", "since"),
    ] {
        let (status, body) = c
            .get(&format!("/admin/v1/orgs/{org}/cases?{filter}"), &token)
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{filter}: {body}");
        assert!(
            matches!(code(&body), "validation_error" | "invalid_id"),
            "{filter} must come out with a validation code: {body}"
        );
        if !field.is_empty() {
            assert_eq!(body["details"]["field"], field, "{filter}: {body}");
        }
    }
}

#[tokio::test]
async fn cursor_pagination_does_not_repeat_or_skip() {
    let c = Scenario::new("paginacao").await;
    let org = c.create_org("paginacao-a").await;
    let token = c.create_token(&org).await;
    let x = c.create_agent(&org, &token, "agente-x").await;
    let y = c.create_agent(&org, &token, "agente-y").await;
    for _ in 0..5 {
        c.standalone_case(&org, &x, "whatsapp");
    }
    for _ in 0..2 {
        c.standalone_case(&org, &y, "whatsapp");
    }

    let (status, body) = c
        .get(&format!("/admin/v1/orgs/{org}/cases?limit=200"), &token)
        .await;
    assert_eq!(status, StatusCode::OK);
    let entire: Vec<String> = body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(item_id)
        .collect();
    assert_eq!(entire.len(), 7);

    let paged = c.paginate(&org, &token, "", 2).await;
    assert_eq!(paged, entire, "pages of 2 differ from the whole list");
    assert_eq!(id_set(&paged).len(), 7, "item repeated between pages");

    let (_, only_x) = c
        .get(
            &format!("/admin/v1/orgs/{org}/cases?limit=200&agent={x}"),
            &token,
        )
        .await;
    let only_x: Vec<String> = only_x["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(item_id)
        .collect();
    assert_eq!(only_x.len(), 5);
    let paged_x = c.paginate(&org, &token, &format!("&agent={x}"), 2).await;
    assert_eq!(paged_x, only_x, "pagination with a different filter");

    let (_, full_page) = c
        .get(&format!("/admin/v1/orgs/{org}/cases?limit=7"), &token)
        .await;
    assert_eq!(full_page["items"].as_array().unwrap().len(), 7);
    let cursor = full_page["next_cursor"]
        .as_str()
        .expect("cursor of the full page");
    let (_, after) = c
        .get(
            &format!("/admin/v1/orgs/{org}/cases?limit=7&cursor={cursor}"),
            &token,
        )
        .await;
    assert!(after["items"].as_array().unwrap().is_empty());
    assert!(after["next_cursor"].is_null());

    let (status, error) = c
        .get(
            &format!("/admin/v1/orgs/{org}/cases?cursor=nao-e-cursor"),
            &token,
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{error}");
    assert_eq!(code(&error), "invalid_request");
    assert_eq!(error["details"]["field"], "cursor");
}

#[tokio::test]
async fn case_from_another_org_returns_404_on_read_routes() {
    let c = Scenario::new("isolamento").await;
    let org_a = c.create_org("isolamento-a").await;
    let token_a = c.create_token(&org_a).await;
    let agent_a = c.create_agent(&org_a, &token_a, "agente-a").await;
    let case_a = c.standalone_case(&org_a, &agent_a, "whatsapp");

    let org_b = c.create_org("isolamento-b").await;
    let token_b = c.create_token(&org_b).await;
    let agent_b = c.create_agent(&org_b, &token_b, "agente-b").await;
    let case_b = c.standalone_case(&org_b, &agent_b, "whatsapp");

    let case_b_text = case_b.to_string();
    let missing_id = uuid::Uuid::now_v7().to_string();

    for path in [
        format!("/admin/v1/orgs/{org_a}/cases/{case_b_text}"),
        format!("/admin/v1/orgs/{org_a}/cases/{case_b_text}/events"),
        format!("/admin/v1/orgs/{org_a}/cases/{missing_id}"),
        format!("/admin/v1/orgs/{org_a}/cases/{missing_id}/events"),
    ] {
        let (status, body) = c.get(&path, &token_a).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}: {body}");
        assert_eq!(code(&body), "not_found", "{path}: {body}");
    }
    let (status, body) = c
        .get(
            &format!("/admin/v1/orgs/{org_a}/cases/{case_b_text}"),
            TOKEN_GLOBAL,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");

    let (status, list) = c
        .get(&format!("/admin/v1/orgs/{org_a}/cases"), &token_a)
        .await;
    assert_eq!(status, StatusCode::OK);
    let ids: Vec<String> = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(item_id)
        .collect();
    assert_eq!(ids, vec![case_a.to_string()]);

    for path in [
        format!("/admin/v1/orgs/{org_b}/cases"),
        format!("/admin/v1/orgs/{org_b}/cases/{case_b_text}"),
        format!("/admin/v1/orgs/{org_b}/cases/{case_b_text}/events"),
    ] {
        let (status, body) = c.get(&path, &token_a).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}: {body}");
    }

    let (status, _) = c
        .get(
            &format!("/admin/v1/orgs/{org_b}/cases/{case_b_text}"),
            &token_b,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn events_in_seq_order_with_pagination() {
    let c = Scenario::new("eventos").await;
    let org = c.create_org("eventos-a").await;
    let token = c.create_token(&org).await;
    let agent = c.create_agent(&org, &token, "agente-x").await;
    let (flow, revision) = c.published_flow(&org, "schedule-visit");
    let case = c.standalone_case(&org, &agent, "whatsapp");
    let stored = c.start_execution(&org, &agent, case, flow, revision);
    c.answer_name(&org, &stored, "Ana Test");

    let path = format!("/admin/v1/orgs/{org}/cases/{case}/events");
    let (status, all_events) = c.get(&format!("{path}?limit=200"), &token).await;
    assert_eq!(status, StatusCode::OK, "{all_events}");
    let items = all_events["items"].as_array().unwrap();
    let seqs: Vec<i64> = items.iter().map(|i| i["seq"].as_i64().unwrap()).collect();
    assert!(
        seqs.len() >= 3,
        "expected opening, start and field: {seqs:?}"
    );
    let expected_seqs: Vec<i64> = (1..=seqs.len() as i64).collect();
    assert_eq!(seqs, expected_seqs, "seq out of order or with a hole");
    let kinds: Vec<&str> = items.iter().map(|i| i["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds.first(), Some(&"case_opened"));
    assert!(kinds.contains(&"flow_started"), "{kinds:?}");
    assert_eq!(kinds.last(), Some(&"fields_filled"), "{kinds:?}");

    let mut paginados: Vec<i64> = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..100 {
        let mut current = format!("{path}?limit=1");
        if let Some(value) = &cursor {
            current.push_str(&format!("&cursor={value}"));
        }
        let (status, page) = c.get(&current, &token).await;
        assert_eq!(status, StatusCode::OK, "{page}");
        assert!(page["items"].as_array().unwrap().len() <= 1);
        paginados.extend(
            page["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|i| i["seq"].as_i64().unwrap()),
        );
        cursor = page["next_cursor"].as_str().map(str::to_owned);
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(
        paginados, seqs,
        "pagination by seq differs from the whole list"
    );

    let (_, after_second) = c.get(&format!("{path}?cursor=2&limit=200"), &token).await;
    let from_third: Vec<i64> = after_second["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["seq"].as_i64().unwrap())
        .collect();
    assert_eq!(from_third, seqs[2..].to_vec());

    let (status, error) = c.get(&format!("{path}?cursor=abc"), &token).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{error}");
    assert_eq!(code(&error), "invalid_request");
}

#[tokio::test]
async fn execution_with_stages_and_fields_appears_inside_case() {
    let c = Scenario::new("w6").await;
    let org = c.create_org("w6-a").await;
    let token = c.create_token(&org).await;
    let agent = c.create_agent(&org, &token, "agente-x").await;
    let (flow, revision) = c.published_flow(&org, "schedule-visit");
    let case = c.standalone_case(&org, &agent, "whatsapp");
    let stored = c.start_execution(&org, &agent, case, flow, revision);
    c.answer_name(&org, &stored, "Ana Test");

    let (status, body) = c
        .get(&format!("/admin/v1/orgs/{org}/cases/{case}"), &token)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["id"], case.to_string());
    assert_eq!(body["status"], "open");

    let executions = body["executions"].as_array().expect("execucoes na Ficha");
    assert_eq!(executions.len(), 1, "{body}");
    let execution = &executions[0];
    assert_eq!(execution["id"], stored.execution.id.to_string());
    assert_eq!(execution["flow_id"], flow.to_string());
    assert_eq!(execution["revision_id"], revision.to_string());
    assert_eq!(execution["status"], "active");
    assert_eq!(execution["current_node"], "collect");

    let stages = execution["steps"]
        .as_array()
        .expect("steps in the execution");
    assert_eq!(stages.len(), 1, "{execution}");
    assert_eq!(stages[0]["node_id"], "collect");
    assert_eq!(stages[0]["order"], 1);
    assert_eq!(stages[0]["status"], "partial");
    assert_eq!(
        stages[0]["data"]["name"], "Ana Test",
        "the answered field must be in the step inside the Case: {stages:?}"
    );
    assert_eq!(stages[0]["actors_that_acted"], json!(["agent"]));

    let released = body["permissions"]["flows_released_to_agent"]
        .as_array()
        .expect("permissions");
    assert_eq!(released.len(), 1, "{body}");
    assert_eq!(released[0]["slug"], "schedule-visit");
    assert_eq!(released[0]["id"], flow.to_string());

    assert!(!body.to_string().contains("message_to_customer"));
}

#[tokio::test]
async fn closed_case_remains_readable() {
    let c = Scenario::new("fechada").await;
    let org = c.create_org("fechada-a").await;
    let token = c.create_token(&org).await;
    let agent = c.create_agent(&org, &token, "agente-x").await;
    let (flow, revision) = c.published_flow(&org, "schedule-visit");
    let (conversation, case) = c.conversation(&org, &agent, "whatsapp");
    let stored = c.start_execution(&org, &agent, case, flow, revision);
    c.answer_name(&org, &stored, "Ana Test");
    c.close_conversation(&org, &conversation);

    let (status, body) = c
        .get(&format!("/admin/v1/orgs/{org}/cases/{case}"), &token)
        .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "a closed Case must be readable: {body}"
    );
    assert_eq!(body["status"], "closed");
    assert!(body["closed_at"].is_i64(), "{body}");
    assert_eq!(
        body["closed_by"], "admin",
        "closing through the conversation writes the author: {body}"
    );
    assert!(body["closed_reason"].is_string(), "{body}");
    let execution = &body["executions"][0];
    assert_eq!(execution["status"], "abandoned", "{execution}");
    assert_eq!(execution["end_reason"], "atendimento_encerrado");
    assert_eq!(execution["steps"][0]["data"]["name"], "Ana Test");

    let (status, events) = c
        .get(
            &format!("/admin/v1/orgs/{org}/cases/{case}/events?limit=200"),
            &token,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{events}");
    let kinds: Vec<&str> = events["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["kind"].as_str().unwrap())
        .collect();
    assert!(kinds.contains(&"execution_abandoned"), "{kinds:?}");
    assert_eq!(kinds.last(), Some(&"case_closed"), "{kinds:?}");

    let (_, closed_cases) = c
        .get(&format!("/admin/v1/orgs/{org}/cases?status=closed"), &token)
        .await;
    let ids: Vec<String> = closed_cases["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(item_id)
        .collect();
    assert_eq!(ids, vec![case.to_string()]);
}

#[tokio::test]
async fn document_effect_payload_stays_out_of_case_history() {
    let c = Scenario::new("docfx").await;
    let org = c.create_org("docfx-a").await;
    let token = c.create_token(&org).await;
    let agent = c.create_agent(&org, &token, "agente-doc").await;
    let (flow, revision) = c.published_flow(&org, "docfx-flow");
    let (_conversation, case) = c.conversation(&org, &agent, "console");
    c.release(&org, &agent, flow);
    let stored = c
        .store
        .executions()
        .start_execution(
            parse_org(&org),
            ExecutionStart {
                idempotency_key: None,
                case,
                flow,
                revision,
                actor: EventActor::Agent,
                actor_ref: Some("agente-de-teste"),
                jev_decision: None,
                initial_state: ExecutionState {
                    status: ExecutionStatus::Active,
                    current_node: "collect".to_owned(),
                    data_json: "{}".to_owned(),
                    acting_actors: Vec::new(),
                    result: None,
                    reason: None,
                },
                inbound_effects: vec![TransitionEffect {
                    key: "component:send_proposal:0123456789abcdef".to_owned(),
                    kind: "send_document".to_owned(),
                    payload_json: json!({
                        "component": "send_proposal",
                        "document": "file-1",
                        "values": {
                            "nome": { "kind": "text", "value": "CUSTOMER-DOC-VALUE" }
                        },
                    })
                    .to_string(),
                }],
            },
        )
        .expect("opens the execution with a document effect");
    assert_eq!(stored.execution.case_id, case);

    let (status, detail) = c.get(&format!("/admin/v1/orgs/{org}/cases/{case}"), &token).await;
    assert_eq!(status, StatusCode::OK, "detail: {detail}");
    assert!(
        !detail.to_string().contains("CUSTOMER-DOC-VALUE"),
        "case detail exposed a document value: {detail}"
    );

    let (status, events) = c
        .get(
            &format!("/admin/v1/orgs/{org}/cases/{case}/events"),
            &token,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "events: {events}");
    assert!(
        !events.to_string().contains("CUSTOMER-DOC-VALUE"),
        "case events exposed a document value: {events}"
    );
    let items = events["items"].as_array().expect("event items");
    assert!(
        items.iter().any(|event| {
            event["kind"] == "effect_created"
                && event["payload"]["key"] == "component:send_proposal:0123456789abcdef"
        }),
        "the effect_created event does not reference the document effect: {events}"
    );
}
