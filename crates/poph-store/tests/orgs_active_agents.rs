use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use poph_store::{AgentChange, IntegrationOwner, NewAgent, NewOrg, Org, Status, Store};
use poph_types::OrgId;

struct Scenario {
    folder: PathBuf,
    store: Option<Store>,
}

impl Scenario {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let folder =
            std::env::temp_dir().join(format!("poph-orgs-{label}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("creates the test folder");
        let store = Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
            .expect("opens the database");
        Self {
            folder,
            store: Some(store),
        }
    }

    fn store(&self) -> &Store {
        self.store.as_ref().expect("live store")
    }

    fn org(&self, slug: &str) -> Org {
        self.store()
            .orgs()
            .create(NewOrg {
                name: format!("Org {slug}"),
                slug: slug.to_owned(),
                config_json: String::new(),
            })
            .expect("creates the org")
    }

    fn agent(&self, org: &Org, slug: &str) -> poph_store::Agent {
        self.store()
            .agents()
            .create(
                org.id,
                NewAgent {
                    name: format!("Agent {slug}"),
                    slug: slug.to_owned(),
                    ..NewAgent::default()
                },
            )
            .expect("creates the agent")
    }

    fn situation(&self, org: &Org, agent: &poph_store::Agent, status: Status) {
        let current = self
            .store()
            .agents()
            .get(org.id, agent.id)
            .expect("reads the agent");
        self.store()
            .agents()
            .update(
                org.id,
                agent.id,
                current.version,
                AgentChange {
                    status: Some(status),
                    ..AgentChange::default()
                },
            )
            .expect("changes the situation");
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        self.store = None;
        let _ = fs::remove_dir_all(&self.folder);
    }
}

#[test]
fn counts_only_active_agent_and_omits_org_without_agent() {
    let scenario = Scenario::new("count");
    let with_agents = scenario.org("with-agents");
    let without_agents = scenario.org("without-agents");

    for slug in ["one", "two", "three"] {
        scenario.agent(&with_agents, slug);
    }
    let inactive = scenario.agent(&with_agents, "quatro");
    scenario.situation(&with_agents, &inactive, Status::Inactive);
    let archived = scenario.agent(&with_agents, "cinco");
    scenario.situation(&with_agents, &archived, Status::Archived);

    let count = scenario
        .store()
        .agents()
        .count_active_by_org(&[with_agents.id, without_agents.id])
        .expect("counts the active ones");

    assert_eq!(
        count.get(&with_agents.id).copied(),
        Some(3),
        "inactive and archived cannot enter the count: {count:?}"
    );
    assert_eq!(
        count.get(&without_agents.id),
        None,
        "an org without an active agent does not appear in the map (the caller uses 0): {count:?}"
    );
    assert_eq!(count.len(), 1);
}

#[test]
fn page_count_is_a_single_query() {
    let scenario = Scenario::new("one-query");
    let mut ids: Vec<OrgId> = Vec::new();
    for index in 0..5 {
        let org = scenario.org(&format!("org-{index}"));
        if index % 2 == 0 {
            scenario.agent(&org, "a");
        }
        ids.push(org.id);
    }

    let before = scenario.store().reads_done();
    let count = scenario
        .store()
        .agents()
        .count_active_by_org(&ids)
        .expect("counts the active ones");
    let later = scenario.store().reads_done();

    assert_eq!(count.len(), 3, "three orgs with one active agent each");
    assert_eq!(
        later - before,
        1,
        "the count of the whole page must cost one read, not one per org"
    );

    let before = scenario.store().reads_done();
    let empty = scenario
        .store()
        .agents()
        .count_active_by_org(&[])
        .expect("empty list");
    assert!(empty.is_empty());
    assert_eq!(scenario.store().reads_done(), before);
}

#[test]
fn counts_only_requested_orgs() {
    let scenario = Scenario::new("closed-in-the-page");
    let requested = scenario.org("requested");
    let other = scenario.org("other");
    scenario.agent(&requested, "a");
    scenario.agent(&other, "b");
    scenario.agent(&other, "c");

    let count = scenario
        .store()
        .agents()
        .count_active_by_org(&[requested.id])
        .expect("counts the active ones");

    assert_eq!(count.get(&requested.id).copied(), Some(1));
    assert_eq!(
        count.get(&other.id),
        None,
        "the org outside the page cannot appear: {count:?}"
    );
}

#[test]
fn the_anchor_of_a_channel_without_an_assistant_is_not_an_active_agent() {
    let scenario = Scenario::new("reserved-anchor");
    let org = scenario.org("with-anchor");
    scenario.agent(&org, "one");
    scenario
        .store()
        .create_org_integration(
            org.id,
            IntegrationOwner::None,
            "whatsapp".to_owned(),
            "active".to_owned(),
            serde_json::json!({}),
            None,
        )
        .expect("creates the channel without an assistant");

    let count = |org: OrgId| {
        scenario
            .store()
            .agents()
            .count_active_by_org(&[org])
            .expect("counts the active ones")
    };
    assert_eq!(count(org.id).get(&org.id).copied(), Some(1));

    rusqlite::Connection::open(scenario.folder.join("harness.db"))
        .expect("opens the database")
        .execute(
            "UPDATE agents SET status = 'active' WHERE slug = 'no-assistant'",
            [],
        )
        .expect("activates the anchor");
    assert_eq!(
        count(org.id).get(&org.id).copied(),
        Some(1),
        "the slug keeps an activated anchor out of the count"
    );
}
