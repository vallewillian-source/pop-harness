use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use poph_server::ServerState;
use poph_store::{
    AgentChange, ExecutionStart, ExecutionState, FlowEffect, FlowTransition, NewAgent,
    NewConversation, NewInternalConversation, NewOrg, NewRecord, NewRecordEvent, Status, Store,
    TransitionEffect, TransitionEvent, TransitionExtras,
};
use poph_types::config::{AuthLevel, AuthMode, ExternalAuthConfig};
use poph_types::{
    AgentId, ConversationId, EffectId, EventActor, ExecutionId, ExecutionStatus, FlowId,
    HarnessConfig, OrgId, RecordEventKind, RecordId, RevisionId,
};
use reqwest::{Client, Method, StatusCode};
use ring::signature::KeyPair as _;
use serde_json::{Value, json};
use tokio::sync::oneshot;

const ISSUER: &str = "https://auth.example.test";
const AUDIENCE: &str = "test-harness";
const SUBJECT: &str = "usr_0123456789abcdef";
const ASSIGNEE: &str = "user:usr_0123456789abcdef";
const SCOPE: &str = "poph:calendar-context";
const OTHER_SCOPE: &str = "poph:other-service";
const TENANT_A: &str = "tenant-a";
const TENANT_B: &str = "tenant-b";
const EFFECT_KEY: &str = "step:agendar/0";
const ENTRY_KEY: &str = "step:welcome/0";

struct Signer {
    key: EncodingKey,
    kid: String,
    public: String,
}

impl Signer {
    fn new(kid: &str) -> Self {
        let random = ring::rand::SystemRandom::new();
        let document = ring::signature::Ed25519KeyPair::generate_pkcs8(&random).expect("keypair");
        let pair = ring::signature::Ed25519KeyPair::from_pkcs8(document.as_ref()).expect("ed25519");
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

    fn token(&self, subject: &str, org: Option<&str>, roles: &[&str], scope: &[&str]) -> String {
        let issued_at = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .expect("clock")
            .as_secs() as i64;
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
        if let Some(org) = org {
            claims["org_id"] = json!(org);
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
        platform_scopes: BTreeSet::from(["poph:platform".to_owned()]),
        clock_skew_seconds: 60,
        levels: BTreeMap::from([
            ("viewer".to_owned(), AuthLevel::Read),
            ("service".to_owned(), AuthLevel::Write),
        ]),
        ..ExternalAuthConfig::default()
    }
}

#[derive(Clone, Copy)]
struct Flowset {
    flow: FlowId,
    revision: RevisionId,
}

struct Fixture {
    base: String,
    client: Client,
    directory: PathBuf,
    store: Arc<Store>,
    signer: Signer,
    org_a: OrgId,
    agent_a: AgentId,
    flow_a: Flowset,
    conversation_a: ConversationId,
    case_a: RecordId,
    execution_a: ExecutionId,
    effect_a: EffectId,
    created_seq_a: i64,
    case_b: RecordId,
    effect_b: EffectId,
    case_org_b: RecordId,
    effect_org_b: EffectId,
    shutdown: Option<oneshot::Sender<()>>,
}

impl Fixture {
    async fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let directory = std::env::temp_dir().join(format!(
            "poph-calendar-context-{}-{stamp}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(directory.join("data")).expect("data directory");

        let signer = Signer::new("key-1");
        let jwks = directory.join("jwks.json");
        fs::write(&jwks, signer.jwks_document()).expect("jwks file");

        let mut config = HarnessConfig::default();
        config.data.directory = directory.join("data");
        config.server.port = 7482;
        config.auth.mode = AuthMode::External;
        config.auth.external = external_config(jwks);
        config.validate().expect("valid configuration");

        let store = Arc::new(Store::open(&config).expect("open database"));
        let org_a = store
            .orgs()
            .create_with_external_tenant(
                NewOrg {
                    name: "Org A".to_owned(),
                    slug: "org-a".to_owned(),
                    config_json: "{}".to_owned(),
                },
                Some(TENANT_A.to_owned()),
            )
            .expect("org a")
            .id;
        let org_b = store
            .orgs()
            .create_with_external_tenant(
                NewOrg {
                    name: "Org B".to_owned(),
                    slug: "org-b".to_owned(),
                    config_json: "{}".to_owned(),
                },
                Some(TENANT_B.to_owned()),
            )
            .expect("org b")
            .id;

        let zulu = agent(&store, org_a, "Zulu Support", "zulu-support");
        let alpha = agent(&store, org_a, "Alpha Support", "alpha-support");
        let beta = agent(&store, org_b, "Beta Support", "beta-support");

        let conversation_a = store
            .conversations()
            .create(
                org_a,
                NewConversation {
                    agent_id: alpha,
                    integration_id: None,
                    channel: "whatsapp".to_owned(),
                    external_peer: Some("5521999990001".to_owned()),
                    target_department: None,
                },
            )
            .expect("conversation a");
        let case_a = store
            .cases()
            .by_conversation(org_a, conversation_a.id)
            .expect("case of conversation a")
            .expect("the conversation is born with a case")
            .id;
        assign(&store, org_a, conversation_a.id, ASSIGNEE);
        let case_b = store
            .cases()
            .create(
                org_a,
                NewRecord {
                    conversation_id: None,
                    agent_id: alpha,
                    channel: "console".to_owned(),
                    external_peer: None,
                },
            )
            .expect("case without conversation")
            .id;
        let conversation_org_b = store
            .conversations()
            .create(
                org_b,
                NewConversation {
                    agent_id: beta,
                    integration_id: None,
                    channel: "whatsapp".to_owned(),
                    external_peer: Some("5521988880002".to_owned()),
                    target_department: None,
                },
            )
            .expect("conversation of org b");
        let case_org_b = store
            .cases()
            .by_conversation(org_b, conversation_org_b.id)
            .expect("case of conversation b")
            .expect("the conversation is born with a case")
            .id;

        let flow_a = published_flow(&store, org_a, "schedule-visit");
        let flow_b = published_flow(&store, org_b, "schedule-visit");

        let execution_a = start(&store, org_a, alpha, flow_a, case_a, Vec::new());
        let (effect_a, created_seq_a) =
            add_effect(&store, org_a, execution_a, 1, EFFECT_KEY, "transition-a-1");
        let effect_a = effect_a.expect("the effect of the transition").id;

        let execution_b = start(
            &store,
            org_a,
            alpha,
            flow_a,
            case_b,
            vec![sync_calendar_effect(ENTRY_KEY)],
        );
        let effect_b = pending_effect(&store, org_a, execution_b);

        let execution_org_b = start(
            &store,
            org_b,
            beta,
            flow_b,
            case_org_b,
            vec![sync_calendar_effect(ENTRY_KEY)],
        );
        let effect_org_b = pending_effect(&store, org_b, execution_org_b);

        let state = Arc::new(ServerState::new(Arc::clone(&store), config).expect("server state"));
        let serving_state = state.as_ref().clone();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("ephemeral port");
        let address = listener.local_addr().expect("local address");
        let (shutdown, signal) = oneshot::channel();
        tokio::spawn(async move {
            let _ = poph_server::serve_at(listener, serving_state, async {
                let _ = signal.await;
            })
            .await;
        });
        let fixture = Self {
            base: format!("http://{address}"),
            client: Client::builder()
                .timeout(Duration::from_secs(20))
                .build()
                .expect("http client"),
            directory,
            store,
            signer,
            org_a,
            agent_a: alpha,
            flow_a,
            conversation_a: conversation_a.id,
            case_a,
            execution_a,
            effect_a,
            created_seq_a,
            case_b,
            effect_b,
            case_org_b,
            effect_org_b,
            shutdown: Some(shutdown),
        };
        assert!(zulu != alpha, "the two agents of org a differ");
        fixture.wait_until_ready().await;
        fixture
    }

    async fn wait_until_ready(&self) {
        let started_at = Instant::now();
        loop {
            match self
                .client
                .get(format!("{}/healthz", self.base))
                .send()
                .await
            {
                Ok(response) if response.status().is_success() => return,
                _ if started_at.elapsed() < Duration::from_secs(10) => {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                other => panic!("server did not start: {other:?}"),
            }
        }
    }

    fn token(&self, tenant: Option<&str>, roles: &[&str], scope: &[&str]) -> String {
        self.signer.token(SUBJECT, tenant, roles, scope)
    }

    fn service_token(&self) -> String {
        self.token(Some(TENANT_A), &[], &[SCOPE])
    }

    fn context_path(&self, case: RecordId, effect: EffectId) -> String {
        format!("/v1/internal/calendars/context/{case}?effect_id={effect}")
    }

    async fn request(&self, method: Method, path: &str, token: &str) -> (StatusCode, Value) {
        let mut request = self.client.request(method, format!("{}{path}", self.base));
        if !token.is_empty() {
            request = request.bearer_auth(token);
        }
        let response = request.send().await.expect("http request");
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        let json = if text.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text).unwrap_or(Value::String(text))
        };
        (status, json)
    }

    fn new_case(&self) -> RecordId {
        self.store
            .cases()
            .create(
                self.org_a,
                NewRecord {
                    conversation_id: None,
                    agent_id: self.agent_a,
                    channel: "console".to_owned(),
                    external_peer: None,
                },
            )
            .expect("case")
            .id
    }

    fn execution_of(&self, effect: EffectId) -> ExecutionId {
        self.store
            .effects()
            .get(self.org_a, effect)
            .expect("the effect")
            .execution_id
    }

    async fn sequence_of(&self, case: RecordId, effect: EffectId) -> i64 {
        let (status, body) = self
            .request(
                Method::GET,
                &self.context_path(case, effect),
                &self.service_token(),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "body: {body}");
        body["effect"]["sequence"].as_i64().expect("sequence")
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
        let _ = fs::remove_dir_all(&self.directory);
    }
}

fn agent(store: &Store, org: OrgId, name: &str, slug: &str) -> AgentId {
    store
        .agents()
        .create(
            org,
            NewAgent {
                name: name.to_owned(),
                slug: slug.to_owned(),
                ..Default::default()
            },
        )
        .expect("agent")
        .id
}

fn assign(store: &Store, org: OrgId, conversation: ConversationId, actor: &str) {
    let conn = rusqlite::Connection::open(store.harness_path()).expect("open to write");
    conn.execute(
        "UPDATE conversations SET assignee_id = ?1 WHERE org_id = ?2 AND id = ?3",
        rusqlite::params![actor, org.to_string(), conversation.to_string()],
    )
    .expect("assignee");
}

fn published_flow(store: &Store, org: OrgId, slug: &str) -> Flowset {
    let flow: FlowId = uuid::Uuid::now_v7().to_string().parse().expect("flow");
    let revision: RevisionId = uuid::Uuid::now_v7().to_string().parse().expect("revision");
    let conn = rusqlite::Connection::open(store.harness_path()).expect("open to write");
    conn.execute(
        "INSERT INTO flows (id, org_id, slug, name, description, status, draft_source,
                             current_revision, version)
         VALUES (?1, ?2, ?3, ?3, '', 'active', '', 1, 1)",
        rusqlite::params![flow.to_string(), org.to_string(), slug],
    )
    .expect("flow row");
    conn.execute(
        "INSERT INTO flow_revisions (id, org_id, flow_id, number, source, source_sha256,
                                    definition_json, schema_version, published_at, published_by,
                                    resolutions_json)
         VALUES (?1, ?2, ?3, 1, 'flow()', 'sha', '{}', 1, 1, 'admin_token', '{}')",
        rusqlite::params![revision.to_string(), org.to_string(), flow.to_string()],
    )
    .expect("revision row");
    Flowset { flow, revision }
}

fn active_state() -> ExecutionState {
    ExecutionState {
        status: ExecutionStatus::Active,
        current_node: "step:agendar".to_owned(),
        data_json: "{}".to_owned(),
        acting_actors: Vec::new(),
        result: None,
        reason: None,
    }
}

fn completed_state() -> ExecutionState {
    ExecutionState {
        status: ExecutionStatus::Completed,
        ..active_state()
    }
}

fn sync_calendar_effect(key: &str) -> TransitionEffect {
    TransitionEffect {
        key: key.to_owned(),
        kind: "sync_calendar".to_owned(),
        payload_json: json!({
            "operation": "create",
            "start": "2027-01-10T18:00:00-03:00",
        })
        .to_string(),
    }
}

fn start(
    store: &Store,
    org: OrgId,
    agent: AgentId,
    flowset: Flowset,
    case: RecordId,
    effects: Vec<TransitionEffect>,
) -> ExecutionId {
    store
        .flows()
        .release(org, agent, flowset.flow)
        .expect("release the flow");
    store
        .executions()
        .start_execution(
            org,
            ExecutionStart {
                case,
                flow: flowset.flow,
                revision: flowset.revision,
                actor: EventActor::Agent,
                actor_ref: Some("agent-test"),
                jev_decision: None,
                initial_state: active_state(),
                inbound_effects: effects,
                idempotency_key: None,
            },
        )
        .expect("start the execution")
        .execution
        .id
}

fn add_effect(
    store: &Store,
    org: OrgId,
    execution: ExecutionId,
    expected: u64,
    key: &str,
    transition_key: &str,
) -> (Option<FlowEffect>, i64) {
    let transition = FlowTransition {
        new_state: active_state(),
        events: vec![TransitionEvent {
            kind: RecordEventKind::EffectCreated,
            actor_kind: EventActor::System,
            payload_json: json!({
                "key": key,
                "kind": "sync_calendar",
                "node": "step:agendar",
            })
            .to_string(),
        }],
        effects: vec![sync_calendar_effect(key)],
        closes_service: false,
        repeated: false,
        rule_error: false,
    };
    let stored = store
        .executions()
        .apply_transition(
            org,
            execution,
            expected,
            &transition,
            transition_key,
            TransitionExtras::default(),
        )
        .expect("apply the transition");
    let event = stored.events.into_iter().next().expect("the event");
    (stored.effects.into_iter().next(), event.seq)
}

fn finish(store: &Store, org: OrgId, execution: ExecutionId, expected: u64, key: &str) {
    let transition = FlowTransition {
        new_state: completed_state(),
        events: Vec::new(),
        effects: Vec::new(),
        closes_service: false,
        repeated: false,
        rule_error: false,
    };
    store
        .executions()
        .apply_transition(
            org,
            execution,
            expected,
            &transition,
            key,
            TransitionExtras::default(),
        )
        .expect("complete the execution");
}

fn pending_effect(store: &Store, org: OrgId, execution: ExecutionId) -> EffectId {
    store
        .effects()
        .list_pending(org, 100)
        .expect("pending effects")
        .into_iter()
        .find(|effect| effect.execution_id == execution)
        .expect("the effect of the opening")
        .id
}

fn creation_events(
    store: &Store,
    org: OrgId,
    case: RecordId,
    key: &str,
) -> Vec<(Option<ExecutionId>, i64)> {
    store
        .cases()
        .events(org, case, None, 500)
        .expect("the case history")
        .into_iter()
        .filter(|event| event.kind == RecordEventKind::EffectCreated)
        .filter(|event| {
            let payload: Value = serde_json::from_str(&event.payload_json).expect("payload");
            payload["key"].as_str() == Some(key)
        })
        .map(|event| (event.execution_id, event.seq))
        .collect()
}

fn object_keys(value: &Value) -> Vec<String> {
    value
        .as_object()
        .expect("JSON object")
        .keys()
        .cloned()
        .collect()
}

#[tokio::test]
async fn context_serves_the_agent_the_assignee_and_the_effect_sequence() {
    let fixture = Fixture::new().await;
    let token = fixture.service_token();
    let path = fixture.context_path(fixture.case_a, fixture.effect_a);
    let (status, body) = fixture.request(Method::GET, &path, &token).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(
        object_keys(&body),
        vec![
            "org_id".to_owned(),
            "case_id".to_owned(),
            "agent_id".to_owned(),
            "effect".to_owned(),
            "human_assignee".to_owned(),
        ]
    );
    assert_eq!(body["org_id"], json!(fixture.org_a.to_string()));
    assert_eq!(body["case_id"], json!(fixture.case_a.to_string()));
    assert_eq!(body["agent_id"], json!(fixture.agent_a.to_string()));
    assert_eq!(body["effect"]["id"], json!(fixture.effect_a.to_string()));
    assert_eq!(body["effect"]["key"], json!(EFFECT_KEY));
    assert_eq!(body["effect"]["kind"], json!("sync_calendar"));
    assert_eq!(
        object_keys(&body["effect"]),
        vec![
            "id".to_owned(),
            "key".to_owned(),
            "sequence".to_owned(),
            "kind".to_owned(),
        ]
    );
    assert_eq!(
        body["effect"]["sequence"],
        json!(fixture.created_seq_a),
        "the sequence is the creation event of that effect"
    );
    assert_eq!(
        creation_events(&fixture.store, fixture.org_a, fixture.case_a, EFFECT_KEY),
        vec![(Some(fixture.execution_a), fixture.created_seq_a)],
        "one creation event, from this execution"
    );
    assert_eq!(
        body["human_assignee"],
        json!({ "actor_id": ASSIGNEE }),
        "the assignee comes from the conversation, as stored"
    );

    let (repeated, again) = fixture.request(Method::GET, &path, &token).await;
    assert_eq!(repeated, StatusCode::OK);
    assert_eq!(again, body, "a replayed read answers the same body");
}

#[tokio::test]
async fn entry_effects_get_a_creation_event_and_a_stable_sequence() {
    let fixture = Fixture::new().await;
    let events = creation_events(&fixture.store, fixture.org_a, fixture.case_b, ENTRY_KEY);
    assert_eq!(
        events.len(),
        1,
        "the opening writes one creation event for its entry effect"
    );
    let (execution, seq) = events[0];
    assert_eq!(
        execution,
        Some(fixture.execution_of(fixture.effect_b)),
        "the same execution"
    );
    assert!(seq > 0);

    let sequence = fixture.sequence_of(fixture.case_b, fixture.effect_b).await;
    assert_eq!(sequence, seq, "the entry effect follows its creation event");
    assert_eq!(
        fixture.sequence_of(fixture.case_b, fixture.effect_b).await,
        sequence,
        "a replay answers the same value"
    );
}

#[tokio::test]
async fn a_case_without_a_conversation_answers_no_assignee() {
    let fixture = Fixture::new().await;
    let (status, body) = fixture
        .request(
            Method::GET,
            &fixture.context_path(fixture.case_b, fixture.effect_b),
            &fixture.service_token(),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(body["human_assignee"], Value::Null);
}

#[tokio::test]
async fn a_conversation_without_an_assignee_answers_no_assignee() {
    let fixture = Fixture::new().await;
    let token_b = fixture.token(Some(TENANT_B), &[], &[SCOPE]);
    let (status, body) = fixture
        .request(
            Method::GET,
            &fixture.context_path(fixture.case_org_b, fixture.effect_org_b),
            &token_b,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(
        body["human_assignee"],
        Value::Null,
        "the conversation exists and nobody is assigned to it"
    );
}

#[tokio::test]
async fn legacy_history_without_a_creation_event_answers_zero() {
    let fixture = Fixture::new().await;
    {
        let conn = rusqlite::Connection::open(fixture.store.harness_path()).expect("to write");
        conn.execute(
            "DELETE FROM case_events
              WHERE org_id = ?1 AND case_id = ?2 AND kind = 'effect_created'",
            rusqlite::params![fixture.org_a.to_string(), fixture.case_b.to_string()],
        )
        .expect("remove the creation event");
    }
    assert_eq!(
        fixture.sequence_of(fixture.case_b, fixture.effect_b).await,
        0,
        "history written before entry effects had a creation event answers zero"
    );
    assert_eq!(
        fixture.sequence_of(fixture.case_b, fixture.effect_b).await,
        0,
        "and a replay answers the same zero"
    );
}

#[tokio::test]
async fn two_executions_of_the_same_case_keep_each_effect_sequence() {
    let fixture = Fixture::new().await;
    let case = fixture.new_case();

    let first_execution = start(
        &fixture.store,
        fixture.org_a,
        fixture.agent_a,
        fixture.flow_a,
        case,
        Vec::new(),
    );
    let (first_effect, first_seq) = add_effect(
        &fixture.store,
        fixture.org_a,
        first_execution,
        1,
        EFFECT_KEY,
        "transition-first",
    );
    let first_effect = first_effect.expect("the effect of the first execution").id;
    finish(
        &fixture.store,
        fixture.org_a,
        first_execution,
        2,
        "end-first",
    );

    let second_execution = start(
        &fixture.store,
        fixture.org_a,
        fixture.agent_a,
        fixture.flow_a,
        case,
        Vec::new(),
    );
    let (second_effect, second_seq) = add_effect(
        &fixture.store,
        fixture.org_a,
        second_execution,
        1,
        EFFECT_KEY,
        "transition-second",
    );
    let second_effect = second_effect
        .expect("the effect of the second execution")
        .id;
    assert!(
        second_seq > first_seq,
        "the second execution writes a later creation event"
    );
    assert_ne!(first_effect, second_effect);

    assert_eq!(
        fixture.sequence_of(case, first_effect).await,
        first_seq,
        "the first effect keeps its own creation point"
    );
    assert_eq!(
        fixture.sequence_of(case, first_effect).await,
        first_seq,
        "and a replay answers the same value"
    );
    assert_eq!(
        fixture.sequence_of(case, second_effect).await,
        second_seq,
        "the second effect answers its own creation point"
    );
}

#[tokio::test]
async fn a_loop_back_inside_one_execution_keeps_the_first_creation_sequence() {
    let fixture = Fixture::new().await;
    let case = fixture.new_case();
    let execution = start(
        &fixture.store,
        fixture.org_a,
        fixture.agent_a,
        fixture.flow_a,
        case,
        Vec::new(),
    );

    let (effect, first_seq) = add_effect(
        &fixture.store,
        fixture.org_a,
        execution,
        1,
        EFFECT_KEY,
        "visit-first",
    );
    let effect = effect.expect("the effect of the first visit").id;
    let (again, second_seq) = add_effect(
        &fixture.store,
        fixture.org_a,
        execution,
        2,
        EFFECT_KEY,
        "visit-second",
    );
    assert!(again.is_none(), "the effect row is deduplicated");
    assert!(
        second_seq > first_seq,
        "the loop back records another creation event"
    );
    assert_eq!(
        creation_events(&fixture.store, fixture.org_a, case, EFFECT_KEY)
            .into_iter()
            .filter(|(event_execution, _)| *event_execution == Some(execution))
            .count(),
        2,
        "two creation events for the same effect"
    );

    assert_eq!(
        fixture.sequence_of(case, effect).await,
        first_seq,
        "the effect follows its first creation, not the loop back"
    );
}

#[tokio::test]
async fn the_assignee_actor_id_is_the_stored_value() {
    let fixture = Fixture::new().await;
    let token = fixture.service_token();

    for stored in ["usr_bare_subject", "global:console"] {
        assign(
            &fixture.store,
            fixture.org_a,
            fixture.conversation_a,
            stored,
        );
        let (status, body) = fixture
            .request(
                Method::GET,
                &fixture.context_path(fixture.case_a, fixture.effect_a),
                &token,
            )
            .await;
        assert_eq!(status, StatusCode::OK, "body: {body}");
        assert_eq!(
            body["human_assignee"],
            json!({ "actor_id": stored }),
            "the stored actor id is returned unchanged"
        );
    }
}

#[tokio::test]
async fn the_case_sequence_ignores_an_event_that_is_not_a_creation() {
    let fixture = Fixture::new().await;
    let first = fixture.sequence_of(fixture.case_a, fixture.effect_a).await;
    fixture
        .store
        .cases()
        .register_event(
            fixture.org_a,
            fixture.case_a,
            NewRecordEvent {
                execution_id: Some(fixture.execution_a),
                kind: RecordEventKind::EffectSent,
                actor_kind: EventActor::System,
                actor_ref: Some("flow"),
                payload_json: json!({ "key": EFFECT_KEY, "kind": "sync_calendar" }).to_string(),
                idempotency_key: Some("effect_sent:effect:effect_sent"),
            },
        )
        .expect("the delivery event");
    assert_eq!(
        fixture.sequence_of(fixture.case_a, fixture.effect_a).await,
        first,
        "a delivery event of the same effect does not move the creation point"
    );
}

#[tokio::test]
async fn context_hides_what_belongs_to_another_case_or_organization() {
    let fixture = Fixture::new().await;
    let token = fixture.service_token();
    let unknown_case = RecordId::generate();
    let unknown_effect = EffectId::generate();
    let other_org_case = RecordId::generate();

    for path in [
        fixture.context_path(unknown_case, fixture.effect_a),
        fixture.context_path(fixture.case_a, unknown_effect),
        fixture.context_path(fixture.case_a, fixture.effect_b),
        fixture.context_path(fixture.case_a, fixture.effect_org_b),
        fixture.context_path(other_org_case, fixture.effect_org_b),
    ] {
        let (status, body) = fixture.request(Method::GET, &path, &token).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path} answered {body}");
        assert_eq!(body["code"], json!("not_found"));
    }

    let token_b = fixture.token(Some(TENANT_B), &[], &[SCOPE]);
    let (status, _) = fixture
        .request(
            Method::GET,
            &fixture.context_path(fixture.case_a, fixture.effect_a),
            &token_b,
        )
        .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "the case of another organization is not disclosed"
    );

    for path in [
        "/v1/internal/calendars/context/not-a-uuid?effect_id=x".to_owned(),
        format!(
            "/v1/internal/calendars/context/{}?effect_id=nope",
            fixture.case_a
        ),
        format!("/v1/internal/calendars/context/{}", fixture.case_a),
    ] {
        let (status, body) = fixture.request(Method::GET, &path, &token).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{path} answered {body}");
    }
}

#[tokio::test]
async fn catalog_lists_only_the_agents_of_the_token_organization_sorted_by_name() {
    let fixture = Fixture::new().await;
    let muted = agent(
        &fixture.store,
        fixture.org_a,
        "Muted Support",
        "muted-support",
    );
    fixture
        .store
        .agents()
        .update(
            fixture.org_a,
            muted,
            1,
            AgentChange {
                status: Some(Status::Inactive),
                ..Default::default()
            },
        )
        .expect("archive the agent");
    let title = "Team chat".to_owned();
    fixture
        .store
        .internal_chat()
        .create(
            fixture.org_a,
            NewInternalConversation {
                title: Some(&title),
                created_by: ASSIGNEE,
                participant_ids: &[],
            },
        )
        .expect("internal conversation");
    let token = fixture.service_token();
    let (status, body) = fixture
        .request(Method::GET, "/v1/internal/calendars/agents", &token)
        .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    let names: Vec<&str> = body["agents"]
        .as_array()
        .expect("agents")
        .iter()
        .map(|agent| agent["name"].as_str().expect("name"))
        .collect();
    assert_eq!(
        names,
        vec!["Alpha Support", "Muted Support", "Zulu Support"],
        "the org agents, sorted by name, archived ones included and the internal chat anchor excluded"
    );
    assert_eq!(
        body["agents"][0]["id"],
        json!(fixture.agent_a.to_string()),
        "the catalog carries the agent id"
    );

    let token_b = fixture.token(Some(TENANT_B), &[], &[SCOPE]);
    let (status, body) = fixture
        .request(Method::GET, "/v1/internal/calendars/agents", &token_b)
        .await;
    assert_eq!(status, StatusCode::OK);
    let names: Vec<&str> = body["agents"]
        .as_array()
        .expect("agents")
        .iter()
        .map(|agent| agent["name"].as_str().expect("name"))
        .collect();
    assert_eq!(names, vec!["Beta Support"]);
}

#[tokio::test]
async fn head_is_gated_like_get_and_answers_no_body() {
    let fixture = Fixture::new().await;
    let service = fixture.service_token();
    for path in [
        fixture.context_path(fixture.case_a, fixture.effect_a),
        "/v1/internal/calendars/agents".to_owned(),
    ] {
        let (status, body) = fixture.request(Method::HEAD, &path, &service).await;
        assert_eq!(status, StatusCode::OK, "{path} answered {body}");
        assert_eq!(body, Value::Null, "HEAD answers no body");
    }

    let without_scope = fixture.token(Some(TENANT_A), &["service"], &[]);
    for path in [
        fixture.context_path(fixture.case_a, fixture.effect_a),
        "/v1/internal/calendars/agents".to_owned(),
    ] {
        let (status, body) = fixture.request(Method::HEAD, &path, &without_scope).await;
        assert_eq!(
            status,
            StatusCode::FORBIDDEN,
            "HEAD without the scope answers {body}"
        );
    }
}

#[tokio::test]
async fn the_calendar_scope_opens_only_the_calendar_routes() {
    let fixture = Fixture::new().await;
    let scope_only = fixture.service_token();
    let agents_path = format!("/admin/v1/orgs/{}/agents", fixture.org_a);
    let (status, body) = fixture
        .request(Method::GET, &agents_path, &scope_only)
        .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "the service scope alone does not open the administrative routes: {body}"
    );

    let viewer = fixture.token(Some(TENANT_A), &["viewer"], &[]);
    let (status, body) = fixture.request(Method::GET, &agents_path, &viewer).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "a role keeps the behaviour it had: {body}"
    );

    let (status, _) = fixture
        .request(Method::GET, "/v1/internal/calendars/agents", &viewer)
        .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "a role without the scope does not open the calendar routes"
    );

    let writer = fixture.token(Some(TENANT_A), &["service"], &[]);
    let (status, _) = fixture
        .request(Method::POST, "/v1/internal/calendars/agents", &writer)
        .await;
    assert_eq!(
        status,
        StatusCode::METHOD_NOT_ALLOWED,
        "the routes are GET-only"
    );
}

#[tokio::test]
async fn requests_without_a_usable_identity_are_refused() {
    let fixture = Fixture::new().await;
    let context = fixture.context_path(fixture.case_a, fixture.effect_a);
    for path in [context.as_str(), "/v1/internal/calendars/agents"] {
        for token in ["", "not-a-token"] {
            let (status, body) = fixture.request(Method::GET, path, token).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{path} answered {body}");
        }
    }

    let unmapped = fixture.token(Some("tenant-unmapped"), &[], &[SCOPE]);
    let (status, _) = fixture.request(Method::GET, &context, &unmapped).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let without_org = fixture.token(None, &[], &[SCOPE]);
    let (status, _) = fixture.request(Method::GET, &context, &without_org).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let wrong_scope = fixture.token(Some(TENANT_A), &[], &[OTHER_SCOPE]);
    for path in [context.as_str(), "/v1/internal/calendars/agents"] {
        let (status, body) = fixture.request(Method::GET, path, &wrong_scope).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path} answered {body}");
    }

    let role_without_scope = fixture.token(Some(TENANT_A), &["service"], &[]);
    for path in [context.as_str(), "/v1/internal/calendars/agents"] {
        let (status, body) = fixture
            .request(Method::GET, path, &role_without_scope)
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path} answered {body}");
    }
}
