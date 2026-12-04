use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use poph_agent::actors::{ActorOptions, Actors, BoxFuture, Processor, Task};
use poph_agent::config_hot::{ConfigHot, HotConfigOptions};
use poph_agent::context::{build, estimate_tokens};
use poph_agent::limits::{LimitOptions, Limiter};
use poph_agent::metrics::MetricsMemory;
use poph_store::{Direction, Message, NewAgent, NewConversation, NewMessage, NewOrg, Role, Store};
use poph_types::{AgentId, ConversationId, MessageId, OrgId};

struct Scenario {
    folder: PathBuf,
    store: Arc<Store>,
    org: OrgId,
    agent: AgentId,
    conversation: ConversationId,
}

impl Scenario {
    fn new(label: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("poph-hr11-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).expect("cria a pasta do teste");
        let store = Arc::new(
            Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
                .expect("abre o banco"),
        );
        let org = store
            .orgs()
            .create(NewOrg {
                name: "Org HR-11".to_owned(),
                slug: format!("org-hr11-{label}"),
                config_json: String::new(),
            })
            .expect("cria a org")
            .id;
        Self {
            folder,
            store,
            org,
            agent: AgentId::generate(),
            conversation: ConversationId::generate(),
        }
    }

    fn create_agent(&mut self, slug: &str) -> AgentId {
        let agent = self
            .store
            .agents()
            .create(
                self.org,
                NewAgent {
                    name: format!("Agente {slug}"),
                    slug: slug.to_owned(),
                    ..NewAgent::default()
                },
            )
            .expect("cria o agente");
        self.agent = agent.id;
        self.open_conversation();
        agent.id
    }

    fn open_conversation(&mut self) {
        let conversation = self
            .store
            .conversations()
            .create(
                self.org,
                NewConversation {
                    agent_id: self.agent,
                    integration_id: None,
                    channel: "cli".to_owned(),
                    external_peer: None,
                    target_department: None,
                },
            )
            .expect("abre a conversa");
        self.conversation = conversation.id;
    }

    fn texts(&self) -> Vec<String> {
        self.store
            .messages()
            .list(
                self.org,
                self.conversation,
                poph_store::Page::with_limit(200),
            )
            .expect("lista as mensagens")
            .into_iter()
            .map(|message| message.text)
            .collect()
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

#[derive(Default)]
struct DataSerialization {
    executing: AtomicUsize,
    maximum: AtomicUsize,
    order: Mutex<Vec<MessageId>>,
    delay: Duration,
}

struct Serializador {
    data: Arc<DataSerialization>,
}

impl Processor for Serializador {
    fn process(&self, task: Task) -> BoxFuture {
        let data = Arc::clone(&self.data);
        Box::pin(async move {
            let current = data.executing.fetch_add(1, Ordering::SeqCst) + 1;
            data.maximum.fetch_max(current, Ordering::SeqCst);
            data.order
                .lock()
                .expect("without poison")
                .push(task.message);
            tokio::time::sleep(data.delay).await;
            data.executing.fetch_sub(1, Ordering::SeqCst);
            Ok(())
        })
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_events_same_conversation_never_run_parallel() {
    let scenario = Scenario::new("serializacao");
    let data = Arc::new(DataSerialization {
        delay: Duration::from_millis(15),
        ..DataSerialization::default()
    });
    let actors = Actors::new(
        Arc::new(Serializador {
            data: Arc::clone(&data),
        }),
        ActorOptions {
            ociosidade: Duration::from_secs(30),
            queue_by_conversation: 32,
            max_actors: 16,
        },
        MetricsMemory::own(),
    );
    let sent: Vec<MessageId> = (0..8).map(|_| MessageId::generate()).collect();
    for message in &sent {
        actors
            .send(Task {
                org: scenario.org,
                conversation: scenario.conversation,
                message: *message,
                entry: None,
            })
            .expect("enfileira");
    }
    assert!(
        actors.wait_queues_empty(Duration::from_secs(10)).await,
        "as filas deviam esvaziar"
    );
    assert_eq!(
        data.maximum.load(Ordering::SeqCst),
        1,
        "there can never be two turns in the same conversation"
    );
    assert_eq!(*data.order.lock().expect("without poison"), sent);
    assert_eq!(actors.actors_live(), 1);
}

struct EcoCounter {
    store: Arc<Store>,
    org: OrgId,
    conversation: ConversationId,
    acordadas: Arc<AtomicUsize>,
    arrived: Arc<AtomicUsize>,
}

impl Processor for EcoCounter {
    fn process(&self, _task: Task) -> BoxFuture {
        let store = Arc::clone(&self.store);
        let org = self.org;
        let conversation = self.conversation;
        let arrived = Arc::clone(&self.arrived);
        Box::pin(async move {
            let number = arrived.fetch_add(1, Ordering::SeqCst) + 1;
            store
                .messages()
                .write(
                    org,
                    NewMessage {
                        conversation_id: conversation,
                        direction: Direction::Outbound,
                        role: Role::Assistant,
                        text: format!("eco {number}"),
                        attachments_json: String::new(),
                        external_id: None,
                        turn_id: None,
                        origin: poph_store::Origin::Agent,
                        author_name: None,
                    },
                )
                .expect("grava a resposta");
            Ok(())
        })
    }

    fn to_acordar(&self, _org: OrgId, _conversation: ConversationId) -> BoxFuture {
        let acordadas = Arc::clone(&self.acordadas);
        let store = Arc::clone(&self.store);
        let org = self.org;
        let conversation = self.conversation;
        Box::pin(async move {
            store
                .messages()
                .last_set(org, conversation, 10)
                .expect("reads the history on waking");
            acordadas.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn conversation_idle_evicted_reloaded_without_lose_message() {
    let mut scenario = Scenario::new("despejo");
    scenario.create_agent("despejo");
    let acordadas = Arc::new(AtomicUsize::new(0));
    let arrived = Arc::new(AtomicUsize::new(0));
    let actors = Actors::new(
        Arc::new(EcoCounter {
            store: Arc::clone(&scenario.store),
            org: scenario.org,
            conversation: scenario.conversation,
            acordadas: Arc::clone(&acordadas),
            arrived: Arc::clone(&arrived),
        }),
        ActorOptions {
            ociosidade: Duration::from_millis(80),
            queue_by_conversation: 32,
            max_actors: 16,
        },
        MetricsMemory::own(),
    );

    for _ in 0..5 {
        actors
            .send(Task {
                org: scenario.org,
                conversation: scenario.conversation,
                message: MessageId::generate(),
                entry: None,
            })
            .expect("enfileira");
    }
    assert!(actors.wait_queues_empty(Duration::from_secs(5)).await);
    assert_eq!(actors.actors_live(), 1);

    assert!(
        actors.wait_despejo(Duration::from_secs(5)).await,
        "o ator ocioso devia ser despejado"
    );
    assert_eq!(acordadas.load(Ordering::SeqCst), 1, "woke up once");

    for _ in 0..3 {
        actors
            .send(Task {
                org: scenario.org,
                conversation: scenario.conversation,
                message: MessageId::generate(),
                entry: None,
            })
            .expect("enfileira depois do despejo");
    }
    assert!(actors.wait_queues_empty(Duration::from_secs(5)).await);
    assert_eq!(acordadas.load(Ordering::SeqCst), 2, "recarregou do banco");

    let texts = scenario.texts();
    let expected: Vec<String> = (1..=8).map(|number| format!("eco {number}")).collect();
    assert_eq!(texts, expected, "no message may be missing or change order");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn change_version_invalid_cache() {
    let mut scenario = Scenario::new("cache");
    let agent = scenario.create_agent("cache");
    scenario
        .store
        .instructions()
        .save(
            scenario.org,
            agent,
            0,
            r#"{"identity":{"name":"Bia"}}"#,
            "v1 do prompt",
            true,
        )
        .expect("writes the instructions");

    let metrics = MetricsMemory::own();
    let cache = ConfigHot::new(
        Arc::clone(&scenario.store),
        HotConfigOptions::default(),
        metrics.clone(),
    );

    let first = cache.load_verify(scenario.org, agent).expect("carrega");
    assert_eq!(first.markdown, "v1 do prompt");
    assert_eq!(first.version(), 1);
    assert_eq!(metrics.config_errors.value(), 1);

    let second_one = cache
        .load_verify(scenario.org, agent)
        .expect("carrega do cache");
    assert_eq!(second_one.markdown, "v1 do prompt");
    assert_eq!(metrics.config_hits.value(), 1);

    let instructions = scenario
        .store
        .instructions()
        .get(scenario.org, agent)
        .expect("reads the instructions");
    scenario
        .store
        .instructions()
        .save(
            scenario.org,
            agent,
            instructions.version,
            r#"{"identity":{"name":"Bia v2"}}"#,
            "v2 do prompt",
            true,
        )
        .expect("rewrites the instructions");

    let third = cache.load_verify(scenario.org, agent).expect("recarrega");
    assert_eq!(third.markdown, "v2 do prompt");
    assert_eq!(metrics.config_invalidadas.value(), 1);

    let current = scenario
        .store
        .agents()
        .get(scenario.org, agent)
        .expect("reads the agent");
    scenario
        .store
        .agents()
        .update(
            scenario.org,
            agent,
            current.version,
            poph_store::AgentChange {
                name: Some("Bia Editada".to_owned()),
                ..poph_store::AgentChange::default()
            },
        )
        .expect("edita o agente");
    let quarta = cache
        .load_verify(scenario.org, agent)
        .expect("recarrega de novo");
    assert_eq!(quarta.agent.name, "Bia Editada");
    assert_eq!(quarta.markdown, "v2 do prompt");

    let other_org = scenario
        .store
        .orgs()
        .create(NewOrg {
            name: "Other".to_owned(),
            slug: "other-org".to_owned(),
            config_json: String::new(),
        })
        .expect("creates the other org")
        .id;
    assert!(
        cache.load_verify(other_org, agent).is_err(),
        "the agent does not exist in the other org"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn org_saturated_not_delays_other_org() {
    let limiter = Limiter::new(
        LimitOptions {
            turns_global: 16,
            turns_by_org: 1,
            turns_by_agent: 0,
            calls_by_provider: 4,
            cap_by_provider: Default::default(),
            rate_per_org_per_minute: 0,
        },
        MetricsMemory::own(),
    );
    let org_a = OrgId::generate();
    let org_b = OrgId::generate();
    let agent = AgentId::generate();

    let slot = limiter
        .acquire_turn(org_a, agent, Duration::from_millis(200))
        .await
        .expect("org A pega a vaga");
    let safe = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(400)).await;
        drop(slot);
    });

    tokio::time::sleep(Duration::from_millis(30)).await;
    let beginning = Instant::now();
    let slot_b = limiter
        .acquire_turn(org_b, agent, Duration::from_secs(2))
        .await
        .expect("org B pega a vaga");
    let waited = beginning.elapsed();
    drop(slot_b);
    safe.await.expect("tarefa de apoio");
    assert!(
        waited < Duration::from_millis(150),
        "org B waited {waited:?}: the saturation of org A leaked to it"
    );

    let first = limiter
        .acquire_turn(org_a, agent, Duration::from_millis(50))
        .await
        .expect("org A pega a primeira vaga");
    let second_one = limiter
        .acquire_turn(org_a, agent, Duration::from_millis(50))
        .await;
    assert!(
        second_one.is_err(),
        "org A cannot have two slots with limit 1"
    );
    drop(first);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn quota_by_minute_org_consumed_refused() {
    let limiter = Limiter::new(
        LimitOptions {
            rate_per_org_per_minute: 2,
            ..LimitOptions::default()
        },
        MetricsMemory::own(),
    );
    let org = OrgId::generate();
    limiter.consumir_cota(org).expect("1ª mensagem");
    limiter.consumir_cota(org).expect("2ª mensagem");
    let third = limiter.consumir_cota(org);
    assert!(third.is_err(), "a cota da org devia ter acabado");
    assert!(third.expect_err("erro de cota").eh_transient());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cache_respects_cap_memory_with_ten_thousand_agents() {
    let mut scenario = Scenario::new("teto");
    scenario.create_agent("teto-0");
    let cap = 1024 * 1024;
    let cache = ConfigHot::new(
        Arc::clone(&scenario.store),
        HotConfigOptions {
            validity: Duration::from_secs(600),
            cap_bytes: cap,
        },
        MetricsMemory::own(),
    );

    let mut created = 0u64;
    let mut last = AgentId::generate();
    for index in 0..10_000u32 {
        let agent = scenario
            .store
            .agents()
            .create(
                scenario.org,
                NewAgent {
                    name: format!("Agente de carga {index}"),
                    slug: format!("carga-{index}"),
                    description: "synthetic config to measure the cache cap".repeat(4),
                    ..NewAgent::default()
                },
            )
            .expect("cria o agente da carga");
        cache.load(scenario.org, agent.id).expect("carrega");
        last = agent.id;
        created += 1;
    }
    cache.synchronise();
    assert_eq!(created, 10_000);
    assert!(
        cache.bytes() <= cap,
        "o cache passou do teto: {} bytes > {cap}",
        cache.bytes()
    );
    assert!(
        cache.size() < 10_000,
        "the cache kept everything ({} entries): the cap was not applied",
        cache.size()
    );
    assert!(cache.load(scenario.org, last).is_ok());
}

fn message(text: &str) -> Message {
    Message {
        id: MessageId::generate(),
        org_id: OrgId::generate(),
        conversation_id: ConversationId::generate(),
        direction: Direction::Inbound,
        role: Role::User,
        origin: poph_store::Origin::Agent,
        author_name: None,
        text: text.to_owned(),
        attachments_json: String::new(),
        external_id: None,
        turn_id: None,
        created_at: 0,
    }
}

#[test]
fn window_respects_budget_keeps_recent() {
    let messages: Vec<Message> = (1..=10)
        .map(|index| message(&format!("{index:02}-{}", "x".repeat(397))))
        .collect();
    let last_text = messages.last().expect("tem mensagens").text.clone();

    let window = build(messages, 300, 0);
    assert_eq!(window.messages.len(), 2);
    assert_eq!(window.discarded, 8);
    assert_eq!(window.messages.last().expect("last").text, last_text);
    assert!(window.tokens_estimate <= 300, "blew the budget");
    assert!(!window.last_truncate);
}

#[test]
fn window_respects_cap_quantity_messages() {
    let messages: Vec<Message> = (0..5).map(|_| message("curta")).collect();
    let window = build(messages, 10_000, 2);
    assert_eq!(window.messages.len(), 2);
    assert_eq!(window.discarded, 3);
}

#[test]
fn message_single_bigger_budget_cut() {
    let messages = vec![message(&"a".repeat(1000))];
    let window = build(messages, 50, 0);
    assert_eq!(window.messages.len(), 1);
    assert!(window.last_truncate);
    assert!(window.tokens_estimate <= 50);
    assert!(window.messages[0].text.ends_with('…'));
    assert!(estimate_tokens(&window.messages[0].text) <= 50);
}

#[test]
fn window_empty_not_breaks() {
    let window = build(Vec::new(), 100, 10);
    assert!(window.messages.is_empty());
    assert_eq!(window.discarded, 0);
    assert_eq!(window.tokens_estimate, 0);
}

struct NoCost;

impl Processor for NoCost {
    fn process(&self, _task: Task) -> BoxFuture {
        Box::pin(async { Ok(()) })
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "measures the cost; run with --ignored --nocapture"]
async fn cost_by_event_by_read_cache() {
    const EVENTS: usize = 8_000;
    let scenario = Scenario::new("custo");
    let actors = Actors::new(
        Arc::new(NoCost),
        ActorOptions {
            ociosidade: Duration::from_secs(60),
            queue_by_conversation: EVENTS,
            max_actors: 8,
        },
        MetricsMemory::own(),
    );
    let beginning = Instant::now();
    for _ in 0..EVENTS {
        actors
            .send(Task {
                org: scenario.org,
                conversation: scenario.conversation,
                message: MessageId::generate(),
                entry: None,
            })
            .expect("enfileira");
    }
    let enqueue = beginning.elapsed();
    assert!(actors.wait_queues_empty(Duration::from_secs(60)).await);
    let total = beginning.elapsed();
    println!(
        "actor: {EVENTS} events; enqueue {:.3} µs/event; full loop {:.3} µs/event",
        enqueue.as_secs_f64() * 1e6 / EVENTS as f64,
        total.as_secs_f64() * 1e6 / EVENTS as f64
    );

    let mut scenario_cache = Scenario::new("custo-cache");
    let agent = scenario_cache.create_agent("cache");
    let cache = ConfigHot::new(
        Arc::clone(&scenario_cache.store),
        HotConfigOptions::default(),
        MetricsMemory::own(),
    );
    cache.load(scenario_cache.org, agent).expect("aquecer");
    let reads = 50_000;
    let beginning = Instant::now();
    for _ in 0..reads {
        cache
            .load(scenario_cache.org, agent)
            .expect("leitura quente");
    }
    let by_read = beginning.elapsed().as_secs_f64() * 1e6 / reads as f64;
    println!("cache de config quente: {by_read:.3} µs por leitura (acerto)");
}
