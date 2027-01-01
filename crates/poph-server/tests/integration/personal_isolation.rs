use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use axum::Json;
use axum::Router;
use axum::extract::{Path as AxumPath, State};
use axum::routing::{get as axum_get, post as axum_post};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use futures::{Stream, StreamExt};
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use poph_agent::actors::{ActorOptions, Actors};
use poph_agent::config_hot::{ConfigHot, HotConfigOptions};
use poph_agent::entry_output::{Flow, FlowOptions};
use poph_agent::limits::{LimitOptions, Limiter};
use poph_agent::metrics::{MetricsMemory, MetricsTurn};
use poph_agent::turn::{TurnEngine, TurnOptions, TurnProcessor};
use poph_core::llm::{
    FakeProvider, FinishReason, LlmEvent, LlmProvider, Message as LlmMessage, Request, Script,
    ToolCall,
};
use poph_evolution::{ATTACHMENT_CAP, ConfigEvolution, EvolutionClient};
use poph_files::{avatar, blob};
use poph_flows::{Limits as FlowLimits, compile};
use poph_matrix::error::CallError;
use poph_matrix::rooms::{ConversationToRoom, RoomError};
use poph_matrix::users::Ghost;
use poph_server::ServerState;
use poph_server::evolution::EvolutionChannel;
use poph_server::matrix_mirror::{
    AssetSend, MatrixMirror, MatrixTarget, PublishedAsset, RoomNotice,
};
use poph_store::{
    AddressBookName, Agent, AvatarAges, AvatarImage, AvatarKey, AvatarSource, ContactObservation,
    Direction, ExternalActions, IntegrationOwner, NewAgent, NewChannelAttachment,
    NewChannelInboxItem, NewConversation, NewDepartment, NewFlow, NewMessage, NewOrg,
    NewOrgMcpSettings, NewPushSubscription, ObservationSource, Org, Origin, RevisionPublication,
    Role, Store,
};
use poph_types::config::{AuthLevel, AuthMode, ExternalAuthConfig};
use poph_types::{
    AgentId, AttachmentId, ConversationId, DepartmentId, ExecutionId, FlowId, HarnessConfig,
    IntegrationId, MatrixConfig, MessageId, OrgId, RecordId, Secret,
};
use rand_core::OsRng;
use reqwest::{Client, Method, StatusCode};
use ring::signature::KeyPair as _;
use rusqlite::params;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

const ISSUER: &str = "https://auth.example.test";
const AUDIENCE: &str = "test-harness";
const TENANT_A: &str = "cta17-tenant-a";
const TENANT_B: &str = "cta17-tenant-b";
const EVO_KEY: &str = "cta17-evolution-key";
const MEDIA_SIGNING_KEY: &str = "cta17-media-signing-key";
const OFFBOARD_SCOPE: &str = "poph:actor-offboard";
const PHONE_SHARED: &str = "5511912345678";
const PHONE_FRESH: &str = "5511900000111";
const PHONE_COMPANY: &str = "5511900000777";
const PHONE_DEPARTMENT: &str = "5511900000999";
const PHONE_MEMBER: &str = "5511900000666";
const PERSONAL_TEXT: &str = "CTA17-ANA-PERSONAL-SECRET-TEXT-9f3a";
const PERSONAL_TEXT_SECOND: &str = "CTA17-ANA-SECOND-PERSONAL-TEXT-4d21";
const PERSONAL_MEMBER_TEXT: &str = "CTA17-ANA-MEMBER-PERSONAL-TEXT-7b2c";
const PERSONAL_PRIVATE_NAME: &str = "CTA17-ANA-PRIVATE-NAME";
const PERSONAL_FILE_NAME: &str = "cta17-ana-private-photo.png";
const PERSONAL_EXTERNAL_ID: &str = "MSG-CTA17-PERSONAL";
const COMPANY_TEXT: &str = "CTA17-COMPANY-MESSAGE";
const DEPARTMENT_TEXT: &str = "CTA17-DEPARTMENT-MESSAGE";
const CARLA_COMPANY_TEXT: &str = "CTA17-CARLA-COMPANY-MESSAGE";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x06\x00\x00\x00\x1f\x15\xc4\x89";
const FLOW_SCRIPT: &str = r#"flow(
    id = "cta17",
    name = "CTA17 isolation flow",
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
        action("record", "Record", actor = "agent", requires = ["name"], goes_to = "review"),
        action("confirm", "Confirm", actor = "attendant", goes_to = "review"),
    ],
)

step(
    id = "review",
    name = "Review",
    actors = ["attendant"],
    actions = [
        action("finish", "Finish", actor = "attendant", goes_to = end("done", result = "Scheduled")),
    ],
)
"#;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReadClass {
    Public,
    Platform,
    OrgConfig,
    ConversationSurface,
    PersonalScoped,
    EventStream,
    Backup,
}

const READ_ROUTES: &[(&str, ReadClass)] = &[
    ("/admin/v1/instance/model", ReadClass::Platform),
    ("/admin/v1/instance/update", ReadClass::Platform),
    ("/admin/v1/orgs", ReadClass::Platform),
    ("/admin/v1/orgs/{org_id}", ReadClass::OrgConfig),
    (
        "/admin/v1/orgs/{org_id}/active-contact/targets",
        ReadClass::ConversationSurface,
    ),
    (
        "/admin/v1/orgs/{org_id}/adapter-conversations/{id}",
        ReadClass::ConversationSurface,
    ),
    (
        "/admin/v1/orgs/{org_id}/adapter-conversations/{id}/events",
        ReadClass::ConversationSurface,
    ),
    (
        "/admin/v1/orgs/{org_id}/adapter-conversations/{id}/messages",
        ReadClass::ConversationSurface,
    ),
    (
        "/admin/v1/orgs/{org_id}/adapter-conversations/{id}/turns/{turn_id}",
        ReadClass::ConversationSurface,
    ),
    ("/admin/v1/orgs/{org_id}/agents", ReadClass::OrgConfig),
    (
        "/admin/v1/orgs/{org_id}/agents/{agent_id}",
        ReadClass::OrgConfig,
    ),
    (
        "/admin/v1/orgs/{org_id}/agents/{agent_id}/adapter-conversations/{id}/events",
        ReadClass::ConversationSurface,
    ),
    (
        "/admin/v1/orgs/{org_id}/agents/{agent_id}/avatar",
        ReadClass::OrgConfig,
    ),
    (
        "/admin/v1/orgs/{org_id}/agents/{agent_id}/files",
        ReadClass::OrgConfig,
    ),
    (
        "/admin/v1/orgs/{org_id}/agents/{agent_id}/files/{file_id}",
        ReadClass::OrgConfig,
    ),
    (
        "/admin/v1/orgs/{org_id}/agents/{agent_id}/files/{file_id}/content",
        ReadClass::OrgConfig,
    ),
    (
        "/admin/v1/orgs/{org_id}/agents/{agent_id}/files/{file_id}/fields",
        ReadClass::OrgConfig,
    ),
    (
        "/admin/v1/orgs/{org_id}/agents/{agent_id}/flows",
        ReadClass::OrgConfig,
    ),
    (
        "/admin/v1/orgs/{org_id}/agents/{agent_id}/instructions",
        ReadClass::OrgConfig,
    ),
    (
        "/admin/v1/orgs/{org_id}/agents/{agent_id}/instructions/current",
        ReadClass::OrgConfig,
    ),
    (
        "/admin/v1/orgs/{org_id}/agents/{agent_id}/integrations",
        ReadClass::OrgConfig,
    ),
    (
        "/admin/v1/orgs/{org_id}/agents/{agent_id}/integrations/{integration_id}",
        ReadClass::OrgConfig,
    ),
    (
        "/admin/v1/orgs/{org_id}/agents/{agent_id}/integrations/{integration_id}/whatsapp/state",
        ReadClass::OrgConfig,
    ),
    (
        "/admin/v1/orgs/{org_id}/agents/{agent_id}/test-chat",
        ReadClass::ConversationSurface,
    ),
    (
        "/admin/v1/orgs/{org_id}/agents/{agent_id}/test-chat/{conversation_id}",
        ReadClass::ConversationSurface,
    ),
    (
        "/admin/v1/orgs/{org_id}/agents/{agent_id}/test-chat/{conversation_id}/messages/{message_id}/attachments/{attachment_id}/content",
        ReadClass::ConversationSurface,
    ),
    (
        "/admin/v1/orgs/{org_id}/analytics/conversations",
        ReadClass::ConversationSurface,
    ),
    (
        "/admin/v1/orgs/{org_id}/analytics/operational-summary",
        ReadClass::ConversationSurface,
    ),
    (
        "/admin/v1/orgs/{org_id}/analytics/sla",
        ReadClass::ConversationSurface,
    ),
    (
        "/admin/v1/orgs/{org_id}/assistant/threads",
        ReadClass::ConversationSurface,
    ),
    (
        "/admin/v1/orgs/{org_id}/assistant/threads/{thread_id}",
        ReadClass::ConversationSurface,
    ),
    (
        "/admin/v1/orgs/{org_id}/assistant/threads/{thread_id}/tray",
        ReadClass::ConversationSurface,
    ),
    ("/admin/v1/orgs/{org_id}/backup", ReadClass::Backup),
    ("/admin/v1/orgs/{org_id}/capabilities", ReadClass::OrgConfig),
    (
        "/admin/v1/orgs/{org_id}/cases",
        ReadClass::ConversationSurface,
    ),
    (
        "/admin/v1/orgs/{org_id}/cases/{case_id}",
        ReadClass::ConversationSurface,
    ),
    (
        "/admin/v1/orgs/{org_id}/cases/{case_id}/events",
        ReadClass::ConversationSurface,
    ),
    ("/admin/v1/orgs/{org_id}/categories", ReadClass::OrgConfig),
    (
        "/admin/v1/orgs/{org_id}/categories/{category_id}",
        ReadClass::OrgConfig,
    ),
    (
        "/admin/v1/orgs/{org_id}/contacts",
        ReadClass::ConversationSurface,
    ),
    (
        "/admin/v1/orgs/{org_id}/contacts/sources",
        ReadClass::ConversationSurface,
    ),
    (
        "/admin/v1/orgs/{org_id}/contacts/{contact_id}",
        ReadClass::ConversationSurface,
    ),
    (
        "/admin/v1/orgs/{org_id}/contacts/{contact_id}/avatar",
        ReadClass::ConversationSurface,
    ),
    (
        "/admin/v1/orgs/{org_id}/contacts/{contact_id}/channels",
        ReadClass::ConversationSurface,
    ),
    (
        "/admin/v1/orgs/{org_id}/conversations",
        ReadClass::ConversationSurface,
    ),
    (
        "/admin/v1/orgs/{org_id}/conversations/department-counts",
        ReadClass::ConversationSurface,
    ),
    (
        "/admin/v1/orgs/{org_id}/conversations/{conversation_id}",
        ReadClass::PersonalScoped,
    ),
    (
        "/admin/v1/orgs/{org_id}/conversations/{conversation_id}/attachments/{attachment_id}",
        ReadClass::PersonalScoped,
    ),
    (
        "/admin/v1/orgs/{org_id}/conversations/{conversation_id}/avatar",
        ReadClass::PersonalScoped,
    ),
    (
        "/admin/v1/orgs/{org_id}/conversations/{conversation_id}/messages",
        ReadClass::PersonalScoped,
    ),
    (
        "/admin/v1/orgs/{org_id}/conversations/{conversation_id}/reactions",
        ReadClass::PersonalScoped,
    ),
    (
        "/admin/v1/orgs/{org_id}/conversations/{conversation_id}/turns",
        ReadClass::PersonalScoped,
    ),
    (
        "/admin/v1/orgs/{org_id}/department-invites",
        ReadClass::OrgConfig,
    ),
    ("/admin/v1/orgs/{org_id}/departments", ReadClass::OrgConfig),
    (
        "/admin/v1/orgs/{org_id}/departments/{department_id}",
        ReadClass::OrgConfig,
    ),
    (
        "/admin/v1/orgs/{org_id}/departments/{department_id}/invites",
        ReadClass::OrgConfig,
    ),
    ("/admin/v1/orgs/{org_id}/documents", ReadClass::OrgConfig),
    (
        "/admin/v1/orgs/{org_id}/documents/{file_id}",
        ReadClass::OrgConfig,
    ),
    ("/admin/v1/orgs/{org_id}/events", ReadClass::EventStream),
    (
        "/admin/v1/orgs/{org_id}/events/page",
        ReadClass::ConversationSurface,
    ),
    (
        "/admin/v1/orgs/{org_id}/flow-publications/{operation_id}",
        ReadClass::OrgConfig,
    ),
    ("/admin/v1/orgs/{org_id}/flows", ReadClass::OrgConfig),
    (
        "/admin/v1/orgs/{org_id}/flows/{flow_id}",
        ReadClass::OrgConfig,
    ),
    (
        "/admin/v1/orgs/{org_id}/flows/{flow_id}/diff",
        ReadClass::OrgConfig,
    ),
    (
        "/admin/v1/orgs/{org_id}/flows/{flow_id}/preview",
        ReadClass::OrgConfig,
    ),
    (
        "/admin/v1/orgs/{org_id}/flows/{flow_id}/revisions",
        ReadClass::OrgConfig,
    ),
    (
        "/admin/v1/orgs/{org_id}/flows/{flow_id}/revisions/{number}",
        ReadClass::OrgConfig,
    ),
    (
        "/admin/v1/orgs/{org_id}/flows/{flow_id}/runs",
        ReadClass::ConversationSurface,
    ),
    (
        "/admin/v1/orgs/{org_id}/flows/{flow_id}/runs/{run_id}",
        ReadClass::ConversationSurface,
    ),
    ("/admin/v1/orgs/{org_id}/integrations", ReadClass::OrgConfig),
    (
        "/admin/v1/orgs/{org_id}/integrations/{integration_id}",
        ReadClass::OrgConfig,
    ),
    (
        "/admin/v1/orgs/{org_id}/integrations/{integration_id}/whatsapp/state",
        ReadClass::OrgConfig,
    ),
    (
        "/admin/v1/orgs/{org_id}/internal-conversations",
        ReadClass::ConversationSurface,
    ),
    (
        "/admin/v1/orgs/{org_id}/internal-conversations/{conversation_id}/messages",
        ReadClass::ConversationSurface,
    ),
    ("/admin/v1/orgs/{org_id}/knowledge", ReadClass::OrgConfig),
    (
        "/admin/v1/orgs/{org_id}/knowledge/{group_id}",
        ReadClass::OrgConfig,
    ),
    (
        "/admin/v1/orgs/{org_id}/knowledge/{group_id}/items",
        ReadClass::OrgConfig,
    ),
    (
        "/admin/v1/orgs/{org_id}/knowledge/{group_id}/items/{item_id}",
        ReadClass::OrgConfig,
    ),
    ("/admin/v1/orgs/{org_id}/manifests", ReadClass::OrgConfig),
    (
        "/admin/v1/orgs/{org_id}/manifests/{kind}",
        ReadClass::OrgConfig,
    ),
    ("/admin/v1/orgs/{org_id}/matrix", ReadClass::OrgConfig),
    (
        "/admin/v1/orgs/{org_id}/matrix/spaces",
        ReadClass::OrgConfig,
    ),
    ("/admin/v1/orgs/{org_id}/mcp", ReadClass::OrgConfig),
    (
        "/admin/v1/orgs/{org_id}/mcp/activity",
        ReadClass::ConversationSurface,
    ),
    ("/admin/v1/orgs/{org_id}/members", ReadClass::OrgConfig),
    (
        "/admin/v1/orgs/{org_id}/notifications/events/{seq}",
        ReadClass::ConversationSurface,
    ),
    (
        "/admin/v1/orgs/{org_id}/operation",
        ReadClass::ConversationSurface,
    ),
    ("/admin/v1/orgs/{org_id}/products", ReadClass::OrgConfig),
    (
        "/admin/v1/orgs/{org_id}/products/{product_id}",
        ReadClass::OrgConfig,
    ),
    ("/admin/v1/orgs/{org_id}/push/key", ReadClass::OrgConfig),
    (
        "/admin/v1/orgs/{org_id}/site-conversations/{id}/events",
        ReadClass::ConversationSurface,
    ),
    (
        "/admin/v1/orgs/{org_id}/site-conversations/{id}/events/stream",
        ReadClass::EventStream,
    ),
    (
        "/admin/v1/orgs/{org_id}/site-conversations/{id}/messages",
        ReadClass::ConversationSurface,
    ),
    (
        "/admin/v1/orgs/{org_id}/site-conversations/{id}/turns/{turn_id}",
        ReadClass::ConversationSurface,
    ),
    ("/admin/v1/orgs/{org_id}/tokens", ReadClass::OrgConfig),
    (
        "/admin/v1/orgs/{org_id}/tokens/{token_id}",
        ReadClass::OrgConfig,
    ),
    ("/admin/v1/orgs/{org_id}/usage/tokens", ReadClass::OrgConfig),
    ("/admin/v1/ui-config", ReadClass::Platform),
    ("/healthz", ReadClass::Public),
    ("/metrics", ReadClass::Public),
];

fn hash_argon2(value: &str) -> String {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(value.as_bytes(), &salt)
        .expect("argon2 hash")
        .to_string()
}

fn now_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_secs() as i64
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

fn rfc3339(epoch: i64) -> String {
    let days = epoch.div_euclid(86_400);
    let seconds = epoch.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let hour = seconds / 3_600;
    let minute = (seconds % 3_600) / 60;
    let second = seconds % 60;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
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
        scopes: &[&str],
        issued_at: i64,
    ) -> String {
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
            "exp": issued_at + 3600,
        });
        if let Some(tenant) = tenant {
            claims["org_id"] = json!(tenant);
        }
        let mut header = Header::new(Algorithm::EdDSA);
        header.kid = Some(self.kid.clone());
        encode(&header, &claims, &self.key).expect("token")
    }

    fn token(&self, subject: &str, tenant: &str, roles: &[&str]) -> String {
        self.token_at(subject, Some(tenant), roles, &[], now_seconds())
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

#[derive(Clone, Default)]
struct FakeEvolution {
    calls: Arc<Mutex<Vec<String>>>,
}

async fn fake_check_number(
    State(fake): State<FakeEvolution>,
    AxumPath(_instance): AxumPath<String>,
    Json(body): Json<Value>,
) -> Json<Value> {
    fake.calls
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .push("whatsappNumbers".to_owned());
    let numbers = body
        .get("numbers")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let rows: Vec<Value> = numbers
        .iter()
        .filter_map(Value::as_str)
        .map(|number| {
            let digits: String = number.chars().filter(char::is_ascii_digit).collect();
            json!({
                "jid": format!("{digits}@s.whatsapp.net"),
                "exists": true,
                "number": digits,
            })
        })
        .collect();
    Json(Value::Array(rows))
}

async fn fake_connection_state(
    State(fake): State<FakeEvolution>,
    AxumPath(instance): AxumPath<String>,
) -> Json<Value> {
    fake.calls
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .push("connectionState".to_owned());
    Json(json!({"instance": {"instanceName": instance, "state": "open"}}))
}

async fn fake_contacts(State(fake): State<FakeEvolution>) -> Json<Value> {
    fake.calls
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .push("findContacts".to_owned());
    Json(json!([]))
}

async fn fake_instances(State(fake): State<FakeEvolution>) -> Json<Value> {
    fake.calls
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .push("fetchInstances".to_owned());
    Json(json!([]))
}

async fn start_fake_evolution() -> (String, FakeEvolution, JoinHandle<()>) {
    let fake = FakeEvolution::default();
    let router = Router::new()
        .route(
            "/chat/whatsappNumbers/{instance}",
            axum_post(fake_check_number),
        )
        .route("/chat/findContacts/{instance}", axum_post(fake_contacts))
        .route(
            "/instance/connectionState/{instance}",
            axum_get(fake_connection_state),
        )
        .route("/instance/fetchInstances", axum_get(fake_instances))
        .with_state(fake.clone());
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("fake evolution port");
    let address = listener.local_addr().expect("fake evolution address");
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    (format!("http://{address}"), fake, task)
}

struct Scenario {
    dir: PathBuf,
    store: Arc<Store>,
    config: HarnessConfig,
    signer: Signer,
    llm: Arc<FakeProvider>,
    fake_evolution: FakeEvolution,
    fake_evolution_url: String,
    evolution_task: Option<JoinHandle<()>>,
}

impl Drop for Scenario {
    fn drop(&mut self) {
        if let Some(task) = self.evolution_task.take() {
            task.abort();
        }
        let _ = fs::remove_dir_all(&self.dir);
    }
}

impl Scenario {
    async fn new(label: &str, scripts: Vec<Script>) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "poph-cta17-{label}-{}-{}",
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
        config.assistant.enabled = true;
        config.assistant.model = Some("assistant-model".to_owned());
        config.avatars.enabled = false;
        config.validate().expect("valid configuration");
        let store = Arc::new(Store::open(&config).expect("opens the database"));
        let (fake_evolution_url, fake_evolution, evolution_task) = start_fake_evolution().await;
        let llm = Arc::new(FakeProvider::with_scripts(scripts));
        Self {
            dir,
            store,
            config,
            signer,
            llm,
            fake_evolution,
            fake_evolution_url,
            evolution_task: Some(evolution_task),
        }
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

    fn members(&self, org: OrgId, department: DepartmentId, actors: &[&str]) {
        let actors: Vec<String> = actors.iter().map(|actor| (*actor).to_owned()).collect();
        self.store
            .department_memberships()
            .replace(org, department, &actors)
            .expect("replaces the members");
    }

    fn token(&self, org: OrgId, label: &str) -> (String, String) {
        let secret = format!("secret-{label}-{}", OrgId::generate());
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

    fn company_channel(&self, org: OrgId, agent: AgentId, instance: &str) -> IntegrationId {
        let integration = self
            .store
            .create_integration_with_config(
                org,
                agent,
                "whatsapp".to_owned(),
                "active".to_owned(),
                json!({"evolution_instance_name": instance}),
                None,
            )
            .expect("creates the company channel")
            .id
            .parse::<IntegrationId>()
            .expect("integration id");
        self.store
            .set_integration_connection_state(org, integration, "connected")
            .expect("connected");
        integration
    }

    fn member_channel(&self, org: OrgId, owner: &str, instance: &str) -> IntegrationId {
        let integration = self
            .store
            .create_org_integration(
                org,
                IntegrationOwner::Member(owner.to_owned()),
                "whatsapp".to_owned(),
                "active".to_owned(),
                json!({"evolution_instance_name": instance}),
                None,
            )
            .expect("creates the member channel")
            .id
            .parse::<IntegrationId>()
            .expect("integration id");
        self.store
            .set_integration_connection_state(org, integration, "connected")
            .expect("connected");
        integration
    }

    fn evolution_channels(&self, specs: &[(OrgId, IntegrationId, &str)]) -> Vec<EvolutionChannel> {
        specs
            .iter()
            .map(|(org, integration, instance)| {
                let client = EvolutionClient::new(
                    ConfigEvolution::new(
                        self.fake_evolution_url.clone(),
                        (*instance).to_owned(),
                        Secret::new(EVO_KEY.to_owned()),
                    )
                    .expect("fake evolution configuration")
                    .with_retries(0)
                    .with_retry_delay(Duration::ZERO),
                )
                .expect("fake evolution client");
                EvolutionChannel {
                    org: *org,
                    instance: (*instance).to_owned(),
                    integration: *integration,
                    secret: None,
                    client: Some(client),
                    attachment_limit: ATTACHMENT_CAP,
                }
            })
            .collect()
    }

    fn conversation(
        &self,
        org: OrgId,
        agent: AgentId,
        integration: Option<IntegrationId>,
        peer: &str,
        department: Option<DepartmentId>,
    ) -> ConversationId {
        self.store
            .conversations()
            .create(
                org,
                NewConversation {
                    agent_id: agent,
                    integration_id: integration,
                    channel: "whatsapp".to_owned(),
                    external_peer: Some(peer.to_owned()),
                    target_department: department,
                },
            )
            .expect("creates the conversation")
            .id
    }

    fn set_personal_owner(&self, conversation: ConversationId, owner: &str) {
        let conn =
            rusqlite::Connection::open(self.store.harness_path()).expect("opens the database");
        conn.execute_batch("PRAGMA busy_timeout = 5000;")
            .expect("sets the busy timeout");
        conn.execute(
            "UPDATE conversations
                SET personal_owner_id = ?1, status = 'transferred',
                    assignee_id = ?1, assigned_at = ?2
              WHERE id = ?3",
            params![owner, self.store.now(), conversation.to_string()],
        )
        .expect("sets the personal owner");
    }

    fn apply_contact(&self, org: OrgId, integration: IntegrationId, phone: &str, name: &str) {
        self.store
            .contacts()
            .apply_observations(
                org,
                integration,
                &[ContactObservation {
                    external_key: phone.to_owned(),
                    phone: Some(phone.to_owned()),
                    alias: None,
                    address_book_name: AddressBookName::Keep,
                    business_name: None,
                    profile_name: Some(name.to_owned()),
                    details: None,
                    source: ObservationSource::Message,
                    line_phone: None,
                    observed_at: self.store.now(),
                }],
            )
            .expect("applies the contact observation");
    }

    fn contact_id(&self, org: OrgId, integration: IntegrationId, key: &str) -> String {
        let conn =
            rusqlite::Connection::open(self.store.harness_path()).expect("opens the database");
        conn.query_row(
            "SELECT org_contact_id FROM org_contact_origins
              WHERE org_id = ?1 AND integration_id = ?2 AND external_key = ?3",
            params![org.to_string(), integration.to_string(), key],
            |row| row.get(0),
        )
        .expect("org contact id")
    }

    fn message(
        &self,
        org: OrgId,
        conversation: ConversationId,
        text: &str,
        external_id: Option<&str>,
        attachment: Option<(&str, &str)>,
    ) -> poph_store::Message {
        if let Some((name, mime)) = attachment {
            let written =
                blob::write(&self.config.blobs(), org, PNG).expect("writes the attachment blob");
            self.store
                .messages()
                .write_with_attachments(
                    org,
                    NewMessage {
                        conversation_id: conversation,
                        direction: Direction::Inbound,
                        role: Role::User,
                        origin: Origin::Agent,
                        author_name: None,
                        text: text.to_owned(),
                        attachments_json: "[]".to_owned(),
                        external_id: external_id.map(str::to_owned),
                        turn_id: None,
                    },
                    &[NewChannelAttachment {
                        name: name.to_owned(),
                        mime: mime.to_owned(),
                        size_bytes: PNG.len() as u64,
                        sha256: written.sha256.clone(),
                        blob_path: format!("{org}/{}", written.sha256),
                        extracted_text: None,
                        extraction_status: "skipped",
                        stored_at: None,
                    }],
                )
                .expect("writes the message with attachment")
        } else {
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
                        external_id: external_id.map(str::to_owned),
                        turn_id: None,
                    },
                )
                .expect("writes the message")
        }
    }

    fn subscribe(&self, org: OrgId, actor: &str, endpoint: &str) {
        self.store
            .push_subscriptions()
            .register(
                org,
                actor,
                NewPushSubscription {
                    endpoint: endpoint.to_owned(),
                    p256dh: "p256dh".to_owned(),
                    auth: "auth".to_owned(),
                },
            )
            .expect("registers the push subscription");
    }

    fn state(&self, channels: Vec<EvolutionChannel>) -> ServerState {
        let state = ServerState::new(Arc::clone(&self.store), self.config.clone())
            .expect("server state")
            .with_media_signing_key(Secret::new(MEDIA_SIGNING_KEY.to_owned()))
            .with_evolution_channels(channels);
        let provider: Arc<dyn LlmProvider> = self.llm.clone();
        let engine = TurnEngine::new(
            Arc::clone(&self.store),
            ConfigHot::new(
                Arc::clone(&self.store),
                HotConfigOptions::default(),
                MetricsMemory::own(),
            ),
            Arc::new(Limiter::new(LimitOptions::default(), MetricsMemory::own())),
            provider,
            TurnOptions::default(),
            MetricsTurn::own(),
        );
        let engine = Arc::new(engine);
        let processor = Arc::new(TurnProcessor::new(Arc::clone(&engine)));
        let actors = Actors::new(
            processor.clone(),
            ActorOptions::default(),
            MetricsMemory::own(),
        );
        let flow = Flow::new(Arc::clone(&self.store), actors, FlowOptions::default());
        processor.attach_io(flow.clone());
        state
            .with_engine(engine)
            .with_turn(flow, Duration::from_millis(20))
    }
}

struct ApiResponse {
    status: StatusCode,
    bytes: Vec<u8>,
    text: String,
    json: Value,
}

async fn api(
    client: &Client,
    base: &str,
    method: Method,
    path: &str,
    token: &str,
    body: Option<Value>,
    headers: &[(&str, &str)],
) -> ApiResponse {
    let mut call = client.request(method, format!("{base}{path}"));
    if !token.is_empty() {
        call = call.bearer_auth(token);
    }
    for (name, value) in headers {
        call = call.header(*name, *value);
    }
    if let Some(payload) = body {
        call = call.json(&payload);
    }
    let response = call.send().await.expect("HTTP request");
    let status = response.status();
    let bytes = response.bytes().await.unwrap_or_default().to_vec();
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    ApiResponse {
        status,
        bytes,
        text,
        json,
    }
}

async fn get(client: &Client, base: &str, path: &str, token: &str) -> ApiResponse {
    api(client, base, Method::GET, path, token, None, &[]).await
}

async fn post(
    client: &Client,
    base: &str,
    path: &str,
    token: &str,
    body: Option<Value>,
    headers: &[(&str, &str)],
) -> ApiResponse {
    api(client, base, Method::POST, path, token, body, headers).await
}

async fn patch(
    client: &Client,
    base: &str,
    path: &str,
    token: &str,
    body: Option<Value>,
    headers: &[(&str, &str)],
) -> ApiResponse {
    api(client, base, Method::PATCH, path, token, body, headers).await
}

async fn launch(state: ServerState) -> (String, Client, oneshot::Sender<()>) {
    let app = poph_server::router(state);
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("ephemeral port");
    let address = listener.local_addr().expect("local address");
    let (disable, signal) = oneshot::channel();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async {
                let _ = signal.await;
            })
            .await;
    });
    let base = format!("http://{address}");
    let client = Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .expect("HTTP client");
    let started = Instant::now();
    loop {
        if let Ok(response) = client.get(format!("{base}/healthz")).send().await
            && response.status().is_success()
        {
            break;
        }
        if started.elapsed() > Duration::from_secs(10) {
            panic!("server did not start");
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    (base, client, disable)
}

async fn stream_get(
    client: &Client,
    base: &str,
    path: &str,
    token: &str,
    max_wait: Duration,
) -> (StatusCode, Vec<u8>) {
    let mut call = client.get(format!("{base}{path}"));
    if !token.is_empty() {
        call = call.bearer_auth(token);
    }
    let response = match call.send().await {
        Ok(response) => response,
        Err(_) => return (StatusCode::REQUEST_TIMEOUT, Vec::new()),
    };
    let status = response.status();
    let mut stream = response.bytes_stream();
    let deadline = Instant::now() + max_wait;
    let mut bytes = Vec::new();
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        match tokio::time::timeout(remaining, stream.next()).await {
            Ok(Some(Ok(chunk))) => bytes.extend_from_slice(&chunk),
            Ok(Some(Err(_))) | Ok(None) => break,
            Err(_) => break,
        }
    }
    (status, bytes)
}

struct SseClient {
    stream: Pin<Box<dyn Stream<Item = reqwest::Result<axum::body::Bytes>> + Send>>,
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
    SseClient::new(response)
}

fn published_get_paths(doc: &Value) -> BTreeSet<String> {
    doc["paths"]
        .as_object()
        .expect("openapi paths")
        .iter()
        .filter(|(_, methods)| methods.get("get").is_some())
        .map(|(path, _)| path.clone())
        .collect()
}

fn missing_read_classifications(doc: &Value, table: &[(&str, ReadClass)]) -> Vec<String> {
    let published = published_get_paths(doc);
    let classified: BTreeSet<String> = table.iter().map(|(path, _)| (*path).to_owned()).collect();
    let mut problems = Vec::new();
    for path in published.difference(&classified) {
        problems.push(format!("unclassified read route: GET {path}"));
    }
    for path in classified.difference(&published) {
        problems.push(format!("stale read classification: GET {path}"));
    }
    problems
}

struct ScanActor<'a> {
    label: &'a str,
    token: &'a str,
    org: OrgId,
    agent: AgentId,
    integration: IntegrationId,
    department: DepartmentId,
    contact: String,
}

struct ScanIds {
    personal: ConversationId,
    personal_message: MessageId,
    personal_attachment: AttachmentId,
    personal_case: RecordId,
    flow: FlowId,
    personal_run: ExecutionId,
    personal_event_seq: u64,
    random_id: String,
}

fn query_for(path: &str) -> String {
    match path {
        "/admin/v1/orgs/{org_id}/backup" => "?with_conversations=true".to_owned(),
        "/admin/v1/orgs/{org_id}/events/page" => "?after=0".to_owned(),
        "/admin/v1/orgs/{org_id}/active-contact/targets" | "/admin/v1/orgs/{org_id}/contacts" => {
            format!("?q={PHONE_SHARED}")
        }
        "/admin/v1/orgs/{org_id}/analytics/conversations"
        | "/admin/v1/orgs/{org_id}/analytics/operational-summary" => {
            "?from=0&to=9999999999999".to_owned()
        }
        "/admin/v1/orgs/{org_id}/analytics/sla" => {
            "?to=9999999999999&now=9999999999999&limit=100".to_owned()
        }
        _ => String::new(),
    }
}

fn materialize_path(path: &str, actor: &ScanActor<'_>, ids: &ScanIds) -> String {
    path.replace("{org_id}", &actor.org.to_string())
        .replace("{agent_id}", &actor.agent.to_string())
        .replace("{integration_id}", &actor.integration.to_string())
        .replace("{conversation_id}", &ids.personal.to_string())
        .replace("{message_id}", &ids.personal_message.to_string())
        .replace("{attachment_id}", &ids.personal_attachment.to_string())
        .replace("{file_id}", &ids.personal_attachment.to_string())
        .replace("{contact_id}", &actor.contact)
        .replace("{department_id}", &actor.department.to_string())
        .replace("{case_id}", &ids.personal_case.to_string())
        .replace("{flow_id}", &ids.flow.to_string())
        .replace("{run_id}", &ids.personal_run.to_string())
        .replace("{seq}", &ids.personal_event_seq.to_string())
        .replace("{kind}", "whatsapp")
        .replace("{number}", "1")
        .replace("{turn_id}", &ids.random_id)
        .replace("{category_id}", &ids.random_id)
        .replace("{group_id}", &ids.random_id)
        .replace("{item_id}", &ids.random_id)
        .replace("{operation_id}", &ids.random_id)
        .replace("{product_id}", &ids.random_id)
        .replace("{thread_id}", &ids.random_id)
        .replace("{token_id}", &ids.random_id)
        .replace("{id}", &ids.personal.to_string())
}

fn assert_no_secrets(label: &str, path: &str, status: StatusCode, body: &[u8], secrets: &[String]) {
    let text = String::from_utf8_lossy(body);
    let mut scan = text.to_string();
    if status == StatusCode::NOT_FOUND {
        for secret in secrets {
            if path.contains(secret) {
                scan = scan.replace(secret, "");
            }
        }
    }
    for secret in secrets {
        assert!(
            !scan.contains(secret),
            "{label} leaked `{secret}` on {path}: {text}"
        );
    }
}

fn assert_not_found_like(
    hidden: &ApiResponse,
    missing: &ApiResponse,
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

fn query_script(prefix: &str, resources: &[&str]) -> Script {
    let mut events: Vec<LlmEvent> = resources
        .iter()
        .map(|resource| {
            LlmEvent::Tool(ToolCall {
                id: format!("{prefix}-{resource}"),
                name: "query".to_owned(),
                arguments: json!({ "resource": resource }),
            })
        })
        .collect();
    events.push(LlmEvent::End(FinishReason::ToolCalls));
    Script::Events(events)
}

fn done_script(text: &str) -> Script {
    Script::Events(vec![
        LlmEvent::Text(text.to_owned()),
        LlmEvent::End(FinishReason::Completed),
    ])
}

fn tool_outputs(requests: &[Request]) -> BTreeMap<String, String> {
    let mut output = BTreeMap::new();
    for request in requests {
        for message in &request.messages {
            if let LlmMessage::TransitionOutcome { id, content } = message {
                output.insert(id.clone(), content.clone());
            }
        }
    }
    output
}

fn rpc_meta() -> Value {
    json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientInfo": {
            "name": "cta17-isolation-client",
            "version": "1.0.0"
        },
        "io.modelcontextprotocol/clientCapabilities": {}
    })
}

fn tool_call_body(id: i64, name: &str, arguments: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "tools/call",
        "params": {
            "_meta": rpc_meta(),
            "name": name,
            "arguments": arguments
        }
    })
}

fn parse_mcp_body(text: &str) -> Value {
    if let Ok(value) = serde_json::from_str::<Value>(text) {
        return value;
    }
    for line in text.lines() {
        if let Some(data) = line.strip_prefix("data: ")
            && let Ok(value) = serde_json::from_str::<Value>(data)
        {
            return value;
        }
    }
    Value::Null
}

async fn mcp_rpc(
    client: &Client,
    base: &str,
    token: &str,
    body: Value,
) -> (StatusCode, Value, String) {
    let mut request = client
        .post(format!("{base}/mcp"))
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .header("mcp-protocol-version", "2026-07-28")
        .bearer_auth(token);
    if let Some(method) = body.get("method").and_then(Value::as_str) {
        request = request.header("mcp-method", method);
        if method == "tools/call"
            && let Some(name) = body
                .get("params")
                .and_then(|params| params.get("name"))
                .and_then(Value::as_str)
        {
            request = request.header("mcp-name", name);
        }
    }
    let response = request.json(&body).send().await.expect("MCP request");
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    let json = parse_mcp_body(&text);
    (status, json, text)
}

fn mcp_is_error(body: &Value) -> bool {
    body["result"]["isError"].as_bool().unwrap_or(false) || body.get("error").is_some()
}

fn mcp_tool_text(body: &Value) -> String {
    body["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

fn scan_mcp(
    label: &str,
    tool: &str,
    raw: &str,
    arguments: &Value,
    allow_argument_echo: bool,
    secrets: &[String],
) {
    let mut scan = raw.to_owned();
    if allow_argument_echo {
        let arguments_text = arguments.to_string();
        for secret in secrets {
            if arguments_text.contains(secret) {
                scan = scan.replace(secret, "");
            }
        }
    }
    for secret in secrets {
        assert!(
            !scan.contains(secret),
            "{label} MCP {tool} leaked `{secret}`: {raw}"
        );
    }
}

#[derive(Default)]
struct MirrorSink {
    events: Mutex<Vec<(String, String, String)>>,
}

struct RecordingMirror(Arc<MirrorSink>);

impl MatrixTarget for RecordingMirror {
    fn ensure_room(
        &self,
        data: &ConversationToRoom,
    ) -> impl Future<Output = Result<String, RoomError>> + Send {
        let room = format!("!{}:matrix.test", data.conversation);
        async move { Ok(room) }
    }

    async fn ensure_device(
        &self,
        _data: &ConversationToRoom,
        _room: &str,
        _device: &Ghost,
    ) -> Result<(), RoomError> {
        Ok(())
    }

    fn send(
        &self,
        room: &str,
        send: &poph_matrix::format::Outbound,
    ) -> impl Future<Output = Result<(), CallError>> + Send {
        let sink = &self.0;
        let room = room.to_owned();
        let txn = send.txn_id.clone();
        let body = send.body.clone();
        sink.events
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .push((room, txn, body));
        async move { Ok(()) }
    }

    fn send_asset(
        &self,
        room: &str,
        send: &AssetSend,
    ) -> impl Future<Output = Result<PublishedAsset, CallError>> + Send {
        let sink = &self.0;
        let room = room.to_owned();
        let txn = send.asset.txn_id.clone();
        let body = send.asset.name.clone();
        sink.events
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .push((room, txn.clone(), body));
        async move {
            Ok(PublishedAsset {
                event: format!("$cta17-{txn}:matrix.test"),
                mxc: format!("mxc://matrix.test/{txn}"),
            })
        }
    }

    fn send_notice(
        &self,
        room: &str,
        notice: &RoomNotice,
    ) -> impl Future<Output = Result<(), CallError>> + Send {
        let sink = &self.0;
        let room = room.to_owned();
        let txn = notice.txn_id.clone();
        sink.events
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .push((room, txn, "notice".to_owned()));
        async move { Ok(()) }
    }
}

fn reply_event_json(
    integration: IntegrationId,
    external_id: &str,
    peer: &str,
    quoted_external_id: &str,
    quoted_text: &str,
    occurred_at: i64,
) -> String {
    json!({
        "integration": integration.to_string(),
        "external_id": external_id,
        "peer": peer,
        "sender": null,
        "text": "customer quote reply",
        "attachments": [],
        "occurred_at": occurred_at,
        "metadata": {
            "canal": "whatsapp",
            "remote_jid": format!("{peer}@s.whatsapp.net"),
            "from_me": false,
            "grupo": false,
            "instance": "line-a",
        },
        "reply": {
            "external_id": quoted_external_id,
            "from_account": false,
            "author_address": peer,
            "author_name": "Contact",
            "kind": "text",
            "text": quoted_text,
        }
    })
    .to_string()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn personal_isolation_is_proven_across_all_read_surfaces() {
    let popbot_actors = [
        ("ana", "ana"),
        ("bruno", "bruno"),
        ("manager", "manager"),
        ("reader", "reader"),
        ("token", "token"),
        ("carla", "carla"),
    ];
    let mut scripts = Vec::new();
    for (prefix, _) in popbot_actors {
        scripts.push(query_script(prefix, &["conversations", "cases"]));
        scripts.push(done_script("done"));
    }
    let c = Scenario::new("personal-isolation", scripts).await;
    let org_a = c.org("cta17-alpha", TENANT_A);
    let org_b = c.org("cta17-beta", TENANT_B);
    let agent_a = c.agent(org_a.id, "cta17-alpha-agent");
    let agent_b = c.agent(org_b.id, "cta17-beta-agent");
    let support_a = c.department(org_a.id, "Support");
    let sales_a = c.department(org_a.id, "Sales");
    let support_b = c.department(org_b.id, "Support");
    c.members(org_a.id, support_a, &["user:ana"]);
    c.members(org_a.id, sales_a, &["user:bruno"]);
    let integration_a = c.company_channel(org_a.id, agent_a.id, "line-alpha");
    let integration_b = c.company_channel(org_b.id, agent_b.id, "line-beta");
    let integration_ana = c.member_channel(org_a.id, "user:ana", "line-ana");
    c.store.matrix().enable(org_a.id).expect("enables matrix");
    let anchor_a = c
        .store
        .agents()
        .no_assistant_anchor(org_a.id)
        .expect("anchor query")
        .expect("anchor exists");
    c.apply_contact(org_a.id, integration_a, PHONE_SHARED, "CT17 Alpha Customer");
    c.apply_contact(org_b.id, integration_b, PHONE_SHARED, "CT17 Beta Customer");
    let contact_a = c.contact_id(org_a.id, integration_a, PHONE_SHARED);
    let contact_b = c.contact_id(org_b.id, integration_b, PHONE_SHARED);

    let company = c.conversation(
        org_a.id,
        agent_a.id,
        Some(integration_a),
        PHONE_COMPANY,
        None,
    );
    let department = c.conversation(
        org_a.id,
        agent_a.id,
        Some(integration_a),
        PHONE_DEPARTMENT,
        Some(support_a),
    );
    let personal = c.conversation(
        org_a.id,
        agent_a.id,
        Some(integration_a),
        PHONE_SHARED,
        None,
    );
    c.set_personal_owner(personal, "user:ana");
    c.store
        .conversations()
        .set_customer_name(org_a.id, personal, PERSONAL_PRIVATE_NAME)
        .expect("sets the personal display name");
    let personal_member = c.conversation(
        org_a.id,
        anchor_a,
        Some(integration_ana),
        PHONE_MEMBER,
        None,
    );
    c.set_personal_owner(personal_member, "user:ana");
    let company_b = c.conversation(
        org_b.id,
        agent_b.id,
        Some(integration_b),
        PHONE_SHARED,
        None,
    );

    let _company_message = c.message(
        org_a.id,
        company,
        COMPANY_TEXT,
        Some("MSG-CTA17-COMPANY"),
        None,
    );
    let _department_message = c.message(
        org_a.id,
        department,
        DEPARTMENT_TEXT,
        Some("MSG-CTA17-DEPARTMENT"),
        None,
    );
    let personal_message = c.message(
        org_a.id,
        personal,
        PERSONAL_TEXT,
        Some(PERSONAL_EXTERNAL_ID),
        Some((PERSONAL_FILE_NAME, "image/png")),
    );
    let _member_message = c.message(
        org_a.id,
        personal_member,
        PERSONAL_MEMBER_TEXT,
        Some("MSG-CTA17-MEMBER"),
        None,
    );
    let _carla_message = c.message(
        org_b.id,
        company_b,
        CARLA_COMPANY_TEXT,
        Some("MSG-CTA17-CARLA"),
        None,
    );
    let personal_attachment: AttachmentId =
        serde_json::from_str::<Vec<String>>(&personal_message.attachments_json)
            .expect("attachment ids")
            .first()
            .expect("attachment id")
            .parse()
            .expect("attachment id");
    let now = c.store.now();
    let conn = rusqlite::Connection::open(c.store.harness_path()).expect("opens the database");
    conn.execute(
        "INSERT INTO message_channel_refs
            (org_id, integration_id, chat_key, external_id, conversation_id, message_id,
             remote_jid, from_me, participant, part_seq, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, NULL, 0, ?8)",
        params![
            org_a.id.to_string(),
            integration_a.to_string(),
            PHONE_SHARED,
            PERSONAL_EXTERNAL_ID,
            personal.to_string(),
            personal_message.id.to_string(),
            format!("{PHONE_SHARED}@s.whatsapp.net"),
            now
        ],
    )
    .expect("registers the personal channel reference");

    let personal_case = c
        .store
        .cases()
        .by_conversation(org_a.id, personal)
        .expect("case query")
        .expect("personal case")
        .id;
    let personal_member_case = c
        .store
        .cases()
        .by_conversation(org_a.id, personal_member)
        .expect("case query")
        .expect("personal member case")
        .id;
    let company_case = c
        .store
        .cases()
        .by_conversation(org_a.id, company)
        .expect("case query")
        .expect("company case")
        .id;
    let _department_case = c
        .store
        .cases()
        .by_conversation(org_a.id, department)
        .expect("case query")
        .expect("department case")
        .id;

    let flow = c
        .store
        .flows()
        .create(
            org_a.id,
            NewFlow {
                slug: "cta17_flow".to_owned(),
                name: "CTA17 Flow".to_owned(),
                description: String::new(),
                draft_source: FLOW_SCRIPT.to_owned(),
            },
        )
        .expect("creates the flow")
        .id;
    let compiled = compile(FLOW_SCRIPT, &FlowLimits::default());
    let ir = match compiled.ir() {
        Ok(ir) => ir,
        Err(errors) => panic!("invalid flow script: {errors:?}"),
    };
    let flow_row = c.store.flows().get(org_a.id, flow).expect("reads the flow");
    let revision = c
        .store
        .revisions()
        .publish_revision(
            org_a.id,
            flow,
            RevisionPublication {
                expected: flow_row.version,
                source: FLOW_SCRIPT.to_owned(),
                definition_json: ir.to_json(),
                schema_version: Some(ir.schema_version),
                resolutions_json: "{}".to_owned(),
                actor_kind: "admin_token".to_owned(),
                actor_id: None,
            },
        )
        .expect("publishes the flow revision")
        .id;
    let personal_run = ExecutionId::generate();
    let company_run = ExecutionId::generate();
    for (run, case_id, node) in [
        (&personal_run, &personal_case, "personal_node"),
        (&company_run, &company_case, "company_node"),
    ] {
        conn.execute(
            "INSERT INTO flow_executions
                (id, org_id, case_id, flow_id, revision_id, status, current_node, data_json,
                 result, end_reason, started_at, completed_at, version)
             VALUES (?1, ?2, ?3, ?4, ?5, 'active', ?6, '{}', NULL, NULL, ?7, NULL, 1)",
            params![
                run.to_string(),
                org_a.id.to_string(),
                case_id.to_string(),
                flow.to_string(),
                revision.to_string(),
                node,
                now
            ],
        )
        .expect("inserts the flow execution");
    }
    drop(conn);

    let avatar_written =
        avatar::write(&c.config.avatars_folder(), org_a.id, PNG).expect("writes the avatar blob");
    let avatar_version = avatar_written.sha256[..16].to_owned();
    c.store
        .avatars()
        .record_ready(
            org_a.id,
            &AvatarKey::contact(integration_a, PHONE_SHARED.to_owned()),
            &AvatarImage {
                sha256: &avatar_written.sha256,
                mime: "image/png",
                size_bytes: PNG.len() as u64,
                width: 1,
                height: 1,
                source: AvatarSource::Stored,
            },
            AvatarAges::default(),
            now,
        )
        .expect("records the avatar");
    for org in [org_a.id, org_b.id] {
        let current = c
            .store
            .mcp_settings()
            .get(org)
            .expect("reads mcp settings")
            .map(|row| row.version)
            .unwrap_or(0);
        c.store
            .mcp_settings()
            .upsert(
                org,
                NewOrgMcpSettings {
                    enabled: true,
                    toolsets_json: json!(["inbox", "cases", "flows"]).to_string(),
                    external_actions: ExternalActions::default(),
                },
                current,
            )
            .expect("writes mcp settings");
    }

    let ana_iat = now_seconds() - 600;
    let ana = c
        .signer
        .token_at("ana", Some(TENANT_A), &["operator"], &[], ana_iat);
    let bruno = c.signer.token("bruno", TENANT_A, &["operator"]);
    let manager = c.signer.token("manager", TENANT_A, &["manager"]);
    let reader = c.signer.token("reader", TENANT_A, &["viewer"]);
    let carla = c.signer.token("carla", TENANT_B, &["operator"]);
    let (org_token, org_token_actor) = c.token(org_a.id, "console");

    let channels = c.evolution_channels(&[
        (org_a.id, integration_a, "line-alpha"),
        (org_a.id, integration_ana, "line-ana"),
        (org_b.id, integration_b, "line-beta"),
    ]);
    let state = c.state(channels);
    let (base, client, disable) = launch(state).await;

    let doc_response = get(&client, &base, "/admin/v1/openapi.json", "").await;
    assert_eq!(doc_response.status, StatusCode::OK, "{}", doc_response.text);
    let openapi = doc_response.json;
    let names: BTreeSet<&str> = READ_ROUTES.iter().map(|(path, _)| *path).collect();
    assert_eq!(names.len(), READ_ROUTES.len(), "duplicate read route entry");
    assert_eq!(
        missing_read_classifications(&openapi, READ_ROUTES),
        Vec::<String>::new()
    );
    let mut probe = openapi.clone();
    probe["paths"]
        .as_object_mut()
        .expect("openapi paths")
        .insert(
            "/admin/v1/orgs/{org_id}/cta17-unclassified-probe".to_owned(),
            json!({"get": {"responses": {}}}),
        );
    assert_eq!(
        missing_read_classifications(&probe, READ_ROUTES),
        vec![
            "unclassified read route: GET /admin/v1/orgs/{org_id}/cta17-unclassified-probe"
                .to_owned()
        ],
        "a new read route without classification must fail the isolation test"
    );

    let personal_id = personal.to_string();
    let personal_member_id = personal_member.to_string();
    let personal_message_id = personal_message.id.to_string();
    let personal_attachment_id = personal_attachment.to_string();
    let personal_case_id = personal_case.to_string();

    let ana_detail = get(
        &client,
        &base,
        &format!("/admin/v1/orgs/{}/conversations/{}", org_a.id, personal),
        &ana,
    )
    .await;
    assert_eq!(ana_detail.status, StatusCode::OK, "{}", ana_detail.text);
    assert_eq!(ana_detail.json["personal"], true);
    let ana_messages = get(
        &client,
        &base,
        &format!(
            "/admin/v1/orgs/{}/conversations/{}/messages",
            org_a.id, personal
        ),
        &ana,
    )
    .await;
    assert_eq!(ana_messages.status, StatusCode::OK, "{}", ana_messages.text);
    let personal_item = ana_messages.json["items"]
        .as_array()
        .expect("messages")
        .iter()
        .find(|item| item["text"] == PERSONAL_TEXT)
        .unwrap_or_else(|| panic!("the personal message is listed: {}", ana_messages.text));
    let media_url = personal_item["attachments"][0]["url"]
        .as_str()
        .unwrap_or_else(|| panic!("the attachment URL is listed: {}", ana_messages.text))
        .to_owned();
    assert!(
        media_url.starts_with(&format!(
            "/admin/v1/orgs/{}/conversations/{}/attachments/{}?exp=",
            org_a.id, personal, personal_attachment
        )),
        "{media_url}"
    );
    let avatar_url = format!(
        "/admin/v1/orgs/{}/conversations/{}/avatar?kind=contact&v={}",
        org_a.id, personal, avatar_version
    );
    let owner_media = get(&client, &base, &media_url, &ana).await;
    assert_eq!(owner_media.status, StatusCode::OK, "{}", owner_media.text);
    assert_eq!(owner_media.bytes, PNG);
    let owner_avatar = get(&client, &base, &avatar_url, &ana).await;
    assert_eq!(owner_avatar.status, StatusCode::OK, "{}", owner_avatar.text);
    assert_eq!(owner_avatar.bytes, PNG);
    let owner_case = get(
        &client,
        &base,
        &format!("/admin/v1/orgs/{}/cases/{}", org_a.id, personal_case),
        &ana,
    )
    .await;
    assert_eq!(owner_case.status, StatusCode::OK, "{}", owner_case.text);
    let owner_run = get(
        &client,
        &base,
        &format!(
            "/admin/v1/orgs/{}/flows/{}/runs/{}",
            org_a.id, flow, personal_run
        ),
        &ana,
    )
    .await;
    assert_eq!(owner_run.status, StatusCode::OK, "{}", owner_run.text);

    let secrets = vec![
        PERSONAL_TEXT.to_owned(),
        PERSONAL_TEXT_SECOND.to_owned(),
        PERSONAL_MEMBER_TEXT.to_owned(),
        PERSONAL_PRIVATE_NAME.to_owned(),
        PERSONAL_FILE_NAME.to_owned(),
        personal_id.clone(),
        personal_member_id.clone(),
        personal_message_id.clone(),
        personal_attachment_id.clone(),
        personal_case_id.clone(),
        personal_member_case.to_string(),
        personal_run.to_string(),
        media_url.clone(),
        avatar_url.clone(),
    ];

    let backup = get(
        &client,
        &base,
        &format!("/admin/v1/orgs/{}/backup?with_conversations=true", org_a.id),
        &org_token,
    )
    .await;
    assert_eq!(backup.status, StatusCode::OK, "{}", backup.text);
    assert_eq!(
        backup.json["personal_conversations_omitted"], 2,
        "{}",
        backup.text
    );
    assert_no_secrets(
        "backup",
        &backup_path(org_a.id),
        backup.status,
        &backup.bytes,
        &secrets,
    );
    let backup_conversations = backup.json["tables"]["conversations"]
        .as_array()
        .expect("backup conversations");
    assert!(
        backup_conversations
            .iter()
            .all(|item| item["id"] != personal_id && item["id"] != personal_member_id),
        "backup conversations omit the personal rows"
    );

    let hidden_actors = vec![
        ScanActor {
            label: "bruno",
            token: &bruno,
            org: org_a.id,
            agent: agent_a.id,
            integration: integration_a,
            department: support_a,
            contact: contact_a.clone(),
        },
        ScanActor {
            label: "manager",
            token: &manager,
            org: org_a.id,
            agent: agent_a.id,
            integration: integration_a,
            department: support_a,
            contact: contact_a.clone(),
        },
        ScanActor {
            label: "reader",
            token: &reader,
            org: org_a.id,
            agent: agent_a.id,
            integration: integration_a,
            department: support_a,
            contact: contact_a.clone(),
        },
        ScanActor {
            label: "token",
            token: &org_token,
            org: org_a.id,
            agent: agent_a.id,
            integration: integration_a,
            department: support_a,
            contact: contact_a.clone(),
        },
        ScanActor {
            label: "carla",
            token: &carla,
            org: org_b.id,
            agent: agent_b.id,
            integration: integration_b,
            department: support_b,
            contact: contact_b.clone(),
        },
    ];

    let personal_event = c
        .store
        .org_events()
        .list_since(org_a.id, None, 1_000)
        .expect("reads events")
        .into_iter()
        .find(|event| event.conversation_id == Some(personal) && event.kind == "message.created")
        .expect("the personal message event");
    let scan_ids = ScanIds {
        personal,
        personal_message: personal_message.id,
        personal_attachment,
        personal_case,
        flow,
        personal_run,
        personal_event_seq: personal_event.seq,
        random_id: uuid::Uuid::now_v7().to_string(),
    };

    for actor in &hidden_actors {
        for (path, class) in READ_ROUTES {
            let materialized = materialize_path(path, actor, &scan_ids);
            let full_path = format!("{materialized}{}", query_for(path));
            let (status, bytes, text) = if *class == ReadClass::EventStream {
                let (status, bytes) = stream_get(
                    &client,
                    &base,
                    &full_path,
                    actor.token,
                    Duration::from_millis(350),
                )
                .await;
                let text = String::from_utf8_lossy(&bytes).into_owned();
                (status, bytes, text)
            } else {
                let response = get(&client, &base, &full_path, actor.token).await;
                (response.status, response.bytes, response.text)
            };
            if *class == ReadClass::PersonalScoped {
                assert_eq!(
                    status,
                    StatusCode::NOT_FOUND,
                    "{} GET {full_path} must hide the personal conversation: {text}",
                    actor.label
                );
            }
            assert_no_secrets(actor.label, &full_path, status, &bytes, &secrets);
        }
    }

    for actor in &hidden_actors {
        for query in [
            format!("q={PERSONAL_PRIVATE_NAME}"),
            "line=personal&line_owner=me".to_owned(),
            format!("q={PHONE_SHARED}"),
        ] {
            let path = format!("/admin/v1/orgs/{}/conversations?{}", actor.org, query);
            let response = get(&client, &base, &path, actor.token).await;
            assert_eq!(
                response.status,
                StatusCode::OK,
                "{} {query}: {}",
                actor.label,
                response.text
            );
            assert_no_secrets(
                actor.label,
                &path,
                response.status,
                &response.bytes,
                &secrets,
            );
            let items = response.json["items"].as_array().expect("items");
            assert!(
                items
                    .iter()
                    .all(|item| item["id"].as_str() != Some(personal_id.as_str())),
                "{} search {query} leaks the personal id: {}",
                actor.label,
                response.text
            );
            if query.starts_with("q=") && query != format!("q={PHONE_SHARED}") {
                assert!(
                    items.is_empty(),
                    "{} search {query} finds no personal conversation: {}",
                    actor.label,
                    response.text
                );
            }
        }
        let list_path = format!("/admin/v1/orgs/{}/conversations", actor.org);
        let listed = get(&client, &base, &list_path, actor.token).await;
        assert_eq!(listed.status, StatusCode::OK, "{}", listed.text);
        assert_no_secrets(
            actor.label,
            &list_path,
            listed.status,
            &listed.bytes,
            &secrets,
        );
        let visible_items = listed.json["items"].as_array().expect("items").len() as u64;
        assert_eq!(
            listed.json["counts"]["all"], visible_items,
            "{} counters exclude the personal conversation: {}",
            actor.label, listed.text
        );
    }

    let missing = ConversationId::generate();
    let missing_id = missing.to_string();
    for actor in &hidden_actors {
        let hidden_detail = get(
            &client,
            &base,
            &format!("/admin/v1/orgs/{}/conversations/{}", actor.org, personal),
            actor.token,
        )
        .await;
        let missing_detail = get(
            &client,
            &base,
            &format!("/admin/v1/orgs/{}/conversations/{}", actor.org, missing),
            actor.token,
        )
        .await;
        assert_not_found_like(
            &hidden_detail,
            &missing_detail,
            &personal_id,
            &missing_id,
            &format!("{} detail", actor.label),
        );
        let hidden_messages = get(
            &client,
            &base,
            &format!(
                "/admin/v1/orgs/{}/conversations/{}/messages",
                actor.org, personal
            ),
            actor.token,
        )
        .await;
        let missing_messages = get(
            &client,
            &base,
            &format!(
                "/admin/v1/orgs/{}/conversations/{}/messages",
                actor.org, missing
            ),
            actor.token,
        )
        .await;
        assert_not_found_like(
            &hidden_messages,
            &missing_messages,
            &personal_id,
            &missing_id,
            &format!("{} messages", actor.label),
        );
    }

    for actor in &hidden_actors[..4] {
        let media = get(&client, &base, &media_url, actor.token).await;
        assert_eq!(media.status, StatusCode::NOT_FOUND, "{} media", actor.label);
        assert_ne!(media.bytes, PNG);
        assert_no_secrets(
            actor.label,
            &media_url,
            media.status,
            &media.bytes,
            &secrets,
        );
        let avatar_response = get(&client, &base, &avatar_url, actor.token).await;
        assert_eq!(
            avatar_response.status,
            StatusCode::NOT_FOUND,
            "{} avatar",
            actor.label
        );
        assert_ne!(avatar_response.bytes, PNG);
        assert_no_secrets(
            actor.label,
            &avatar_url,
            avatar_response.status,
            &avatar_response.bytes,
            &secrets,
        );
    }
    for url in [&media_url, &avatar_url] {
        let response = get(&client, &base, url, &carla).await;
        assert_eq!(response.status, StatusCode::FORBIDDEN, "{}", response.text);
        assert_ne!(response.bytes, PNG);
        assert_no_secrets("carla", url, response.status, &response.bytes, &secrets);
    }

    let personal_before = c
        .store
        .conversations()
        .get(org_a.id, personal)
        .expect("reads the personal conversation");
    for (label, token, path_org) in [
        ("bruno", bruno.as_str(), org_a.id),
        ("manager", manager.as_str(), org_a.id),
        ("token", org_token.as_str(), org_a.id),
        ("carla", carla.as_str(), org_b.id),
    ] {
        let actions: Vec<(&str, Option<Value>, Option<&str>)> = vec![
            (
                "transfer",
                Some(json!({"department_id": support_a.to_string(), "reason": "try"})),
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
                    "text": "must not send",
                    "client_message_id": format!("cta17-try-{label}"),
                    "attachment_ids": []
                })),
                None,
            ),
            ("read", None, None),
        ];
        for (action, body, if_match) in actions {
            let headers: Vec<(&str, &str)> = if_match
                .map(|version| vec![("if-match", version)])
                .unwrap_or_default();
            let hidden = post(
                &client,
                &base,
                &format!(
                    "/admin/v1/orgs/{}/conversations/{}/{}",
                    path_org, personal, action
                ),
                token,
                body.clone(),
                &headers,
            )
            .await;
            let absent = post(
                &client,
                &base,
                &format!(
                    "/admin/v1/orgs/{}/conversations/{}/{}",
                    path_org, missing, action
                ),
                token,
                body,
                &headers,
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
    let personal_after = c
        .store
        .conversations()
        .get(org_a.id, personal)
        .expect("reads the personal conversation");
    assert_eq!(personal_after.version, personal_before.version);
    assert_eq!(
        personal_after.personal_owner_id.as_deref(),
        Some("user:ana")
    );
    let after_actions = get(
        &client,
        &base,
        &format!(
            "/admin/v1/orgs/{}/conversations/{}/messages",
            org_a.id, personal
        ),
        &ana,
    )
    .await;
    assert_eq!(
        after_actions.status,
        StatusCode::OK,
        "{}",
        after_actions.text
    );
    assert!(
        !after_actions.text.contains("must not send"),
        "{}",
        after_actions.text
    );

    let check_a = format!("/admin/v1/orgs/{}/active-contact/check", org_a.id);
    let check_b = format!("/admin/v1/orgs/{}/active-contact/check", org_b.id);
    let phone_check = |phone: &str| {
        json!({
            "target": {"kind": "phone", "phone": phone},
            "destination": {"kind": "personal"}
        })
    };
    let bruno_same = post(
        &client,
        &base,
        &check_a,
        &bruno,
        Some(phone_check(PHONE_SHARED)),
        &[],
    )
    .await;
    assert_eq!(bruno_same.status, StatusCode::OK, "{}", bruno_same.text);
    assert!(bruno_same.json["existing"].is_null(), "{}", bruno_same.text);
    assert_eq!(bruno_same.json["suggested"], "create");
    assert_no_secrets(
        "bruno active contact",
        &check_a,
        bruno_same.status,
        &bruno_same.bytes,
        &secrets,
    );
    let bruno_fresh = post(
        &client,
        &base,
        &check_a,
        &bruno,
        Some(phone_check(PHONE_FRESH)),
        &[],
    )
    .await;
    assert_eq!(bruno_fresh.status, bruno_same.status);
    assert_eq!(bruno_fresh.json["suggested"], bruno_same.json["suggested"]);
    assert!(bruno_fresh.json["existing"].is_null());
    assert_no_secrets(
        "bruno fresh active contact",
        &check_a,
        bruno_fresh.status,
        &bruno_fresh.bytes,
        &secrets,
    );
    let manager_check = post(
        &client,
        &base,
        &check_a,
        &manager,
        Some(phone_check(PHONE_SHARED)),
        &[],
    )
    .await;
    assert_eq!(
        manager_check.status,
        StatusCode::OK,
        "{}",
        manager_check.text
    );
    assert!(
        manager_check.json["existing"].is_null(),
        "{}",
        manager_check.text
    );
    assert_no_secrets(
        "manager active contact",
        &check_a,
        manager_check.status,
        &manager_check.bytes,
        &secrets,
    );
    let reader_check = post(
        &client,
        &base,
        &check_a,
        &reader,
        Some(phone_check(PHONE_SHARED)),
        &[],
    )
    .await;
    assert_eq!(
        reader_check.status,
        StatusCode::FORBIDDEN,
        "{}",
        reader_check.text
    );
    assert_no_secrets(
        "reader active contact",
        &check_a,
        reader_check.status,
        &reader_check.bytes,
        &secrets,
    );
    let token_check = post(
        &client,
        &base,
        &check_a,
        &org_token,
        Some(phone_check(PHONE_SHARED)),
        &[],
    )
    .await;
    assert_eq!(
        token_check.status,
        StatusCode::FORBIDDEN,
        "{}",
        token_check.text
    );
    assert_eq!(token_check.json["code"], "actor_required");
    assert_no_secrets(
        "token active contact",
        &check_a,
        token_check.status,
        &token_check.bytes,
        &secrets,
    );
    let carla_check = post(
        &client,
        &base,
        &check_b,
        &carla,
        Some(phone_check(PHONE_SHARED)),
        &[],
    )
    .await;
    assert_eq!(carla_check.status, StatusCode::OK, "{}", carla_check.text);
    assert_eq!(
        carla_check.json["existing"]["conversation_id"],
        company_b.to_string()
    );
    assert!(
        c.fake_evolution
            .calls
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .iter()
            .any(|call| call == "whatsappNumbers"),
        "the number check reaches the provider"
    );
    assert_no_secrets(
        "carla active contact",
        &check_b,
        carla_check.status,
        &carla_check.bytes,
        &secrets,
    );

    let transferred = post(
        &client,
        &base,
        &format!(
            "/admin/v1/orgs/{}/conversations/{}/transfer",
            org_a.id, department
        ),
        &bruno,
        Some(json!({
            "department_id": sales_a.to_string(),
            "reason": "pull from another department"
        })),
        &[],
    )
    .await;
    assert_eq!(transferred.status, StatusCode::OK, "{}", transferred.text);
    assert_eq!(
        transferred.json["target_department_id"],
        sales_a.to_string()
    );
    let department_after = c
        .store
        .conversations()
        .get(org_a.id, department)
        .expect("reads the transferred conversation");
    assert_eq!(department_after.target_department, Some(sales_a));

    let imported = c
        .store
        .messages()
        .write(
            org_a.id,
            NewMessage {
                conversation_id: personal,
                direction: Direction::Inbound,
                role: Role::User,
                origin: Origin::Agent,
                author_name: None,
                text: PERSONAL_TEXT_SECOND.to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: Some("MSG-CTA17-PERSONAL-2".to_owned()),
                turn_id: None,
            },
        )
        .expect("writes the second personal message");
    let new_event = c
        .store
        .org_events()
        .list_since(org_a.id, Some(personal_event.seq), 100)
        .expect("reads new events")
        .into_iter()
        .find(|event| {
            event.conversation_id == Some(personal)
                && event.kind == "message.created"
                && event.payload.contains(&imported.id.to_string())
        })
        .expect("the second personal message event");
    let second_seq = new_event.seq;

    for org in [org_a.id, org_b.id] {
        let actor = if org == org_a.id {
            "user:ana"
        } else {
            "user:carla"
        };
        c.subscribe(org, actor, &format!("https://push.example.test/{actor}"));
    }
    c.subscribe(org_a.id, "user:bruno", "https://push.example.test/bruno");
    c.subscribe(
        org_a.id,
        "user:manager",
        "https://push.example.test/manager",
    );
    c.subscribe(org_a.id, "user:reader", "https://push.example.test/reader");
    c.subscribe(
        org_a.id,
        &org_token_actor,
        "https://push.example.test/token",
    );
    let push_targets: BTreeSet<String> = c
        .store
        .push_subscriptions()
        .targets(org_a.id, personal)
        .expect("reads push targets")
        .into_iter()
        .map(|target| target.subscription.actor_id)
        .collect();
    assert_eq!(
        push_targets,
        BTreeSet::from(["user:ana".to_owned()]),
        "only the personal owner receives the push target"
    );
    for (label, actor, person) in [
        ("ana", "user:ana", Some("user:ana")),
        ("bruno", "user:bruno", Some("user:bruno")),
        ("manager", "user:manager", Some("user:manager")),
        ("reader", "user:reader", Some("user:reader")),
        ("token", org_token_actor.as_str(), None),
    ] {
        let target = c
            .store
            .push_subscriptions()
            .target_for_actor(org_a.id, personal, actor, person)
            .expect("reads push target");
        assert_eq!(
            target.is_some(),
            actor == "user:ana",
            "push target for {label}"
        );
    }
    assert!(
        c.store
            .push_subscriptions()
            .target_for_actor(org_b.id, personal, "user:carla", Some("user:carla"))
            .expect("reads cross-org push target")
            .is_none()
    );

    for (label, org, token) in [
        ("bruno", org_a.id, bruno.as_str()),
        ("manager", org_a.id, manager.as_str()),
        ("reader", org_a.id, reader.as_str()),
        ("token", org_a.id, org_token.as_str()),
        ("carla", org_b.id, carla.as_str()),
    ] {
        let notification = get(
            &client,
            &base,
            &format!(
                "/admin/v1/orgs/{}/notifications/events/{}",
                org, personal_event.seq
            ),
            token,
        )
        .await;
        assert_eq!(
            notification.status,
            StatusCode::OK,
            "{label}: {}",
            notification.text
        );
        assert_eq!(
            notification.json,
            json!({"notify": false}),
            "notification decision for {label}"
        );
        assert_no_secrets(
            label,
            &format!("/notifications/events/{}", personal_event.seq),
            notification.status,
            &notification.bytes,
            &secrets,
        );
        let notification_second = get(
            &client,
            &base,
            &format!("/admin/v1/orgs/{}/notifications/events/{}", org, second_seq),
            token,
        )
        .await;
        assert_eq!(
            notification_second.json,
            json!({"notify": false}),
            "second notification decision for {label}"
        );
        let page = get(
            &client,
            &base,
            &format!("/admin/v1/orgs/{}/events/page?after=0", org),
            token,
        )
        .await;
        assert_eq!(page.status, StatusCode::OK, "{label}: {}", page.text);
        assert_no_secrets(
            label,
            &format!("/admin/v1/orgs/{}/events/page?after=0", org),
            page.status,
            &page.bytes,
            &secrets,
        );
        assert!(
            !page.json["events"]
                .as_array()
                .expect("events")
                .iter()
                .any(|event| event["conversation_id"] == personal_id),
            "the paged feed for {label} hides the personal event: {}",
            page.text
        );
    }
    let ana_notification = get(
        &client,
        &base,
        &format!(
            "/admin/v1/orgs/{}/notifications/events/{}",
            org_a.id, personal_event.seq
        ),
        &ana,
    )
    .await;
    assert_eq!(
        ana_notification.status,
        StatusCode::OK,
        "{}",
        ana_notification.text
    );
    assert_eq!(ana_notification.json["notify"], true);

    let head = c
        .store
        .org_events()
        .head(org_a.id)
        .expect("reads the event head");
    let mut hidden_feeds = Vec::new();
    for actor in &hidden_actors {
        let feed = connect(&base, actor.token, actor.org, Some(head), None).await;
        hidden_feeds.push((actor.label, feed));
    }
    let mut ana_live = connect(&base, &ana, org_a.id, Some(head), None).await;
    let third = c
        .store
        .messages()
        .write(
            org_a.id,
            NewMessage {
                conversation_id: personal,
                direction: Direction::Inbound,
                role: Role::User,
                origin: Origin::Agent,
                author_name: None,
                text: "CTA17-THIRD-PERSONAL-TEXT-8a1f".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: Some("MSG-CTA17-PERSONAL-3".to_owned()),
                turn_id: None,
            },
        )
        .expect("writes the third personal message");
    let third_event = c
        .store
        .org_events()
        .list_since(org_a.id, Some(head), 100)
        .expect("reads new events")
        .into_iter()
        .find(|event| {
            event.conversation_id == Some(personal)
                && event.kind == "message.created"
                && event.payload.contains(&third.id.to_string())
        })
        .expect("the third personal message event");
    let delivered = ana_live
        .event_within(Duration::from_secs(5))
        .await
        .expect("owner receives the personal event");
    assert_eq!(delivered["seq"], third_event.seq);
    assert_eq!(delivered["conversation_id"], personal_id);
    for (label, feed) in &mut hidden_feeds {
        assert!(
            feed.event_within(Duration::from_millis(600))
                .await
                .is_none(),
            "the personal event does not reach {label}"
        );
    }
    let mut ana_resumed = connect(&base, &ana, org_a.id, Some(head), None).await;
    let replayed = ana_resumed
        .event_within(Duration::from_secs(5))
        .await
        .expect("owner receives the missed personal event after reconnecting");
    assert_eq!(replayed["seq"], third_event.seq);
    for actor in &hidden_actors {
        let mut resumed = connect(&base, actor.token, actor.org, Some(head), None).await;
        assert!(
            resumed
                .event_within(Duration::from_millis(600))
                .await
                .is_none(),
            "reconnecting after the event does not deliver it to {}",
            actor.label
        );
    }
    let mut manager_last_id = connect(&base, &manager, org_a.id, None, Some(head)).await;
    assert!(
        manager_last_id
            .event_within(Duration::from_millis(600))
            .await
            .is_none(),
        "resuming with Last-Event-ID does not deliver the personal event to the manager"
    );

    let manager_token = manager.as_str();
    let summary = get(
        &client,
        &base,
        &format!(
            "/admin/v1/orgs/{}/analytics/operational-summary?from=0&to=9999999999999",
            org_a.id
        ),
        manager_token,
    )
    .await;
    assert_eq!(summary.status, StatusCode::OK, "{}", summary.text);
    assert_eq!(summary.json["open_cases"], 2, "{}", summary.text);
    assert_eq!(summary.json["open_conversations"], 2, "{}", summary.text);
    assert_eq!(
        summary.json["active_flow_nodes"],
        json!([{"node_id": "company_node", "count": 1}]),
        "{}",
        summary.text
    );
    let conversation_report = get(
        &client,
        &base,
        &format!(
            "/admin/v1/orgs/{}/analytics/conversations?from=0&to=9999999999999",
            org_a.id
        ),
        manager_token,
    )
    .await;
    assert_eq!(
        conversation_report.status,
        StatusCode::OK,
        "{}",
        conversation_report.text
    );
    assert_eq!(
        conversation_report.json["summary"]["total"], 2,
        "{}",
        conversation_report.text
    );
    let sla = get(
        &client,
        &base,
        &format!(
            "/admin/v1/orgs/{}/analytics/sla?to=9999999999999&now=9999999999999&limit=100&age_bounds_minutes=1,2,3",
            org_a.id
        ),
        manager_token,
    )
    .await;
    assert_eq!(sla.status, StatusCode::OK, "{}", sla.text);
    assert_eq!(
        sla.json["stale_items"]
            .as_array()
            .expect("stale items")
            .len(),
        2,
        "{}",
        sla.text
    );
    assert_no_secrets(
        "manager sla",
        &format!("/admin/v1/orgs/{}/analytics/sla", org_a.id),
        sla.status,
        &sla.bytes,
        &secrets,
    );

    let sink = Arc::new(MirrorSink::default());
    let matrix_config = MatrixConfig {
        enabled: true,
        homeserver_url: "http://127.0.0.1:1".to_owned(),
        server_name: "matrix.test".to_owned(),
        prefix: "ph".to_owned(),
        concurrency: 4,
        interval_ms: 10,
        ..MatrixConfig::default()
    };
    let matrix = MatrixMirror::new(
        Arc::clone(&c.store),
        RecordingMirror(Arc::clone(&sink)),
        &matrix_config,
    )
    .expect("builds the matrix mirror");
    let report = matrix.cycle().await.expect("mirrors once");
    assert!(report.sent >= 1, "{report:?}");
    let mirror_events = sink
        .events
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .clone();
    assert!(
        mirror_events
            .iter()
            .any(|(_, _, body)| body.contains(COMPANY_TEXT)),
        "the mirror sends company messages: {mirror_events:?}"
    );
    for (room, _, body) in &mirror_events {
        assert!(
            !room.contains(&personal_id),
            "personal room mirrored: {room}"
        );
        for secret in &secrets {
            assert!(
                !body.contains(secret),
                "matrix mirror leaked `{secret}` in room {room}: {body}"
            );
        }
    }

    for actor in &hidden_actors {
        let tools_response = mcp_rpc(
            &client,
            &base,
            actor.token,
            json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/list",
                "params": {"_meta": rpc_meta()}
            }),
        )
        .await;
        assert_eq!(tools_response.0, StatusCode::OK, "{tools_response:?}");
        scan_mcp(
            actor.label,
            "tools/list",
            &tools_response.2,
            &Value::Null,
            false,
            &secrets,
        );
        let listed: Vec<String> = tools_response.1["result"]["tools"]
            .as_array()
            .expect("tools")
            .iter()
            .filter_map(|tool| tool["name"].as_str().map(str::to_owned))
            .collect();
        for required in [
            "conversations_list",
            "conversation_counts",
            "conversation_get",
            "conversation_messages_list",
            "cases_list",
            "flow_runs_list",
        ] {
            assert!(
                listed.iter().any(|name| name == required),
                "{} tools missing {required}: {listed:?}",
                actor.label
            );
        }
        let list_calls = [
            ("conversations_list", json!({})),
            (
                "conversations_list",
                json!({"line": "personal", "line_owner": "me"}),
            ),
            ("conversation_counts", json!({})),
            ("cases_list", json!({})),
            ("flow_runs_list", json!({"flow_id": flow.to_string()})),
        ];
        for (index, (name, arguments)) in list_calls.into_iter().enumerate() {
            let (status, body, raw) = mcp_rpc(
                &client,
                &base,
                actor.token,
                tool_call_body(index as i64 + 10, name, arguments.clone()),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{} {name}: {raw}", actor.label);
            scan_mcp(actor.label, name, &raw, &arguments, false, &secrets);
            if actor.label != "carla" {
                assert!(
                    !mcp_is_error(&body),
                    "{} {name} succeeds: {raw}",
                    actor.label
                );
            }
        }
        let personal_calls = [
            ("conversation_get", json!({"conversation_id": personal_id})),
            (
                "conversation_messages_list",
                json!({"conversation_id": personal_id}),
            ),
            (
                "conversation_turns_list",
                json!({"conversation_id": personal_id}),
            ),
            (
                "conversation_reactions_list",
                json!({"conversation_id": personal_id}),
            ),
            ("case_get", json!({"case_id": personal_case_id})),
            ("case_events_list", json!({"case_id": personal_case_id})),
            (
                "flow_run_get",
                json!({
                    "flow_id": flow.to_string(),
                    "run_id": personal_run.to_string()
                }),
            ),
        ];
        for (index, (name, arguments)) in personal_calls.into_iter().enumerate() {
            let (status, body, raw) = mcp_rpc(
                &client,
                &base,
                actor.token,
                tool_call_body(index as i64 + 100, name, arguments.clone()),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{} {name}: {raw}", actor.label);
            assert!(
                mcp_is_error(&body),
                "{} {name} must be refused: {raw}",
                actor.label
            );
            let tool_text = mcp_tool_text(&body);
            let missing_marker = raw.contains("404")
                || raw.contains("not found")
                || tool_text.contains("404")
                || tool_text.contains("not found");
            assert!(
                missing_marker,
                "{} {name} answers a not found style error: {raw}",
                actor.label
            );
            scan_mcp(actor.label, name, &raw, &arguments, true, &secrets);
        }
    }

    let popbot_actors = [
        ("ana", &ana, org_a.id),
        ("bruno", &bruno, org_a.id),
        ("manager", &manager, org_a.id),
        ("reader", &reader, org_a.id),
        ("token", &org_token, org_a.id),
        ("carla", &carla, org_b.id),
    ];
    let mut popbot_threads = Vec::new();
    for (label, token, org) in popbot_actors {
        let thread = post(
            &client,
            &base,
            &format!("/admin/v1/orgs/{}/assistant/threads", org),
            token,
            Some(json!({"title": format!("cta17-{label}")})),
            &[],
        )
        .await;
        assert_eq!(
            thread.status,
            StatusCode::CREATED,
            "assistant thread {label}: {}",
            thread.text
        );
        popbot_threads.push((
            label,
            token,
            org,
            thread.json["id"].as_str().expect("thread id").to_owned(),
        ));
    }
    for (label, token, org, thread_id) in &popbot_threads {
        let response = post(
            &client,
            &base,
            &format!(
                "/admin/v1/orgs/{}/assistant/threads/{}/messages",
                org, thread_id
            ),
            token,
            Some(json!({
                "text": "what do I see?",
                "client_message_id": format!("cta17-popbot-{label}")
            })),
            &[],
        )
        .await;
        assert_eq!(
            response.status,
            StatusCode::OK,
            "assistant turn {label}: {}",
            response.text
        );
        if *label != "ana" {
            assert_no_secrets(
                &format!("assistant {label}"),
                &format!("/admin/v1/orgs/{org}/assistant/threads/{thread_id}/messages"),
                response.status,
                &response.bytes,
                &secrets,
            );
        }
    }
    let outputs = tool_outputs(&c.llm.received());
    for (label, _, _, _) in &popbot_threads {
        let conversations = outputs
            .get(&format!("{label}-conversations"))
            .unwrap_or_else(|| panic!("assistant conversations output for {label}"));
        let cases = outputs
            .get(&format!("{label}-cases"))
            .unwrap_or_else(|| panic!("assistant cases output for {label}"));
        if *label == "ana" {
            assert!(
                conversations.contains(&personal_id),
                "the owner sees her personal conversation in assistant: {conversations}"
            );
            assert!(
                conversations.contains("CTA17-ANA-"),
                "the owner sees her personal display name in assistant: {conversations}"
            );
            assert!(
                cases.contains(&personal_case_id),
                "the owner sees her personal case in assistant: {cases}"
            );
        } else {
            for secret in &secrets {
                assert!(
                    !conversations.contains(secret),
                    "assistant {label} conversations leaked `{secret}`: {conversations}"
                );
                assert!(
                    !cases.contains(secret),
                    "assistant {label} cases leaked `{secret}`: {cases}"
                );
            }
        }
    }

    let line_version = c
        .store
        .get_org_integration(org_a.id, integration_ana)
        .expect("reads the member line")
        .version;
    let owner_change = patch(
        &client,
        &base,
        &format!(
            "/admin/v1/orgs/{}/integrations/{}",
            org_a.id, integration_ana
        ),
        &manager,
        Some(json!({"owner_actor_id": "user:bruno"})),
        &[("if-match", &line_version.to_string())],
    )
    .await;
    assert_eq!(owner_change.status, StatusCode::OK, "{}", owner_change.text);
    assert_eq!(owner_change.json["owner_actor_id"], "user:bruno");
    let line_after_change = c
        .store
        .conversations()
        .get(org_a.id, personal_member)
        .expect("reads the member conversation after the owner change");
    assert_eq!(
        line_after_change.personal_owner_id.as_deref(),
        Some("user:ana"),
        "changing the line owner does not transfer the personal conversation"
    );
    let ana_after_change = get(
        &client,
        &base,
        &format!(
            "/admin/v1/orgs/{}/conversations/{}",
            org_a.id, personal_member
        ),
        &ana,
    )
    .await;
    assert_eq!(
        ana_after_change.status,
        StatusCode::OK,
        "{}",
        ana_after_change.text
    );
    for (label, token) in [("bruno", &bruno), ("manager", &manager)] {
        let hidden = get(
            &client,
            &base,
            &format!(
                "/admin/v1/orgs/{}/conversations/{}",
                org_a.id, personal_member
            ),
            token,
        )
        .await;
        let absent = get(
            &client,
            &base,
            &format!("/admin/v1/orgs/{}/conversations/{}", org_a.id, missing),
            token,
        )
        .await;
        assert_not_found_like(
            &hidden,
            &absent,
            &personal_member_id,
            &missing_id,
            &format!("{label} member personal after owner change"),
        );
    }

    let cutoff = ana_iat + 60;
    let offboard_token = c.signer.token_at(
        "svc_offboard",
        Some(TENANT_A),
        &[],
        &[OFFBOARD_SCOPE],
        now_seconds(),
    );
    let offboard = post(
        &client,
        &base,
        "/v1/internal/actors/offboard",
        &offboard_token,
        Some(json!({
            "event_id": "cta17-offboard-ana",
            "actor_id": "user:ana",
            "cutoff": rfc3339(cutoff)
        })),
        &[],
    )
    .await;
    assert_eq!(offboard.status, StatusCode::OK, "{}", offboard.text);
    assert_eq!(offboard.json["applied"], true);
    let stale_ana = get(
        &client,
        &base,
        &format!(
            "/admin/v1/orgs/{}/conversations/{}",
            org_a.id, personal_member
        ),
        &ana,
    )
    .await;
    assert_eq!(
        stale_ana.status,
        StatusCode::UNAUTHORIZED,
        "the offboarded owner token is denied: {}",
        stale_ana.text
    );
    for (label, token, path_org) in [
        ("bruno", bruno.as_str(), org_a.id),
        ("manager", manager.as_str(), org_a.id),
        ("reader", reader.as_str(), org_a.id),
        ("token", org_token.as_str(), org_a.id),
        ("carla", carla.as_str(), org_b.id),
    ] {
        for (hidden_id, hidden_text) in [
            (personal, personal_id.as_str()),
            (personal_member, personal_member_id.as_str()),
        ] {
            let hidden = get(
                &client,
                &base,
                &format!("/admin/v1/orgs/{}/conversations/{}", path_org, hidden_id),
                token,
            )
            .await;
            let absent = get(
                &client,
                &base,
                &format!("/admin/v1/orgs/{}/conversations/{}", path_org, missing),
                token,
            )
            .await;
            assert_not_found_like(
                &hidden,
                &absent,
                hidden_text,
                &missing_id,
                &format!("{label} personal after offboarding"),
            );
        }
    }
    assert_eq!(
        c.store
            .conversations()
            .get(org_a.id, personal_member)
            .expect("reads the personal conversation after offboarding")
            .personal_owner_id
            .as_deref(),
        Some("user:ana")
    );

    let quoted = c
        .store
        .inbox()
        .receive_from_channel(
            org_a.id,
            NewChannelInboxItem {
                integration_id: integration_a,
                channel: "whatsapp".to_owned(),
                external_id: "MSG-CTA17-QUOTE".to_owned(),
                peer: PHONE_SHARED.to_owned(),
                event_json: reply_event_json(
                    integration_a,
                    "MSG-CTA17-QUOTE",
                    PHONE_SHARED,
                    PERSONAL_EXTERNAL_ID,
                    "forged personal snippet",
                    c.store.now(),
                ),
                text: "customer quote reply".to_owned(),
                attachments: Vec::new(),
                customer_name: None,
            },
        )
        .expect("receives the customer quote");
    assert_ne!(
        quoted.message.conversation_id, personal,
        "after offboarding the quoted customer reply routes to a company conversation"
    );
    let quoted_conversation = c
        .store
        .conversations()
        .get(org_a.id, quoted.message.conversation_id)
        .expect("reads the routed conversation");
    assert!(quoted_conversation.personal_owner_id.is_none());
    let reply_conn =
        rusqlite::Connection::open(c.store.harness_path()).expect("opens the database");
    let (reply_text, quoted_message_id, reply_scope): (String, Option<String>, String) = reply_conn
        .query_row(
            "SELECT text, quoted_message_id, scope FROM message_replies
              WHERE org_id = ?1 AND message_id = ?2",
            params![org_a.id.to_string(), quoted.message.id.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("reads the stored reply quote");
    assert_eq!(reply_text, "");
    assert_eq!(quoted_message_id, None);
    assert_eq!(reply_scope, "chat");
    let company_messages = get(
        &client,
        &base,
        &format!(
            "/admin/v1/orgs/{}/conversations/{}/messages",
            org_a.id, quoted.message.conversation_id
        ),
        &bruno,
    )
    .await;
    assert_eq!(
        company_messages.status,
        StatusCode::OK,
        "{}",
        company_messages.text
    );
    assert_no_secrets(
        "bruno quoted company messages",
        &format!(
            "/admin/v1/orgs/{}/conversations/{}/messages",
            org_a.id, quoted.message.conversation_id
        ),
        company_messages.status,
        &company_messages.bytes,
        &secrets,
    );

    let _ = disable.send(());
}

fn backup_path(org: OrgId) -> String {
    format!("/admin/v1/orgs/{org}/backup?with_conversations=true")
}
