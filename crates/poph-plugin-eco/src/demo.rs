use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use poph_agent::actors::{ActorOptions, Actors, BoxFuture, Processor, Task};
use poph_agent::entry_output::{Flow, FlowOptions};
use poph_agent::metrics::MetricsMemory;
use poph_agent::queue_integration::{ConversationChannel, InboxChannel, SendByChannel};
use poph_plugins::{PluginOptions, Supervisor};
use poph_store::{NewAgent, NewConversation, NewOrg, NewOutboxItem, OutboxState, Page, Store};
use poph_types::{EventSink, Integration, IntegrationId, SendText, TurnId};

struct NoTurn;

impl Processor for NoTurn {
    fn process(&self, _task: Task) -> BoxFuture {
        Box::pin(async { Ok(()) })
    }
}

#[tokio::main(flavor = "multi_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let directory = match std::env::args().nth(1) {
        Some(path) => PathBuf::from(path),
        None => std::env::temp_dir().join(format!("poph-eco-demo-{}", std::process::id())),
    };
    let temporary = std::env::args().nth(1).is_none();
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory)?;

    let program = echo_program()?;
    println!("0. example plugin: {}", program.display());

    let store = Arc::new(Store::open_at(
        &directory.join("harness.db"),
        &directory.join("rag.db"),
    )?);
    let org = store
        .orgs()
        .create(NewOrg {
            name: "Example org".to_owned(),
            slug: "example-org".to_owned(),
            config_json: String::new(),
        })?
        .id;
    let agent = store
        .agents()
        .create(
            org,
            NewAgent {
                name: "Echo agent".to_owned(),
                slug: "echo-agent".to_owned(),
                ..NewAgent::default()
            },
        )?
        .id;
    let conversation = store.conversations().create(
        org,
        NewConversation {
            agent_id: agent,
            integration_id: None,
            channel: "eco".to_owned(),
            external_peer: Some("5511999999999".to_owned()),
            target_department: None,
        },
    )?;
    println!(
        "1. conversation opened with contact {} (echo channel)",
        conversation.external_peer.as_deref().unwrap_or("-")
    );

    let actors = Actors::new(
        Arc::new(NoTurn),
        ActorOptions::default(),
        MetricsMemory::own(),
    );
    let flow = Flow::new(Arc::clone(&store), actors, FlowOptions::default());

    let resolver = Arc::new(ConversationChannel::new(
        Arc::clone(&store),
        agent,
        "eco",
        None,
    ));
    let inbox = InboxChannel::start(flow.clone(), org, resolver);

    let integration = IntegrationId::generate();
    let options = PluginOptions::new(&program, integration, org).with_kind("eco");
    let supervisor = Supervisor::start(options, Arc::clone(&inbox) as Arc<dyn EventSink>).await?;
    let manifest = supervisor.manifest().expect("handshake manifest");
    println!(
        "2. supervisor ready: {} v{} (kind={}, protocol={})",
        manifest.name, manifest.version, manifest.kind, manifest.protocol
    );
    let channel: Arc<dyn Integration> = Arc::new(supervisor.clone());

    let turn = TurnId::generate();
    let enqueued = store.outbox().enqueue(
        org,
        NewOutboxItem {
            conversation_id: conversation.id,
            turn_id: turn,
            seq: 0,
            kind: "text".to_owned(),
            content_json: serde_json::json!({"text": "hello, world"}).to_string(),
        },
    )?;
    println!(
        "3. item in the outbox queue: `hello, world` (state {:?})",
        enqueued.1.state
    );

    let transport = SendByChannel::new(Arc::clone(&store), Arc::clone(&channel));
    let report = flow.send_pending(org, &transport).await?;
    let item = store.outbox().get(org, enqueued.1.id)?;
    println!(
        "4. send through the plugin: sent={} failed={} → state {:?}",
        report.sent, report.failed, item.state
    );

    wait_until(|| inbox.counters().stored >= 1).await?;
    let messages = store
        .messages()
        .list(org, conversation.id, Page::with_limit(10))?;
    for message in &messages {
        println!(
            "5. inbox → message ({}/{}): {:?}",
            message.direction.as_text(),
            message.role.as_text(),
            message.text
        );
    }

    channel
        .send_text(SendText {
            idempotency: format!("{turn}:0"),
            peer: "5511999999999".to_owned(),
            text: "hello, world".to_owned(),
            reply: None,
        })
        .await?;
    wait_until(|| inbox.counters().duplicated >= 1).await?;
    let counters = inbox.counters();
    println!(
        "6. redelivery of the same command: stored={} duplicated={} (nothing duplicated in the conversation)",
        counters.stored, counters.duplicated
    );
    let messages = store
        .messages()
        .list(org, conversation.id, Page::with_limit(10))?;
    println!(
        "7. messages in the conversation at the end: {}",
        messages.len()
    );

    let health = channel.health().await?;
    println!(
        "8. channel health: ok={} ({})",
        health.ok,
        health.detail.unwrap_or_default()
    );
    println!(
        "9. outbox at the end: pending={} sent={}",
        store.outbox().count_by_state(org, OutboxState::Pending)?,
        store.outbox().count_by_state(org, OutboxState::Sent)?
    );

    supervisor.shutdown().await;
    drop(inbox);
    if temporary {
        let _ = std::fs::remove_dir_all(&directory);
    }
    Ok(())
}

fn echo_program() -> Result<PathBuf, Box<dyn std::error::Error>> {
    let current = std::env::current_exe()?;
    let name = if cfg!(windows) {
        "plugin-eco.exe"
    } else {
        "plugin-eco"
    };
    let mut directory = current.parent();
    for _ in 0..3 {
        let Some(here) = directory else { break };
        let path = here.join(name);
        if path.exists() {
            return Ok(path);
        }
        directory = here.parent();
    }
    Err(format!(
        "could not find `{}` near {}: run `cargo build -p poph-plugin-eco --bins`",
        name,
        current.display()
    )
    .into())
}

async fn wait_until(condition: impl Fn() -> bool) -> Result<(), Box<dyn std::error::Error>> {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if condition() {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    Err("the condition did not become true within 5 s".into())
}
