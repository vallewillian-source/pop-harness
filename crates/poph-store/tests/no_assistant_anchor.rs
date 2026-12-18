use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use poph_store::{
    AdminIntegration, Agent, IntegrationOwner, RESERVED_AGENT_SLUGS, SLUG_NO_ASSISTANT,
    SLUG_RESERVED_AGENT, Status, Store, TransitionOutcome, agents_by_provider_at,
};
use poph_types::{AgentId, DepartmentId, DomainError, IntegrationId, OrgId};
use rusqlite::Connection;
use serde_json::{Value, json};

struct Scenario {
    folder: PathBuf,
    store: Option<Store>,
}

impl Scenario {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!(
            "poph-no-assistant-{label}-{}-{n}",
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
        self.store.as_ref().expect("live store")
    }

    fn connection(&self) -> Connection {
        let conn = Connection::open(self.folder.join("harness.db")).expect("opens to check");
        conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;")
            .expect("pragmas");
        conn
    }

    fn count(&self, sql: &str) -> i64 {
        self.connection()
            .query_row(sql, [], |row| row.get(0))
            .expect("counts the rows")
    }

    fn org(&self, slug: &str) -> poph_store::Org {
        self.store()
            .orgs()
            .create(poph_store::NewOrg {
                name: format!("Org {slug}"),
                slug: slug.to_owned(),
                config_json: String::new(),
            })
            .expect("creates the org")
    }

    fn agent(&self, org: &poph_store::Org, slug: &str) -> Agent {
        self.store()
            .agents()
            .create(
                org.id,
                poph_store::NewAgent {
                    name: format!("Agent {slug}"),
                    slug: slug.to_owned(),
                    ..poph_store::NewAgent::default()
                },
            )
            .expect("creates the agent")
    }

    fn without_assistant(&self, org: OrgId, configuration: Value) -> AdminIntegration {
        self.store()
            .create_org_integration(
                org,
                IntegrationOwner::None,
                "whatsapp".to_owned(),
                "active".to_owned(),
                configuration,
                None,
            )
            .expect("creates the channel without an assistant")
    }

    fn with_assistant(&self, org: OrgId, agent: AgentId, configuration: Value) -> AdminIntegration {
        self.store()
            .create_org_integration(
                org,
                IntegrationOwner::Agent(agent),
                "whatsapp".to_owned(),
                "active".to_owned(),
                configuration,
                None,
            )
            .expect("creates the channel with an assistant")
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        self.store = None;
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn id_of(item: &AdminIntegration) -> IntegrationId {
    item.id.parse().expect("integration id")
}

fn ids_of(items: &[AdminIntegration]) -> BTreeSet<IntegrationId> {
    items.iter().map(id_of).collect()
}

fn agent_ids(agents: &[Agent]) -> BTreeSet<AgentId> {
    agents.iter().map(|agent| agent.id).collect()
}

fn assert_not_found<T: std::fmt::Debug>(outcome: TransitionOutcome<T>, entity: &str, what: &str) {
    match outcome {
        Err(poph_store::StoreError::Domain(DomainError::NotFound { entity: found, id })) => {
            assert_eq!(found, entity, "{what}: {id}");
        }
        other => panic!("{what}: expected not found, got {other:?}"),
    }
}

fn page(limit: u32) -> poph_store::Page {
    poph_store::Page::with_limit(limit)
}

#[test]
fn the_reserved_slugs_are_the_two_anchor_slugs() {
    assert_eq!(SLUG_NO_ASSISTANT, "no-assistant");
    assert_eq!(SLUG_RESERVED_AGENT, "internal-chat");
    assert_eq!(RESERVED_AGENT_SLUGS, ["internal-chat", "no-assistant"]);
}

#[test]
fn the_anchor_is_created_once_and_stays_archived() {
    let scenario = Scenario::new("idempotent");
    let org = scenario.org("anchors");
    let agents = scenario.store().agents();
    assert_eq!(
        agents
            .no_assistant_anchor(org.id)
            .expect("reads the anchor"),
        None,
        "an org that never had a channel without an assistant has no anchor"
    );
    assert_eq!(scenario.count("SELECT count(*) FROM agents"), 0);

    let first = scenario.without_assistant(org.id, json!({ "instance": "poph-first" }));
    let second = scenario.without_assistant(org.id, json!({ "instance": "poph-second" }));
    let anchor = agents
        .no_assistant_anchor(org.id)
        .expect("reads the anchor");

    assert_eq!(anchor, Some(first.agent_id));
    assert_eq!(anchor, Some(second.agent_id));
    assert_ne!(first.id, second.id, "each call creates its own channel");
    assert!(!first.has_assistant);
    assert!(!second.has_assistant);
    assert_eq!(
        scenario.count("SELECT count(*) FROM agents WHERE slug = 'no-assistant'"),
        1,
        "the second call reuses the anchor instead of creating another"
    );
    assert_eq!(scenario.count("SELECT count(*) FROM integrations"), 2);

    let stored = agents
        .get(org.id, first.agent_id)
        .expect("reads the anchor row");
    assert_eq!(stored.slug, SLUG_NO_ASSISTANT);
    assert_eq!(stored.status, Status::Archived);
    assert_eq!(stored.provider, "internal");
    assert_eq!(stored.model, "internal");
    assert_eq!(stored.default_department, None);
    assert!(!stored.can_open_turn());
    assert!(!stored.name.trim().is_empty());
    assert!(!stored.description.trim().is_empty());
    assert!(
        agents
            .is_reserved(org.id, first.agent_id)
            .expect("asks the store")
    );
}

#[test]
fn the_anchor_stays_out_of_every_agent_listing() {
    let scenario = Scenario::new("hidden");
    let org = scenario.org("hidden");
    let regular = scenario.agent(&org, "sales");
    let channel = scenario.without_assistant(org.id, json!({}));
    let anchor = channel.agent_id;
    let agents = scenario.store().agents();
    let only_regular = BTreeSet::from([regular.id]);

    assert_eq!(
        agent_ids(&agents.list(org.id, page(50)).expect("lists")),
        only_regular
    );
    assert_eq!(
        agent_ids(
            &agents
                .list_customer(org.id, page(50))
                .expect("lists the customer agents")
        ),
        only_regular
    );
    let (found, total) = agents
        .list_customer_query(org.id, None, None, 20)
        .expect("searches without a term");
    assert_eq!(agent_ids(&found), only_regular);
    assert_eq!(total, 1);
    let (by_name, total) = agents
        .list_customer_query(org.id, Some("without"), None, 20)
        .expect("searches by the anchor name");
    assert!(
        by_name.is_empty(),
        "the anchor name is not searchable: {by_name:?}"
    );
    assert_eq!(total, 0);
    assert_eq!(
        agents.catalog(org.id).expect("lists the catalog"),
        vec![(regular.id, "Agent sales".to_owned())]
    );

    let summaries = agents
        .summaries(org.id, &[regular.id, anchor])
        .expect("reads the summaries");
    assert_eq!(
        summaries.keys().copied().collect::<BTreeSet<_>>(),
        only_regular,
        "the anchor has no summary"
    );

    let by_provider = agents_by_provider_at(&scenario.folder.join("harness.db"))
        .expect("counts the agents by provider");
    assert_eq!(
        by_provider,
        vec![(String::new(), 1)],
        "the `internal` provider of the anchor is not counted"
    );

    assert_eq!(
        agent_ids(&agents.list_active(org.id).expect("lists the active agents")),
        only_regular
    );
    assert_eq!(
        agents
            .count_active_by_org(&[org.id])
            .expect("counts the active agents")
            .get(&org.id),
        Some(&1)
    );

    scenario
        .connection()
        .execute(
            "UPDATE agents SET status = 'active' WHERE slug = 'no-assistant'",
            [],
        )
        .expect("activates the anchor to prove the slug is what hides it");
    assert_eq!(
        agent_ids(&agents.list_active(org.id).expect("lists the active agents")),
        only_regular,
        "an activated anchor is still kept out by its slug"
    );
    assert_eq!(
        agents
            .count_active_by_org(&[org.id])
            .expect("counts the active agents")
            .get(&org.id),
        Some(&1),
        "an activated anchor is still kept out of the count by its slug"
    );

    let reached = agents
        .get(org.id, anchor)
        .expect("get still reaches the anchor");
    assert_eq!(reached.id, anchor);
    assert!(agents.is_reserved(org.id, anchor).expect("asks the store"));
    assert!(
        !agents
            .is_reserved(org.id, regular.id)
            .expect("asks the store")
    );
    assert_not_found(
        agents.is_reserved(org.id, AgentId::generate()),
        "agent",
        "an unknown agent",
    );
}

#[test]
fn the_org_delete_count_ignores_the_anchor() {
    let scenario = Scenario::new("org-delete");
    let store = scenario.store();
    let only_anchor = scenario.org("only-anchor");
    scenario.without_assistant(only_anchor.id, json!({}));
    assert_eq!(
        store
            .orgs()
            .delete_forced(only_anchor.id)
            .expect("deletes the org"),
        0,
        "the anchor is not an agent for the delete count"
    );
    assert!(store.orgs().get(only_anchor.id).is_err(), "the org is gone");
    assert_eq!(
        store
            .agents()
            .no_assistant_anchor(only_anchor.id)
            .expect("reads the anchor"),
        None,
        "the anchor goes away with its org"
    );

    let with_regular = scenario.org("with-regular");
    scenario.agent(&with_regular, "sales");
    scenario.without_assistant(with_regular.id, json!({}));
    match store.orgs().delete(with_regular.id) {
        Err(poph_store::StoreError::Domain(DomainError::Conflict { reason, .. })) => {
            assert!(
                reason.starts_with("1 agent(s)"),
                "only the regular agent counts: {reason}"
            );
        }
        other => panic!("expected the conflict of an org with agents, got {other:?}"),
    }
    assert_eq!(
        store
            .orgs()
            .delete_forced(with_regular.id)
            .expect("deletes the org"),
        1,
        "the forced delete reports only the regular agent"
    );
}

#[test]
fn a_regular_agent_holding_the_reserved_slug_blocks_the_anchor() {
    let scenario = Scenario::new("taken");
    let org = scenario.org("taken");
    let holder = scenario.agent(&org, SLUG_NO_ASSISTANT);
    let store = scenario.store();

    let error = store
        .create_org_integration(
            org.id,
            IntegrationOwner::None,
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({}),
            None,
        )
        .expect_err("the reserved slug is taken");
    let poph_store::StoreError::Domain(domain) = &error else {
        panic!("expected a domain conflict, got {error:?}");
    };
    let DomainError::ReservedSlugTaken { slug } = domain else {
        panic!("expected reserved_slug_taken, got {domain:?}");
    };
    assert_eq!(slug, SLUG_NO_ASSISTANT, "the error names the slug");
    assert_eq!(
        domain.http_status(),
        409,
        "the reserved slug collision answers 409"
    );
    assert_eq!(
        domain.api_code(),
        "reserved_slug_taken",
        "the API code is the reserved slug code"
    );
    assert_eq!(
        store
            .agents()
            .no_assistant_anchor(org.id)
            .expect("reads the anchor"),
        None,
        "no anchor is created next to the holder"
    );
    assert_eq!(
        scenario.count("SELECT count(*) FROM agents"),
        1,
        "no new agent row"
    );
    assert_eq!(
        scenario.count("SELECT count(*) FROM integrations"),
        0,
        "no channel row"
    );
    assert_eq!(
        store
            .agents()
            .get(org.id, holder.id)
            .expect("reads the holder")
            .id,
        holder.id,
        "the holder is left as it was"
    );

    store
        .agents()
        .delete(org.id, holder.id)
        .expect("deletes the holder");
    let channel = scenario.without_assistant(org.id, json!({}));
    assert_ne!(channel.agent_id, holder.id, "the anchor is a new row");
    assert_eq!(
        store
            .agents()
            .no_assistant_anchor(org.id)
            .expect("reads the anchor"),
        Some(channel.agent_id)
    );
}

#[test]
fn the_anchor_and_the_channel_are_written_in_one_transaction() {
    let scenario = Scenario::new("transaction");
    let org = scenario.org("transaction");
    let store = scenario.store();
    scenario
        .connection()
        .execute_batch(
            "CREATE TRIGGER injected_failure BEFORE INSERT ON integrations
             BEGIN SELECT RAISE(ABORT, 'injected failure in the channel insert'); END;",
        )
        .expect("creates the failure trigger");

    let error = store
        .create_org_integration(
            org.id,
            IntegrationOwner::None,
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({}),
            None,
        )
        .expect_err("the channel insert fails");
    assert!(
        format!("{error}").contains("injected failure"),
        "the trigger error appears: {error}"
    );
    assert_eq!(
        store
            .agents()
            .no_assistant_anchor(org.id)
            .expect("reads the anchor"),
        None,
        "the anchor of the failed write does not survive"
    );
    assert_eq!(scenario.count("SELECT count(*) FROM agents"), 0);
    assert_eq!(scenario.count("SELECT count(*) FROM integrations"), 0);

    scenario
        .connection()
        .execute_batch("DROP TRIGGER injected_failure;")
        .expect("removes the trigger");
    let channel = scenario.without_assistant(org.id, json!({}));
    assert_eq!(
        store
            .agents()
            .no_assistant_anchor(org.id)
            .expect("reads the anchor"),
        Some(channel.agent_id)
    );
    assert_eq!(scenario.count("SELECT count(*) FROM agents"), 1);
    assert_eq!(scenario.count("SELECT count(*) FROM integrations"), 1);
}

#[test]
fn the_org_channels_stay_inside_their_org() {
    let scenario = Scenario::new("isolation");
    let org_a = scenario.org("isolation-a");
    let org_b = scenario.org("isolation-b");
    let seller = scenario.agent(&org_a, "seller");
    let foreign = scenario.agent(&org_b, "foreign");
    let store = scenario.store();

    let assisted = scenario.with_assistant(org_a.id, seller.id, json!({ "instance": "poph-a1" }));
    let assistant_less = scenario.without_assistant(org_a.id, json!({ "instance": "poph-a2" }));
    let theirs = scenario.without_assistant(org_b.id, json!({ "instance": "poph-b1" }));
    let (assisted_id, less_id, theirs_id) =
        (id_of(&assisted), id_of(&assistant_less), id_of(&theirs));
    assert!(assisted.has_assistant);
    assert!(!assistant_less.has_assistant);
    assert!(!theirs.has_assistant);
    assert_ne!(
        assistant_less.agent_id, theirs.agent_id,
        "each org has its own anchor"
    );
    assert_eq!(
        store
            .agents()
            .no_assistant_anchor(org_b.id)
            .expect("reads the anchor"),
        Some(theirs.agent_id)
    );

    let listed = store
        .list_org_integrations(org_a.id, page(50), None)
        .expect("lists the channels of org A");
    assert_eq!(
        ids_of(&listed),
        BTreeSet::from([assisted_id, less_id]),
        "with and without an assistant, and nothing from org B"
    );
    assert!(!ids_of(&listed).contains(&theirs_id));
    let first = store
        .list_org_integrations(
            org_a.id,
            poph_store::Page {
                after: None,
                limit: 1,
            },
            None,
        )
        .expect("lists one channel");
    let second = store
        .list_org_integrations(
            org_a.id,
            poph_store::Page {
                after: first.first().map(|item| id_of(item).as_uuid()),
                limit: 1,
            },
            None,
        )
        .expect("lists the next channel");
    assert_eq!(first.len(), 1);
    assert_eq!(second.len(), 1);
    assert_ne!(first[0].id, second[0].id);
    assert_eq!(
        ids_of(
            &store
                .list_integrations(org_a.id, seller.id, page(50))
                .expect("per-agent listing")
        ),
        BTreeSet::from([assisted_id]),
        "the per-agent listing keeps its scope"
    );

    assert_eq!(
        store
            .get_org_integration(org_a.id, assisted_id)
            .expect("reads in its org")
            .id,
        assisted.id
    );
    assert_not_found(
        store.get_org_integration(org_b.id, assisted_id),
        "integration",
        "get with (org B, id of org A)",
    );
    assert_not_found(
        store.get_org_integration(org_a.id, theirs_id),
        "integration",
        "get with (org A, id of org B)",
    );
    assert_not_found(
        store.get_org_integration(org_a.id, IntegrationId::generate()),
        "integration",
        "get of an unknown id",
    );

    let pause = || poph_store::IntegrationChange {
        version: assisted.version,
        status: Some("inactive"),
        ..poph_store::IntegrationChange::default()
    };
    assert_not_found(
        store.update_org_integration(org_b.id, assisted_id, pause()),
        "integration",
        "update with (org B, id of org A)",
    );
    assert_not_found(
        store.delete_org_integration(org_b.id, assisted_id),
        "integration",
        "delete with (org B, id of org A)",
    );
    let untouched = store
        .get_org_integration(org_a.id, assisted_id)
        .expect("reads in its org");
    assert_eq!(untouched.status, "active");
    assert_eq!(untouched.version, assisted.version);
    assert_eq!(scenario.count("SELECT count(*) FROM integrations"), 3);

    let updated = store
        .update_org_integration(org_a.id, assisted_id, pause())
        .expect("updates in its org");
    assert_eq!(updated.status, "inactive");
    assert_eq!(updated.version, assisted.version + 1);
    assert!(updated.has_assistant);
    let stale = poph_store::IntegrationChange {
        version: assisted.version,
        status: Some("active"),
        ..poph_store::IntegrationChange::default()
    };
    match store.update_org_integration(org_a.id, assisted_id, stale) {
        Err(poph_store::StoreError::Domain(DomainError::VersionConflict {
            expected,
            current,
            ..
        })) => assert_eq!(
            (expected, current),
            (assisted.version, assisted.version + 1)
        ),
        other => panic!("expected a version conflict, got {other:?}"),
    }
    let configuration = json!({ "instance": "poph-a1", "phone": "5511999999999" });
    let updated = store
        .update_org_integration(
            org_a.id,
            assisted_id,
            poph_store::IntegrationChange {
                version: updated.version,
                configuration: Some(&configuration),
                ..poph_store::IntegrationChange::default()
            },
        )
        .expect("changes the configuration in its org");
    assert_eq!(updated.configuration["phone"], "5511999999999");
    assert!(
        updated.has_assistant,
        "a configuration change keeps the assistant flag"
    );

    store
        .delete_org_integration(org_a.id, less_id)
        .expect("deletes in its org");
    assert_not_found(
        store.delete_org_integration(org_a.id, less_id),
        "integration",
        "deleting twice",
    );
    assert_eq!(
        ids_of(
            &store
                .list_org_integrations(org_a.id, page(50), None)
                .expect("lists again")
        ),
        BTreeSet::from([assisted_id]),
    );
    assert_eq!(
        store
            .agents()
            .no_assistant_anchor(org_a.id)
            .expect("reads the anchor"),
        Some(assistant_less.agent_id),
        "the anchor outlives the channel that created it"
    );
    assert_eq!(
        store
            .get_org_integration(org_b.id, theirs_id)
            .expect("org B keeps its channel")
            .id,
        theirs.id
    );

    let before = scenario.count("SELECT count(*) FROM integrations");
    for (agent, what) in [
        (foreign.id, "create with the agent of another org"),
        (assistant_less.agent_id, "create with the reserved anchor"),
        (AgentId::generate(), "create with an unknown agent"),
    ] {
        assert_not_found(
            store.create_org_integration(
                org_a.id,
                IntegrationOwner::Agent(agent),
                "whatsapp".to_owned(),
                "active".to_owned(),
                json!({}),
                None,
            ),
            "agent",
            what,
        );
    }
    assert_eq!(
        scenario.count("SELECT count(*) FROM integrations"),
        before,
        "a refused creation writes nothing"
    );
    assert_eq!(
        store
            .list_org_integrations(org_a.id, page(50), None)
            .expect("lists the channels of org A")
            .len(),
        1,
        "a refused creation of a channel without an assistant creates nothing"
    );
}

#[test]
fn the_channel_tells_whether_it_has_an_assistant_and_its_department() {
    let scenario = Scenario::new("channel");
    let org = scenario.org("channel");
    let seller = scenario.agent(&org, "seller");
    let store = scenario.store();
    let department = DepartmentId::generate();

    let assistant_less = scenario.without_assistant(
        org.id,
        json!({ "instance": "poph-less", "department_id": department.to_string() }),
    );
    let assisted = scenario.with_assistant(org.id, seller.id, json!({ "instance": "poph-full" }));
    let (less_id, full_id) = (id_of(&assistant_less), id_of(&assisted));

    let channel = store
        .channel_integration(org.id, less_id)
        .expect("reads the channel")
        .expect("the channel exists");
    assert!(!channel.has_assistant);
    assert_eq!(channel.department_id, Some(department));
    assert_eq!(channel.agent_id, assistant_less.agent_id);
    assert_eq!(channel.kind, "whatsapp");
    assert_eq!(channel.status, "active");

    let channel = store
        .channel_integration(org.id, full_id)
        .expect("reads the channel")
        .expect("the channel exists");
    assert!(channel.has_assistant);
    assert_eq!(channel.department_id, None);
    assert_eq!(channel.agent_id, seller.id);
    assert_eq!(
        store
            .channel_integration(org.id, IntegrationId::generate())
            .expect("reads an unknown channel"),
        None
    );

    assert!(
        !store
            .get_integration(org.id, assistant_less.agent_id, less_id)
            .expect("per-agent read of the channel without an assistant")
            .has_assistant
    );
    assert!(
        store
            .get_integration(org.id, seller.id, full_id)
            .expect("per-agent read of the channel with an assistant")
            .has_assistant
    );
    assert_eq!(
        store
            .list_whatsapp_integrations()
            .expect("lists the WhatsApp channels")
            .len(),
        2,
        "the Evolution resolver still sees the channel without an assistant"
    );

    for configuration in [
        json!({ "department_id": "not-an-id" }),
        json!({ "department_id": "00000000-0000-4000-8000-000000000000" }),
        json!({ "department_id": 123 }),
        json!({ "department_id": null }),
        json!({ "department_id": { "id": "x" } }),
        json!({ "department_id": ["x"] }),
        json!({ "instance": "poph-plain" }),
        json!("a text instead of an object"),
        json!(["not", "an", "object"]),
    ] {
        let channel = scenario.without_assistant(org.id, configuration.clone());
        let read = store
            .channel_integration(org.id, id_of(&channel))
            .expect("reads the channel")
            .expect("the channel exists");
        assert_eq!(
            read.department_id, None,
            "an absent or invalid department reads as none: {configuration}"
        );
        assert!(!read.has_assistant);
    }

    let broken = scenario.without_assistant(org.id, json!({}));
    scenario
        .connection()
        .execute(
            "UPDATE integrations SET config_json = '{not json' WHERE id = ?1",
            [&broken.id],
        )
        .expect("breaks the stored configuration");
    let read = store
        .channel_integration(org.id, id_of(&broken))
        .expect("a broken configuration does not fail the read")
        .expect("the channel exists");
    assert_eq!(read.department_id, None);
    assert!(!read.has_assistant);
}
