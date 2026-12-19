use std::collections::BTreeSet;
use std::fs;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

use poph_store::{
    EVENT_TURN_FINISHED, EVENT_TURN_STARTED, NewAgent, NewConversation, NewOrg, OrgEvent, Store,
    TurnFinalization, TurnState,
};
use poph_types::{AgentId, ConversationId, OrgId, TurnId};
use serde_json::Value;

struct Scenario {
    store: Option<Store>,
    now: Arc<AtomicI64>,
}

impl Scenario {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!(
            "poph-turn-events-{label}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("creates the test folder");
        let now = Arc::new(AtomicI64::new(1_700_000_000_000));
        let tick = now.clone();
        let store = Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
            .expect("opens the database")
            .with_clock(Arc::new(move || tick.load(Ordering::SeqCst)));
        Self {
            store: Some(store),
            now,
        }
    }

    fn store(&self) -> &Store {
        self.store.as_ref().expect("live store")
    }

    fn advance(&self) {
        self.now.fetch_add(1_000, Ordering::SeqCst);
    }

    fn org(&self, slug: &str) -> OrgId {
        self.store()
            .orgs()
            .create(NewOrg {
                name: format!("Org {slug}"),
                slug: slug.to_owned(),
                config_json: "{}".to_owned(),
            })
            .expect("creates the org")
            .id
    }

    fn agent(&self, org: OrgId, slug: &str) -> AgentId {
        self.store()
            .agents()
            .create(
                org,
                NewAgent {
                    name: "Bia".to_owned(),
                    slug: slug.to_owned(),
                    ..NewAgent::default()
                },
            )
            .expect("creates the agent")
            .id
    }

    fn conversation(&self, org: OrgId, agent: AgentId) -> ConversationId {
        self.store()
            .conversations()
            .create(
                org,
                NewConversation {
                    agent_id: agent,
                    integration_id: None,
                    channel: "cli".to_owned(),
                    external_peer: None,
                    target_department: None,
                },
            )
            .expect("creates the conversation")
            .id
    }

    fn events(&self, org: OrgId) -> Vec<OrgEvent> {
        self.store()
            .org_events()
            .list_since(org, None, 1_000)
            .expect("lists the org events")
    }
}

fn payload(event: &OrgEvent) -> Value {
    serde_json::from_str(&event.payload).expect("event payload is JSON")
}

fn payload_keys(event: &OrgEvent) -> BTreeSet<String> {
    payload(event)
        .as_object()
        .expect("payload is an object")
        .keys()
        .cloned()
        .collect()
}

fn assert_turn_event(
    event: &OrgEvent,
    kind: &str,
    conversation: ConversationId,
    turn: TurnId,
    state: &str,
) {
    assert_eq!(event.kind, kind);
    assert_eq!(event.conversation_id, Some(conversation));
    assert_eq!(
        payload_keys(event),
        ["conversation_id", "turn_id", "state"]
            .into_iter()
            .map(str::to_owned)
            .collect::<BTreeSet<_>>()
    );
    let body = payload(event);
    assert_eq!(body["conversation_id"], conversation.to_string());
    assert_eq!(body["turn_id"], turn.to_string());
    assert_eq!(body["state"], state);
}

#[test]
fn start_and_start_with_messages_publish_turn_started() {
    let scenario = Scenario::new("started");
    let org = scenario.org("started");
    let agent = scenario.agent(org, "bia");
    let conversation = scenario.conversation(org, agent);

    let turn = scenario
        .store()
        .turns()
        .start(org, conversation, Some(agent))
        .expect("starts the turn");
    let events = scenario.events(org);
    assert_eq!(events.len(), 1, "start publishes exactly one event");
    assert_turn_event(
        &events[0],
        EVENT_TURN_STARTED,
        conversation,
        turn.id,
        "running",
    );

    let grouped = scenario
        .store()
        .turns()
        .start_with_messages(
            org,
            conversation,
            Some(agent),
            &[poph_types::MessageId::generate()],
        )
        .expect("starts the grouped turn");
    let events = scenario.events(org);
    assert_eq!(events.len(), 2, "start_with_messages publishes one event");
    assert_turn_event(
        &events[1],
        EVENT_TURN_STARTED,
        conversation,
        grouped.id,
        "running",
    );
}

#[test]
fn finalise_publishes_turn_finished_with_final_state() {
    let scenario = Scenario::new("finished");
    let org = scenario.org("finished");
    let agent = scenario.agent(org, "bia");
    let conversation = scenario.conversation(org, agent);

    let completed = scenario
        .store()
        .turns()
        .start(org, conversation, Some(agent))
        .expect("starts the completed turn");
    scenario
        .store()
        .turns()
        .finalise(org, completed.id, TurnFinalization::completed("{}"))
        .expect("finishes the completed turn");
    let events = scenario.events(org);
    assert_eq!(events.len(), 2);
    assert_turn_event(
        &events[1],
        EVENT_TURN_FINISHED,
        conversation,
        completed.id,
        "done",
    );

    let failed = scenario
        .store()
        .turns()
        .start(org, conversation, Some(agent))
        .expect("starts the failed turn");
    scenario
        .store()
        .turns()
        .finalise(
            org,
            failed.id,
            TurnFinalization::failed("model unavailable"),
        )
        .expect("fails the turn");
    let events = scenario.events(org);
    assert_eq!(events.len(), 4);
    assert_turn_event(
        &events[3],
        EVENT_TURN_FINISHED,
        conversation,
        failed.id,
        "failed",
    );
}

#[test]
fn fail_orphans_publishes_turn_finished_for_each_orphan_it_closes() {
    let scenario = Scenario::new("orphans");
    let org = scenario.org("orphans");
    let agent = scenario.agent(org, "bia");
    let first = scenario.conversation(org, agent);
    let second = scenario.conversation(org, agent);

    let orphan = scenario
        .store()
        .turns()
        .start(org, first, Some(agent))
        .expect("starts the first orphan");
    let orphan_second = scenario
        .store()
        .turns()
        .start(org, second, Some(agent))
        .expect("starts the second orphan");
    let cutoff = scenario.store().now() + 1;
    scenario.advance();
    let later = scenario
        .store()
        .turns()
        .start(org, first, Some(agent))
        .expect("starts the turn after the cutoff");

    let closed = scenario
        .store()
        .turns()
        .fail_orphans(org, "interrupted", cutoff)
        .expect("closes the orphans");
    assert_eq!(closed, 2);

    let events = scenario.events(org);
    let finished: Vec<&OrgEvent> = events
        .iter()
        .filter(|event| event.kind == EVENT_TURN_FINISHED)
        .collect();
    assert_eq!(finished.len(), 2, "one finish event per orphan");
    assert_turn_event(finished[0], EVENT_TURN_FINISHED, first, orphan.id, "failed");
    assert_turn_event(
        finished[1],
        EVENT_TURN_FINISHED,
        second,
        orphan_second.id,
        "failed",
    );
    assert!(
        finished.iter().all(|event| {
            let body = payload(event);
            body["turn_id"] != later.id.to_string()
        }),
        "a turn started after the cutoff is not announced as finished"
    );
}

#[test]
fn turn_events_are_conversation_scoped() {
    let scenario = Scenario::new("scoped");
    let org = scenario.org("scoped");
    let agent = scenario.agent(org, "bia");
    let first = scenario.conversation(org, agent);
    let second = scenario.conversation(org, agent);

    let turn = scenario
        .store()
        .turns()
        .start(org, first, Some(agent))
        .expect("starts the turn on the first conversation");
    scenario
        .store()
        .turns()
        .finalise(org, turn.id, TurnFinalization::completed("{}"))
        .expect("finishes the turn");

    let events = scenario.events(org);
    assert_eq!(events.len(), 2);
    for event in &events {
        assert_eq!(event.conversation_id, Some(first));
        assert_eq!(payload(event)["conversation_id"], first.to_string());
        assert_eq!(payload(event)["turn_id"], turn.id.to_string());
    }
    assert!(
        events
            .iter()
            .all(|event| event.conversation_id != Some(second)),
        "the other conversation receives no event"
    );
    let missing = TurnId::generate();
    let failed = scenario.store().turns().finalise(
        org,
        missing,
        TurnFinalization {
            state: Some(TurnState::Failed),
            ..TurnFinalization::default()
        },
    );
    assert!(failed.is_err(), "finalising an unknown turn fails");
    assert_eq!(
        scenario.events(org).len(),
        2,
        "no event for an unknown turn"
    );
}
