use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::State;
use axum::http::header::AUTHORIZATION;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use poph_matrix::config::{MatrixModule, MatrixSecrets};
use poph_matrix::rooms::METADATA_KIND;
use poph_server::matrix_beginning::StartupSettings;
use poph_server::{ServerState, matrix_beginning};
use poph_store::{
    ConversationStatus, Direction, FilterConversations, NewAgent, NewConversation, NewDepartment,
    NewMessage, NewOrg, Origin, OutboxState, Page, Role, Store,
};
use poph_types::{
    AgentId, ConversationId, DepartmentId, HarnessConfig, MatrixConfig, OrgId, Secret,
};
use serde_json::{Value, json};

const AS_TOKEN: &str = "CANARY-AS-mx20-cannot-leak";
const HS_TOKEN: &str = "CANARY-HS-mx20-cannot-leak";
const SERVIDOR: &str = "matrix-dev.local";
const PREFIX: &str = "ph";

#[derive(Default, Clone)]
struct FakeRoom {
    name: Option<String>,
    tipo: Option<String>,
    members: Vec<String>,
    guests: Vec<String>,
    state: BTreeMap<(String, String), Value>,
    messages: Vec<(String, String, Value)>,
}

#[derive(Default)]
struct FakeState {
    users: BTreeMap<String, Option<String>>,
    children_written: u32,
    rooms: BTreeMap<String, FakeRoom>,
    aliases: BTreeMap<String, String>,
    next_room: u32,
    fail_send: bool,
    versions: u32,
}

fn respond(status: u16, body: Value) -> Response {
    (
        StatusCode::from_u16(status).expect("valid status"),
        [("content-type", "application/json")],
        body.to_string(),
    )
        .into_response()
}

fn decode(segment: &str) -> String {
    let bytes = segment.as_bytes();
    let mut saida = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
            if let Ok(byte) = u8::from_str_radix(hex, 16) {
                saida.push(byte);
                i += 3;
                continue;
            }
        }
        saida.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&saida).into_owned()
}

fn query(raw: &str, name: &str) -> Option<String> {
    raw.split('&').find_map(|pair| {
        let (chave, value) = pair.split_once('=')?;
        (chave == name).then(|| decode(value))
    })
}

async fn attend(
    State(state): State<Arc<Mutex<FakeState>>>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: String,
) -> Response {
    let body: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
    let mut guard = state.lock().expect("fake Synapse lock");

    let authorization = headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    if authorization != format!("Bearer {AS_TOKEN}") {
        return respond(
            401,
            json!({ "errcode": "M_UNKNOWN_TOKEN", "error": "Invalid token" }),
        );
    }

    if uri.path() == "/_matrix/client/versions" {
        guard.versions += 1;
        return respond(200, json!({ "versions": ["v1.11"] }));
    }

    let path = uri.path().trim_start_matches("/_matrix/client/v3");
    let parts: Vec<String> = path
        .split('/')
        .filter(|piece| !piece.is_empty())
        .map(decode)
        .collect();
    let raw_query = uri.query().unwrap_or_default().to_owned();
    let who = query(&raw_query, "user_id").unwrap_or_default();

    match (method.as_str(), parts.as_slice()) {
        ("POST", [registration]) if registration == "register" => {
            let localpart = body["username"].as_str().unwrap_or_default();
            let id = format!("@{localpart}:{SERVIDOR}");
            if guard.users.contains_key(&id) {
                return respond(
                    400,
                    json!({ "errcode": "M_USER_IN_USE", "error": "User ID already taken." }),
                );
            }
            guard.users.insert(id.clone(), None);
            respond(200, json!({ "user_id": id }))
        }
        ("GET", [profile, id]) if profile == "profile" => match guard.users.get(id) {
            Some(name) => {
                let mut reply = json!({});
                if let Some(name) = name {
                    reply["displayname"] = Value::String(name.clone());
                }
                respond(200, reply)
            }
            None => respond(
                404,
                json!({ "errcode": "M_NOT_FOUND", "error": "User does not exist" }),
            ),
        },
        ("PUT", [profile, id, campo]) if profile == "profile" && campo == "displayname" => {
            guard
                .users
                .insert(id.clone(), body["displayname"].as_str().map(str::to_owned));
            respond(200, json!({}))
        }
        ("POST", [creation]) if creation == "createRoom" => {
            let alias = body["room_alias_name"]
                .as_str()
                .map(|localpart| format!("#{localpart}:{SERVIDOR}"));
            if let Some(alias) = &alias
                && guard.aliases.contains_key(alias)
            {
                return respond(
                    400,
                    json!({ "errcode": "M_ROOM_IN_USE", "error": "Room alias already taken." }),
                );
            }
            guard.next_room += 1;
            let room = format!("!{}:{SERVIDOR}", guard.next_room);
            let mut members = Vec::new();
            if !who.is_empty() {
                members.push(who.clone());
            }
            guard.rooms.insert(
                room.clone(),
                FakeRoom {
                    name: body["name"].as_str().map(str::to_owned),
                    tipo: body["creation_content"]["type"].as_str().map(str::to_owned),
                    members,
                    ..FakeRoom::default()
                },
            );
            if let Some(alias) = alias {
                guard.aliases.insert(alias, room.clone());
            }
            respond(200, json!({ "room_id": room }))
        }
        ("GET", [directory, room, alias]) if directory == "directory" && room == "room" => {
            match guard.aliases.get(alias) {
                Some(room) => respond(200, json!({ "room_id": room })),
                None => respond(
                    404,
                    json!({ "errcode": "M_NOT_FOUND", "error": "Alias not found" }),
                ),
            }
        }
        ("POST", [rooms, room, invite]) if rooms == "rooms" && invite == "invite" => {
            match guard.rooms.get_mut(room) {
                Some(target) => {
                    let invited = body["user_id"].as_str().unwrap_or_default().to_owned();
                    if !target.guests.contains(&invited) {
                        target.guests.push(invited);
                    }
                    respond(200, json!({}))
                }
                None => respond(
                    404,
                    json!({ "errcode": "M_NOT_FOUND", "error": "Room does not exist" }),
                ),
            }
        }
        ("POST", [enter, target]) if enter == "join" => {
            let room = if target.starts_with('#') {
                guard.aliases.get(target).cloned()
            } else {
                Some(target.clone())
            };
            match room.and_then(|room| guard.rooms.get_mut(&room).map(|target| (room, target))) {
                Some((room, target)) => {
                    if !target.members.contains(&who) {
                        target.members.push(who.clone());
                    }
                    respond(200, json!({ "room_id": room }))
                }
                None => respond(
                    404,
                    json!({ "errcode": "M_NOT_FOUND", "error": "Room does not exist" }),
                ),
            }
        }
        ("GET", [rooms, room, members]) if rooms == "rooms" && members == "joined_members" => {
            match guard.rooms.get(room) {
                Some(target) => {
                    let together: BTreeMap<String, Value> = target
                        .members
                        .iter()
                        .map(|id| (id.clone(), json!({})))
                        .collect();
                    respond(200, json!({ "joined": together }))
                }
                None => respond(
                    404,
                    json!({ "errcode": "M_NOT_FOUND", "error": "Room does not exist" }),
                ),
            }
        }
        ("PUT", [rooms, room, state, tipo, chave @ ..]) if rooms == "rooms" && state == "state" => {
            let chave = chave.join("/");
            if tipo == "m.space.child" && !body.as_object().is_none_or(|body| body.is_empty()) {
                guard.children_written += 1;
            }
            match guard.rooms.get_mut(room) {
                Some(target) => {
                    target.state.insert((tipo.clone(), chave), body);
                    respond(200, json!({ "event_id": "$estado" }))
                }
                None => respond(
                    404,
                    json!({ "errcode": "M_NOT_FOUND", "error": "Room does not exist" }),
                ),
            }
        }
        ("GET", [rooms, room, state]) if rooms == "rooms" && state == "state" => {
            match guard.rooms.get(room) {
                Some(target) => {
                    let events: Vec<Value> = target
                    .state
                    .iter()
                    .map(|((tipo, chave), body)| json!({ "type": tipo, "state_key": chave, "content": body }))
                    .collect();
                    respond(200, Value::Array(events))
                }
                None => respond(
                    404,
                    json!({ "errcode": "M_NOT_FOUND", "error": "Room does not exist" }),
                ),
            }
        }
        ("GET", [rooms, room, state, tipo, chave @ ..]) if rooms == "rooms" && state == "state" => {
            let chave = chave.join("/");
            match guard.rooms.get(room) {
                Some(target) => match target.state.get(&(tipo.clone(), chave)) {
                    Some(body) => respond(200, body.clone()),
                    None => respond(
                        404,
                        json!({ "errcode": "M_NOT_FOUND", "error": "Event does not exist" }),
                    ),
                },
                None => respond(
                    404,
                    json!({ "errcode": "M_NOT_FOUND", "error": "Room does not exist" }),
                ),
            }
        }
        ("PUT", [rooms, room, send, tipo, txn]) if rooms == "rooms" && send == "send" => {
            if guard.fail_send {
                return respond(
                    503,
                    json!({ "errcode": "M_UNKNOWN", "error": "unavailable" }),
                );
            }
            match guard.rooms.get_mut(room) {
                Some(target) => {
                    if !target.messages.iter().any(|(already, _, _)| already == txn) {
                        target.messages.push((txn.clone(), tipo.clone(), body));
                    }
                    respond(200, json!({ "event_id": format!("$msg_{txn}") }))
                }
                None => respond(
                    404,
                    json!({ "errcode": "M_NOT_FOUND", "error": "Room does not exist" }),
                ),
            }
        }
        _ => respond(
            404,
            json!({ "errcode": "M_UNRECOGNIZED", "error": "Route does not exist in the fake Synapse" }),
        ),
    }
}

struct Synapse {
    address: String,
    state: Arc<Mutex<FakeState>>,
    disable: Option<tokio::sync::oneshot::Sender<()>>,
}

impl Synapse {
    async fn boot() -> Self {
        let state = Arc::new(Mutex::new(FakeState::default()));
        let app = Router::new()
            .fallback(attend)
            .with_state(Arc::clone(&state));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("ephemeral port");
        let address = format!("http://{}", listener.local_addr().expect("address"));
        let (disable, signal) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app)
                .with_graceful_shutdown(async {
                    let _ = signal.await;
                })
                .await;
        });
        Self {
            address,
            state,
            disable: Some(disable),
        }
    }

    fn rooms(&self) -> Vec<(String, FakeRoom)> {
        self.state
            .lock()
            .expect("lock")
            .rooms
            .iter()
            .map(|(id, room)| (id.clone(), room.clone()))
            .collect()
    }

    fn room_state(&self, room: &str, tipo: &str, chave: &str) -> Option<Value> {
        self.state
            .lock()
            .expect("lock")
            .rooms
            .get(room)
            .and_then(|room| {
                room.state
                    .get(&(tipo.to_owned(), chave.to_owned()))
                    .cloned()
            })
    }

    fn messages(&self, room: &str) -> Vec<String> {
        self.state
            .lock()
            .expect("lock")
            .rooms
            .get(room)
            .map(|room| {
                room.messages
                    .iter()
                    .map(|(txn, _, _)| txn.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    fn message_bodies(&self) -> Vec<Value> {
        self.state
            .lock()
            .expect("lock")
            .rooms
            .values()
            .flat_map(|room| room.messages.iter().map(|(_, _, body)| body.clone()))
            .collect()
    }

    fn total_messages(&self) -> usize {
        self.state
            .lock()
            .expect("lock")
            .rooms
            .values()
            .map(|room| room.messages.len())
            .sum()
    }

    fn versions(&self) -> u32 {
        self.state.lock().expect("lock").versions
    }

    fn children_written(&self) -> u32 {
        self.state.lock().expect("lock").children_written
    }

    fn fail_send(&self, fail: bool) {
        self.state.lock().expect("lock").fail_send = fail;
    }
}

impl Drop for Synapse {
    fn drop(&mut self) {
        if let Some(disable) = self.disable.take() {
            let _ = disable.send(());
        }
    }
}

struct Scenario {
    dir: PathBuf,
    store: Arc<Store>,
    config: HarnessConfig,
    clock: Arc<AtomicI64>,
}

impl Scenario {
    fn new(label: &str, homeserver_url: String) -> Self {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "poph-matrix-inicio-{label}-{}-{stamp}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("dados")).expect("data folder");

        let mut config = HarnessConfig::default();
        config.data.directory = dir.join("dados");
        config.matrix = Some(MatrixConfig {
            enabled: true,
            homeserver_url,
            server_name: SERVIDOR.to_owned(),
            prefix: PREFIX.to_owned(),
            concurrency: 4,
            interval_ms: 50,
            ..MatrixConfig::default()
        });
        config.validate().expect("valid configuration");

        let clock = Arc::new(AtomicI64::new(1_000_000));
        let own = Arc::clone(&clock);
        let store = Arc::new(
            Store::open(&config)
                .expect("opens the database")
                .with_clock(Arc::new(move || own.fetch_add(10, Ordering::SeqCst))),
        );
        Self {
            dir,
            store,
            config,
            clock,
        }
    }

    fn state(&self) -> ServerState {
        ServerState::new(Arc::clone(&self.store), self.config.clone()).expect("server state")
    }

    fn module(&self) -> MatrixModule {
        MatrixModule {
            config: self.config.matrix.clone().expect("[matrix] section"),
            secrets: MatrixSecrets {
                as_token: Secret::new(AS_TOKEN.to_owned()),
                hs_token: Secret::new(HS_TOKEN.to_owned()),
            },
        }
    }

    fn org(&self, slug: &str) -> OrgId {
        self.store
            .orgs()
            .create(NewOrg {
                name: format!("Org {slug}"),
                slug: slug.to_owned(),
                config_json: String::new(),
            })
            .expect("creates the org")
            .id
    }

    fn agent(&self, org: OrgId) -> AgentId {
        self.store
            .agents()
            .create(
                org,
                NewAgent {
                    name: "Bia".to_owned(),
                    slug: "bia".to_owned(),
                    ..NewAgent::default()
                },
            )
            .expect("creates the agent")
            .id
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

    fn agent_with_department(&self, org: OrgId, department: DepartmentId) -> AgentId {
        self.store
            .agents()
            .create(
                org,
                NewAgent {
                    name: "Bia".to_owned(),
                    slug: "bia".to_owned(),
                    default_department: Some(department),
                    ..NewAgent::default()
                },
            )
            .expect("creates the agent")
            .id
    }

    fn conversation(&self, org: OrgId, agent: AgentId, peer: &str) -> ConversationId {
        self.store
            .conversations()
            .create(
                org,
                NewConversation {
                    agent_id: agent,
                    integration_id: None,
                    canal: "whatsapp".to_owned(),
                    peer_externo: Some(peer.to_owned()),
                    target_department: None,
                },
            )
            .expect("creates the conversation")
            .id
    }

    fn message(&self, org: OrgId, conversation: ConversationId, text: &str) -> String {
        self.clock.fetch_add(10, Ordering::SeqCst);
        self.store
            .messages()
            .write(
                org,
                NewMessage {
                    conversation_id: conversation,
                    direction: Direction::Outbound,
                    role: Role::Assistant,
                    origin: Origin::Agente,
                    author_name: None,
                    texto: text.to_owned(),
                    attachments_json: "[]".to_owned(),
                    external_id: None,
                    turn_id: None,
                },
            )
            .expect("writes the message")
            .id
            .to_string()
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

async fn wait_until(descricao: &str, mut condition: impl FnMut() -> bool) {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(20) {
        if condition() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("timed out waiting: {descricao}");
}

async fn serve(state: ServerState) -> (String, tokio::sync::oneshot::Sender<()>) {
    let app = poph_server::router(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("ephemeral port");
    let address = format!("http://{}", listener.local_addr().expect("address"));
    let (disable, signal) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async {
                let _ = signal.await;
            })
            .await;
    });
    (address, disable)
}

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .expect("HTTP client")
}

async fn search(url: &str, token: Option<&str>) -> (StatusCode, String) {
    let mut request = client().get(url);
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    let reply = request.send().await.expect("HTTP request");
    let status = reply.status();
    (status, reply.text().await.unwrap_or_default())
}

#[tokio::test]
async fn module_off_starts_no_tasks_nor_metrics() {
    let scenario = Scenario::new("desligado", "http://127.0.0.1:9".to_owned());
    for section in [None, Some(MatrixConfig::default())] {
        let mut config = scenario.config.clone();
        config.matrix = section;
        let mut state = ServerState::new(Arc::clone(&scenario.store), config).expect("estado");

        let running = matrix_beginning::start(&mut state);
        assert!(
            running.is_none(),
            "a disabled module may not render a module task"
        );
        assert!(
            state.matrix_as.is_none(),
            "without an injected receiver, the Synapse routes do not exist"
        );
        assert!(
            state.matrix_connected().is_none(),
            "a disabled module has no connection state for the API to read"
        );
    }
}

#[tokio::test]
async fn module_off_answers_404_on_application_service() {
    let scenario = Scenario::new("desligado-http", "http://127.0.0.1:9".to_owned());
    let mut config = scenario.config.clone();
    config.matrix = None;
    let state = ServerState::new(Arc::clone(&scenario.store), config).expect("estado");
    let (base, disable) = serve(state).await;

    let target = format!("{base}/_matrix/app/v1/users/@ph_wa_5511999999999:{SERVIDOR}");
    let (status, _) = search(&target, Some(HS_TOKEN)).await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "module disabled: no Application Service route"
    );

    let (status, body) = search(&format!("{base}/metrics"), None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        !body.contains("poph_matrix_"),
        "a disabled module may not publish a module metric"
    );
    let _ = disable.send(());
}

#[tokio::test]
async fn synapse_down_at_boot_does_not_block_serve() {
    let scenario = Scenario::new("fora", "http://127.0.0.1:9".to_owned());
    let mut state = scenario.state();
    let running = matrix_beginning::start_with(&mut state, scenario.module())
        .expect("the enabled module starts even with Synapse down");
    assert!(state.matrix_as.is_some(), "receptor injetado");

    let (base, disable) = serve(state.clone()).await;
    let (status, _) = search(&format!("{base}/healthz"), None).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "the server serves with Synapse down"
    );

    let target = format!("{base}/_matrix/app/v1/users/@ph_wa_5511999999999:{SERVIDOR}");
    let (status, _) = search(&target, Some(HS_TOKEN)).await;
    assert_eq!(status, StatusCode::OK);

    assert!(
        !running.connected(),
        "without Synapse on the other side, the module is degraded"
    );
    assert_eq!(
        state.matrix_connected(),
        Some(false),
        "the module state says 'degraded' for the admin API"
    );
    running
        .with_shutdown_timeout(Duration::from_secs(2))
        .stop()
        .await;
    let _ = disable.send(());
}

#[tokio::test]
async fn probe_marks_connected_and_back_to_degraded() {
    let synapse = Synapse::boot().await;
    let scenario = Scenario::new("sonda", synapse.address.clone());
    let mut state = scenario.state();
    let settings = StartupSettings {
        probe_period: Duration::from_millis(50),
        probe_delay_cap: Duration::from_millis(200),
        shutdown_timeout: Duration::from_secs(2),
    };
    let running = matrix_beginning::start_with_settings(&mut state, scenario.module(), settings)
        .expect("module enabled");

    wait_until("a sonda marcar conectado", || running.connected()).await;
    assert!(synapse.versions() >= 1, "the probe talks to Synapse");
    assert_eq!(state.matrix_connected(), Some(true));

    drop(synapse);
    wait_until("a sonda marcar degradado depois da queda", || {
        !running.connected()
    })
    .await;

    running
        .with_shutdown_timeout(Duration::from_secs(2))
        .stop()
        .await;
}

struct Scene {
    scenario: Scenario,
    org: OrgId,
    conversation: ConversationId,
    first: String,
}

fn scene(label: &str, address: String) -> Scene {
    let scenario = Scenario::new(label, address);
    let org = scenario.org("a");
    let agent = scenario.agent(org);
    let conversation = scenario.conversation(org, agent, "5511999999999");
    scenario
        .store
        .conversations()
        .set_customer_name(org, conversation, "Ana Souza")
        .expect("writes the customer name");
    scenario.store.matrix().enable(org).expect("liga a org");
    let first = scenario.message(org, conversation, "first agent reply");
    Scene {
        scenario,
        org,
        conversation,
        first,
    }
}

#[tokio::test]
async fn room_created_uses_customer_name_and_mirrors_message() {
    let synapse = Synapse::boot().await;
    let scene = scene("nome", synapse.address.clone());
    let mut state = scene.scenario.state();
    let running =
        matrix_beginning::start_with(&mut state, scene.scenario.module()).expect("module enabled");

    wait_until("Synapse receives the message", || {
        synapse.total_messages() >= 1
    })
    .await;

    let (room, fake) = synapse.rooms().pop().expect("a sala foi criada");
    assert_eq!(
        fake.name.as_deref(),
        Some("Ana Souza"),
        "the room is born with the customer name, not with the phone"
    );
    assert_eq!(
        fake.tipo.as_deref(),
        Some(poph_matrix::rooms::ROOM_KIND),
        "the room is born with the interaction type Element recognizes"
    );
    assert!(
        synapse
            .messages(&room)
            .contains(&format!("poph-msg-{}", scene.first)),
        "the Harness message arrived in the room"
    );
    let metadata = synapse
        .room_state(&room, METADATA_KIND, "")
        .expect("metadata escrito");
    assert_eq!(metadata["client_name"], json!("Ana Souza"));
    assert_eq!(
        metadata["conversation_id"],
        json!(scene.conversation.to_string())
    );

    let recorded = scene
        .scenario
        .store
        .matrix()
        .room(scene.org, scene.conversation)
        .expect("reads the room")
        .expect("room row");
    assert_eq!(
        recorded.state,
        poph_store::StateRoom::Ready,
        "the row becomes ready after the creation"
    );
    assert_eq!(recorded.room_id, room);

    running
        .with_shutdown_timeout(Duration::from_secs(2))
        .stop()
        .await;
}

#[tokio::test]
async fn room_created_after_state_pass_joins_department_space() {
    let synapse = Synapse::boot().await;
    let scenario = Scenario::new("espaco", synapse.address.clone());
    let org = scenario.org("a");
    let department = scenario.department(org, "Comercial");
    let agent = scenario.agent_with_department(org, department);
    let conversation = scenario.conversation(org, agent, "5511988887777");
    scenario.store.matrix().enable(org).expect("liga a org");

    let mut state = scenario.state();
    let running =
        matrix_beginning::start_with(&mut state, scenario.module()).expect("module enabled");

    wait_until(
        "the state loop goes through the conversation without a room",
        || {
            let cursors = scenario.store.matrix().read_cursors(org).expect("cursores");
            cursors.conversations.id == conversation.to_string()
        },
    )
    .await;
    assert_eq!(
        scenario
            .store
            .matrix()
            .room(org, conversation)
            .expect("reads the room"),
        None,
        "the state loop does not create a room: the mirror is what creates it"
    );

    let first = scenario.message(org, conversation, "first agent reply");
    wait_until("Synapse receives the message", || {
        synapse.total_messages() >= 1
    })
    .await;

    let (room, _) = synapse
        .rooms()
        .into_iter()
        .find(|(id, _)| !synapse.messages(id).is_empty())
        .expect("a sala da conversa foi criada");
    assert!(
        synapse
            .messages(&room)
            .contains(&format!("poph-msg-{first}"))
    );

    let space = scenario
        .store
        .matrix()
        .space(org, department)
        .expect("reads the space")
        .expect("the department space was created");
    let child = synapse
        .room_state(&space.room_id, "m.space.child", &room)
        .expect("m.space.child in the department space");
    assert!(
        child["via"].is_array(),
        "the child carries `via`, which is what Element uses to draw the room under the space: {child}"
    );
    let recorded = scenario
        .store
        .matrix()
        .room(org, conversation)
        .expect("reads the room")
        .expect("room row");
    assert_eq!(
        recorded.space.as_deref(),
        Some(space.room_id.as_str()),
        "the room link with the space is recorded"
    );
    let writes = synapse.children_written();
    assert_eq!(writes, 1, "the `m.space.child` was written once");

    let second = scenario.message(org, conversation, "segunda resposta do agente");
    wait_until("a segunda mensagem ser espelhada", || {
        synapse
            .messages(&room)
            .contains(&format!("poph-msg-{second}"))
    })
    .await;
    assert_eq!(
        synapse.children_written(),
        writes,
        "a room already placed does not write `m.space.child` again"
    );

    running
        .with_shutdown_timeout(Duration::from_secs(2))
        .stop()
        .await;
}

#[tokio::test]
async fn turning_org_off_stops_its_mirror_without_restart() {
    let synapse = Synapse::boot().await;
    let scene = scene("org", synapse.address.clone());
    let mut state = scene.scenario.state();
    let running =
        matrix_beginning::start_with(&mut state, scene.scenario.module()).expect("module enabled");

    wait_until("a primeira mensagem ser espelhada", || {
        synapse.total_messages() >= 1
    })
    .await;
    let before = synapse.total_messages();

    scene
        .scenario
        .store
        .matrix()
        .disable(scene.org)
        .expect("desliga");
    scene.scenario.message(
        scene.org,
        scene.conversation,
        "message with the org disabled",
    );
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(
        synapse.total_messages(),
        before,
        "a disabled org mirrors nothing else"
    );

    scene
        .scenario
        .store
        .matrix()
        .enable(scene.org)
        .expect("religa");
    scene
        .scenario
        .message(scene.org, scene.conversation, "mensagem depois de religar");
    wait_until("a mensagem nova sair depois de religar", || {
        synapse.total_messages() > before
    })
    .await;

    running
        .with_shutdown_timeout(Duration::from_secs(2))
        .stop()
        .await;
}

#[tokio::test]
async fn ordered_shutdown_keeps_pending_message() {
    let synapse = Synapse::boot().await;
    let scene = scene("parada", synapse.address.clone());
    synapse.fail_send(true);

    let mut state = scene.scenario.state();
    let running =
        matrix_beginning::start_with(&mut state, scene.scenario.module()).expect("module enabled");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(
        synapse.total_messages(),
        0,
        "nothing delivered while the sending fails"
    );
    let cursor = scene
        .scenario
        .store
        .matrix()
        .read_cursors(scene.org)
        .expect("cursor")
        .messages;
    assert_eq!(cursor, 0, "the cursor does not move without success");

    running
        .with_shutdown_timeout(Duration::from_secs(5))
        .stop()
        .await;

    synapse.fail_send(false);
    let mut state = scene.scenario.state();
    let running =
        matrix_beginning::start_with(&mut state, scene.scenario.module()).expect("module enabled");
    wait_until("a mensagem pendente sair na subida seguinte", || {
        synapse.total_messages() >= 1
    })
    .await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(
        synapse.total_messages(),
        1,
        "a single delivery, without duplicating"
    );
    running
        .with_shutdown_timeout(Duration::from_secs(2))
        .stop()
        .await;
}

#[tokio::test]
async fn attendant_reply_is_wired_in_server() {
    let synapse = Synapse::boot().await;
    let scene = scene("resposta", synapse.address.clone());
    let mut state = scene.scenario.state();
    let running =
        matrix_beginning::start_with(&mut state, scene.scenario.module()).expect("module enabled");
    wait_until("the conversation room exists", || {
        !synapse.rooms().is_empty()
    })
    .await;
    let (room, _) = synapse.rooms().pop().expect("room created");

    let (base, disable) = serve(state).await;
    let body = json!({
        "events": [{
            "type": "m.room.message",
            "room_id": room,
            "sender": "@ana:matrix-dev.local",
            "event_id": "$humano-1",
            "content": { "msgtype": "m.text", "body": "hi, this is Ana from the interaction" }
        }]
    })
    .to_string();
    let reply = client()
        .put(format!("{base}/_matrix/app/v1/transactions/9"))
        .bearer_auth(HS_TOKEN)
        .header("content-type", "application/json")
        .body(body)
        .send()
        .await
        .expect("HTTP request");
    assert_eq!(reply.status(), StatusCode::OK);

    wait_until("the reply enters the outbox", || {
        scene
            .scenario
            .store
            .outbox()
            .count_by_state(scene.org, OutboxState::Pending)
            .map(|total| total >= 1)
            .unwrap_or(false)
    })
    .await;
    let conversation = scene
        .scenario
        .store
        .conversations()
        .get(scene.org, scene.conversation)
        .expect("reads the conversation");
    assert_eq!(
        conversation.status,
        ConversationStatus::Transferred,
        "the attendant reply pauses the agent"
    );

    let _ = disable.send(());
    running
        .with_shutdown_timeout(Duration::from_secs(2))
        .stop()
        .await;
}

#[tokio::test]
async fn attendant_file_is_wired_in_server() {
    let synapse = Synapse::boot().await;
    let scene = scene("file", synapse.address.clone());
    let mut state = scene.scenario.state();
    let running =
        matrix_beginning::start_with(&mut state, scene.scenario.module()).expect("module enabled");
    wait_until("the conversation room exists", || {
        !synapse.rooms().is_empty()
    })
    .await;
    let (room, _) = synapse.rooms().pop().expect("room created");

    let (base, disable) = serve(state).await;
    let body = json!({
        "events": [{
            "type": "m.room.message",
            "room_id": room,
            "sender": "@ana:matrix-dev.local",
            "event_id": "$midia-1",
            "content": { "msgtype": "m.image", "body": "foto.png" }
        }]
    })
    .to_string();
    let reply = client()
        .put(format!("{base}/_matrix/app/v1/transactions/10"))
        .bearer_auth(HS_TOKEN)
        .header("content-type", "application/json")
        .body(body)
        .send()
        .await
        .expect("HTTP request");
    assert_eq!(reply.status(), StatusCode::OK);

    wait_until("the media notice appears in the room", || {
        synapse
            .message_bodies()
            .iter()
            .any(|body| body["msgtype"] == json!("m.notice"))
    })
    .await;
    let notice = synapse
        .message_bodies()
        .into_iter()
        .find(|body| body["msgtype"] == json!("m.notice"))
        .expect("the notice is in the room");
    assert_eq!(
        notice["body"],
        json!("I could not send the file to the customer: the event did not bring the file"),
        "the server blob folder is enabled in the receiver"
    );

    let _ = disable.send(());
    running
        .with_shutdown_timeout(Duration::from_secs(2))
        .stop()
        .await;
}

fn created_room_metadata(synapse: &Synapse) -> Option<(String, Value)> {
    let (room, _) = synapse.rooms().into_iter().next()?;
    let metadata = synapse.room_state(&room, METADATA_KIND, "")?;
    Some((room, metadata))
}

#[tokio::test]
async fn metadata_carries_external_peer_without_spaces_on_create_and_close() {
    let synapse = Synapse::boot().await;
    let scenario = Scenario::new("peer-espacos", synapse.address.clone());
    let org = scenario.org("a");
    let agent = scenario.agent(org);
    let conversation = scenario.conversation(org, agent, "  5511999999999 ");
    scenario.store.matrix().enable(org).expect("liga a org");
    scenario.message(org, conversation, "first agent reply");

    let mut state = scenario.state();
    let running =
        matrix_beginning::start_with(&mut state, scenario.module()).expect("module enabled");

    wait_until("the room created with metadata", || {
        created_room_metadata(&synapse).is_some()
    })
    .await;
    let (room, created) = created_room_metadata(&synapse).expect("room and metadata");
    assert_eq!(
        created["client_identifier"],
        json!("5511999999999"),
        "at creation, the identifier comes out without surrounding spaces"
    );

    let current = scenario
        .store
        .conversations()
        .get(org, conversation)
        .expect("conversa");
    scenario
        .store
        .conversations()
        .close_audited(org, conversation, current.version, "teste".to_owned())
        .expect("closes the conversation");
    wait_until("o metadata reescrito no fechamento", || {
        synapse
            .room_state(&room, METADATA_KIND, "")
            .is_some_and(|metadata| metadata["status"] == json!("closed"))
    })
    .await;
    let closed = synapse
        .room_state(&room, METADATA_KIND, "")
        .expect("metadata do fechamento");
    assert_eq!(
        closed["client_identifier"],
        json!("5511999999999"),
        "at closing, the identifier stays the same"
    );

    running
        .with_shutdown_timeout(Duration::from_secs(2))
        .stop()
        .await;
}

#[tokio::test]
async fn conversation_without_peer_uses_conversation_id_in_metadata() {
    let synapse = Synapse::boot().await;
    let scenario = Scenario::new("without-peer", synapse.address.clone());
    let org = scenario.org("a");
    let agent = scenario.agent(org);
    let conversation = scenario
        .store
        .conversations()
        .create(
            org,
            NewConversation {
                agent_id: agent,
                integration_id: None,
                canal: "whatsapp".to_owned(),
                peer_externo: None,
                target_department: None,
            },
        )
        .expect("creates the conversation without a customer")
        .id;
    scenario.store.matrix().enable(org).expect("liga a org");
    scenario.message(org, conversation, "first agent reply");

    let mut state = scenario.state();
    let running =
        matrix_beginning::start_with(&mut state, scenario.module()).expect("module enabled");

    wait_until("the room created with metadata", || {
        created_room_metadata(&synapse).is_some()
    })
    .await;
    let (_, created) = created_room_metadata(&synapse).expect("room and metadata");
    assert_eq!(
        created["client_identifier"],
        json!(conversation.to_string()),
        "without external_peer, the identifier is the conversation id (the listing uses the same value)"
    );

    running
        .with_shutdown_timeout(Duration::from_secs(2))
        .stop()
        .await;
}

#[tokio::test]
async fn listing_by_customer_finds_only_metadata_identifier_conversation() {
    let synapse = Synapse::boot().await;
    let scenario = Scenario::new("listagem", synapse.address.clone());
    let org_a = scenario.org("a");
    let agent_a = scenario.agent(org_a);
    let conversation_a = scenario.conversation(org_a, agent_a, "5511888888888");
    let org_b = scenario.org("b");
    let agent_b = scenario.agent(org_b);
    let conversation_b = scenario.conversation(org_b, agent_b, "5511888888888");
    scenario.store.matrix().enable(org_a).expect("liga a org");
    scenario.message(org_a, conversation_a, "first agent reply");

    let mut state = scenario.state();
    let running =
        matrix_beginning::start_with(&mut state, scenario.module()).expect("module enabled");

    wait_until("the room created with metadata", || {
        created_room_metadata(&synapse).is_some()
    })
    .await;
    let (_, created) = created_room_metadata(&synapse).expect("room and metadata");
    let identifier = created["client_identifier"]
        .as_str()
        .expect("identificador em texto")
        .to_owned();
    assert_eq!(identifier, "5511888888888");

    let filter = FilterConversations {
        status: None,
        external_peer: Some(identifier),
        ..Default::default()
    };
    let of_a: Vec<String> = scenario
        .store
        .conversations()
        .list_filter(org_a, &filter, Page::default())
        .expect("lista a org A")
        .iter()
        .map(|conversation| conversation.id.to_string())
        .collect();
    assert_eq!(
        of_a,
        vec![conversation_a.to_string()],
        "the org A listing finds exactly the room conversation"
    );
    let of_b: Vec<String> = scenario
        .store
        .conversations()
        .list_filter(org_b, &filter, Page::default())
        .expect("lista a org B")
        .iter()
        .map(|conversation| conversation.id.to_string())
        .collect();
    assert_eq!(
        of_b,
        vec![conversation_b.to_string()],
        "the org B listing finds only its conversation, with the same phone"
    );

    running
        .with_shutdown_timeout(Duration::from_secs(2))
        .stop()
        .await;
}
