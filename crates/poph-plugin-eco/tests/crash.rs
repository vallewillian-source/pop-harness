mod common;

use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use common::{Scenario, temporary_dir};
use poph_agent::queue_integration::SendByChannel;
use poph_types::IntegrationState;
use poph_types::TurnId;

fn plugin_binary() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_plugin-eco"))
}

struct Cleanup(PathBuf);

impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn unique_copy() -> (Cleanup, PathBuf, String) {
    let directory = temporary_dir("crash-bin");
    let name = format!("plugin-eco-{}-{}", std::process::id(), now_ms());
    let destination = directory.join(&name);
    std::fs::copy(plugin_binary(), &destination).expect("copy the plugin binary");
    (Cleanup(directory), destination, name)
}

fn now_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis())
        .unwrap_or(0)
}

fn kill(name: &str) -> bool {
    let output = Command::new("pkill")
        .args(["-9", "-f", name])
        .output()
        .expect("run pkill");
    output.status.success()
}

#[tokio::test(flavor = "multi_thread")]
async fn kill_9_on_the_plugin_does_not_drop_the_supervisor_and_the_message_comes_back() {
    let (_cleanup, program, name) = unique_copy();
    let scenario = Scenario::new("crash", &program, Some("5511999999999")).await;
    let transport: SendByChannel = scenario.transport();

    scenario.enqueue_text(TurnId::generate(), "before");
    let report = scenario
        .flow
        .send_pending(scenario.org, &transport)
        .await
        .expect("send the first text");
    assert_eq!(report.sent, 1, "{report:?}");
    scenario
        .wait_until("the first message arrives", || {
            scenario.inbox.counters().stored >= 1
        })
        .await;

    let mut killed = false;
    for _ in 0..50 {
        if kill(&name) {
            killed = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(killed, "did not find the plugin process to kill");

    let turn = TurnId::generate();
    let item = scenario.enqueue_text(turn, "after the crash");
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut attempts = 0;
    loop {
        attempts += 1;
        scenario
            .flow
            .send_pending(scenario.org, &transport)
            .await
            .expect("the send cycle ends even with the plugin falling");
        if scenario.item_state(item.id) == poph_store::OutboxState::Sent {
            break;
        }
        assert!(
            !scenario.supervisor.state().is_closed(),
            "the supervisor cannot give up on the plugin: {:?}",
            scenario.supervisor.state()
        );
        assert!(
            Instant::now() < deadline,
            "the item was not delivered after the crash (state {:?}, attempts {attempts})",
            scenario.item_state(item.id)
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    scenario
        .wait_until("the plugin becomes ready again", || {
            scenario.supervisor.state() == IntegrationState::Ready
        })
        .await;
    let counters = scenario.supervisor.counters();
    assert!(
        counters.restarts >= 1,
        "expected at least one restart: {counters:?}"
    );

    scenario
        .wait_until("the second message arrives", || {
            scenario.inbox.counters().stored >= 2
        })
        .await;
    let messages = scenario.messages();
    assert_eq!(messages.len(), 2, "{messages:#?}");
    assert_eq!(messages[0].texto, "erofeb");
    assert_eq!(messages[1].texto, "hsarc eht retfa");
    assert_eq!(scenario.inbox.counters().duplicated, 0);

    let health = scenario.channel.health().await.expect("check the health");
    assert!(health.ok, "{health:?}");

    scenario.shutdown().await;
}
