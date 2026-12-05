use std::path::PathBuf;
use std::sync::Arc;

use poph_agent::turn::assistant_tools::{
    Caller, MAX_RESOURCE_FIELD, MAX_RESOURCES, RESOURCES, run, run_with_resources,
};
use poph_store::{
    NewAgent, NewCategory, NewConversation, NewDepartment, NewKnowledgeGroup, NewOrg, NewProduct,
    NewRecord, Store, TurnFinalization, TurnState,
};
use poph_types::config::AuthLevel;
use poph_types::{AgentId, ConversationId, DepartmentId, OrgId};
use serde_json::json;

struct Scenario {
    folder: PathBuf,
    store: Arc<Store>,
    org: OrgId,
    agent: AgentId,
    department: DepartmentId,
    product: String,
    group: String,
    case_id: String,
    queue_conversation: ConversationId,
    private_conversation: ConversationId,
    other_department_conversation: ConversationId,
}

impl Scenario {
    fn new(label: &str) -> Self {
        let folder = std::env::temp_dir().join(format!(
            "poph-assistant-tools-{label}-{}-{}",
            std::process::id(),
            AgentId::generate()
        ));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).expect("creates the folder");
        let store = Arc::new(
            Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
                .expect("opens the database"),
        );
        let org = store
            .orgs()
            .create(NewOrg {
                name: format!("Org {label}"),
                slug: format!("org-{label}-{}", AgentId::generate()),
                config_json: "{}".to_owned(),
            })
            .expect("creates the org")
            .id;
        let agent = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: "Bia Attendant".to_owned(),
                    slug: "bia".to_owned(),
                    description: "Customer assistant".to_owned(),
                    ..NewAgent::default()
                },
            )
            .expect("creates the agent")
            .id;
        let department = store
            .departments()
            .create(
                org,
                NewDepartment {
                    name: "Plans".to_owned(),
                    description: "Plan sales".to_owned(),
                },
            )
            .expect("creates the department")
            .id;
        let other_department = store
            .departments()
            .create(
                org,
                NewDepartment {
                    name: "Support".to_owned(),
                    description: "After sales".to_owned(),
                },
            )
            .expect("creates the other department")
            .id;
        store
            .department_memberships()
            .replace(org, department, &["user:ana".to_owned()])
            .expect("adds the member");
        let category = store
            .categories()
            .create(
                org,
                NewCategory {
                    name: "Services".to_owned(),
                    description: "Service catalogue".to_owned(),
                },
            )
            .expect("creates the category");
        let product = store
            .products()
            .create(
                org,
                NewProduct {
                    category_id: Some(category.id),
                    name: "Annual plan".to_owned(),
                    slug: Some("annual-plan".to_owned()),
                    description: "One year of support".to_owned(),
                    price_text: "R$ 1200".to_owned(),
                    price_cents: 120_000,
                    ..NewProduct::default()
                },
            )
            .expect("creates the product")
            .id
            .to_string();
        let group = store
            .knowledge()
            .create_group(
                org,
                NewKnowledgeGroup {
                    name: "Billing".to_owned(),
                    description: "How invoices work".to_owned(),
                },
            )
            .expect("creates the group")
            .id
            .to_string();
        let conversation = store
            .conversations()
            .create(
                org,
                NewConversation {
                    agent_id: agent,
                    integration_id: None,
                    channel: "whatsapp".to_owned(),
                    external_peer: Some("5511999990000".to_owned()),
                    target_department: Some(department),
                },
            )
            .expect("creates the conversation")
            .id;
        store
            .conversations()
            .set_customer_name(org, conversation, "Ana Silva")
            .expect("names the customer");
        let case = store
            .cases()
            .create(
                org,
                NewRecord {
                    conversation_id: None,
                    agent_id: agent,
                    channel: "whatsapp".to_owned(),
                    external_peer: Some("5511999990000".to_owned()),
                },
            )
            .expect("creates the case")
            .id
            .to_string();
        let private = store
            .conversations()
            .create(
                org,
                NewConversation {
                    agent_id: agent,
                    integration_id: None,
                    channel: "assistant".to_owned(),
                    external_peer: None,
                    target_department: None,
                },
            )
            .expect("creates the private conversation")
            .id;
        let queue_conversation = store
            .conversations()
            .create(
                org,
                NewConversation {
                    agent_id: agent,
                    integration_id: None,
                    channel: "whatsapp".to_owned(),
                    external_peer: Some("5511777770000".to_owned()),
                    target_department: None,
                },
            )
            .expect("creates the queue conversation")
            .id;
        store
            .conversations()
            .transfer(
                org,
                queue_conversation,
                Some(department),
                None,
                "{\"reason\":\"queue fixture\"}".to_owned(),
            )
            .expect("transfers the queue conversation");
        store
            .assistant()
            .create(org, "user:other", "Private", private)
            .expect("creates the private thread");
        let other_department_conversation = store
            .conversations()
            .create(
                org,
                NewConversation {
                    agent_id: agent,
                    integration_id: None,
                    channel: "whatsapp".to_owned(),
                    external_peer: Some("5511888880000".to_owned()),
                    target_department: Some(other_department),
                },
            )
            .expect("creates the other department conversation")
            .id;
        store
            .conversations()
            .assign_audited(
                org,
                other_department_conversation,
                Some("user:other".to_owned()),
                "user:admin".to_owned(),
            )
            .expect("assigns the other department conversation");
        let turn = store
            .turns()
            .start(org, conversation, Some(agent))
            .expect("starts the turn");
        store
            .turns()
            .finalise(
                org,
                turn.id,
                TurnFinalization {
                    state: Some(TurnState::Completed),
                    input_tokens: Some(120),
                    output_tokens: Some(30),
                    ..TurnFinalization::default()
                },
            )
            .expect("finalises the turn");
        Self {
            folder,
            store,
            org,
            agent,
            department,
            product,
            group,
            case_id: case,
            queue_conversation,
            private_conversation: private,
            other_department_conversation,
        }
    }

    fn caller(&self, level: AuthLevel, actor: &str) -> Caller {
        Caller::new(level, actor)
    }

    fn query(&self, caller: &Caller, arguments: serde_json::Value) -> String {
        run(self.store.as_ref(), self.org, caller, &arguments).expect("the query runs")
    }

    fn conversation(
        &self,
        label: &str,
        department: Option<DepartmentId>,
        channel: &str,
    ) -> ConversationId {
        let conversation = self
            .store
            .conversations()
            .create(
                self.org,
                NewConversation {
                    agent_id: self.agent,
                    integration_id: None,
                    channel: channel.to_owned(),
                    external_peer: Some(format!("peer-{label}")),
                    target_department: department,
                },
            )
            .expect("creates the conversation")
            .id;
        self.store
            .conversations()
            .set_customer_name(self.org, conversation, label)
            .expect("names the customer");
        conversation
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

#[test]
fn every_resource_renders_with_the_fixture_data() {
    let scenario = Scenario::new("render");
    let admin = scenario.caller(AuthLevel::Admin, "user:admin");

    let conversations = scenario.query(&admin, json!({"resource": "conversations", "limit": 5}));
    assert!(conversations.contains("conv:"), "{conversations}");
    assert!(conversations.contains("Ana_Silva"), "{conversations}");

    let queue = scenario.query(&admin, json!({"resource": "queue", "limit": 5}));
    assert!(
        queue.contains(&format!("conv:{}", scenario.queue_conversation)),
        "{queue}"
    );

    let assistants = scenario.query(&admin, json!({"resource": "assistants"}));
    assert!(
        assistants.contains(&format!("agent:{}", scenario.agent)),
        "{assistants}"
    );
    assert!(assistants.contains("Bia Attendant"), "{assistants}");

    let knowledge = scenario.query(&admin, json!({"resource": "knowledge"}));
    assert!(
        knowledge.contains(&format!("kb:{}", scenario.group)),
        "{knowledge}"
    );

    let products = scenario.query(&admin, json!({"resource": "products"}));
    assert!(
        products.contains(&format!("product:{}", scenario.product)),
        "{products}"
    );
    assert!(products.contains("Annual plan"), "{products}");

    let departments = scenario.query(&admin, json!({"resource": "departments"}));
    assert!(
        departments.contains(&format!("dept:{}", scenario.department)),
        "{departments}"
    );

    let members = scenario.query(&admin, json!({"resource": "members"}));
    assert!(members.contains("member:user:ana"), "{members}");

    let cases = scenario.query(&admin, json!({"resource": "cases"}));
    assert!(
        cases.contains(&format!("case:{}", scenario.case_id)),
        "{cases}"
    );

    let usage = scenario.query(&admin, json!({"resource": "usage", "limit": 5}));
    assert!(usage.contains("usage:total"), "{usage}");
    assert!(usage.contains("turns=1"), "{usage}");
}

#[test]
fn resource_rows_carry_kind_ref_and_compact_fields() {
    let scenario = Scenario::new("resources");
    let admin = scenario.caller(AuthLevel::Admin, "user:admin");

    let products = run_with_resources(
        scenario.store.as_ref(),
        scenario.org,
        &admin,
        &json!({"resource": "products"}),
    )
    .expect("the products query runs");
    let product = products.resources.first().expect("one product row");
    assert_eq!(product.kind, "product");
    assert_eq!(product.reference, scenario.product);
    assert_eq!(product.title, "Annual plan");
    assert!(product.subtitle.contains("1200"), "{}", product.subtitle);

    let knowledge = run_with_resources(
        scenario.store.as_ref(),
        scenario.org,
        &admin,
        &json!({"resource": "knowledge"}),
    )
    .expect("the knowledge query runs");
    let group = knowledge.resources.first().expect("one knowledge row");
    assert_eq!(group.kind, "knowledge");
    assert_eq!(group.reference, scenario.group);
    assert_eq!(group.title, "Billing");
    assert!(
        group.subtitle.contains("How invoices work"),
        "{}",
        group.subtitle
    );

    for row in products.resources.iter().chain(&knowledge.resources) {
        assert!(
            row.title.chars().count() <= MAX_RESOURCE_FIELD,
            "title too long: {}",
            row.title
        );
        assert!(
            row.subtitle.chars().count() <= MAX_RESOURCE_FIELD,
            "subtitle too long: {}",
            row.subtitle
        );
    }
}

#[test]
fn a_query_publishes_at_most_ten_resources() {
    let scenario = Scenario::new("resources-cap");
    let admin = scenario.caller(AuthLevel::Admin, "user:admin");
    for index in 0..15 {
        scenario.conversation(
            &format!("Resource customer {index}"),
            Some(scenario.department),
            "whatsapp",
        );
    }
    let result = run_with_resources(
        scenario.store.as_ref(),
        scenario.org,
        &admin,
        &json!({"resource": "conversations", "limit": 20}),
    )
    .expect("the conversations query runs");
    assert_eq!(result.resources.len(), MAX_RESOURCES);
    assert!(
        result
            .text
            .lines()
            .filter(|line| line.starts_with("conv:"))
            .count()
            > MAX_RESOURCES,
        "{}",
        result.text
    );
}

#[test]
fn read_actor_is_refused_usage_and_members() {
    let scenario = Scenario::new("read");
    let reader = scenario.caller(AuthLevel::Read, "user:ana");
    for resource in ["usage", "members"] {
        let error = run(
            scenario.store.as_ref(),
            scenario.org,
            &reader,
            &json!({"resource": resource}),
        )
        .expect_err("the read actor is refused");
        assert_eq!(error.reason, "forbidden", "{error}");
        assert!(error.to_string().contains("admin"), "{error}");
    }
    let writer = scenario.caller(AuthLevel::Write, "user:ana");
    assert!(
        run(
            scenario.store.as_ref(),
            scenario.org,
            &writer,
            &json!({"resource": "usage"}),
        )
        .is_err()
    );
}

#[test]
fn another_user_private_conversation_never_appears() {
    let scenario = Scenario::new("privacy");
    let admin = scenario.caller(AuthLevel::Admin, "user:admin");
    let result = scenario.query(&admin, json!({"resource": "conversations", "limit": 20}));
    assert!(
        !result.contains(&scenario.private_conversation.to_string()),
        "the private assistant conversation leaked: {result}"
    );
    assert!(
        !result.contains("Private"),
        "the private assistant thread title leaked: {result}"
    );

    let writer = scenario.caller(AuthLevel::Write, "user:ana");
    let result = scenario.query(&writer, json!({"resource": "conversations", "limit": 20}));
    assert!(
        !result.contains(&scenario.other_department_conversation.to_string()),
        "a conversation of another department leaked: {result}"
    );
}

#[test]
fn unknown_resource_lists_the_valid_ones() {
    let scenario = Scenario::new("unknown");
    let admin = scenario.caller(AuthLevel::Admin, "user:admin");
    let error = run(
        scenario.store.as_ref(),
        scenario.org,
        &admin,
        &json!({"resource": "orders"}),
    )
    .expect_err("the unknown resource fails");
    for resource in RESOURCES {
        assert!(error.to_string().contains(resource), "{error}");
    }
}

#[test]
fn twenty_row_page_stays_under_four_hundred_tokens() {
    let scenario = Scenario::new("budget");
    let admin = scenario.caller(AuthLevel::Admin, "user:admin");
    for index in 0..25 {
        scenario.conversation(
            &format!("Customer {index} with a long name"),
            Some(scenario.department),
            "whatsapp",
        );
    }
    let result = scenario.query(&admin, json!({"resource": "conversations", "limit": 20}));
    let estimated = result.chars().count().div_ceil(4);
    assert!(estimated < 400, "estimated {estimated} tokens: {result}");
    assert!(result.contains("total="), "the total is missing: {result}");
}

#[test]
fn limit_is_capped_at_twenty() {
    let scenario = Scenario::new("limit");
    let admin = scenario.caller(AuthLevel::Admin, "user:admin");
    for index in 0..25 {
        scenario.conversation(
            &format!("Customer {index}"),
            Some(scenario.department),
            "whatsapp",
        );
    }
    let result = scenario.query(&admin, json!({"resource": "conversations", "limit": 100}));
    let rows = result
        .lines()
        .filter(|line| line.starts_with("conv:"))
        .count();
    assert_eq!(rows, 20, "{result}");
    assert!(result.contains("total=28"), "{result}");
}

#[test]
fn filters_are_applied_to_the_query() {
    let scenario = Scenario::new("filter");
    let admin = scenario.caller(AuthLevel::Admin, "user:admin");
    for index in 0..3 {
        scenario.conversation(
            &format!("Target {index}"),
            Some(scenario.department),
            "whatsapp",
        );
    }
    let result = scenario.query(
        &admin,
        json!({"resource": "conversations", "filter": {"search": "Target"}}),
    );
    assert_eq!(
        result
            .lines()
            .filter(|line| line.starts_with("conv:"))
            .count(),
        3,
        "{result}"
    );
    let result = scenario.query(
        &admin,
        json!({"resource": "departments", "filter": {"status": "inactive"}}),
    );
    assert!(result.starts_with("no rows"), "{result}");
    let error = run(
        scenario.store.as_ref(),
        scenario.org,
        &admin,
        &json!({"resource": "products", "filter": {"period": "7d"}}),
    )
    .expect_err("the unsupported filter fails");
    assert!(error.to_string().contains("period"), "{error}");
}

#[test]
fn invalid_arguments_are_refused() {
    let scenario = Scenario::new("invalid");
    let admin = scenario.caller(AuthLevel::Admin, "user:admin");
    let error = run(
        scenario.store.as_ref(),
        scenario.org,
        &admin,
        &json!({"resource": "conversations", "limit": 0}),
    )
    .expect_err("limit zero fails");
    assert!(error.to_string().contains("at least 1"), "{error}");
    let error = run(
        scenario.store.as_ref(),
        scenario.org,
        &admin,
        &json!({"resource": "conversations", "filter": {"unknown": true}}),
    )
    .expect_err("the unknown filter fails");
    assert!(error.to_string().contains("unknown"), "{error}");
}
