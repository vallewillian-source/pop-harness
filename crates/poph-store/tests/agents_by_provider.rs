use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use poph_store::{AgentChange, IntegrationOwner, NewAgent, NewOrg, Store, agents_by_provider_at};
use poph_types::OrgId;

struct Scenario {
    folder: PathBuf,
    store: Option<Store>,
}

impl Scenario {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!(
            "poph-agents-provider-{label}-{}-{n}",
            std::process::id()
        ));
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
        self.store.as_ref().expect("database open")
    }

    fn org(&self) -> OrgId {
        self.store()
            .orgs()
            .create(NewOrg {
                name: "Providers org".to_owned(),
                slug: format!("providers-org-{}", std::process::id()),
                config_json: "{}".to_owned(),
            })
            .expect("creates the org")
            .id
    }

    fn agent(&self, org: OrgId, name: &str) -> poph_types::AgentId {
        self.store()
            .agents()
            .create(
                org,
                NewAgent {
                    name: name.to_owned(),
                    slug: name.to_lowercase().replace(' ', "-"),
                    ..NewAgent::default()
                },
            )
            .expect("creates the agent")
            .id
    }

    fn swap_provider(&self, org: OrgId, id: poph_types::AgentId, provider: &str) {
        let agent = self.store().agents().get(org, id).expect("reads the agent");
        self.store()
            .agents()
            .update(
                org,
                id,
                agent.version,
                AgentChange {
                    provider: Some(provider.to_owned()),
                    ..AgentChange::default()
                },
            )
            .expect("swaps the provider");
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        self.store = None;
        let _ = fs::remove_dir_all(&self.folder);
    }
}

#[test]
fn counts_agents_by_provider_without_creating_anything() {
    let scenario = Scenario::new("count");
    let org = scenario.org();
    let first_value = scenario.agent(org, "Ana");
    let second_value = scenario.agent(org, "Bruno");
    let third_value = scenario.agent(org, "Carla");
    scenario.swap_provider(org, second_value, "openai-forte");
    scenario.swap_provider(org, third_value, "openai-forte");

    let path = scenario.folder.join("harness.db");
    let count = agents_by_provider_at(&path).expect("counts the agents");
    assert_eq!(
        count,
        vec![(String::new(), 1), ("openai-forte".to_owned(), 2),]
    );
    assert_eq!(
        scenario
            .store()
            .agents()
            .get(org, first_value)
            .expect("the agent is still there")
            .provider,
        ""
    );
}

#[test]
fn a_new_agent_stores_empty_provider_and_model_by_default() {
    let scenario = Scenario::new("default-empty");
    let org = scenario.org();
    let id = scenario.agent(org, "Dora");
    let agent = scenario
        .store()
        .agents()
        .get(org, id)
        .expect("reads the created agent");
    assert_eq!(agent.provider, "");
    assert_eq!(agent.model, "");
    let fresh = NewAgent::default();
    assert_eq!(fresh.provider, "");
    assert_eq!(fresh.model, "");
}

#[test]
fn the_anchor_of_a_channel_without_an_assistant_is_not_counted() {
    let scenario = Scenario::new("reserved-anchor");
    let org = scenario.org();
    scenario.agent(org, "Ana");
    scenario
        .store()
        .create_org_integration(
            org,
            IntegrationOwner::None,
            "whatsapp".to_owned(),
            "active".to_owned(),
            serde_json::json!({}),
            None,
        )
        .expect("creates the channel without an assistant");

    let path = scenario.folder.join("harness.db");
    let count = agents_by_provider_at(&path).expect("counts the agents");
    assert_eq!(
        count,
        vec![(String::new(), 1)],
        "the `internal` provider of the anchor stays out of the count"
    );
}

#[test]
fn missing_database_is_error_and_creates_no_file() {
    let folder = std::env::temp_dir().join(format!(
        "poph-agents-provider-without-database-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).expect("creates the test folder");
    let path = folder.join("harness.db");
    assert!(agents_by_provider_at(&path).is_err());
    assert!(!path.exists(), "it cannot create the database");
    let _ = fs::remove_dir_all(&folder);
}
