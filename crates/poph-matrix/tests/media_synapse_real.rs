use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use poph_matrix::asset::{self, ATTACHMENT_BLOCK, AttachmentForAsset, MSGTYPE_FILE, MSGTYPE_IMAGE};
use poph_matrix::client::{ClientConfig, MatrixClient};
use poph_matrix::rooms::{
    ConversationToRoom, PortError, Provisioner, RoomStored, RoomsPort, StoredState,
};
use poph_matrix::{AssetError, CallError};
use poph_types::{AgentId, ConversationId, MatrixConfig, OrgId, Secret};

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

#[tokio::test]
#[ignore = "needs the MX-01 development Synapse up"]
async fn client_image_and_pdf_appear_in_real_synapse_room() {
    let base = credential("POPH_MATRIX_DEV_BASE_URL");
    let server_name = credential("POPH_MATRIX_DEV_SERVER_NAME");
    let token = credential("POPH_MATRIX_DEV_HARNESS_AS_TOKEN");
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
            Secret::new(token),
        )
        .expect("client configuration"),
    )
    .expect("client");
    let provisioner = Provisioner::of_config(client.clone(), MemoryPort::default(), &config)
        .expect("provisioner");

    let mark = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_secs();
    let peer = format!("5521{mark}");
    let givens = ConversationToRoom {
        org: OrgId::generate(),
        conversation: ConversationId::generate(),
        client: peer.clone(),
        client_name: Some(format!("Customer MX-43 {mark}")),
        agent: AgentId::generate(),
        agent_name: Some("Test Agent".to_owned()),
        channel: "whatsapp".to_owned(),
        department: None,
        closed: false,
        backfill_cutoff: None,
    };
    let ready = provisioner
        .provision(&givens)
        .await
        .expect("room created against the real Synapse");
    let room = ready.room_id.clone();
    let ids = poph_matrix::users::GhostIds::new("ph", server_name.clone()).expect("ids");
    let sender = ids.client(&peer).expect("client ghost");

    let pdf =
        b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog >>\nendobj\ntrailer\n<< /Root 1 0 R >>\n%%EOF\n"
            .to_vec();

    let mut events = Vec::new();
    for (name, mime, bytes) in [
        ("photo.png", "image/png", PNG.to_vec()),
        ("report.pdf", "application/pdf", pdf),
    ] {
        let decided_asset = asset::decide(&AttachmentForAsset {
            id: &format!("anx-mx43-{mark}-{name}"),
            name,
            mime,
            size_bytes: bytes.len() as u64,
            source: "whatsapp",
        })
        .expect("decide the media");
        let sent = asset::send(&client, &sender, &room, &decided_asset, &bytes)
            .await
            .unwrap_or_else(|error| {
                panic!("[{name}] the real Synapse refused the media ({error:?})")
            });
        let read = client
            .read_event(sender.user_id(), &room, &sent.event)
            .await
            .unwrap_or_else(|error| panic!("[{name}] the event is not in the room ({error:?})"));
        events.push((name, read));
    }

    for (name, event) in &events {
        assert_eq!(
            event["type"],
            serde_json::json!("m.room.message"),
            "[{name}] event kind"
        );
        assert_eq!(
            event["sender"],
            serde_json::json!(sender.user_id()),
            "[{name}] the client ghost signs it"
        );
        let content = &event["content"];
        let expected = if *name == "photo.png" {
            MSGTYPE_IMAGE
        } else {
            MSGTYPE_FILE
        };
        assert_eq!(content["msgtype"], serde_json::json!(expected), "[{name}]");
        assert_eq!(content["body"], serde_json::json!(name), "[{name}]");
        assert!(
            content["url"]
                .as_str()
                .is_some_and(|url| url.starts_with("mxc://")),
            "[{name}] mxc:// in the content: {}",
            content["url"]
        );
        assert!(
            content[ATTACHMENT_BLOCK]["id"].is_string(),
            "[{name}] attachment block with id: {}",
            content[ATTACHMENT_BLOCK]
        );
    }

    assert_eq!(
        events[0].1["content"]["msgtype"],
        serde_json::json!(MSGTYPE_IMAGE)
    );
    assert_eq!(
        events[1].1["content"]["msgtype"],
        serde_json::json!(MSGTYPE_FILE)
    );
    println!(
        "MX-43 in the real Synapse: image and PDF in room {room} by the ghost {}",
        sender.user_id()
    );
}

#[tokio::test]
#[ignore = "needs the MX-01 development Synapse up"]
async fn room_attachment_downloads_whole_through_matrix_client() {
    let base = credential("POPH_MATRIX_DEV_BASE_URL");
    let server_name = credential("POPH_MATRIX_DEV_SERVER_NAME");
    let token = credential("POPH_MATRIX_DEV_HARNESS_AS_TOKEN");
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
            Secret::new(token),
        )
        .expect("client configuration"),
    )
    .expect("client");
    let provisioner = Provisioner::of_config(client.clone(), MemoryPort::default(), &config)
        .expect("provisioner");

    let mark = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_secs();
    let peer = format!("5521{mark}");
    let givens = ConversationToRoom {
        org: OrgId::generate(),
        conversation: ConversationId::generate(),
        client: peer.clone(),
        client_name: Some(format!("Customer MX-44 {mark}")),
        agent: AgentId::generate(),
        agent_name: Some("Test Agent".to_owned()),
        channel: "whatsapp".to_owned(),
        department: None,
        closed: false,
        backfill_cutoff: None,
    };
    let ready = provisioner
        .provision(&givens)
        .await
        .expect("room created against the real Synapse");
    let ids = poph_matrix::users::GhostIds::new("ph", server_name.clone()).expect("ids");
    let sender = ids.agent(&givens.agent.to_string()).expect("agent ghost");

    let decided_asset = asset::decide(&AttachmentForAsset {
        id: &format!("anx-mx44-{mark}"),
        name: "photo.png",
        mime: "image/png",
        size_bytes: PNG.len() as u64,
        source: "whatsapp",
    })
    .expect("decide the media");
    let sent = asset::send(&client, &sender, &ready.room_id, &decided_asset, PNG)
        .await
        .expect("the real Synapse accepted the media in the room");
    let read = client
        .read_event(sender.user_id(), &ready.room_id, &sent.event)
        .await
        .expect("the event is in the room");
    let mxc = read["content"]["url"]
        .as_str()
        .expect("the event carries the mxc://")
        .to_owned();

    let human = format!("@attendant-mx44-{mark}:{server_name}");
    let refusal = client
        .download_asset(&human, &mxc, asset::ASSET_BYTES_LIMIT)
        .await
        .expect_err("the Application Service does not impersonate anyone outside the namespace");
    assert!(
        !refusal.transient(),
        "a namespace refusal is definitive: {refusal:?}"
    );
    match &refusal {
        AssetError::Call(CallError::Response {
            status: 403,
            errcode,
            ..
        }) => assert_eq!(errcode.as_deref(), Some("M_FORBIDDEN")),
        other => panic!("expected 403 M_FORBIDDEN on the human disguise, got {other:?}"),
    }

    let downloaded = client
        .download_asset(sender.user_id(), &mxc, asset::ASSET_BYTES_LIMIT)
        .await
        .unwrap_or_else(|error| panic!("the real Synapse did not deliver the media ({error:?})"));
    assert_eq!(
        downloaded, PNG,
        "the content downloads whole through the agent ghost"
    );

    let refused = client.download_asset(sender.user_id(), &mxc, 10).await;
    assert!(
        matches!(refused, Err(AssetError::Large { cap: 10, .. })),
        "above the cap the client refuses: {refused:?}"
    );

    assert!(matches!(
        client
            .download_asset(sender.user_id(), "https://example/x", 1024)
            .await,
        Err(AssetError::Address(_))
    ));

    println!(
        "MX-44 in the real Synapse: media from room {room} downloaded whole",
        room = ready.room_id
    );
}

const AUDIO_OGG: &[u8] = &[
    0x4f, 0x67, 0x67, 0x53, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x01, 0x00, 0x00, 0x00, 0x4f, 0x70, 0x75, 0x73, 0x48, 0x65, 0x61, 0x64, 0x01, 0x02, 0x38, 0x01,
    0x80, 0xbb, 0x00, 0x00,
];

const VIDEO_MP4: &[u8] = &[
    0x00, 0x00, 0x00, 0x18, 0x66, 0x74, 0x79, 0x70, 0x69, 0x73, 0x6f, 0x6d, 0x00, 0x00, 0x02, 0x00,
    0x69, 0x73, 0x6f, 0x6d, 0x69, 0x73, 0x6f, 0x32,
];

#[tokio::test]
#[ignore = "needs the MX-01 development Synapse up"]
async fn attendant_audio_and_video_upload_and_download_whole() {
    let base = credential("POPH_MATRIX_DEV_BASE_URL");
    let server_name = credential("POPH_MATRIX_DEV_SERVER_NAME");
    let token = credential("POPH_MATRIX_DEV_HARNESS_AS_TOKEN");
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
            Secret::new(token),
        )
        .expect("client configuration"),
    )
    .expect("client");
    let provisioner = Provisioner::of_config(client.clone(), MemoryPort::default(), &config)
        .expect("provisioner");

    let mark = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_secs();
    let peer = format!("5522{mark}");
    let givens = ConversationToRoom {
        org: OrgId::generate(),
        conversation: ConversationId::generate(),
        client: peer.clone(),
        client_name: Some(format!("Customer MX-48 {mark}")),
        agent: AgentId::generate(),
        agent_name: Some("Test Agent".to_owned()),
        channel: "whatsapp".to_owned(),
        department: None,
        closed: false,
        backfill_cutoff: None,
    };
    let ready = provisioner
        .provision(&givens)
        .await
        .expect("room created against the real Synapse");
    let ids = poph_matrix::users::GhostIds::new("ph", server_name.clone()).expect("ids");
    let sender = ids.agent(&givens.agent.to_string()).expect("agent ghost");

    for (event, name, mime, bytes) in [
        ("m.audio", "voice-message.ogg", "audio/ogg", AUDIO_OGG),
        ("m.video", "video.mp4", "video/mp4", VIDEO_MP4),
    ] {
        let mxc = client
            .send_asset(sender.user_id(), name, mime, bytes)
            .await
            .unwrap_or_else(|error| {
                panic!("[{name}] the real Synapse refused the upload ({error:?})")
            });
        let content = serde_json::json!({
            "msgtype": event,
            "body": name,
            "filename": name,
            "url": mxc,
            "info": { "mimetype": mime, "size": bytes.len() },
        });
        let published = client
            .send_event(
                sender.user_id(),
                &ready.room_id,
                "m.room.message",
                &format!("ph-mx48-{mark}-{name}"),
                &content,
            )
            .await
            .unwrap_or_else(|error| panic!("[{name}] the event was not published ({error:?})"));

        let downloaded = client
            .download_asset(
                sender.user_id(),
                &mxc,
                poph_matrix::asset::ASSET_BYTES_LIMIT,
            )
            .await
            .unwrap_or_else(|error| {
                panic!("[{name}] the real Synapse did not deliver the media ({error:?})")
            });
        assert_eq!(downloaded, bytes, "[{name}] the content downloads whole");

        let kind = poph_files::outbound::classify(&downloaded, name)
            .unwrap_or_else(|error| panic!("[{name}] the downloaded type was refused ({error:?})"));
        let expected_family = if event == "m.audio" {
            poph_files::OutboundFamily::Audio
        } else {
            poph_files::OutboundFamily::Video
        };
        assert_eq!(kind.family(), expected_family, "[{name}] content family");
        assert_eq!(kind.mime(), mime, "[{name}] content MIME");

        println!(
            "MX-48 in the real Synapse: {name} published as {published} in room {} and downloaded whole",
            ready.room_id
        );
    }
}
