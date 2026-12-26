mod common;

use std::path::PathBuf;

use common::Scenario;
use poph_agent::queue_integration::SendByChannel;
use poph_store::{NewOutboxItem, OutboxState};
use poph_types::{OutboxId, SendText, TurnId};

fn plugin_binary() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_plugin-eco"))
}

#[tokio::test(flavor = "multi_thread")]
async fn text_goes_out_through_the_plugin_and_comes_back_inverted_through_the_inbox() {
    let scenario = Scenario::new("conversation", &plugin_binary(), Some("5511999999999")).await;

    let turn = TurnId::generate();
    let item = scenario.enqueue_text(turn, "hello, world");
    assert_eq!(scenario.item_state(item.id), OutboxState::Pending);

    let transport = scenario.transport();
    let report = scenario
        .flow
        .send_pending(scenario.org, &transport)
        .await
        .expect("send the pending item");
    assert_eq!(report.sent, 1, "{report:?}");
    assert_eq!(scenario.item_state(item.id), OutboxState::Sent);

    scenario
        .wait_until("the event arrives in the inbox", || {
            scenario.inbox.counters().stored >= 1
        })
        .await;
    let messages = scenario.messages();
    assert_eq!(messages.len(), 1, "{messages:#?}");
    assert_eq!(messages[0].text, "dlrow ,olleh");
    assert_eq!(messages[0].direction.as_text(), "in");
    assert_eq!(
        messages[0].external_id.as_deref(),
        Some(&*format!("eco-{turn}:0"))
    );

    scenario
        .channel
        .send_text(SendText {
            idempotency: format!("{turn}:0"),
            peer: "5511999999999".to_owned(),
            text: "hello, world".to_owned(),
            reply: None,
        })
        .await
        .expect("the plugin accepts the repetition");
    scenario
        .wait_until("the repetition is discarded", || {
            scenario.inbox.counters().duplicated >= 1
        })
        .await;

    let counters = scenario.inbox.counters();
    assert_eq!(counters.stored, 1, "{counters:?}");
    assert_eq!(counters.duplicated, 1, "{counters:?}");
    assert_eq!(counters.failures, 0, "{counters:?}");
    assert_eq!(
        scenario.messages().len(),
        1,
        "the conversation cannot gain a repetition"
    );

    let health = scenario.channel.health().await.expect("check the health");
    assert!(health.ok, "{health:?}");
    assert_eq!(
        scenario
            .store
            .outbox()
            .count_by_state(scenario.org, OutboxState::Pending)
            .expect("count the pending items"),
        0
    );

    scenario.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn library_file_becomes_a_send_command() {
    let scenario = Scenario::new("file", &plugin_binary(), Some("5511999999999")).await;

    let turn = TurnId::generate();
    let sha256 = "b".repeat(64);
    let item = scenario
        .store
        .outbox()
        .enqueue(
            scenario.org,
            NewOutboxItem {
                conversation_id: scenario.conversation_id(),
                turn_id: turn,
                seq: 4,
                kind: "file".to_owned(),
                content_json: serde_json::json!({
                    "blob_ref": format!("{}/{sha256}", scenario.org),
                    "file_id": "01a1f6a5-cd9b-7000-8000-000000000000",
                    "name": "manual.pdf",
                    "mime": "application/pdf",
                    "size_bytes": 1234,
                    "sha256": sha256,
                })
                .to_string(),
            },
        )
        .expect("enqueue the file")
        .1;

    let transport = scenario.transport();
    scenario
        .flow
        .send_pending(scenario.org, &transport)
        .await
        .expect("send the file");
    assert_eq!(scenario.item_state(item.id), OutboxState::Sent);

    assert_eq!(scenario.inbox.counters().stored, 0);
    assert!(scenario.messages().is_empty());

    scenario.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn conversation_without_a_contact_fails_without_blocking_the_queue() {
    let scenario = Scenario::new("without-peer", &plugin_binary(), None).await;

    let item = scenario.enqueue_text(TurnId::generate(), "hi");
    let transport = scenario.transport();
    let report = scenario
        .flow
        .send_pending(scenario.org, &transport)
        .await
        .expect("the cycle ends");

    assert_eq!(report.failed, 1, "{report:?}");
    let stored = scenario
        .store
        .outbox()
        .get(scenario.org, item.id)
        .expect("read the item");
    assert_eq!(stored.state, OutboxState::Failed);
    let reason = stored.last_error.unwrap_or_default();
    assert!(reason.contains("peer"), "{reason}");

    assert_eq!(scenario.inbox.counters().stored, 0);
    assert_eq!(scenario.supervisor.counters().commands, 0);

    scenario.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn agent_without_a_contact_uses_the_one_from_the_event() {
    let scenario = Scenario::new("two-contacts", &plugin_binary(), Some("5511911111111")).await;

    scenario
        .channel
        .send_text(SendText {
            idempotency: "turn-a:0".to_owned(),
            peer: "5511911111111".to_owned(),
            text: "abc".to_owned(),
            reply: None,
        })
        .await
        .expect("send to the contact of the conversation");
    scenario
        .wait_until("store the first contact", || {
            scenario.inbox.counters().stored >= 1
        })
        .await;

    scenario
        .channel
        .send_text(SendText {
            idempotency: "turn-b:0".to_owned(),
            peer: "5511922222222".to_owned(),
            text: "xyz".to_owned(),
            reply: None,
        })
        .await
        .expect("send to another contact");
    scenario
        .wait_until("store the second contact", || {
            scenario.inbox.counters().stored >= 2
        })
        .await;

    let from_the_first = scenario.messages();
    assert_eq!(from_the_first.len(), 1);
    assert_eq!(from_the_first[0].text, "cba");

    let conversations = scenario
        .store
        .conversations()
        .list(scenario.org, None, poph_store::Page::with_limit(10))
        .expect("list the conversations");
    assert_eq!(
        conversations.len(),
        2,
        "each contact has its own conversation"
    );

    scenario.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn transport_rejects_item_of_unknown_type_without_calling_the_plugin() {
    let scenario = Scenario::new("strange-type", &plugin_binary(), Some("5511999999999")).await;

    let item = scenario
        .store
        .outbox()
        .enqueue(
            scenario.org,
            NewOutboxItem {
                conversation_id: scenario.conversation_id(),
                turn_id: TurnId::generate(),
                seq: 1,
                kind: "text".to_owned(),
                content_json: serde_json::json!({"other": 1}).to_string(),
            },
        )
        .expect("enqueue")
        .1;

    let transport: SendByChannel = scenario.transport();
    let report = scenario
        .flow
        .send_pending(scenario.org, &transport)
        .await
        .expect("the cycle ends");
    assert_eq!(report.failed, 1, "{report:?}");
    let stored: OutboxId = item.id;
    assert_eq!(
        scenario.item_state(stored),
        OutboxState::Failed,
        "payload without `texto` is definitive"
    );

    scenario.shutdown().await;
}
