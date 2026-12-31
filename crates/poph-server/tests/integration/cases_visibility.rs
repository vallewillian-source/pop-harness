use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use poph_flows::{Limits, compile};
use poph_server::ServerState;
use poph_store::{
    Conversation, IntegrationOwner, NewAgent, NewConversation, NewDepartment, NewFlow, NewOrg,
    NewRecord, RevisionPublication, Store,
};
use poph_types::config::{AuthLevel, AuthMode, ExternalAuthConfig};
use poph_types::{
    AgentId, ConversationId, DepartmentId, ExecutionId, FlowId, HarnessConfig, IntegrationId,
    OrgId, RecordId,
};
use rand_core::OsRng;
use reqwest::{Client, Method};
use ring::signature::KeyPair as _;
use serde_json::{Value, json};
use tokio::sync::oneshot;

const ISSUER: &str = "https://auth.example.test";
const AUDIENCE: &str = "test-harness";
const TENANT_A: &str = "tenant-a";

const SCRIPT: &str = r#"flow(
    id = "agendar",
    name = "Schedule visit",
    start = "collect",
    trigger = trigger(
        when = "The client wants to schedule a visit.",
        not_when = "The client does not want to schedule.",
        examples = ["I want to schedule"],
    ),
)

step(
    id = "collect",
    name = "Collection",
    actors = ["agent", "attendant"],
    fields = [field("name", "Name", required = True)],
    actions = [
        action("registrar", "Record", actor = "agent", requires = ["name"], goes_to = "revisao"),
        action("confirm", "Confirm", actor = "attendant", goes_to = "revisao"),
    ],
)

step(
    id = "revisao",
    name = "Revision",
    actors = ["attendant"],
    actions = [
        action("concluir", "Finish", actor = "attendant", goes_to = end("concluido", result = "Scheduled")),
    ],
)
"#;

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
        ]),
        ..ExternalAuthConfig::default()
    }
}

struct Scenario {
    base: String,
    client: Client,
    dir: PathBuf,
    store: Arc<Store>,
    signer: Signer,
    disable: Option<oneshot::Sender<()>>,
}

struct Seeded {
    org: OrgId,
    org_token: String,
    agent: AgentId,
    anchor: AgentId,
    support: DepartmentId,
    integration: IntegrationId,
    owned: Conversation,
    owned_case: RecordId,
    assigned: Conversation,
    assigned_case: RecordId,
    department: Conversation,
    department_case: RecordId,
    standalone: RecordId,
    flow: FlowId,
}

impl Scenario {
    async fn new(label: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("poph-cases-vis-{label}-{}", OrgId::generate()));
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
        let state = ServerState::new(Arc::clone(&store), config).expect("server state");
        let app = poph_server::router(state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("ephemeral port");
        let base = format!("http://{}", listener.local_addr().expect("address"));
        let (disable, signal) = oneshot::channel();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app)
                .with_graceful_shutdown(async {
                    let _ = signal.await;
                })
                .await;
        });
        Self {
            base,
            client: Client::builder()
                .timeout(Duration::from_secs(20))
                .build()
                .expect("HTTP client"),
            dir,
            store,
            signer,
            disable: Some(disable),
        }
    }

    fn external(&self, subject: &str, roles: &[&str]) -> String {
        self.signer.token(subject, TENANT_A, roles)
    }

    fn token(&self, org: OrgId, label: &str) -> String {
        let secret = format!("secret-{label}");
        let created = self
            .store
            .tokens()
            .create(Some(org), label, &hash_argon2(&secret))
            .expect("creates the token");
        format!("poph_{}_{secret}", created.id)
    }

    fn seed(&self) -> Seeded {
        let org = self
            .store
            .orgs()
            .create_with_external_tenant(
                NewOrg {
                    name: "Cases visibility".to_owned(),
                    slug: "cases-visibility".to_owned(),
                    config_json: String::new(),
                },
                Some(TENANT_A.to_owned()),
            )
            .expect("creates the org")
            .id;
        let org_token = self.token(org, "org");
        let agent = self
            .store
            .agents()
            .create(
                org,
                NewAgent {
                    name: "Agent".to_owned(),
                    slug: "agent".to_owned(),
                    ..NewAgent::default()
                },
            )
            .expect("creates the agent")
            .id;
        let support = self
            .store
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
        self.store
            .department_memberships()
            .replace(org, support, &["user:dave".to_owned()])
            .expect("adds the department member");
        let channel = self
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
        let anchor = channel.agent_id;
        let make_member = |peer: &str| {
            self.store
                .conversations()
                .create(
                    org,
                    NewConversation {
                        agent_id: anchor,
                        integration_id: Some(integration),
                        channel: "whatsapp".to_owned(),
                        external_peer: Some(peer.to_owned()),
                        target_department: None,
                    },
                )
                .expect("creates the member conversation")
        };
        let owned = make_member("peer-owned");
        let owned_case = self
            .store
            .cases()
            .by_conversation(org, owned.id)
            .expect("reads the case")
            .expect("the conversation has a case")
            .id;
        self.store
            .conversations()
            .assign_audited(
                org,
                owned.id,
                Some("user:alice".to_owned()),
                "user:manager".to_owned(),
            )
            .expect("assigns the owner");
        let assigned = make_member("peer-assigned");
        let assigned_case = self
            .store
            .cases()
            .by_conversation(org, assigned.id)
            .expect("reads the case")
            .expect("the conversation has a case")
            .id;
        self.store
            .conversations()
            .assign_audited(
                org,
                assigned.id,
                Some("user:bob".to_owned()),
                "user:manager".to_owned(),
            )
            .expect("assigns another operator");
        let department = self
            .store
            .conversations()
            .create(
                org,
                NewConversation {
                    agent_id: agent,
                    integration_id: None,
                    channel: "whatsapp".to_owned(),
                    external_peer: Some("peer-department".to_owned()),
                    target_department: None,
                },
            )
            .expect("creates the ordinary conversation");
        let department_case = self
            .store
            .cases()
            .by_conversation(org, department.id)
            .expect("reads the case")
            .expect("the conversation has a case")
            .id;
        self.store
            .conversations()
            .transfer(
                org,
                department.id,
                Some(support),
                Some("user:manager".to_owned()),
                "{}".to_owned(),
            )
            .expect("transfers the conversation to a department");
        let standalone = self
            .store
            .cases()
            .create(
                org,
                NewRecord {
                    conversation_id: None,
                    agent_id: agent,
                    channel: "whatsapp".to_owned(),
                    external_peer: Some("peer-standalone".to_owned()),
                },
            )
            .expect("creates the standalone case")
            .id;
        let flow = self
            .store
            .flows()
            .create(
                org,
                NewFlow {
                    slug: "schedule_visit".to_owned(),
                    name: "Schedule visit".to_owned(),
                    description: String::new(),
                    draft_source: SCRIPT.to_owned(),
                },
            )
            .expect("creates the flow")
            .id;
        let compiled = compile(SCRIPT, &Limits::default());
        let ir = match compiled.ir() {
            Ok(ir) => ir,
            Err(errors) => panic!("invalid test script: {errors:?}"),
        };
        let flow_row = self.store.flows().get(org, flow).expect("reads the flow");
        self.store
            .revisions()
            .publish_revision(
                org,
                flow,
                RevisionPublication {
                    expected: flow_row.version,
                    source: SCRIPT.to_owned(),
                    definition_json: ir.to_json(),
                    schema_version: Some(ir.schema_version),
                    resolutions_json: "{}".to_owned(),
                    actor_kind: "admin_token".to_owned(),
                    actor_id: None,
                },
            )
            .expect("publishes the revision");
        self.store
            .flows()
            .release(org, anchor, flow)
            .expect("releases the flow to the member channel agent");
        self.store
            .flows()
            .release(org, agent, flow)
            .expect("releases the flow to the agent");
        Seeded {
            org,
            org_token,
            agent,
            anchor,
            support,
            integration,
            owned,
            owned_case,
            assigned,
            assigned_case,
            department,
            department_case,
            standalone,
            flow,
        }
    }

    fn member_conversation(&self, seeded: &Seeded, peer: &str, assignee: &str) -> Conversation {
        let conversation = self
            .store
            .conversations()
            .create(
                seeded.org,
                NewConversation {
                    agent_id: seeded.anchor,
                    integration_id: Some(seeded.integration),
                    channel: "whatsapp".to_owned(),
                    external_peer: Some(peer.to_owned()),
                    target_department: None,
                },
            )
            .expect("creates the member conversation");
        self.store
            .conversations()
            .assign_audited(
                seeded.org,
                conversation.id,
                Some(assignee.to_owned()),
                "user:manager".to_owned(),
            )
            .expect("assigns the conversation");
        conversation
    }

    fn set_personal_owner(&self, conversation: ConversationId, owner: &str) {
        let connection =
            rusqlite::Connection::open(self.store.harness_path()).expect("opens database");
        connection
            .execute(
                "UPDATE conversations SET personal_owner_id = ?1 WHERE id = ?2",
                rusqlite::params![owner, conversation.to_string()],
            )
            .expect("sets personal owner");
    }

    async fn send(
        &self,
        method: Method,
        path: &str,
        token: &str,
        body: Option<Value>,
        if_match: Option<&str>,
    ) -> (reqwest::StatusCode, Value, String) {
        let mut call = self
            .client
            .request(method, format!("{}{path}", self.base))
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
        (status, json, text)
    }

    async fn get(&self, path: &str, token: &str) -> (reqwest::StatusCode, Value, String) {
        self.send(Method::GET, path, token, None, None).await
    }

    fn case_version(&self, org: OrgId, case: RecordId) -> u64 {
        self.store
            .cases()
            .get(org, case)
            .expect("reads the case")
            .version
    }

    fn case_event_count(&self, org: OrgId, case: RecordId) -> usize {
        self.store
            .cases()
            .events(org, case, None, 500)
            .expect("reads the case events")
            .len()
    }

    fn audit_count(&self, org: OrgId) -> i64 {
        let conn =
            rusqlite::Connection::open(self.store.harness_path()).expect("opens the database");
        conn.query_row(
            "SELECT COUNT(*) FROM audit_log WHERE org_id = ?1",
            rusqlite::params![org.to_string()],
            |row| row.get(0),
        )
        .expect("counts audit rows")
    }

    async fn paginate(&self, org: OrgId, token: &str, limit: u32) -> Vec<String> {
        let mut ids = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..100 {
            let mut path = format!("/admin/v1/orgs/{org}/cases?limit={limit}");
            if let Some(current) = &cursor {
                path.push_str(&format!("&cursor={current}"));
            }
            let (status, body, text) = self.get(&path, token).await;
            assert_eq!(status, reqwest::StatusCode::OK, "{text}");
            let items = body["items"].as_array().expect("items");
            ids.extend(
                items
                    .iter()
                    .map(|item| item["id"].as_str().expect("case id").to_owned()),
            );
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
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn id_set(ids: &[String]) -> BTreeSet<String> {
    ids.iter().cloned().collect()
}

fn case_path(org: OrgId, case: RecordId) -> String {
    format!("/admin/v1/orgs/{org}/cases/{case}")
}

fn not_found_body(entity: &str, id: &str) -> Value {
    json!({
        "code": "not_found",
        "message": format!("{entity} `{id}` not found"),
        "details": Value::Null,
    })
}

async fn start_run(
    c: &Scenario,
    org: OrgId,
    case: RecordId,
    token: &str,
    flow: FlowId,
    key: &str,
) -> String {
    let version = c.case_version(org, case);
    let (status, body, text) = c
        .send(
            Method::POST,
            &format!("{}/flow-runs", case_path(org, case)),
            token,
            Some(json!({
                "flow_id": flow.to_string(),
                "idempotency_key": key,
            })),
            Some(&version.to_string()),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::CREATED, "{text}");
    body["id"].as_str().expect("run id").to_owned()
}

async fn list_ids(c: &Scenario, org: OrgId, token: &str) -> Vec<String> {
    let (status, body, text) = c
        .get(&format!("/admin/v1/orgs/{org}/cases?limit=200"), token)
        .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{text}");
    body["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["id"].as_str().expect("case id").to_owned())
        .collect()
}

#[tokio::test]
async fn member_line_cases_are_filtered_and_guarded() {
    let c = Scenario::new("reads").await;
    let seeded = c.seed();
    let org = seeded.org;
    let alice = c.external("alice", &["operator"]);
    let bob = c.external("bob", &["operator"]);
    let carol = c.external("carol", &["operator"]);
    let dave = c.external("dave", &["operator"]);
    let manager = c.external("manager", &["manager"]);
    let org_token = &seeded.org_token;
    let owned = seeded.owned_case.to_string();
    let assigned = seeded.assigned_case.to_string();
    let department = seeded.department_case.to_string();
    let standalone = seeded.standalone.to_string();
    let department_conversation = c
        .store
        .conversations()
        .get(org, seeded.department.id)
        .expect("reads the department conversation");
    assert_eq!(
        department_conversation.target_department,
        Some(seeded.support),
        "{department_conversation:?}"
    );

    let carol_list: BTreeSet<String> = list_ids(&c, org, &carol).await.into_iter().collect();
    assert_eq!(
        carol_list,
        id_set(std::slice::from_ref(&standalone)),
        "owned={owned} assigned={assigned} department={department} standalone={standalone}"
    );
    let carol_paged: Vec<String> = c.paginate(org, &carol, 1).await;
    assert_eq!(carol_paged.len(), 1);
    assert_eq!(id_set(&carol_paged), carol_list);

    let dave_list: BTreeSet<String> = list_ids(&c, org, &dave).await.into_iter().collect();
    assert_eq!(dave_list, id_set(&[department.clone(), standalone.clone()]));
    let dave_paged: Vec<String> = c.paginate(org, &dave, 1).await;
    assert_eq!(dave_paged.len(), 2);
    assert_eq!(id_set(&dave_paged), dave_list);

    let bob_list: BTreeSet<String> = list_ids(&c, org, &bob).await.into_iter().collect();
    assert_eq!(bob_list, id_set(&[assigned.clone(), standalone.clone()]));
    let alice_list: BTreeSet<String> = list_ids(&c, org, &alice).await.into_iter().collect();
    assert_eq!(
        alice_list,
        id_set(&[owned.clone(), assigned.clone(), standalone.clone()])
    );
    for token in [&manager, org_token] {
        let all: BTreeSet<String> = list_ids(&c, org, token).await.into_iter().collect();
        assert_eq!(
            all,
            id_set(&[
                owned.clone(),
                assigned.clone(),
                department.clone(),
                standalone.clone()
            ])
        );
    }

    let missing_case = RecordId::generate();
    let (status, missing_body, text) = c.get(&case_path(org, missing_case), &carol).await;
    assert_eq!(status, reqwest::StatusCode::NOT_FOUND, "{text}");
    assert_eq!(
        missing_body,
        not_found_body("case", &missing_case.to_string()),
        "{text}"
    );

    for (case, conversation) in [
        (&seeded.owned_case, &seeded.owned),
        (&seeded.assigned_case, &seeded.assigned),
    ] {
        let expected = not_found_body("case", &case.to_string());
        for token in [&carol, &dave] {
            let (status, body, text) = c.get(&case_path(org, *case), token).await;
            assert_eq!(status, reqwest::StatusCode::NOT_FOUND, "{text}");
            assert_eq!(body, expected, "{text}");
            assert!(!text.contains(&conversation.id.to_string()), "{text}");
            let (status, body, text) = c
                .get(&format!("{}/events", case_path(org, *case)), token)
                .await;
            assert_eq!(status, reqwest::StatusCode::NOT_FOUND, "{text}");
            assert_eq!(body, expected, "{text}");
            assert!(!text.contains(&conversation.id.to_string()), "{text}");
        }
    }
    let (status, body, text) = c.get(&case_path(org, seeded.department_case), &carol).await;
    assert_eq!(status, reqwest::StatusCode::NOT_FOUND, "{text}");
    assert_eq!(
        body,
        not_found_body("case", &seeded.department_case.to_string()),
        "{text}"
    );
    assert!(!text.contains(&seeded.department.id.to_string()), "{text}");
    let (status, _, text) = c.get(&case_path(org, seeded.department_case), &dave).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{text}");
    let (status, _, text) = c
        .get(
            &format!("{}/events", case_path(org, seeded.department_case)),
            &dave,
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{text}");
    let (status, _, text) = c.get(&case_path(org, seeded.standalone), &carol).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{text}");
    let (status, _, text) = c
        .get(
            &format!("{}/events", case_path(org, seeded.standalone)),
            &carol,
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{text}");

    let (status, _, text) = c.get(&case_path(org, seeded.owned_case), &alice).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{text}");
    let (status, _, text) = c
        .get(
            &format!("{}/events", case_path(org, seeded.owned_case)),
            &alice,
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{text}");
    let (status, _, text) = c.get(&case_path(org, seeded.assigned_case), &alice).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{text}");
    let (status, _, text) = c.get(&case_path(org, seeded.assigned_case), &bob).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{text}");
    let (status, body, text) = c.get(&case_path(org, seeded.owned_case), &bob).await;
    assert_eq!(status, reqwest::StatusCode::NOT_FOUND, "{text}");
    assert_eq!(
        body,
        not_found_body("case", &seeded.owned_case.to_string()),
        "{text}"
    );
    assert!(!text.contains(&seeded.owned.id.to_string()), "{text}");
    for token in [&manager, org_token] {
        let (status, _, text) = c.get(&case_path(org, seeded.owned_case), token).await;
        assert_eq!(status, reqwest::StatusCode::OK, "{text}");
        let (status, _, text) = c
            .get(
                &format!("{}/events", case_path(org, seeded.owned_case)),
                token,
            )
            .await;
        assert_eq!(status, reqwest::StatusCode::OK, "{text}");
    }
}

#[tokio::test]
async fn personal_cases_and_flow_runs_are_visible_only_to_the_owner() {
    let c = Scenario::new("personal").await;
    let seeded = c.seed();
    let org = seeded.org;
    let ana = c.external("ana", &["operator"]);
    let bruno = c.external("bruno", &["operator"]);
    let carol = c.external("carol", &["operator"]);
    let gerente = c.external("gerente", &["manager"]);
    let org_token = &seeded.org_token;
    c.store
        .department_memberships()
        .replace(
            org,
            seeded.support,
            &[
                "user:ana".to_owned(),
                "user:bruno".to_owned(),
                "user:dave".to_owned(),
            ],
        )
        .expect("replaces the department members");
    let personal = c
        .store
        .conversations()
        .create(
            org,
            NewConversation {
                agent_id: seeded.agent,
                integration_id: None,
                channel: "whatsapp".to_owned(),
                external_peer: Some("peer-personal".to_owned()),
                target_department: Some(seeded.support),
            },
        )
        .expect("creates the personal conversation");
    c.set_personal_owner(personal.id, "user:ana");
    let personal_case = c
        .store
        .cases()
        .by_conversation(org, personal.id)
        .expect("reads the case")
        .expect("the personal conversation has a case")
        .id;
    let make = |peer: &str| {
        c.store
            .cases()
            .create(
                org,
                NewRecord {
                    conversation_id: None,
                    agent_id: seeded.agent,
                    channel: "whatsapp".to_owned(),
                    external_peer: Some(peer.to_owned()),
                },
            )
            .expect("creates a standalone case")
            .id
    };
    let first_case = make("peer-first");
    let second_case = make("peer-second");
    let run_first = start_run(&c, org, first_case, &carol, seeded.flow, "personal-first").await;
    tokio::time::sleep(Duration::from_millis(10)).await;
    let run_hidden = start_run(&c, org, personal_case, &ana, seeded.flow, "personal-hidden").await;
    tokio::time::sleep(Duration::from_millis(10)).await;
    let run_second = start_run(&c, org, second_case, &carol, seeded.flow, "personal-second").await;

    let personal_case_id = personal_case.to_string();
    let missing_case = RecordId::generate();
    let (missing_status, missing_body, _) = c.get(&case_path(org, missing_case), &gerente).await;
    assert_eq!(missing_status, reqwest::StatusCode::NOT_FOUND);

    for (label, token) in [
        ("bruno", &bruno),
        ("gerente", &gerente),
        ("token", org_token),
    ] {
        let listed = list_ids(&c, org, token).await;
        assert!(
            !listed.contains(&personal_case_id),
            "{label} sees the personal case"
        );
        let paged = c.paginate(org, token, 1).await;
        assert_eq!(
            id_set(&paged),
            id_set(&listed),
            "{label} pagination drifts from the filtered list"
        );
        let (status, body, text) = c.get(&case_path(org, personal_case), token).await;
        assert_eq!(status, reqwest::StatusCode::NOT_FOUND, "{text}");
        assert_eq!(body, not_found_body("case", &personal_case_id), "{text}");
        assert!(!text.contains(&personal.id.to_string()), "{text}");
        let (status, _, text) = c
            .get(&format!("{}/events", case_path(org, personal_case)), token)
            .await;
        assert_eq!(status, reqwest::StatusCode::NOT_FOUND, "{text}");
        assert!(!text.contains(&personal.id.to_string()), "{text}");

        let runs_path = format!("/admin/v1/orgs/{org}/flows/{}/runs", seeded.flow);
        let (status, body, text) = c.get(&runs_path, token).await;
        assert_eq!(status, reqwest::StatusCode::OK, "{text}");
        let ids: Vec<String> = body["items"]
            .as_array()
            .expect("items")
            .iter()
            .map(|item| item["id"].as_str().expect("run id").to_owned())
            .collect();
        assert_eq!(
            ids,
            vec![run_second.clone(), run_first.clone()],
            "{label} runs: {body}"
        );
        assert!(!text.contains(&run_hidden), "{label} sees the hidden run");
        assert!(
            !text.contains(&personal_case_id),
            "{label} sees the hidden case"
        );

        let (hidden_status, hidden_body, hidden_text) = c
            .get(&format!("{runs_path}?cursor={run_hidden}"), token)
            .await;
        let invalid = ExecutionId::generate().to_string();
        let (invalid_status, invalid_body, invalid_text) =
            c.get(&format!("{runs_path}?cursor={invalid}"), token).await;
        assert_eq!(
            hidden_status,
            reqwest::StatusCode::BAD_REQUEST,
            "{hidden_text}"
        );
        assert_eq!(
            invalid_status,
            reqwest::StatusCode::BAD_REQUEST,
            "{invalid_text}"
        );
        assert_eq!(hidden_body, invalid_body);
        assert_eq!(hidden_text, invalid_text);

        let (status, _, text) = c
            .get(
                &format!(
                    "/admin/v1/orgs/{org}/flows/{}/runs/{run_hidden}",
                    seeded.flow
                ),
                token,
            )
            .await;
        assert_eq!(status, reqwest::StatusCode::NOT_FOUND, "{text}");
        assert!(!text.contains(&personal_case_id), "{text}");
    }

    let ana_list = list_ids(&c, org, &ana).await;
    assert!(
        ana_list.contains(&personal_case_id),
        "the owner must see the personal case"
    );
    let ana_paged = c.paginate(org, &ana, 1).await;
    assert_eq!(id_set(&ana_paged), id_set(&ana_list));
    let (status, _, text) = c.get(&case_path(org, personal_case), &ana).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{text}");
    let runs_path = format!("/admin/v1/orgs/{org}/flows/{}/runs", seeded.flow);
    let (status, body, text) = c.get(&runs_path, &ana).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{text}");
    let ids: Vec<String> = body["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["id"].as_str().expect("run id").to_owned())
        .collect();
    assert_eq!(
        ids,
        vec![run_second.clone(), run_hidden.clone(), run_first.clone()],
        "{body}"
    );
    let (status, _, text) = c
        .get(
            &format!(
                "/admin/v1/orgs/{org}/flows/{}/runs/{run_hidden}",
                seeded.flow
            ),
            &ana,
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{text}");

    assert!(!missing_body.to_string().contains(&personal_case_id));
}

#[tokio::test]
async fn member_line_case_actions_are_guarded() {
    let c = Scenario::new("actions").await;
    let seeded = c.seed();
    let org = seeded.org;
    let alice = c.external("alice", &["operator"]);
    let bob = c.external("bob", &["operator"]);
    let carol = c.external("carol", &["operator"]);
    let manager = c.external("manager", &["manager"]);
    let org_token = &seeded.org_token;
    let case = seeded.owned_case;
    let version = c.case_version(org, case);
    let events = c.case_event_count(org, case);
    let audits = c.audit_count(org);
    let denied_case = not_found_body("case", &case.to_string());
    let missing_case = RecordId::generate();
    let (status, missing_body, text) = c
        .send(
            Method::POST,
            &format!("{}/close", case_path(org, missing_case)),
            &carol,
            None,
            Some("1"),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::NOT_FOUND, "{text}");
    assert_eq!(
        missing_body,
        not_found_body("case", &missing_case.to_string()),
        "{text}"
    );
    let start_path = format!("{}/flow-runs", case_path(org, case));
    let start_body = json!({
        "flow_id": seeded.flow.to_string(),
        "idempotency_key": "carol-start",
    });

    let (status, body, text) = c
        .send(
            Method::POST,
            &start_path,
            &carol,
            Some(start_body.clone()),
            Some(&version.to_string()),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::NOT_FOUND, "{text}");
    assert_eq!(body, denied_case, "{text}");
    assert!(!text.contains(&seeded.owned.id.to_string()), "{text}");
    assert_eq!(c.case_version(org, case), version);
    assert_eq!(c.case_event_count(org, case), events);
    assert_eq!(c.audit_count(org), audits);
    assert!(
        c.store
            .executions()
            .from_case(org, case, 100)
            .expect("reads executions")
            .is_empty()
    );

    let (status, opened, text) = c
        .send(
            Method::POST,
            &start_path,
            &alice,
            Some(json!({
                "flow_id": seeded.flow.to_string(),
                "idempotency_key": "alice-start",
            })),
            Some(&version.to_string()),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::CREATED, "{text}");
    let run = opened["id"].as_str().expect("run id").to_owned();
    let run_path = format!("{start_path}/{run}");
    let run_before = c
        .store
        .executions()
        .get(org, run.parse().expect("execution id"))
        .expect("reads the execution");
    let events_after_start = c.case_event_count(org, case);
    let audits_after_start = c.audit_count(org);

    let (status, body, text) = c
        .send(
            Method::POST,
            &format!("{run_path}/actions"),
            &carol,
            Some(json!({
                "action": "confirm",
                "fields": {},
                "idempotency_key": "carol-action",
            })),
            Some(&run_before.version.to_string()),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::NOT_FOUND, "{text}");
    assert_eq!(body, denied_case, "{text}");
    assert!(!text.contains(&seeded.owned.id.to_string()), "{text}");
    let (status, body, text) = c
        .send(
            Method::POST,
            &format!("{run_path}/abandon"),
            &carol,
            Some(json!({
                "reason": "test",
                "idempotency_key": "carol-abandon",
            })),
            Some(&run_before.version.to_string()),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::NOT_FOUND, "{text}");
    assert_eq!(body, denied_case, "{text}");
    assert!(!text.contains(&seeded.owned.id.to_string()), "{text}");
    let run_after = c
        .store
        .executions()
        .get(org, run.parse().expect("execution id"))
        .expect("reads the execution");
    assert_eq!(run_after, run_before);
    assert_eq!(c.case_event_count(org, case), events_after_start);

    let (status, body, text) = c
        .send(
            Method::POST,
            &format!("{}/close", case_path(org, case)),
            &carol,
            None,
            Some(&version.to_string()),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::NOT_FOUND, "{text}");
    assert_eq!(body, denied_case, "{text}");
    assert!(!text.contains(&seeded.owned.id.to_string()), "{text}");
    let case_after = c.store.cases().get(org, case).expect("reads the case");
    assert_eq!(case_after.status.as_text(), "open");
    assert_eq!(case_after.version, version);
    let conversation_after = c
        .store
        .conversations()
        .get(org, seeded.owned.id)
        .expect("reads the conversation");
    assert_eq!(conversation_after.status.as_text(), "open");
    assert_eq!(c.case_event_count(org, case), events_after_start);
    assert_eq!(c.audit_count(org), audits_after_start);

    let (status, acted, text) = c
        .send(
            Method::POST,
            &format!("{run_path}/actions"),
            &alice,
            Some(json!({
                "action": "confirm",
                "fields": {},
                "idempotency_key": "alice-action",
            })),
            Some(&run_before.version.to_string()),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{text}");
    assert_eq!(acted["repeated"], false);
    assert!(
        c.store
            .executions()
            .get(org, run.parse().expect("execution id"))
            .expect("reads the execution")
            .version
            > run_before.version
    );

    let (status, runs, text) = c
        .get(
            &format!("/admin/v1/orgs/{org}/flows/{}/runs", seeded.flow),
            &carol,
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{text}");
    assert!(
        runs["items"]
            .as_array()
            .expect("items")
            .iter()
            .all(|item| item["id"] != run),
        "the second operator does not see the private run: {runs}"
    );
    let (status, body, text) = c
        .get(
            &format!("/admin/v1/orgs/{org}/flows/{}/runs/{run}", seeded.flow),
            &carol,
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::NOT_FOUND, "{text}");
    assert_eq!(body, not_found_body("flow execution", &run), "{text}");
    assert!(!text.contains(&seeded.owned.id.to_string()), "{text}");
    assert!(!text.contains(&seeded.owned_case.to_string()), "{text}");
    let missing_run = ExecutionId::generate();
    let (status, missing_body, text) = c
        .get(
            &format!(
                "/admin/v1/orgs/{org}/flows/{}/runs/{missing_run}",
                seeded.flow
            ),
            &carol,
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::NOT_FOUND, "{text}");
    assert_eq!(
        missing_body,
        not_found_body("flow execution", &missing_run.to_string()),
        "{text}"
    );
    let (status, runs, text) = c
        .get(
            &format!("/admin/v1/orgs/{org}/flows/{}/runs", seeded.flow),
            &alice,
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{text}");
    assert!(
        runs["items"]
            .as_array()
            .expect("items")
            .iter()
            .any(|item| item["id"] == run),
        "the owner sees the run: {runs}"
    );
    let (status, _, text) = c
        .get(
            &format!("/admin/v1/orgs/{org}/flows/{}/runs/{run}", seeded.flow),
            &alice,
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{text}");

    let (status, body, text) = c
        .send(
            Method::POST,
            &format!("{}/close", case_path(org, case)),
            &alice,
            None,
            Some(&version.to_string()),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{text}");
    assert_eq!(body["status"], "closed");
    assert_eq!(
        c.store
            .conversations()
            .get(org, seeded.owned.id)
            .expect("reads the conversation")
            .status
            .as_text(),
        "closed"
    );

    let assigned_version = c.case_version(org, seeded.assigned_case);
    let (status, body, text) = c
        .send(
            Method::POST,
            &format!("{}/close", case_path(org, seeded.assigned_case)),
            &carol,
            None,
            Some(&assigned_version.to_string()),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::NOT_FOUND, "{text}");
    assert_eq!(
        body,
        not_found_body("case", &seeded.assigned_case.to_string()),
        "{text}"
    );
    assert!(!text.contains(&seeded.assigned.id.to_string()), "{text}");
    let assigned_start = format!("{}/flow-runs", case_path(org, seeded.assigned_case));
    let (status, assigned_opened, text) = c
        .send(
            Method::POST,
            &assigned_start,
            &bob,
            Some(json!({
                "flow_id": seeded.flow.to_string(),
                "idempotency_key": "bob-start",
            })),
            Some(&assigned_version.to_string()),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::CREATED, "{text}");
    let assigned_run = assigned_opened["id"].as_str().expect("run id").to_owned();
    let assigned_run_version = c
        .store
        .executions()
        .get(org, assigned_run.parse().expect("execution id"))
        .expect("reads the execution")
        .version;
    let (status, _, text) = c
        .send(
            Method::POST,
            &format!("{assigned_start}/{assigned_run}/abandon"),
            &bob,
            Some(json!({
                "reason": "done",
                "idempotency_key": "bob-abandon",
            })),
            Some(&assigned_run_version.to_string()),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{text}");
    let (status, body, text) = c
        .send(
            Method::POST,
            &format!("{}/close", case_path(org, seeded.assigned_case)),
            &bob,
            None,
            Some(&assigned_version.to_string()),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{text}");
    assert_eq!(body["status"], "closed");

    let manager_conversation = c.member_conversation(&seeded, "peer-manager", "user:alice");
    let manager_case = c
        .store
        .cases()
        .by_conversation(org, manager_conversation.id)
        .expect("reads the case")
        .expect("the conversation has a case")
        .id;
    let (status, _, text) = c
        .send(
            Method::POST,
            &format!("{}/close", case_path(org, manager_case)),
            &manager,
            None,
            Some(&c.case_version(org, manager_case).to_string()),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{text}");
    let token_conversation = c.member_conversation(&seeded, "peer-token", "user:alice");
    let token_case = c
        .store
        .cases()
        .by_conversation(org, token_conversation.id)
        .expect("reads the case")
        .expect("the conversation has a case")
        .id;
    let (status, _, text) = c
        .send(
            Method::POST,
            &format!("{}/close", case_path(org, token_case)),
            org_token,
            None,
            Some(&c.case_version(org, token_case).to_string()),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{text}");
    let _ = (seeded.agent, seeded.support, seeded.department);
}

#[tokio::test]
async fn flow_run_cursor_does_not_reveal_hidden_runs() {
    let c = Scenario::new("cursor").await;
    let seeded = c.seed();
    let org = seeded.org;
    let alice = c.external("alice", &["operator"]);
    let carol = c.external("carol", &["operator"]);
    let make = |peer: &str| {
        c.store
            .cases()
            .create(
                org,
                NewRecord {
                    conversation_id: None,
                    agent_id: seeded.agent,
                    channel: "whatsapp".to_owned(),
                    external_peer: Some(peer.to_owned()),
                },
            )
            .expect("creates the standalone case")
            .id
    };
    let first_case = make("peer-first");
    let second_case = make("peer-second");
    let run_first = start_run(&c, org, first_case, &carol, seeded.flow, "first-start").await;
    tokio::time::sleep(Duration::from_millis(10)).await;
    let run_hidden = start_run(
        &c,
        org,
        seeded.owned_case,
        &alice,
        seeded.flow,
        "hidden-start",
    )
    .await;
    tokio::time::sleep(Duration::from_millis(10)).await;
    let run_second = start_run(&c, org, second_case, &carol, seeded.flow, "second-start").await;

    let runs_path = format!("/admin/v1/orgs/{org}/flows/{}/runs", seeded.flow);
    let (status, body, text) = c.get(&runs_path, &carol).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{text}");
    let ids: Vec<String> = body["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["id"].as_str().expect("run id").to_owned())
        .collect();
    assert_eq!(ids, vec![run_second.clone(), run_first.clone()], "{body}");
    assert!(!text.contains(&run_hidden), "{text}");
    assert!(!text.contains(&seeded.owned_case.to_string()), "{text}");
    assert!(!text.contains(&seeded.owned.id.to_string()), "{text}");

    let (hidden_status, hidden_body, hidden_text) = c
        .get(&format!("{runs_path}?cursor={run_hidden}"), &carol)
        .await;
    let invalid = ExecutionId::generate().to_string();
    let (invalid_status, invalid_body, invalid_text) = c
        .get(&format!("{runs_path}?cursor={invalid}"), &carol)
        .await;
    assert_eq!(
        hidden_status,
        reqwest::StatusCode::BAD_REQUEST,
        "{hidden_text}"
    );
    assert_eq!(
        invalid_status,
        reqwest::StatusCode::BAD_REQUEST,
        "{invalid_text}"
    );
    assert_eq!(hidden_body, invalid_body);
    assert_eq!(hidden_text, invalid_text);
    assert!(!hidden_text.contains(&run_hidden), "{hidden_text}");
    assert!(
        !hidden_text.contains(&seeded.owned.id.to_string()),
        "{hidden_text}"
    );

    let (status, page, text) = c
        .get(&format!("{runs_path}?cursor={run_second}"), &carol)
        .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{text}");
    let ids: Vec<String> = page["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["id"].as_str().expect("run id").to_owned())
        .collect();
    assert_eq!(ids, vec![run_first.clone()], "{page}");

    let (status, page, text) = c
        .get(&format!("{runs_path}?cursor={run_hidden}"), &alice)
        .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{text}");
    let ids: Vec<String> = page["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["id"].as_str().expect("run id").to_owned())
        .collect();
    assert_eq!(ids, vec![run_first.clone()], "{page}");
}

fn conversation_path(org: OrgId, conversation: impl std::fmt::Display) -> String {
    format!("/admin/v1/orgs/{org}/conversations/{conversation}")
}

#[tokio::test]
async fn conversation_close_and_reopen_are_guarded_by_visibility() {
    let c = Scenario::new("conversation-close-reopen").await;
    let seeded = c.seed();
    let org = seeded.org;
    let alice = c.external("alice", &["operator"]);
    let carol = c.external("carol", &["operator"]);
    let vera = c.external("vera", &["viewer"]);
    let conversation = seeded.owned;
    let denied = not_found_body("conversation", &conversation.id.to_string());
    let stored = |c: &Scenario| {
        c.store
            .conversations()
            .get(org, conversation.id)
            .expect("reads the conversation")
    };
    let version = stored(&c).version;

    for action in ["close", "reopen"] {
        let (status, body, text) = c
            .send(
                Method::POST,
                &format!("{}/{action}", conversation_path(org, conversation.id)),
                &carol,
                None,
                Some(&version.to_string()),
            )
            .await;
        assert_eq!(status, reqwest::StatusCode::NOT_FOUND, "{action}: {text}");
        assert_eq!(body, denied, "{action}: {text}");
    }
    let missing = ConversationId::generate();
    let (status, missing_body, text) = c
        .send(
            Method::POST,
            &format!("{}/close", conversation_path(org, missing)),
            &carol,
            None,
            Some(&version.to_string()),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::NOT_FOUND, "{text}");
    assert_eq!(
        missing_body,
        not_found_body("conversation", &missing.to_string()),
        "{text}"
    );

    for action in ["close", "reopen"] {
        let (status, body, text) = c
            .send(
                Method::POST,
                &format!("{}/{action}", conversation_path(org, conversation.id)),
                &vera,
                None,
                Some(&version.to_string()),
            )
            .await;
        assert_eq!(status, reqwest::StatusCode::FORBIDDEN, "{action}: {text}");
        assert_eq!(body["code"], "forbidden", "{action}: {text}");
    }
    let unchanged = stored(&c);
    assert_eq!(unchanged.status.as_text(), "open");
    assert_eq!(unchanged.version, version);

    let (status, body, text) = c
        .send(
            Method::POST,
            &format!("{}/close", conversation_path(org, conversation.id)),
            &alice,
            None,
            Some(&version.to_string()),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{text}");
    assert_eq!(body["status"], "closed");
    let closed_version = stored(&c).version;

    let (status, body, text) = c
        .send(
            Method::POST,
            &format!("{}/reopen", conversation_path(org, conversation.id)),
            &carol,
            None,
            Some(&closed_version.to_string()),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::NOT_FOUND, "{text}");
    assert_eq!(body, denied, "{text}");
    let (status, body, text) = c
        .send(
            Method::POST,
            &format!("{}/reopen", conversation_path(org, conversation.id)),
            &vera,
            None,
            Some(&closed_version.to_string()),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::FORBIDDEN, "{text}");
    assert_eq!(body["code"], "forbidden", "{text}");
    let still_closed = stored(&c);
    assert_eq!(still_closed.status.as_text(), "closed");
    assert_eq!(still_closed.version, closed_version);

    let (status, body, text) = c
        .send(
            Method::POST,
            &format!("{}/reopen", conversation_path(org, conversation.id)),
            &alice,
            None,
            Some(&closed_version.to_string()),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{text}");
    assert_ne!(body["status"], "closed", "{text}");
    assert_ne!(stored(&c).status.as_text(), "closed");
}
