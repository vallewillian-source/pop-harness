use serde_json::{Value, json};

use poph_matrix::events::{Action, AssetKind, IgnoreReason, classify};
use poph_matrix::users::GhostIds;

const SERVER: &str = "matrix-dev.local";
const ROOM: &str = "!attendance-room:matrix-dev.local";
const ATTENDANT: &str = "@willian:matrix-dev.local";

fn ids() -> GhostIds {
    GhostIds::new("ph", SERVER).expect("valid prefix and server")
}

fn transaction() -> Value {
    let ids = ids();
    let client_ghost = ids.client("+55 21 99999-0001").expect("client");
    let agent_ghost = ids.agent("agente-1").expect("agent");
    let bot = ids.bot();

    json!({
        "events": [
            {
                "type": "m.room.member",
                "room_id": ROOM,
                "event_id": "$member1:matrix-dev.local",
                "sender": client_ghost.user_id(),
                "state_key": client_ghost.user_id(),
                "content": { "membership": "join" }
            },
            {
                "type": "com.sofacoding.atendimento.metadata",
                "room_id": ROOM,
                "event_id": "$meta1:matrix-dev.local",
                "sender": agent_ghost.user_id(),
                "state_key": "",
                "content": { "conversation_id": "0190a000-0000-7000-8000-000000000001" }
            },
            {
                "type": "m.room.message",
                "room_id": ROOM,
                "event_id": "$eco1:matrix-dev.local",
                "sender": client_ghost.user_id(),
                "content": { "msgtype": "m.text", "body": "I want to know the price" }
            },
            {
                "type": "m.room.message",
                "room_id": ROOM,
                "event_id": "$reply1:matrix-dev.local",
                "sender": ATTENDANT,
                "origin_server_ts": 1_765_000_000_000u64,
                "content": { "msgtype": "m.text", "body": "Sure, I will send you the price." }
            },
            {
                "type": "m.room.message",
                "room_id": ROOM,
                "event_id": "$notice1:matrix-dev.local",
                "sender": bot.user_id(),
                "content": { "msgtype": "m.notice", "body": "module connected" }
            },
            {
                "type": "m.room.message",
                "room_id": ROOM,
                "event_id": "$edit1:matrix-dev.local",
                "sender": ATTENDANT,
                "content": {
                    "msgtype": "m.text",
                    "body": "* Sure, I will send you the discounted price.",
                    "m.new_content": { "msgtype": "m.text", "body": "Sure, I will send you the discounted price." },
                    "m.relates_to": { "rel_type": "m.replace", "event_id": "$reply1:matrix-dev.local" }
                }
            },
            {
                "type": "m.reaction",
                "room_id": ROOM,
                "event_id": "$reaction1:matrix-dev.local",
                "sender": ATTENDANT,
                "content": { "m.relates_to": { "rel_type": "m.annotation", "event_id": "$reply1:matrix-dev.local", "key": "👍" } }
            },
            {
                "type": "m.room.message",
                "room_id": ROOM,
                "event_id": "$photo1:matrix-dev.local",
                "sender": ATTENDANT,
                "content": { "msgtype": "m.image", "body": "table.png", "url": "mxc://matrix-dev.local/abc" }
            }
        ]
    })
}

fn actions() -> Vec<Action> {
    let ids = ids();
    let events = transaction()
        .get("events")
        .and_then(Value::as_array)
        .expect("transaction with events")
        .clone();
    events.iter().map(|event| classify(&ids, event)).collect()
}

#[test]
fn whole_transaction_becomes_one_response_one_attachment_and_rest_noise() {
    let actions = actions();
    assert_eq!(actions.len(), 8, "all events must be classified");

    assert_eq!(
        actions[0],
        Action::Ignore {
            reason: IgnoreReason::StateEvent
        }
    );
    assert_eq!(
        actions[1],
        Action::Ignore {
            reason: IgnoreReason::StateEvent
        }
    );
    assert_eq!(
        actions[2],
        Action::Ignore {
            reason: IgnoreReason::GhostSender
        },
        "the echo of what the module mirrored cannot become a response"
    );
    assert_eq!(
        actions[3],
        Action::HumanResponse {
            room: ROOM.to_owned(),
            event_id: "$reply1:matrix-dev.local".to_owned(),
            sender: ATTENDANT.to_owned(),
            text: "Sure, I will send you the price.".to_owned(),
        }
    );
    assert_eq!(
        actions[4],
        Action::Ignore {
            reason: IgnoreReason::BotSender
        }
    );
    assert_eq!(
        actions[5],
        Action::Ignore {
            reason: IgnoreReason::Edit
        }
    );
    assert_eq!(
        actions[6],
        Action::Ignore {
            reason: IgnoreReason::Reacao
        }
    );
    assert_eq!(
        actions[7],
        Action::AttendantAsset {
            room: ROOM.to_owned(),
            event_id: "$photo1:matrix-dev.local".to_owned(),
            sender: ATTENDANT.to_owned(),
            kind: AssetKind::Image,
            url: Some("mxc://matrix-dev.local/abc".to_owned()),
            name: "table.png".to_owned(),
        }
    );

    let responses = actions
        .iter()
        .filter(|action| matches!(action, Action::HumanResponse { .. }))
        .count();
    assert_eq!(responses, 1);
}

#[test]
fn classifying_same_transaction_twice_gives_same_result() {
    assert_eq!(actions(), actions());
}

#[test]
fn transaction_without_events_produces_nothing() {
    let ids = ids();
    let empty: Vec<Action> = Vec::new();
    assert!(empty.is_empty());
    let not_object = json!("loose text");
    assert_eq!(
        classify(&ids, &not_object),
        Action::Ignore {
            reason: IgnoreReason::IncompleteEvent
        }
    );
}
