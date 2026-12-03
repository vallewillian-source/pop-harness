use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use poph_matrix::client::{ClientConfig, CreateRoom, MatrixClient};
use poph_matrix::rooms::PortError;
use poph_matrix::spaces::{
    CHILD_KIND, DepartmentSpace, InviteLimits, PARENT_KIND, Position, RoomForSpace, SpaceOrigin,
    Spaces, SpacesPort, StoredSpace,
};
use poph_matrix::users::GhostIds;
use poph_types::{ConversationId, DepartmentId, OrgId, Secret};
use serde_json::json;

fn credential(name: &str) -> String {
    let path = std::env::var("HOME").expect("HOME") + "/.cache/poph-matrix/credenciais.env";
    let content = std::fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!(
            "could not read {path} ({error}): bring the environment up with \
             `bash apps/pop-harness/scripts/matrix-dev.sh subir`"
        )
    });
    content
        .lines()
        .filter_map(|line| line.split_once('='))
        .find(|(key, _)| key.trim() == name)
        .map(|(_, value)| value.trim().trim_matches('"').to_owned())
        .unwrap_or_else(|| panic!("{name} missing in {path}"))
}

#[derive(Clone, Default)]
struct MemoryPort(Arc<Mutex<BTreeMap<String, String>>>);

impl SpacesPort for MemoryPort {
    async fn space(
        &self,
        _org: OrgId,
        department: DepartmentId,
    ) -> Result<Option<StoredSpace>, PortError> {
        let guard = self.0.lock().expect("lock");
        Ok(guard
            .get(&format!("space:{department}"))
            .map(|value| StoredSpace {
                room_id: value.clone(),
                alias: String::new(),
                origin: SpaceOrigin::Automatic,
            }))
    }

    async fn ensure_space(
        &self,
        _org: OrgId,
        department: DepartmentId,
        room_id: &str,
        _alias: &str,
        origin: SpaceOrigin,
    ) -> Result<StoredSpace, PortError> {
        let mut guard = self.0.lock().expect("lock");
        let current = guard
            .entry(format!("space:{department}"))
            .or_insert_with(|| room_id.to_owned())
            .clone();
        Ok(StoredSpace {
            room_id: current,
            alias: String::new(),
            origin,
        })
    }

    async fn room_space(
        &self,
        _org: OrgId,
        conversation: ConversationId,
    ) -> Result<Option<String>, PortError> {
        Ok(self
            .0
            .lock()
            .expect("lock")
            .get(&format!("room:{conversation}"))
            .cloned())
    }

    async fn set_room_space(
        &self,
        _org: OrgId,
        conversation: ConversationId,
        space: Option<&str>,
    ) -> Result<(), PortError> {
        let mut guard = self.0.lock().expect("lock");
        match space {
            Some(space) => {
                guard.insert(format!("room:{conversation}"), space.to_owned());
            }
            None => {
                guard.remove(&format!("room:{conversation}"));
            }
        }
        Ok(())
    }
}

#[tokio::test]
#[ignore = "needs the MX-01 development Synapse up"]
async fn room_enters_department_space_and_changes_space() {
    let base = credential("POPH_MATRIX_DEV_BASE_URL");
    let server_name = credential("POPH_MATRIX_DEV_SERVER_NAME");
    let token = credential("POPH_MATRIX_DEV_HARNESS_AS_TOKEN");
    let config = poph_types::MatrixConfig {
        enabled: true,
        homeserver_url: base,
        server_name: server_name.clone(),
        prefix: "ph".to_owned(),
        ..poph_types::MatrixConfig::default()
    };
    let client = MatrixClient::new(
        ClientConfig::new(
            config.homeserver_url.clone(),
            server_name.clone(),
            Secret::new(token),
        )
        .expect("client configuration"),
    )
    .expect("client");
    let bot = format!("@ph_as_bot:{server_name}");
    let marker = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_secs();

    let room = client
        .create_room(
            &bot,
            &CreateRoom {
                room_alias_name: Some(format!("ph_c_test12_{marker}")),
                name: Some(format!("MX-12 room {marker}")),
                ..CreateRoom::default()
            },
        )
        .await
        .expect("room createRoom");
    println!("room: {room}");

    let ids = GhostIds::new("ph", server_name.clone()).expect("ids");
    let spaces = Spaces::with(client.clone(), ids, MemoryPort::default())
        .with_limits(InviteLimits::with(5, 2, Duration::ZERO, 10));

    let commercial = DepartmentSpace {
        id: DepartmentId::generate(),
        name: format!("Sales {marker}"),
    };
    let givens = RoomForSpace {
        org: OrgId::generate(),
        conversation: ConversationId::generate(),
        room: room.clone(),
        agent: client_agent(&server_name),
        department: Some(commercial.clone()),
        existing: None,
    };

    let position = spaces.place(&givens).await.expect("position");
    let Position::Positioned { space, .. } = position else {
        panic!("expected Positioned, got {position:?}");
    };
    println!("department space: {space}");

    let children = client
        .hierarquia(&bot, &space)
        .await
        .expect("space hierarchy");
    println!("rooms under the space: {children:?}");
    assert!(
        children.contains(&room),
        "the room must appear under the department space"
    );
    let parent = client
        .read_state(&bot, &room, PARENT_KIND, Some(&space))
        .await
        .expect("m.space.parent");
    println!("m.space.parent -> {parent}");
    assert_eq!(parent["canonical"], json!(true));

    let repeated = spaces.place(&givens).await.expect("repeat");
    assert_eq!(
        repeated,
        Position::AlreadyPositioned {
            space: space.clone()
        }
    );

    let support = DepartmentSpace {
        id: DepartmentId::generate(),
        name: format!("Support {marker}"),
    };
    let mut transferred = givens.clone();
    transferred.department = Some(support);
    let position = spaces.place(&transferred).await.expect("move");
    let Position::Positioned {
        space: new, moved, ..
    } = position
    else {
        panic!("expected Positioned");
    };
    assert!(moved, "the room came from another space");
    println!("new space: {new}");
    let children = client
        .hierarquia(&bot, &new)
        .await
        .expect("new space hierarchy");
    assert!(children.contains(&room), "the room is under the new space");
    let old = client
        .read_state(&bot, &space, CHILD_KIND, Some(&room))
        .await
        .expect("old space m.space.child");
    println!("old m.space.child -> {old}");
    assert_eq!(old, json!({}), "the old space child became empty (removed)");

    println!("department spaces proven in the development Synapse");
}

fn client_agent(server_name: &str) -> poph_matrix::users::Ghost {
    GhostIds::new("ph", server_name).expect("ids").bot()
}

#[tokio::test]
#[ignore = "needs the MX-01 development Synapse up"]
async fn room_without_record_leaves_old_space_in_real_synapse() {
    let base = credential("POPH_MATRIX_DEV_BASE_URL");
    let server_name = credential("POPH_MATRIX_DEV_SERVER_NAME");
    let token = credential("POPH_MATRIX_DEV_HARNESS_AS_TOKEN");
    let client = MatrixClient::new(
        ClientConfig::new(base, server_name.clone(), Secret::new(token))
            .expect("client configuration"),
    )
    .expect("client");
    let bot = format!("@ph_as_bot:{server_name}");
    let marker = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_secs();

    let room = client
        .create_room(
            &bot,
            &CreateRoom {
                room_alias_name: Some(format!("ph_c_mx51_{marker}")),
                name: Some(format!("MX-51 room {marker}")),
                ..CreateRoom::default()
            },
        )
        .await
        .expect("room createRoom");

    let ids = GhostIds::new("ph", server_name.clone()).expect("ids");
    let port = MemoryPort::default();
    let spaces = Spaces::with(client.clone(), ids, port.clone()).with_limits(InviteLimits::with(
        5,
        2,
        Duration::ZERO,
        10,
    ));

    let mut givens = RoomForSpace {
        org: OrgId::generate(),
        conversation: ConversationId::generate(),
        room: room.clone(),
        agent: client_agent(&server_name),
        department: Some(DepartmentSpace {
            id: DepartmentId::generate(),
            name: format!("Sales MX51 {marker}"),
        }),
        existing: None,
    };
    let Position::Positioned { space: old, .. } =
        spaces.place(&givens).await.expect("in the sales")
    else {
        panic!("expected Positioned");
    };

    port.set_room_space(givens.org, givens.conversation, None)
        .await
        .expect("empty record");
    givens.department = Some(DepartmentSpace {
        id: DepartmentId::generate(),
        name: format!("Support MX51 {marker}"),
    });
    let fresh = spaces
        .place(&givens)
        .await
        .expect("transfer with an empty record");
    let Position::Positioned {
        space: new,
        moved: true,
        ..
    } = fresh
    else {
        panic!("expected the room moved, got {fresh:?}");
    };

    let under_old = client.hierarquia(&bot, &old).await.expect("old hierarchy");
    assert!(
        !under_old.contains(&room),
        "the room cannot stay under the old space"
    );
    let under_new = client.hierarquia(&bot, &new).await.expect("new hierarchy");
    assert!(
        under_new.contains(&room),
        "the room must be under the new space"
    );
    let old_parent = client
        .read_state(&bot, &room, PARENT_KIND, Some(&old))
        .await
        .expect("old m.space.parent");
    assert_eq!(
        old_parent,
        json!({}),
        "the old space parent was taken out of the room"
    );
    println!("room without a record left the old space in the development Synapse");
}
