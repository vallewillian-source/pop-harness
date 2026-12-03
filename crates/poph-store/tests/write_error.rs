use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use poph_store::{AgentChange, NewAgent, NewOrg, Org, Store, StoreError};
use poph_types::DomainError;

struct Scenario {
    folder: PathBuf,
    store: Option<Store>,
}

impl Scenario {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let folder =
            std::env::temp_dir().join(format!("poph-error-{label}-{}-{n}", std::process::id()));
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
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = self.store.take();
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn create_org(store: &Store) -> Org {
    store
        .orgs()
        .create(NewOrg {
            name: "Error org".to_owned(),
            slug: "error-org".to_owned(),
            config_json: String::new(),
        })
        .expect("creates the org")
}

fn new_agent(slug: &str) -> NewAgent {
    NewAgent {
        name: format!("Agent {slug}"),
        slug: slug.to_owned(),
        ..NewAgent::default()
    }
}

fn validation(error: StoreError) -> (&'static str, String) {
    match error {
        StoreError::Domain(DomainError::Validation { field, reason }) => (field, reason),
        another => panic!("expected field validation, got {another:?}"),
    }
}

#[test]
fn repeated_slug_in_agent_remains_duplicate() {
    let scenario = Scenario::new("duplicate");
    let store = scenario.store();
    let org = create_org(store);
    store
        .agents()
        .create(org.id, new_agent("beatriz"))
        .expect("creates the first agent");

    let (campo, motivo) = validation(
        store
            .agents()
            .create(org.id, new_agent("beatriz"))
            .expect_err("a repeated slug should be refused"),
    );
    assert_eq!(campo, "slug");
    assert_eq!(
        motivo,
        "a record with this value already exists in this org"
    );
}

#[test]
fn out_of_range_context_in_agent_patch_names_right_field() {
    let scenario = Scenario::new("range-context");
    let store = scenario.store();
    let org = create_org(store);
    let agent = store
        .agents()
        .create(org.id, new_agent("beatriz"))
        .expect("creates the agent");

    let (campo, motivo) = validation(
        store
            .agents()
            .update(
                org.id,
                agent.id,
                agent.version,
                AgentChange {
                    max_context_tokens: Some(1),
                    ..AgentChange::default()
                },
            )
            .expect_err("context below the range should be refused"),
    );
    assert_eq!(campo, "max_context_tokens");
    assert_eq!(
        motivo,
        "value outside the range or the allowed list for this field"
    );
}

#[test]
fn out_of_range_tools_limit_names_api_field() {
    let scenario = Scenario::new("range-tools");
    let store = scenario.store();
    let org = create_org(store);
    let agent = store
        .agents()
        .create(org.id, new_agent("beatriz"))
        .expect("creates the agent");

    let (campo, _) = validation(
        store
            .agents()
            .update(
                org.id,
                agent.id,
                agent.version,
                AgentChange {
                    max_tools_per_message: Some(101),
                    ..AgentChange::default()
                },
            )
            .expect_err("101 calls should be refused"),
    );
    assert_eq!(campo, "max_tool_calls");
}

#[test]
fn rejected_range_writes_nothing() {
    let scenario = Scenario::new("nothing-recorded");
    let store = scenario.store();
    let org = create_org(store);
    let agent = store
        .agents()
        .create(org.id, new_agent("beatriz"))
        .expect("creates the agent");

    let _ = store.agents().update(
        org.id,
        agent.id,
        agent.version,
        AgentChange {
            max_context_tokens: Some(1),
            ..AgentChange::default()
        },
    );
    let later = store
        .agents()
        .get(org.id, agent.id)
        .expect("reads the agent");
    assert_eq!(later.max_context_tokens, agent.max_context_tokens);
    assert_eq!(later.version, agent.version);
}
