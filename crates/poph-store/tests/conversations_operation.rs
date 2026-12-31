use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

use poph_store::{
    Agent, Conversation, ConversationVisibility, Department, FilterConversations, IntegrationOwner,
    LineFilter, NewAgent, NewConversation, NewDepartment, NewOrg, Org, Store, TurnFinalization,
    TurnState,
};
use poph_types::DepartmentId;
use serde_json::json;

struct Scenario {
    folder: PathBuf,
    store: Arc<Store>,
}

impl Scenario {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let folder =
            std::env::temp_dir().join(format!("poph-operation-{label}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("creates the test folder");
        let clock = Arc::new(AtomicI64::new(1_000));
        let now = Arc::clone(&clock);
        let store = Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
            .expect("opens the database")
            .with_clock(Arc::new(move || now.fetch_add(10, Ordering::SeqCst)));
        Self {
            folder,
            store: Arc::new(store),
        }
    }

    fn org(&self, slug: &str) -> Org {
        self.store
            .orgs()
            .create(NewOrg {
                name: format!("Org {slug}"),
                slug: slug.to_owned(),
                config_json: String::new(),
            })
            .expect("creates the org")
    }

    fn agent(&self, org: &Org, slug: &str, name: &str) -> Agent {
        self.store
            .agents()
            .create(
                org.id,
                NewAgent {
                    name: name.to_owned(),
                    slug: slug.to_owned(),
                    ..NewAgent::default()
                },
            )
            .expect("creates the agent")
    }

    fn department(&self, org: &Org, name: &str) -> Department {
        self.store
            .departments()
            .create(
                org.id,
                NewDepartment {
                    name: name.to_owned(),
                    description: String::new(),
                },
            )
            .expect("creates the department")
    }

    fn conversation(
        &self,
        org: &Org,
        agent: &Agent,
        peer: &str,
        channel: &str,
        department: Option<DepartmentId>,
    ) -> Conversation {
        self.store
            .conversations()
            .create(
                org.id,
                NewConversation {
                    agent_id: agent.id,
                    integration_id: None,
                    channel: channel.to_owned(),
                    external_peer: Some(peer.to_owned()),
                    target_department: department,
                },
            )
            .expect("creates the conversation")
    }

    fn conversation_on(
        &self,
        org: &Org,
        agent: &Agent,
        integration_id: Option<poph_types::IntegrationId>,
        channel: &str,
        peer: &str,
        department: Option<DepartmentId>,
    ) -> Conversation {
        self.store
            .conversations()
            .create(
                org.id,
                NewConversation {
                    agent_id: agent.id,
                    integration_id,
                    channel: channel.to_owned(),
                    external_peer: Some(peer.to_owned()),
                    target_department: department,
                },
            )
            .expect("creates the conversation")
    }

    fn member_integration(&self, org: &Org, owner: &str) -> poph_types::IntegrationId {
        self.store
            .create_org_integration(
                org.id,
                IntegrationOwner::Member(owner.to_owned()),
                "whatsapp".to_owned(),
                "active".to_owned(),
                json!({}),
                None,
            )
            .expect("creates the member integration")
            .id
            .parse()
            .expect("integration id")
    }

    fn touch(&self, org: &Org, conversation: &Conversation, when: i64) {
        self.store
            .conversations()
            .touch(org.id, conversation.id, when)
            .expect("touches the conversation");
    }

    fn transfer(&self, org: &Org, conversation: &Conversation) {
        self.store
            .conversations()
            .transfer(org.id, conversation.id, None, None, "{}".to_owned())
            .expect("transfers the conversation");
    }

    fn assign(&self, org: &Org, conversation: &Conversation, actor: &str) {
        self.store
            .conversations()
            .assign_audited(
                org.id,
                conversation.id,
                Some(actor.to_owned()),
                "user:manager".to_owned(),
            )
            .expect("assigns the conversation");
    }

    fn close(&self, org: &Org, conversation: &Conversation, agent: &Agent) {
        self.store
            .conversations()
            .close_by_agent(org.id, conversation.id, agent.id, "done".to_owned())
            .expect("closes the conversation");
    }

    fn integration(&self, org: &Org, agent: &Agent, kind: &str, status: &str) -> String {
        self.store
            .create_integration(org.id, agent.id, kind.to_owned(), status.to_owned())
            .expect("creates the integration")
            .id
            .to_string()
    }

    fn connect(&self, org: &Org, integration: &str, state: &str) {
        self.store
            .set_integration_connection_state(
                org.id,
                integration.parse().expect("integration id"),
                state,
            )
            .expect("sets the connection state");
    }

    fn snapshot(
        &self,
        org: &Org,
        actor: &str,
        visibility: Option<&ConversationVisibility>,
    ) -> poph_store::OperationSnapshot {
        self.store
            .conversations()
            .operation(org.id, actor, Some(actor), visibility)
            .expect("reads the operation snapshot")
    }

    fn set_personal_owner(&self, conversation: &Conversation, owner: &str) {
        let conn =
            rusqlite::Connection::open(self.folder.join("harness.db")).expect("opens the database");
        conn.execute_batch("PRAGMA busy_timeout = 5000;")
            .expect("sets the busy timeout");
        conn.execute(
            "UPDATE conversations SET personal_owner_id = ?1 WHERE id = ?2",
            rusqlite::params![owner, conversation.id.to_string()],
        )
        .expect("sets the personal owner");
    }

    fn insert_message(
        &self,
        org: &Org,
        conversation: &Conversation,
        direction: &str,
        role: &str,
        origin: &str,
        at: i64,
    ) {
        let conn =
            rusqlite::Connection::open(self.folder.join("harness.db")).expect("opens the database");
        conn.execute(
            "INSERT INTO messages (id, org_id, conversation_id, direction, role, text,
                                   attachments_json, external_id, turn_id, created_at, origin,
                                   author_name)
             VALUES (?1, ?2, ?3, ?4, ?5, 'hello', '[]', NULL, NULL, ?6, ?7, NULL)",
            rusqlite::params![
                uuid::Uuid::now_v7().to_string(),
                org.id.to_string(),
                conversation.id.to_string(),
                direction,
                role,
                at,
                origin,
            ],
        )
        .expect("inserts the message");
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

#[test]
fn conversations_operation_queue_carries_age_and_the_busiest_department() {
    let c = Scenario::new("queue");
    let org = c.org("a");
    let agent = c.agent(&org, "bia", "Bia Attendant");
    let support = c.department(&org, "Support");
    let sales = c.department(&org, "Sales");

    let older = c.conversation(&org, &agent, "5511", "whatsapp", Some(support.id));
    let newer = c.conversation(&org, &agent, "5522", "whatsapp", Some(support.id));
    let other = c.conversation(&org, &agent, "5533", "whatsapp", Some(sales.id));
    let empty_waiting = c.conversation(&org, &agent, "5544", "whatsapp", Some(support.id));
    c.touch(&org, &older, 1_000);
    c.touch(&org, &newer, 2_000);
    c.touch(&org, &other, 3_000);
    c.touch(&org, &empty_waiting, 4_000);
    c.transfer(&org, &older);
    c.transfer(&org, &newer);
    c.transfer(&org, &other);
    c.transfer(&org, &empty_waiting);

    let snapshot = c.snapshot(&org, "user:manager", None);
    assert_eq!(snapshot.queue.count, 4);
    assert_eq!(
        snapshot.queue.oldest_waiting_at,
        Some(1_000),
        "the oldest waiting conversation is the one with the oldest activity"
    );
    assert_eq!(snapshot.queue.department_id, Some(support.id));
    assert_eq!(
        snapshot.queue.department_name.as_deref(),
        Some("Support"),
        "Support holds two of the four waiting conversations"
    );

    assert!(snapshot.generated_at > 0);
}

#[test]
fn conversations_operation_empty_queue_has_null_derived_fields() {
    let c = Scenario::new("empty");
    let org = c.org("a");
    let agent = c.agent(&org, "bia", "Bia Attendant");
    let support = c.department(&org, "Support");
    c.conversation(&org, &agent, "5511", "whatsapp", Some(support.id));

    let snapshot = c.snapshot(&org, "user:manager", None);
    assert_eq!(snapshot.queue.count, 0);
    assert_eq!(snapshot.queue.oldest_waiting_at, None);
    assert_eq!(snapshot.queue.department_id, None);
    assert_eq!(snapshot.queue.department_name, None);
    assert_eq!(
        snapshot.ai.count, 1,
        "an open conversation without assignee"
    );
    assert_eq!(snapshot.team.count, 0);
    assert_eq!(snapshot.team.mine, 0);
}

#[test]
fn conversations_operation_orders_the_ai_count_by_agent() {
    let c = Scenario::new("agents");
    let org = c.org("a");
    let bia = c.agent(&org, "bia", "Bia Attendant");
    let caio = c.agent(&org, "caio", "Caio Attendant");
    let dora = c.agent(&org, "dora", "Dora Attendant");
    let eva = c.agent(&org, "eva", "Eva Attendant");

    for (index, agent) in [&bia, &bia, &bia, &caio, &caio, &dora, &eva]
        .into_iter()
        .enumerate()
    {
        c.conversation(&org, agent, &format!("55{index:02}"), "whatsapp", None);
    }
    let taken = c.conversation(&org, &eva, "5599", "whatsapp", None);
    c.transfer(&org, &taken);
    c.assign(&org, &taken, "user:manager");

    let snapshot = c.snapshot(&org, "user:manager", None);
    assert_eq!(
        snapshot.ai.count, 7,
        "only open conversations without assignee"
    );
    let by_agent: Vec<(String, u64)> = snapshot
        .ai
        .by_agent
        .iter()
        .map(|agent| (agent.name.clone(), agent.count))
        .collect();
    assert_eq!(
        by_agent,
        vec![
            ("Bia Attendant".to_owned(), 3),
            ("Caio Attendant".to_owned(), 2),
            ("Dora Attendant".to_owned(), 1),
            ("Eva Attendant".to_owned(), 1),
        ],
        "ordered by count"
    );
}

#[test]
fn conversations_operation_team_counts_humans_and_the_actor() {
    let c = Scenario::new("team");
    let org = c.org("a");
    let agent = c.agent(&org, "bia", "Bia Attendant");
    let support = c.department(&org, "Support");
    let mine = c.conversation(&org, &agent, "5511", "whatsapp", Some(support.id));
    let other = c.conversation(&org, &agent, "5522", "whatsapp", Some(support.id));
    let closed = c.conversation(&org, &agent, "5533", "whatsapp", Some(support.id));
    c.transfer(&org, &mine);
    c.transfer(&org, &other);
    c.transfer(&org, &closed);
    c.assign(&org, &mine, "user:attendant");
    c.assign(&org, &other, "user:colleague");
    c.assign(&org, &closed, "user:attendant");
    c.close(&org, &closed, &agent);

    let snapshot = c.snapshot(&org, "user:attendant", None);
    assert_eq!(snapshot.team.count, 2, "open conversations with a human");
    assert_eq!(
        snapshot.team.mine, 1,
        "a closed conversation assigned to the actor stays out of mine"
    );
    assert_eq!(snapshot.ai.count, 0, "a closed conversation is not open");

    let inbox = c
        .store
        .conversations()
        .counts(org.id, &FilterConversations::default(), "user:attendant")
        .expect("reads the inbox counters");
    assert_eq!(
        inbox.mine, 1,
        "the inbox counter excludes the closed conversation assigned to the actor"
    );
    assert_eq!(
        inbox.closed, 1,
        "the closed counter includes the closed conversation"
    );
}

#[test]
fn conversations_operation_reopen_reopens_a_closed_conversation() {
    let c = Scenario::new("reopen-closed");
    let org = c.org("reopen");
    let agent = c.agent(&org, "agent", "Agent");
    let conv = c.conversation(&org, &agent, "5511", "whatsapp", None);
    c.close(&org, &conv, &agent);
    let closed = c
        .store
        .conversations()
        .get(org.id, conv.id)
        .expect("reads the closed conversation");
    assert_eq!(closed.status.as_text(), "closed");

    let reopened = c
        .store
        .conversations()
        .reopen_audited(org.id, conv.id, closed.version, "user:attendant".to_owned())
        .expect("reopens the closed conversation");
    assert_eq!(reopened.status.as_text(), "open");
    assert_eq!(reopened.version, closed.version + 1);
}

#[test]
fn conversations_operation_channels_follow_the_integration_state() {
    let c = Scenario::new("channels");
    let org = c.org("a");
    let agent = c.agent(&org, "bia", "Bia Attendant");
    let whatsapp = c.integration(&org, &agent, "whatsapp", "active");
    let _site = c.integration(&org, &agent, "site", "active");
    let archived = c.integration(&org, &agent, "email", "archived");
    c.connect(&org, &whatsapp, "connected");
    c.connect(&org, &archived, "connected");

    let snapshot = c.snapshot(&org, "user:manager", None);
    assert_eq!(snapshot.channels.total, 2, "archived channels are out");
    assert_eq!(snapshot.channels.connected, 2);
    assert!(snapshot.channels.online);
    let by_channel: Vec<(String, bool, bool)> = snapshot
        .channels
        .items
        .iter()
        .map(|item| (item.channel.clone(), item.connected, item.online))
        .collect();
    assert_eq!(
        by_channel,
        vec![
            ("site".to_owned(), true, true),
            ("whatsapp".to_owned(), true, true),
        ]
    );

    c.connect(&org, &whatsapp, "awaiting_scan");
    let snapshot = c.snapshot(&org, "user:manager", None);
    assert_eq!(
        snapshot.channels.connected, 2,
        "an active channel waiting for the scan is still declared"
    );
    assert!(
        !snapshot.channels.online,
        "a connected channel that is not online takes the block down"
    );
    let whatsapp_item = snapshot
        .channels
        .items
        .iter()
        .find(|item| item.channel == "whatsapp")
        .expect("the whatsapp channel");
    assert!(whatsapp_item.connected && !whatsapp_item.online);
    let site_item = snapshot
        .channels
        .items
        .iter()
        .find(|item| item.channel == "site")
        .expect("the site channel");
    assert!(
        site_item.connected && site_item.online,
        "a channel without a health signal follows its connected flag"
    );
}

#[test]
fn conversations_operation_follows_the_department_scope_of_the_actor() {
    let c = Scenario::new("scope");
    let org = c.org("a");
    let agent = c.agent(&org, "bia", "Bia Attendant");
    let support = c.department(&org, "Support");
    let finance = c.department(&org, "Finance");
    let visible = c.conversation(&org, &agent, "5511", "whatsapp", Some(support.id));
    let hidden = c.conversation(&org, &agent, "5522", "whatsapp", Some(finance.id));
    let assigned = c.conversation(&org, &agent, "5533", "whatsapp", Some(finance.id));
    c.transfer(&org, &visible);
    c.transfer(&org, &hidden);
    c.transfer(&org, &assigned);
    c.assign(&org, &assigned, "user:attendant");

    let scope = ConversationVisibility {
        actor_id: "user:attendant".to_owned(),
        departments: vec![support.id],
    };
    let snapshot = c.snapshot(&org, "user:attendant", Some(&scope));
    assert_eq!(
        snapshot.queue.count, 1,
        "only the waiting conversation of the actor's department"
    );
    assert_eq!(snapshot.queue.department_id, Some(support.id));
    assert_eq!(snapshot.team.count, 1);
    assert_eq!(snapshot.team.mine, 1);

    let whole = c.snapshot(&org, "user:manager", None);
    assert_eq!(
        whole.queue.count, 2,
        "a manager sees the whole organization"
    );
}

#[test]
fn conversations_operation_excludes_the_test_channel_but_the_inbox_keeps_it() {
    let c = Scenario::new("test-channel");
    let org = c.org("a");
    let agent = c.agent(&org, "bia", "Bia Attendant");
    let support = c.department(&org, "Support");

    let _test_open = c.conversation(&org, &agent, "sim-1", "test", Some(support.id));
    let test_waiting = c.conversation(&org, &agent, "sim-2", "test", Some(support.id));
    let test_taken = c.conversation(&org, &agent, "sim-3", "test", Some(support.id));
    c.transfer(&org, &test_waiting);
    c.transfer(&org, &test_taken);
    c.assign(&org, &test_taken, "user:attendant");

    let snapshot = c.snapshot(&org, "user:attendant", None);
    assert_eq!(
        snapshot.queue.count, 0,
        "a waiting test conversation is out"
    );
    assert_eq!(snapshot.queue.oldest_waiting_at, None);
    assert_eq!(snapshot.ai.count, 0, "an open test conversation is out");
    assert!(snapshot.ai.by_agent.is_empty());
    assert_eq!(snapshot.team.count, 0, "a taken test conversation is out");
    assert_eq!(snapshot.team.mine, 0);

    let inbox = c
        .store
        .conversations()
        .counts(org.id, &FilterConversations::default(), "user:attendant")
        .expect("reads the inbox counters");
    assert_eq!(
        inbox.all, 3,
        "the inbox list still counts the test conversations"
    );

    let real = c.conversation(&org, &agent, "5511", "whatsapp", Some(support.id));
    let snapshot = c.snapshot(&org, "user:attendant", None);
    assert_eq!(
        snapshot.ai.count, 1,
        "a real open conversation still counts as AI attending"
    );
    c.transfer(&org, &real);
    let snapshot = c.snapshot(&org, "user:attendant", None);
    assert_eq!(
        snapshot.queue.count, 1,
        "and a real waiting one enters the queue"
    );
    assert_eq!(snapshot.ai.count, 0);
}

#[test]
fn turn_proofs_count_answered_turns_and_the_last_turn_state() {
    let c = Scenario::new("proofs");
    let org = c.org("a");
    let agent = c.agent(&org, "bia", "Bia Attendant");
    let answered = c.conversation(&org, &agent, "sim-a", "test", None);
    let failed = c.conversation(&org, &agent, "sim-b", "test", None);
    let mixed = c.conversation(&org, &agent, "sim-c", "test", None);
    let running = c.conversation(&org, &agent, "sim-d", "test", None);
    let skipped = c.conversation(&org, &agent, "sim-e", "test", None);
    let empty = c.conversation(&org, &agent, "sim-f", "test", None);

    let finish = |conversation: &Conversation, end: TurnFinalization| {
        let turn = c
            .store
            .turns()
            .start(org.id, conversation.id, Some(agent.id))
            .expect("starts the turn");
        c.store
            .turns()
            .finalise(org.id, turn.id, end)
            .expect("finalises the turn");
    };
    finish(&answered, TurnFinalization::completed("{}"));
    finish(&failed, TurnFinalization::failed("model unavailable"));
    finish(&mixed, TurnFinalization::completed("{}"));
    finish(&mixed, TurnFinalization::failed("model unavailable"));
    let _running_turn = c
        .store
        .turns()
        .start(org.id, running.id, Some(agent.id))
        .expect("starts a running turn");
    finish(
        &skipped,
        TurnFinalization {
            state: Some(TurnState::Skipped),
            ..TurnFinalization::default()
        },
    );

    let conversations = [&answered, &failed, &mixed, &running, &skipped, &empty]
        .into_iter()
        .map(|conversation| conversation.id)
        .collect::<Vec<_>>();
    let proofs = c
        .store
        .turns()
        .proofs(org.id, &conversations)
        .expect("reads the proofs");

    let answered = proofs.get(&answered.id).expect("answered proof");
    assert_eq!(answered.answered_turns, 1);
    assert_eq!(answered.last_turn_state, Some(TurnState::Completed));

    let failed = proofs.get(&failed.id).expect("failed proof");
    assert_eq!(failed.answered_turns, 0);
    assert_eq!(failed.last_turn_state, Some(TurnState::Failed));

    let mixed = proofs.get(&mixed.id).expect("mixed proof");
    assert_eq!(mixed.answered_turns, 1, "the answered turn stays counted");
    assert_eq!(mixed.last_turn_state, Some(TurnState::Failed));

    let running = proofs.get(&running.id).expect("running proof");
    assert_eq!(running.answered_turns, 0);
    assert_eq!(running.last_turn_state, Some(TurnState::Running));

    let skipped = proofs.get(&skipped.id).expect("skipped proof");
    assert_eq!(skipped.answered_turns, 0);
    assert_eq!(skipped.last_turn_state, Some(TurnState::Skipped));

    assert!(!proofs.contains_key(&empty.id), "no turns, no proof row");

    let none = c
        .store
        .turns()
        .proofs(org.id, &[])
        .expect("an empty ask answers empty");
    assert!(none.is_empty());
}

#[test]
fn conversations_operation_excludes_closed_unassigned_from_ai_and_by_agent() {
    let c = Scenario::new("closed-ai");
    let org = c.org("a");
    let bia = c.agent(&org, "bia", "Bia Attendant");
    let caio = c.agent(&org, "caio", "Caio Attendant");

    c.conversation(&org, &bia, "5511", "whatsapp", None);
    c.conversation(&org, &caio, "5522", "whatsapp", None);
    let bia_closed_agent = c.conversation(&org, &bia, "5533", "whatsapp", None);
    let bia_closed_again = c.conversation(&org, &bia, "5544", "whatsapp", None);
    let caio_closed_admin = c.conversation(&org, &caio, "5555", "whatsapp", None);
    c.close(&org, &bia_closed_agent, &bia);
    c.close(&org, &bia_closed_again, &bia);
    c.store
        .conversations()
        .close_audited(
            org.id,
            caio_closed_admin.id,
            caio_closed_admin.version,
            "user:attendant".to_owned(),
        )
        .expect("closes the conversation as the attendant");

    let snapshot = c.snapshot(&org, "user:attendant", None);
    assert_eq!(
        snapshot.ai.count, 2,
        "only the two open conversations without assignee count as AI attending"
    );
    let mut by_agent: Vec<(String, u64)> = snapshot
        .ai
        .by_agent
        .iter()
        .map(|agent| (agent.name.clone(), agent.count))
        .collect();
    by_agent.sort();
    assert_eq!(
        by_agent,
        vec![
            ("Bia Attendant".to_owned(), 1),
            ("Caio Attendant".to_owned(), 1),
        ],
        "closed conversations stay out of the per-agent AI split"
    );
    assert_eq!(snapshot.team.count, 0);
    assert_eq!(snapshot.queue.count, 0);
}

#[test]
fn conversations_operation_excludes_closed_waiting_from_queue() {
    let c = Scenario::new("closed-queue");
    let org = c.org("a");
    let agent = c.agent(&org, "bia", "Bia Attendant");
    let support = c.department(&org, "Support");
    let sales = c.department(&org, "Sales");

    let waiting = c.conversation(&org, &agent, "5511", "whatsapp", Some(support.id));
    c.touch(&org, &waiting, 1_000);
    c.transfer(&org, &waiting);

    let closed_waiting = c.conversation(&org, &agent, "5522", "whatsapp", Some(sales.id));
    c.touch(&org, &closed_waiting, 500);
    c.transfer(&org, &closed_waiting);
    let closed_waiting = c
        .store
        .conversations()
        .get(org.id, closed_waiting.id)
        .expect("reads the waiting conversation");
    c.store
        .conversations()
        .close_audited(
            org.id,
            closed_waiting.id,
            closed_waiting.version,
            "user:manager".to_owned(),
        )
        .expect("closes the waiting conversation");

    let snapshot = c.snapshot(&org, "user:manager", None);
    assert_eq!(
        snapshot.queue.count, 1,
        "only the still waiting conversation counts in the queue"
    );
    assert_eq!(
        snapshot.queue.oldest_waiting_at,
        Some(1_000),
        "the closed older conversation does not set the queue age"
    );
    assert_eq!(snapshot.queue.department_id, Some(support.id));
    assert_eq!(
        snapshot.queue.department_name.as_deref(),
        Some("Support"),
        "the closed conversation of Sales does not name the busiest department"
    );
    assert_eq!(snapshot.ai.count, 0);
    assert_eq!(snapshot.team.count, 0);
}

#[test]
fn conversations_operation_excludes_closed_assigned_from_team_for_every_close_mode() {
    let c = Scenario::new("closed-team");
    let org = c.org("a");
    let agent = c.agent(&org, "bia", "Bia Attendant");
    let support = c.department(&org, "Support");

    let mine_open = c.conversation(&org, &agent, "5511", "whatsapp", Some(support.id));
    c.transfer(&org, &mine_open);
    c.assign(&org, &mine_open, "user:attendant");

    let colleague_open = c.conversation(&org, &agent, "5522", "whatsapp", Some(support.id));
    c.transfer(&org, &colleague_open);
    c.assign(&org, &colleague_open, "user:colleague");

    let closed_admin = c.conversation(&org, &agent, "5533", "whatsapp", Some(support.id));
    c.transfer(&org, &closed_admin);
    let closed_admin = c
        .store
        .conversations()
        .assign_audited(
            org.id,
            closed_admin.id,
            Some("user:attendant".to_owned()),
            "user:manager".to_owned(),
        )
        .expect("assigns the conversation");
    c.store
        .conversations()
        .close_audited(
            org.id,
            closed_admin.id,
            closed_admin.version,
            "user:attendant".to_owned(),
        )
        .expect("closes the conversation as the attendant");

    let closed_agent = c.conversation(&org, &agent, "5544", "whatsapp", Some(support.id));
    c.transfer(&org, &closed_agent);
    c.assign(&org, &closed_agent, "user:colleague");
    c.close(&org, &closed_agent, &agent);

    let closed_inactive = c.conversation(&org, &agent, "5555", "whatsapp", Some(support.id));
    c.transfer(&org, &closed_inactive);
    c.assign(&org, &closed_inactive, "user:attendant");
    c.insert_message(&org, &closed_inactive, "in", "user", "agent", 100);
    c.insert_message(&org, &closed_inactive, "out", "assistant", "agent", 200);
    let closed = c
        .store
        .auto_close()
        .close_inactive(
            org.id,
            closed_inactive.id,
            1_000_000,
            &["whatsapp".to_owned()],
            60,
            2_000_000,
        )
        .expect("closes the inactive conversation");
    assert!(closed, "the inactive conversation is closed by the sweep");

    let internal_open = c.conversation(&org, &agent, "internal-1", "internal", None);
    c.transfer(&org, &internal_open);
    c.assign(&org, &internal_open, "user:attendant");
    let internal_closed = c.conversation(&org, &agent, "internal-2", "internal", None);
    c.transfer(&org, &internal_closed);
    c.assign(&org, &internal_closed, "user:attendant");
    c.close(&org, &internal_closed, &agent);

    let snapshot = c.snapshot(&org, "user:attendant", None);
    assert_eq!(
        snapshot.team.count, 2,
        "only the two open conversations with a human count with the team"
    );
    assert_eq!(
        snapshot.team.mine, 1,
        "closed conversations assigned to the actor stay out of mine in every close mode"
    );
    assert_eq!(snapshot.ai.count, 0);
    assert_eq!(snapshot.queue.count, 0);
}

#[test]
fn conversations_operation_excludes_personal_line_assigned_conversation() {
    let c = Scenario::new("personal-team");
    let org = c.org("a");
    let agent = c.agent(&org, "bia", "Bia Attendant");
    let support = c.department(&org, "Support");
    let personal_line = c.member_integration(&org, "user:attendant");

    let personal_assigned = c.conversation_on(
        &org,
        &agent,
        Some(personal_line),
        "whatsapp",
        "5511",
        Some(support.id),
    );
    c.transfer(&org, &personal_assigned);
    c.assign(&org, &personal_assigned, "user:attendant");

    let company_closed = c.conversation(&org, &agent, "5522", "whatsapp", Some(support.id));
    c.transfer(&org, &company_closed);
    c.assign(&org, &company_closed, "user:attendant");
    c.close(&org, &company_closed, &agent);
    c.set_personal_owner(&personal_assigned, "user:attendant");

    let snapshot = c.snapshot(&org, "user:attendant", None);
    assert_eq!(
        snapshot.team.count, 0,
        "a personal-line conversation is out of the company Home counters"
    );
    assert_eq!(
        snapshot.team.mine, 0,
        "a personal-line conversation assigned to the actor is not mine on Home"
    );
    assert_eq!(snapshot.queue.count, 0);
    assert_eq!(snapshot.ai.count, 0);
}

#[test]
fn conversations_operation_follows_the_company_line_for_every_counter() {
    let c = Scenario::new("company-line");
    let org = c.org("a");
    let bia = c.agent(&org, "bia", "Bia Attendant");
    let caio = c.agent(&org, "caio", "Caio Attendant");
    let support = c.department(&org, "Support");
    let sales = c.department(&org, "Sales");
    let personal_line = c.member_integration(&org, "user:attendant");

    let personal_assigned = c.conversation_on(
        &org,
        &bia,
        Some(personal_line),
        "whatsapp",
        "5511",
        Some(support.id),
    );
    c.transfer(&org, &personal_assigned);
    c.assign(&org, &personal_assigned, "user:attendant");
    let personal_ai = c.conversation_on(
        &org,
        &bia,
        Some(personal_line),
        "whatsapp",
        "5512",
        Some(support.id),
    );
    let personal_waiting = c.conversation_on(
        &org,
        &bia,
        Some(personal_line),
        "whatsapp",
        "5513",
        Some(support.id),
    );
    c.touch(&org, &personal_waiting, 500);
    c.transfer(&org, &personal_waiting);

    let company_assigned = c.conversation(&org, &bia, "5521", "whatsapp", Some(sales.id));
    c.transfer(&org, &company_assigned);
    c.assign(&org, &company_assigned, "user:attendant");
    c.conversation(&org, &caio, "5522", "whatsapp", Some(sales.id));
    let company_waiting = c.conversation(&org, &bia, "5523", "whatsapp", Some(sales.id));
    c.touch(&org, &company_waiting, 1_000);
    c.transfer(&org, &company_waiting);

    let popbot = c.conversation(&org, &bia, "popbot-1", "popbot", None);
    c.transfer(&org, &popbot);
    c.assign(&org, &popbot, "user:attendant");
    c.set_personal_owner(&personal_assigned, "user:attendant");
    c.set_personal_owner(&personal_ai, "user:attendant");
    c.set_personal_owner(&personal_waiting, "user:attendant");

    let snapshot = c.snapshot(&org, "user:attendant", None);
    assert_eq!(
        snapshot.queue.count, 1,
        "only the company-line waiting conversation counts in the queue"
    );
    assert_eq!(
        snapshot.queue.oldest_waiting_at,
        Some(1_000),
        "the older personal-line waiting conversation does not set the queue age"
    );
    assert_eq!(
        snapshot.queue.department_id,
        Some(sales.id),
        "the personal-line Support queue does not name the busiest department"
    );
    assert_eq!(
        snapshot.ai.count, 1,
        "only the company-line open conversation without assignee counts as AI"
    );
    let by_agent: Vec<(String, u64)> = snapshot
        .ai
        .by_agent
        .iter()
        .map(|agent| (agent.name.clone(), agent.count))
        .collect();
    assert_eq!(
        by_agent,
        vec![("Caio Attendant".to_owned(), 1)],
        "the personal-line AI conversation stays out of the per-agent split"
    );
    assert_eq!(
        snapshot.team.count, 2,
        "the company assigned conversation and the company popbot one count with the team"
    );
    assert_eq!(
        snapshot.team.mine, 2,
        "team.mine follows the same company-line scope as the Atendimentos mine list"
    );

    let company_mine = c
        .store
        .conversations()
        .counts(
            org.id,
            &FilterConversations {
                line: LineFilter::Company,
                assignee: Some("user:attendant".to_owned()),
                ..Default::default()
            },
            "user:attendant",
        )
        .expect("reads the company mine counter");
    assert_eq!(
        snapshot.team.mine, company_mine.mine,
        "the Home mine count equals the company-line mine list counter"
    );
}
