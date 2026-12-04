use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use poph_matrix::asset::{self, ASSET_BYTES_LIMIT, ATTACHMENT_BLOCK, AttachmentForAsset};
use poph_matrix::client::{ClientConfig, MatrixClient};
use poph_matrix::expiration::{
    self, AssetToExpire, CATEGORY_FIELD, EXPIRED_BLOCK, NAME_FIELD, SENT_AT_FIELD,
};
use poph_matrix::rooms::{
    ConversationToRoom, PortError, Provisioner, RoomStored, RoomsPort, StoredState,
};
use poph_matrix::users::GhostIds;
use poph_types::{AgentId, ConversationId, MatrixConfig, OrgId, Secret};
use serde_json::json;

#[derive(Clone, Default)]
struct MemoryPort(Arc<Mutex<BTreeMap<(OrgId, ConversationId), RoomStored>>>);

impl RoomsPort for MemoryPort {
    async fn room(
        &self,
        org: OrgId,
        conversation: ConversationId,
    ) -> Result<Option<RoomStored>, PortError> {
        Ok(self
            .0
            .lock()
            .expect("lock")
            .get(&(org, conversation))
            .cloned())
    }

    async fn ensure_room(
        &self,
        org: OrgId,
        conversation: ConversationId,
        room_id: &str,
    ) -> Result<RoomStored, PortError> {
        let mut guard = self.0.lock().expect("lock");
        let room = guard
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
        _mirrored_name: Option<&str>,
    ) -> Result<RoomStored, PortError> {
        let mut guard = self.0.lock().expect("lock");
        match guard.get_mut(&(org, conversation)) {
            Some(room) => {
                room.state = StoredState::Ready;
                Ok(room.clone())
            }
            None => Err(PortError::fresh("room missing in the port")),
        }
    }

    async fn had_messages_before(
        &self,
        _org: OrgId,
        _conversation: ConversationId,
        _cutoff: i64,
    ) -> Result<bool, PortError> {
        Ok(false)
    }
}

const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0a, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0d, 0x0a, 0x2d, 0xb4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae,
    0x42, 0x60, 0x82,
];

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
        .unwrap_or_else(|| {
            panic!(
                "{name} missing in {path}. For MX-46 an **administrator** user of the \
                 development Synapse and its access token in POPH_MATRIX_DEV_ADMIN_TOKEN are required."
            )
        })
}

#[tokio::test]
#[ignore = "needs the MX-01 development Synapse up, with an administrator token"]
async fn expired_attachment_is_redacted_in_room_and_deleted_from_synapse() {
    let base = credential("POPH_MATRIX_DEV_BASE_URL");
    let server_name = credential("POPH_MATRIX_DEV_SERVER_NAME");
    let as_token = credential("POPH_MATRIX_DEV_HARNESS_AS_TOKEN");
    let admin_token = credential("POPH_MATRIX_DEV_ADMIN_TOKEN");

    let config = MatrixConfig {
        enabled: true,
        homeserver_url: base,
        server_name: server_name.clone(),
        prefix: "ph".to_owned(),
        ..MatrixConfig::default()
    };
    let client = MatrixClient::new(
        ClientConfig::new(
            config.homeserver_url.clone(),
            server_name.clone(),
            Secret::new(as_token),
        )
        .expect("client configuration"),
    )
    .expect("client");
    let ids = GhostIds::new("ph", server_name.clone()).expect("ghost ids");

    let mark = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_secs();
    let peer = format!("5521{mark}");
    let agent_id = AgentId::generate();
    let givens = ConversationToRoom {
        org: OrgId::generate(),
        conversation: ConversationId::generate(),
        client: peer.clone(),
        client_name: Some(format!("Customer MX-46 {mark}")),
        agent: agent_id,
        agent_name: Some("Expiration Agent".to_owned()),
        channel: "whatsapp".to_owned(),
        department: None,
        closed: false,
        backfill_cutoff: None,
    };
    let provisioner = Provisioner::of_config(client.clone(), MemoryPort::default(), &config)
        .expect("provisioner");
    let ready = provisioner
        .provision(&givens)
        .await
        .expect("room created against the real Synapse");
    let room = ready.room_id.clone();
    let agent = ids.agent(&agent_id.to_string()).expect("agent ghost");
    let client_ghost = ids.client(&peer).expect("client ghost");

    let name = format!("photo-{mark}.png");
    let decided_asset = asset::decide(&AttachmentForAsset {
        id: &format!("anx-mx46-{mark}"),
        name: &name,
        mime: "image/png",
        size_bytes: PNG.len() as u64,
        source: "whatsapp",
    })
    .expect("decide the media");
    let published = asset::send(&client, &client_ghost, &room, &decided_asset, PNG)
        .await
        .expect("publish the media in the room");

    assert!(
        published.mxc.starts_with("mxc://"),
        "the upload returned an mxc: {}",
        published.mxc
    );
    let before = client
        .read_event(client_ghost.user_id(), &room, &published.event)
        .await
        .expect("read the published event");
    assert!(before["content"][ATTACHMENT_BLOCK]["id"].is_string());
    let bytes_before = client
        .download_asset(client_ghost.user_id(), &published.mxc, ASSET_BYTES_LIMIT)
        .await
        .expect("before expiring, the media downloads");
    assert_eq!(bytes_before, PNG, "the bytes go up and down whole");

    let to_expire = AssetToExpire {
        id: &decided_asset.id_attachment,
        name: &name,
        mime: "image/png",
        category: "image",
        size_bytes: PNG.len() as u64,
        sent_at: 1_797_900_000_000,
    };
    expiration::redact(&client, &agent, &room, &published.event, &to_expire)
        .await
        .expect("Synapse accepts the redaction");

    let after = client
        .read_event(agent.user_id(), &room, &published.event)
        .await
        .expect("read the redacted event");
    let redaction = &after["unsigned"]["redacted_because"];
    assert_eq!(
        redaction["sender"],
        json!(agent.user_id()),
        "the redaction was signed by the agent ghost"
    );
    let block = &redaction["content"][EXPIRED_BLOCK];
    assert_eq!(
        block[NAME_FIELD],
        json!(name),
        "the notice shows the file name"
    );
    assert_eq!(block[CATEGORY_FIELD], json!("image"));
    assert_eq!(block[SENT_AT_FIELD], json!("2026-12-22T00:40:00Z"));
    assert_eq!(block["mimetype"], json!("image/png"));
    assert_eq!(block["size"], json!(PNG.len() as u64));
    assert!(
        after["content"]["url"].is_null(),
        "the event content was erased by the redaction: {}",
        after["content"]
    );

    expiration::redact(&client, &agent, &room, &published.event, &to_expire)
        .await
        .expect("the second redaction of the same event is not an error");
    let again = client
        .read_event(agent.user_id(), &room, &published.event)
        .await
        .expect("read again");
    assert_eq!(
        again["unsigned"]["redacted_because"]["content"][EXPIRED_BLOCK],
        redaction["content"][EXPIRED_BLOCK],
        "the notice stays the same"
    );

    let deleted = expiration::delete(&client, &Secret::new(admin_token), &published.mxc)
        .await
        .expect("the dev Synapse accepts the deletion through the admin API");
    assert!(deleted, "the file existed and was deleted");

    let error = client
        .download_asset(client_ghost.user_id(), &published.mxc, ASSET_BYTES_LIMIT)
        .await
        .expect_err("deleted media does not download");
    println!("after the deletion, the download answers: {error}");

    println!(
        "MX-46 in the real Synapse: event {} redacted in room {room} and file {} deleted",
        published.event, published.mxc
    );
    println!("servidor: {server_name}");
}
