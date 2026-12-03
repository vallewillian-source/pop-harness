use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::State;
use axum::http::header::AUTHORIZATION;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use poph_matrix::error::Classification;
use poph_matrix::rooms::{
    CREATION_POWER, ConversationToRoom, METADATA_KIND, NOTICE_WITHOUT_HISTORY, PortError,
    Provisioner, ROOM_KIND, RoomStored, RoomsPort, StoredState,
};
use poph_matrix::{ClientConfig, MatrixClient};
use poph_types::{AgentId, ConversationId, DepartmentId, MatrixConfig, OrgId, Secret};
use serde_json::{Value, json};

const CANARIO: &str = "CANARY-MX11-cannot-leak";

const SERVER: &str = "matrix-dev.local";

#[derive(Clone, Debug)]
struct Request {
    method: String,
    path: String,
    body: Value,
}

#[derive(Default, Clone)]
struct FakeRoom {
    kind: Option<String>,
    name: Option<String>,
    topico: Option<String>,
    criador: String,
    members: BTreeSet<String>,
    guests: BTreeSet<String>,
    state: BTreeMap<(String, String), Value>,
    messages: Vec<(String, String, Value)>,
    power: Option<Value>,
}

#[derive(Default)]
struct FakeState {
    expected_token: String,
    users: BTreeMap<String, Option<String>>,
    rooms: BTreeMap<String, FakeRoom>,
    aliases: BTreeMap<String, String>,
    next_room: u32,
    http_requests: Vec<Request>,
    creations: u32,
    fail_creation: Option<(u16, Value)>,
}

impl FakeState {
    fn records(&self, suffix: &str) -> Vec<&Request> {
        self.http_requests
            .iter()
            .filter(|http_request| http_request.path.ends_with(suffix))
            .collect()
    }

    fn count(&self, suffix: &str) -> usize {
        self.records(suffix).len()
    }
}

fn reply(status: u16, body: Value) -> Response {
    (
        StatusCode::from_u16(status).expect("valid status"),
        [("content-type", "application/json")],
        body.to_string(),
    )
        .into_response()
}

fn decode(segment: &str) -> String {
    let bytes = segment.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
            if let Ok(byte) = u8::from_str_radix(hex, 16) {
                output.push(byte);
                i += 3;
                continue;
            }
        }
        output.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&output).into_owned()
}

fn query(raw: &str, name: &str) -> Option<String> {
    raw.split('&').find_map(|pair| {
        let (key, value) = pair.split_once('=')?;
        (key == name).then(|| decode(value))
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

    guard.http_requests.push(Request {
        method: method.to_string(),
        path: uri.path().to_owned(),
        body: body.clone(),
    });

    let authorization = headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    if authorization != format!("Bearer {}", guard.expected_token) {
        return reply(
            401,
            json!({ "errcode": "M_UNKNOWN_TOKEN", "error": "Invalid token" }),
        );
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
        ("POST", [record]) if record == "register" => {
            let localpart = body["username"].as_str().unwrap_or_default();
            let id = format!("@{localpart}:{SERVER}");
            if guard.users.contains_key(&id) {
                return reply(
                    400,
                    json!({ "errcode": "M_USER_IN_USE", "error": "User ID already taken." }),
                );
            }
            guard.users.insert(id.clone(), None);
            reply(200, json!({ "user_id": id }))
        }
        ("GET", [profile, id]) if profile == "profile" => match guard.users.get(id) {
            Some(name) => {
                let mut response = json!({});
                if let Some(name) = name {
                    response["displayname"] = Value::String(name.clone());
                }
                reply(200, response)
            }
            None => reply(
                404,
                json!({ "errcode": "M_NOT_FOUND", "error": "User does not exist" }),
            ),
        },
        ("PUT", [profile, id, field]) if profile == "profile" && field == "displayname" => {
            guard
                .users
                .insert(id.clone(), body["displayname"].as_str().map(str::to_owned));
            reply(200, json!({}))
        }
        ("POST", [creation]) if creation == "createRoom" => {
            if let Some((status, body)) = guard.fail_creation.take() {
                return reply(status, body);
            }
            if let Some(users) = body["power_level_content_override"]["users"].as_object() {
                let power = users.get(&who).and_then(Value::as_i64).unwrap_or(0);
                if power < 100 {
                    return reply(
                        403,
                        json!({
                            "errcode": "M_FORBIDDEN",
                            "error": format!(
                                "You don't have permission to post that to the room. \
                                 user_level ({power}) < send_level (100)"
                            ),
                        }),
                    );
                }
            }
            let alias = body["room_alias_name"]
                .as_str()
                .map(|localpart| format!("#{localpart}:{SERVER}"));
            if let Some(alias) = &alias
                && guard.aliases.contains_key(alias)
            {
                return reply(
                    400,
                    json!({ "errcode": "M_ROOM_IN_USE", "error": "Room alias already taken." }),
                );
            }
            guard.next_room += 1;
            let room = format!("!{}:{SERVER}", guard.next_room);
            let mut members = BTreeSet::new();
            if !who.is_empty() {
                members.insert(who.clone());
            }
            let mut room_state = BTreeMap::new();
            if let Some(name) = body["name"].as_str() {
                room_state.insert(
                    ("m.room.name".to_owned(), String::new()),
                    json!({ "name": name }),
                );
            }
            if !body["power_level_content_override"].is_null() {
                room_state.insert(
                    ("m.room.power_levels".to_owned(), String::new()),
                    body["power_level_content_override"].clone(),
                );
            }
            guard.rooms.insert(
                room.clone(),
                FakeRoom {
                    kind: body["creation_content"]["type"].as_str().map(str::to_owned),
                    name: body["name"].as_str().map(str::to_owned),
                    topico: body["topic"].as_str().map(str::to_owned),
                    criador: who.clone(),
                    members,
                    state: room_state,
                    power: Some(body["power_level_content_override"].clone()),
                    ..FakeRoom::default()
                },
            );
            if let Some(alias) = alias {
                guard.aliases.insert(alias, room.clone());
            }
            guard.creations += 1;
            reply(200, json!({ "room_id": room }))
        }
        ("GET", [directory, room, alias]) if directory == "directory" && room == "room" => {
            match guard.aliases.get(alias) {
                Some(room) => reply(200, json!({ "room_id": room })),
                None => reply(
                    404,
                    json!({ "errcode": "M_NOT_FOUND", "error": "Alias not found" }),
                ),
            }
        }
        ("POST", [rooms, room, invitation]) if rooms == "rooms" && invitation == "invite" => {
            match guard.rooms.get_mut(room) {
                Some(target) => {
                    target
                        .guests
                        .insert(body["user_id"].as_str().unwrap_or_default().to_owned());
                    reply(200, json!({}))
                }
                None => reply(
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
                    target.members.insert(who.clone());
                    reply(200, json!({ "room_id": room }))
                }
                None => reply(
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
                    reply(200, json!({ "joined": together }))
                }
                None => reply(
                    404,
                    json!({ "errcode": "M_NOT_FOUND", "error": "Room does not exist" }),
                ),
            }
        }
        ("PUT", [rooms, room, state, kind, key @ ..]) if rooms == "rooms" && state == "state" => {
            let key = key.join("/");
            match guard.rooms.get_mut(room) {
                Some(target) => {
                    target.state.insert((kind.clone(), key), body);
                    reply(200, json!({ "event_id": "$state" }))
                }
                None => reply(
                    404,
                    json!({ "errcode": "M_NOT_FOUND", "error": "Room does not exist" }),
                ),
            }
        }
        ("GET", [rooms, room, state, kind, key @ ..]) if rooms == "rooms" && state == "state" => {
            let key = key.join("/");
            match guard.rooms.get(room) {
                Some(target) => match target.state.get(&(kind.clone(), key)) {
                    Some(body) => reply(200, body.clone()),
                    None => reply(
                        404,
                        json!({ "errcode": "M_NOT_FOUND", "error": "State event does not exist" }),
                    ),
                },
                None => reply(
                    404,
                    json!({ "errcode": "M_NOT_FOUND", "error": "Room does not exist" }),
                ),
            }
        }
        ("PUT", [rooms, room, send, kind, txn]) if rooms == "rooms" && send == "send" => {
            match guard.rooms.get_mut(room) {
                Some(target) => {
                    if !target.messages.iter().any(|(already, _, _)| already == txn) {
                        target.messages.push((txn.clone(), kind.clone(), body));
                    }
                    reply(200, json!({ "event_id": format!("$msg_{txn}") }))
                }
                None => reply(
                    404,
                    json!({ "errcode": "M_NOT_FOUND", "error": "Room does not exist" }),
                ),
            }
        }
        _ => reply(
            404,
            json!({ "errcode": "M_UNRECOGNIZED", "error": "Route does not exist in the fake Synapse" }),
        ),
    }
}

#[derive(Default)]
struct PortState {
    rooms: BTreeMap<(OrgId, ConversationId), RoomStored>,
    history: bool,
    write_failures: u32,
    recordings: usize,
    ready_marks: usize,
    mirrored_names: BTreeMap<(OrgId, ConversationId), Option<String>>,
}

#[derive(Clone, Default)]
struct FakePort(Arc<Mutex<PortState>>);

impl FakePort {
    fn history(&self, value: bool) {
        self.0.lock().expect("lock").history = value;
    }

    fn fall_back_on_next_write(&self, times: u32) {
        self.0.lock().expect("lock").write_failures = times;
    }

    fn room_of(&self, org: OrgId, conversation: ConversationId) -> Option<RoomStored> {
        self.0
            .lock()
            .expect("lock")
            .rooms
            .get(&(org, conversation))
            .cloned()
    }

    fn return_to_creating(&self, org: OrgId, conversation: ConversationId) {
        if let Some(room) = self
            .0
            .lock()
            .expect("lock")
            .rooms
            .get_mut(&(org, conversation))
        {
            room.state = StoredState::Creating;
        }
    }

    fn ready_marks(&self) -> usize {
        self.0.lock().expect("lock").ready_marks
    }

    fn mirrored_name(&self, org: OrgId, conversation: ConversationId) -> Option<Option<String>> {
        self.0
            .lock()
            .expect("lock")
            .mirrored_names
            .get(&(org, conversation))
            .cloned()
    }
}

impl RoomsPort for FakePort {
    async fn room(
        &self,
        org: OrgId,
        conversation: ConversationId,
    ) -> Result<Option<RoomStored>, PortError> {
        Ok(self.room_of(org, conversation))
    }

    async fn ensure_room(
        &self,
        org: OrgId,
        conversation: ConversationId,
        room_id: &str,
    ) -> Result<RoomStored, PortError> {
        let mut guard = self.0.lock().expect("lock");
        if guard.write_failures > 0 {
            guard.write_failures -= 1;
            return Err(PortError::fresh(
                "the database fell before writing the room",
            ));
        }
        guard.recordings += 1;
        let room = guard
            .rooms
            .entry((org, conversation))
            .or_insert_with(|| RoomStored {
                room_id: room_id.to_owned(),
                state: StoredState::Creating,
            });
        Ok(room.clone())
    }

    async fn mark_ready(
        &self,
        org: OrgId,
        conversation: ConversationId,
        mirrored_name: Option<&str>,
    ) -> Result<RoomStored, PortError> {
        let mut guard = self.0.lock().expect("lock");
        guard.ready_marks += 1;
        let name = mirrored_name.map(str::to_owned);
        let room = match guard.rooms.get_mut(&(org, conversation)) {
            Some(room) => {
                room.state = StoredState::Ready;
                room.clone()
            }
            None => return Err(PortError::fresh("room missing in the port")),
        };
        guard.mirrored_names.insert((org, conversation), name);
        Ok(room)
    }

    async fn had_messages_before(
        &self,
        _org: OrgId,
        _conversation: ConversationId,
        _cutoff: i64,
    ) -> Result<bool, PortError> {
        Ok(self.0.lock().expect("lock").history)
    }
}

struct Scenario {
    state: Arc<Mutex<FakeState>>,
    port: FakePort,
    provisioner: Provisioner<FakePort>,
    givens: ConversationToRoom,
    address: String,
}

impl Scenario {
    fn with_state(&self) -> std::sync::MutexGuard<'_, FakeState> {
        self.state.lock().expect("fake Synapse lock")
    }

    fn restart(&self) -> Provisioner<FakePort> {
        self.with_power(50)
    }

    fn with_power(&self, power: u8) -> Provisioner<FakePort> {
        Provisioner::with(
            self.client_provisioner(),
            self.user_provisioner(),
            self.port.clone(),
            power,
        )
    }

    fn client_provisioner(&self) -> MatrixClient {
        MatrixClient::new(
            ClientConfig::new(
                self.address.clone(),
                SERVER,
                Secret::new(CANARIO.to_owned()),
            )
            .expect("client configuration"),
        )
        .expect("client")
    }

    fn user_provisioner(&self) -> poph_matrix::users::VirtualUsers {
        poph_matrix::users::VirtualUsers::new(
            self.client_provisioner(),
            poph_matrix::users::GhostIds::new("ph", SERVER).expect("ids"),
            64,
        )
    }
}

impl Scenario {
    fn single_room(&self) -> (String, FakeRoom) {
        let guard = self.with_state();
        assert_eq!(guard.rooms.len(), 1, "expected a single room");
        let (id, room) = guard.rooms.iter().next().expect("room");
        (id.clone(), room.clone())
    }
}

async fn scenario() -> Scenario {
    let state = Arc::new(Mutex::new(FakeState {
        expected_token: CANARIO.to_owned(),
        ..FakeState::default()
    }));
    let app = Router::new()
        .fallback(attend)
        .with_state(Arc::clone(&state));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("ephemeral port");
    let address = listener.local_addr().expect("local address");
    tokio::spawn(async move {
        axum::serve(listener, app).await.expect("fake Synapse up");
    });

    let config = MatrixConfig {
        enabled: true,
        homeserver_url: format!("http://{address}"),
        server_name: SERVER.to_owned(),
        prefix: "ph".to_owned(),
        agent_power: 50,
        ..MatrixConfig::default()
    };
    let client = MatrixClient::new(
        ClientConfig::from_parts(
            &config,
            &poph_matrix::MatrixSecrets {
                as_token: Secret::new(CANARIO.to_owned()),
                hs_token: Secret::new(CANARIO.to_owned()),
            },
        )
        .expect("client configuration"),
    )
    .expect("client");
    let port = FakePort::default();
    let provisioner = Provisioner::of_config(client, port.clone(), &config).expect("provisioner");

    let givens = ConversationToRoom {
        org: OrgId::generate(),
        conversation: ConversationId::generate(),
        client: "+55 (11) 99999-9999".to_owned(),
        client_name: Some("Maria".to_owned()),
        agent: AgentId::generate(),
        agent_name: Some("Test Agent".to_owned()),
        channel: "whatsapp".to_owned(),
        department: Some(DepartmentId::generate()),
        closed: false,
        backfill_cutoff: None,
    };

    Scenario {
        state,
        port,
        provisioner,
        givens,
        address: format!("http://{address}"),
    }
}

#[tokio::test]
async fn provisioning_creates_room_with_frontend_kind_name_and_metadata() {
    let c = scenario().await;

    let ready = c
        .provisioner
        .provision(&c.givens)
        .await
        .expect("room ready");

    let (room_id, room) = c.single_room();
    assert_eq!(ready.room_id, room_id);
    assert!(!ready.was_already_ready);

    assert_eq!(room.kind.as_deref(), Some(ROOM_KIND));
    assert_eq!(room.name.as_deref(), Some("Maria"));
    assert!(
        room.topico
            .as_deref()
            .unwrap_or_default()
            .contains("whatsapp"),
        "{:?}",
        room.topico
    );

    let agent = format!("@ph_ag_{}:{SERVER}", c.givens.agent);
    assert_eq!(
        room.power.as_ref().expect("power")["users"][&agent],
        json!(CREATION_POWER),
        "agent power at creation"
    );
    assert_eq!(
        room.state[&("m.room.power_levels".to_owned(), String::new())]["users"][&agent],
        json!(50),
        "final agent power in the room"
    );

    let client = format!("@ph_wa_5511999999999:{SERVER}");
    assert!(room.members.contains(&client), "{:?}", room.members);
    assert!(room.members.contains(&agent), "{:?}", room.members);

    let metadata = room
        .state
        .get(&(METADATA_KIND.to_owned(), String::new()))
        .expect("metadata event");
    assert_eq!(
        metadata["conversation_id"],
        json!(c.givens.conversation.to_string())
    );
    assert_eq!(metadata["agent_id"], json!(c.givens.agent.to_string()));
    assert_eq!(metadata["integration_type"], json!("whatsapp"));
    assert_eq!(metadata["channel"], json!("whatsapp"));
    assert_eq!(metadata["client_identifier"], json!("+55 (11) 99999-9999"));
    assert_eq!(metadata["client_name"], json!("Maria"));
    assert_eq!(
        metadata["department_id"],
        json!(c.givens.department.expect("department").to_string())
    );
    assert_eq!(metadata["status"], json!("active"));
    let mut keies: Vec<&String> = metadata.as_object().expect("object").keys().collect();
    keies.sort();
    assert_eq!(
        keies,
        vec![
            "agent_id",
            "channel",
            "client_identifier",
            "client_name",
            "conversation_id",
            "department_id",
            "integration_type",
            "status",
        ],
        "an extra or missing field in the metadata"
    );

    let alias_expected = c.provisioner.alias(c.givens.conversation);
    assert!(alias_expected.starts_with("#ph_c_"), "{alias_expected}");
    let guard = c.with_state();
    assert_eq!(
        guard.aliases.get(&alias_expected).cloned(),
        Some(room_id.clone())
    );

    let creation = guard
        .http_requests
        .iter()
        .find(|http_request| http_request.path.ends_with("/createRoom"))
        .expect("createRoom");
    assert_eq!(
        creation.body["room_alias_name"],
        json!(format!(
            "ph_c_{}",
            c.givens.conversation.to_string().replace('-', "")
        ))
    );
    assert_eq!(creation.body["creation_content"]["type"], json!(ROOM_KIND));
    assert_eq!(creation.body["preset"], json!("private_chat"));
    assert_eq!(
        creation.body["power_level_content_override"]["users"][&agent],
        json!(100)
    );
    assert_eq!(room.criador, agent, "the agent ghost creates the room");

    for http_request in &guard.http_requests {
        assert!(
            !http_request.body.to_string().contains(CANARIO),
            "token in the body of {}",
            http_request.path
        );
        assert!(
            !http_request.path.contains(CANARIO),
            "token in the path {}",
            http_request.path
        );
        assert!(!http_request.method.is_empty());
    }
    drop(guard);

    let stored = c
        .port
        .room_of(c.givens.org, c.givens.conversation)
        .expect("room row");
    assert_eq!(stored.state, StoredState::Ready);
    assert_eq!(stored.room_id, room_id);

    assert_eq!(
        c.port.mirrored_name(c.givens.org, c.givens.conversation),
        Some(Some("Maria".to_owned())),
        "client name mirrored at creation"
    );
}

#[tokio::test]
async fn room_created_without_client_name_keeps_mirrored_name_empty() {
    let mut c = scenario().await;
    c.givens.client_name = None;

    c.provisioner
        .provision(&c.givens)
        .await
        .expect("room ready");

    assert_eq!(
        c.port.mirrored_name(c.givens.org, c.givens.conversation),
        Some(None),
        "without a client name, the mirrored name is empty"
    );
    let (_, room) = c.single_room();
    assert_eq!(room.name.as_deref(), Some("+55 (11) 99999-9999"));
}

#[tokio::test]
async fn crash_between_create_and_store_leaves_single_room_and_resume_finds_by_alias() {
    let c = scenario().await;
    c.port.fall_back_on_next_write(1);

    let error = c
        .provisioner
        .provision(&c.givens)
        .await
        .expect_err("the database fell before writing");
    assert_eq!(
        error.classification(),
        Classification::Transient,
        "an unavailable database is transient: {error}"
    );

    let (created_room_id, _) = c.single_room();
    assert!(
        c.port
            .room_of(c.givens.org, c.givens.conversation)
            .is_none()
    );

    let restart = c.restart();
    let ready = restart
        .provision(&c.givens)
        .await
        .expect("the resumption completes the room");

    assert_eq!(ready.room_id, created_room_id, "it is the same room");
    let guard = c.with_state();
    assert_eq!(guard.rooms.len(), 1, "no duplicated room");
    assert_eq!(guard.creations, 1, "Synapse created a single room");
    assert!(
        guard.count("/createRoom") >= 2,
        "the resumption tried to create and hit the alias in use"
    );
    drop(guard);

    let stored = c
        .port
        .room_of(c.givens.org, c.givens.conversation)
        .expect("row written on the resumption");
    assert_eq!(stored.state, StoredState::Ready);
    assert_eq!(stored.room_id, created_room_id);
}

#[tokio::test]
async fn row_in_creating_finishes_creation_without_creating_another_room() {
    let c = scenario().await;
    c.port.fall_back_on_next_write(1);
    let _ = c.provisioner.provision(&c.givens).await;
    let (room_id, _) = c.single_room();
    c.port
        .ensure_room(c.givens.org, c.givens.conversation, &room_id)
        .await
        .expect("write the row in creating");
    assert_eq!(
        c.port
            .room_of(c.givens.org, c.givens.conversation)
            .expect("row")
            .state,
        StoredState::Creating
    );

    let ready = c
        .restart()
        .provision(&c.givens)
        .await
        .expect("finish the creation");

    assert_eq!(ready.room_id, room_id);
    let guard = c.with_state();
    assert_eq!(guard.rooms.len(), 1);
    assert_eq!(
        guard.creations, 1,
        "it does not create a new room when finishing the creation"
    );
    let room = guard.rooms.get(&room_id).expect("room");
    assert!(
        room.state
            .contains_key(&(METADATA_KIND.to_owned(), String::new())),
        "the resumption writes the missing metadata"
    );
    drop(guard);
    assert_eq!(
        c.port
            .room_of(c.givens.org, c.givens.conversation)
            .expect("row")
            .state,
        StoredState::Ready
    );
}

#[tokio::test]
async fn different_conversations_never_share_room() {
    let c = scenario().await;
    let other_one = ConversationToRoom {
        conversation: ConversationId::generate(),
        client: "+55 (21) 98888-8888".to_owned(),
        client_name: Some("John".to_owned()),
        ..c.givens.clone()
    };

    let first = c
        .provisioner
        .provision(&c.givens)
        .await
        .expect("first room");
    let second = c
        .provisioner
        .provision(&other_one)
        .await
        .expect("second room");

    assert_ne!(first.room_id, second.room_id);
    let guard = c.with_state();
    assert_eq!(guard.rooms.len(), 2);
    assert_eq!(guard.aliases.len(), 2);
    assert_ne!(
        c.provisioner.alias(c.givens.conversation),
        c.provisioner.alias(other_one.conversation)
    );
    let names: BTreeSet<String> = guard
        .rooms
        .values()
        .filter_map(|room| room.name.clone())
        .collect();
    assert_eq!(
        names,
        BTreeSet::from(["Maria".to_owned(), "John".to_owned()])
    );
}

#[tokio::test]
async fn two_concurrent_calls_create_single_room() {
    let c = scenario().await;

    let (a, other_one) = tokio::join!(
        c.provisioner.provision(&c.givens),
        c.provisioner.provision(&c.givens)
    );
    let a = a.expect("first call");
    let other_one = other_one.expect("second call");

    assert_eq!(a.room_id, other_one.room_id, "both fall into the same room");
    let guard = c.with_state();
    assert_eq!(guard.rooms.len(), 1, "a single room in Synapse");
    assert_eq!(
        guard.creations, 1,
        "the alias prevented the second creation"
    );
    assert!(
        guard.count("/createRoom") >= 2,
        "the second call tried to create and resolved through the alias"
    );
}

#[tokio::test]
async fn ready_room_does_not_talk_to_synapse() {
    let c = scenario().await;
    c.provisioner
        .provision(&c.givens)
        .await
        .expect("first pass");
    let before = c.with_state().http_requests.len();

    let ready = c
        .provisioner
        .provision(&c.givens)
        .await
        .expect("second pass");
    assert!(ready.was_already_ready);
    assert_eq!(
        c.with_state().http_requests.len(),
        before,
        "a ready row generates no request"
    );
}

#[tokio::test]
async fn client_already_in_room_gets_no_invite_again() {
    let c = scenario().await;
    c.provisioner
        .provision(&c.givens)
        .await
        .expect("first pass");
    assert_eq!(c.with_state().count("/invite"), 1);

    c.port
        .return_to_creating(c.givens.org, c.givens.conversation);
    c.provisioner
        .provision(&c.givens)
        .await
        .expect("resumption");

    assert_eq!(
        c.with_state().count("/invite"),
        1,
        "the client was already in the room: no new invite"
    );
    assert_eq!(
        c.port.ready_marks(),
        2,
        "the resumption marks it ready again"
    );
}

#[tokio::test]
async fn history_notice_only_when_message_existed_before_cutoff() {
    let c = scenario().await;
    let givens = ConversationToRoom {
        backfill_cutoff: Some(1_000),
        ..c.givens.clone()
    };
    let ready = c.provisioner.provision(&givens).await.expect("room");
    assert!(!ready.notice_sent);
    let (_, room) = c.single_room();
    assert!(room.messages.is_empty(), "without history: no notice");

    let with_history = scenario().await;
    with_history.port.history(true);
    let givens = ConversationToRoom {
        backfill_cutoff: Some(1_000),
        ..with_history.givens.clone()
    };
    let ready = with_history
        .provisioner
        .provision(&givens)
        .await
        .expect("room");
    assert!(ready.notice_sent);
    let (_, room) = with_history.single_room();
    assert_eq!(room.messages.len(), 1, "one notice");
    let (txn, kind, body) = &room.messages[0];
    assert_eq!(kind, "m.room.message");
    assert_eq!(body["msgtype"], json!("m.notice"));
    assert_eq!(body["body"], json!(NOTICE_WITHOUT_HISTORY));
    assert!(txn.contains("hist"), "{txn}");

    let without_cutoff = scenario().await;
    without_cutoff.port.history(true);
    let ready = without_cutoff
        .provisioner
        .provision(&ConversationToRoom {
            backfill_cutoff: None,
            ..without_cutoff.givens.clone()
        })
        .await
        .expect("room");
    assert!(!ready.notice_sent);
    let (_, room) = without_cutoff.single_room();
    assert!(room.messages.is_empty(), "without a cutoff: no notice");
}

#[tokio::test]
async fn transient_synapse_failure_does_not_store_room() {
    let c = scenario().await;
    c.with_state().fail_creation = Some((
        503,
        json!({ "errcode": "M_UNKNOWN", "error": "Synapse unavailable" }),
    ));

    let error = c
        .provisioner
        .provision(&c.givens)
        .await
        .expect_err("Synapse did not answer");
    assert_eq!(error.classification(), Classification::Transient, "{error}");
    assert!(
        c.port
            .room_of(c.givens.org, c.givens.conversation)
            .is_none(),
        "nothing stored when the room was not born"
    );
    assert_eq!(c.with_state().rooms.len(), 0);
}

#[tokio::test]
async fn channel_unknown_to_frontend_goes_without_integration_type() {
    let c = scenario().await;
    let givens = ConversationToRoom {
        channel: "console".to_owned(),
        closed: true,
        client_name: None,
        client: "5511999999999".to_owned(),
        department: None,
        ..c.givens.clone()
    };
    c.provisioner.provision(&givens).await.expect("room");

    let (_, room) = c.single_room();
    let metadata = room
        .state
        .get(&(METADATA_KIND.to_owned(), String::new()))
        .expect("metadata");
    assert!(metadata.get("integration_type").is_none(), "{metadata}");
    assert_eq!(metadata["channel"], json!("console"));
    assert_eq!(metadata["status"], json!("closed"));
    assert!(metadata.get("department_id").is_none(), "{metadata}");
    assert!(
        metadata.get("client_name").is_none(),
        "without a name no empty field goes: {metadata}"
    );
    assert_eq!(room.name.as_deref(), Some("5511999999999"));
}

#[tokio::test]
async fn room_is_born_with_creation_power_and_drops_to_configured_power() {
    let c = scenario().await;
    let agent = format!("@ph_ag_{}:{SERVER}", c.givens.agent);

    c.with_power(10)
        .provision(&c.givens)
        .await
        .expect("room created even with low power");
    {
        let guard = c.with_state();
        let creation = guard
            .http_requests
            .iter()
            .find(|http_request| http_request.path.ends_with("/createRoom"))
            .expect("createRoom");
        assert_eq!(
            creation.body["power_level_content_override"]["users"][&agent],
            json!(CREATION_POWER),
            "the creation needs the power Synapse requires to write its own powers"
        );
        let (_, room) = guard.rooms.iter().next().expect("room");
        let powers = room
            .state
            .get(&("m.room.power_levels".to_owned(), String::new()))
            .expect("room powers");
        assert_eq!(
            powers["users"][&agent],
            json!(50),
            "the power floor is the minimum that keeps the module able to update the room"
        );
    }

    let other = scenario().await;
    let other_agent = format!("@ph_ag_{}:{SERVER}", other.givens.agent);
    other
        .with_power(80)
        .provision(&other.givens)
        .await
        .expect("room with power 80");
    let guard = other.with_state();
    let creation = guard
        .http_requests
        .iter()
        .find(|http_request| http_request.path.ends_with("/createRoom"))
        .expect("createRoom");
    assert_eq!(
        creation.body["power_level_content_override"]["users"][&other_agent],
        json!(CREATION_POWER)
    );
    drop(guard);
    let (_, room) = other.single_room();
    assert_eq!(
        room.state[&("m.room.power_levels".to_owned(), String::new())]["users"][&other_agent],
        json!(80),
        "the configured power counts as the final power"
    );
}
