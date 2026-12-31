use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use poph_store::{
    AdminIntegration, ConversationVisibility, FilterConversations, IntegrationOwner,
    NewChannelInboxItem, NewDepartment, NewOrg, NewPushSubscription, Org, Page, Store,
};
use poph_types::{ConversationId, DepartmentId, IntegrationId};
use serde_json::json;

struct Scenario {
    folder: PathBuf,
    store: Option<Store>,
}

impl Scenario {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!(
            "poph-member-visibility-{label}-{}-{n}",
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

    fn department(&self, org: &Org, name: &str) -> DepartmentId {
        self.store()
            .departments()
            .create(
                org.id,
                NewDepartment {
                    name: name.to_owned(),
                    description: String::new(),
                },
            )
            .expect("creates the department")
            .id
    }

    fn member_channel(&self, org: &Org, owner: &str) -> AdminIntegration {
        self.store()
            .create_org_integration(
                org.id,
                IntegrationOwner::Member(owner.to_owned()),
                "whatsapp".to_owned(),
                "active".to_owned(),
                json!({}),
                None,
            )
            .expect("creates the member-owned channel")
    }

    fn subscribe(&self, org: &Org, actor: &str, endpoint: &str) {
        self.store()
            .push_subscriptions()
            .register(
                org.id,
                actor,
                NewPushSubscription {
                    endpoint: endpoint.to_owned(),
                    p256dh: "p256dh".to_owned(),
                    auth: "auth".to_owned(),
                },
            )
            .expect("registers the subscription");
    }

    fn set_assignee(&self, conversation: ConversationId, owner: &str) {
        let conn =
            rusqlite::Connection::open(self.folder.join("harness.db")).expect("opens the database");
        conn.execute_batch("PRAGMA busy_timeout = 5000;")
            .expect("sets the busy timeout");
        conn.execute(
            "UPDATE conversations SET assignee_id = ?1, assigned_at = ?2 WHERE id = ?3",
            rusqlite::params![owner, self.store().now(), conversation.to_string()],
        )
        .expect("sets the assignee");
    }

    fn set_personal_owner(&self, conversation: ConversationId, owner: &str) {
        let conn =
            rusqlite::Connection::open(self.folder.join("harness.db")).expect("opens the database");
        conn.execute_batch("PRAGMA busy_timeout = 5000;")
            .expect("sets the busy timeout");
        conn.execute(
            "UPDATE conversations SET personal_owner_id = ?1 WHERE id = ?2",
            rusqlite::params![owner, conversation.to_string()],
        )
        .expect("sets the personal owner");
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        self.store = None;
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn integration_id(channel: &AdminIntegration) -> IntegrationId {
    channel.id.parse().expect("integration id")
}

fn entry(integration: IntegrationId, peer: &str, external_id: &str) -> NewChannelInboxItem {
    NewChannelInboxItem {
        integration_id: integration,
        channel: "whatsapp".to_owned(),
        external_id: external_id.to_owned(),
        peer: peer.to_owned(),
        event_json: "{}".to_owned(),
        text: "hello".to_owned(),
        attachments: Vec::new(),
        customer_name: None,
    }
}

struct ActorCase {
    label: &'static str,
    actor: &'static str,
    operator: bool,
    departments: Vec<DepartmentId>,
    sees_owned: bool,
    sees_reassigned: bool,
    all: u64,
    mine: u64,
    push_owned: bool,
    push_reassigned: bool,
}

fn expected_ids(
    owned: ConversationId,
    reassigned: ConversationId,
    sees_owned: bool,
    sees_reassigned: bool,
) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    if sees_owned {
        ids.insert(owned.to_string());
    }
    if sees_reassigned {
        ids.insert(reassigned.to_string());
    }
    ids
}

#[test]
fn personal_conversation_visibility_is_shared_by_list_counts_sse_and_push() {
    let scenario = Scenario::new("matrix");
    let store = scenario.store();
    let org = scenario.org("matrix");
    let channel = scenario.member_channel(&org, "user:alice");
    let integration = integration_id(&channel);

    let owned = store
        .inbox()
        .receive_from_channel(org.id, entry(integration, "5511999990100", "MSG-1"))
        .expect("receives the first message")
        .message
        .conversation_id;
    scenario.set_assignee(owned, "user:alice");
    scenario.set_personal_owner(owned, "user:alice");

    let reassigned = store
        .inbox()
        .receive_from_channel(org.id, entry(integration, "5511999990101", "MSG-2"))
        .expect("receives the second message")
        .message
        .conversation_id;
    scenario.set_assignee(reassigned, "user:bob");
    scenario.set_personal_owner(reassigned, "user:alice");

    let support = scenario.department(&org, "Support");
    store
        .department_memberships()
        .replace(org.id, support, &["user:dave".to_owned()])
        .expect("adds the department member");

    let subscribed = [
        "user:alice",
        "user:bob",
        "user:carol",
        "user:dave",
        "user:manager",
        "token:org",
    ];
    for (index, actor) in subscribed.iter().enumerate() {
        scenario.subscribe(&org, actor, &format!("https://push.example.test/{index}"));
    }

    let owned_targets: BTreeSet<String> = store
        .push_subscriptions()
        .targets(org.id, owned)
        .expect("reads the targets")
        .into_iter()
        .map(|target| target.subscription.actor_id)
        .collect();
    let reassigned_targets: BTreeSet<String> = store
        .push_subscriptions()
        .targets(org.id, reassigned)
        .expect("reads the targets")
        .into_iter()
        .map(|target| target.subscription.actor_id)
        .collect();
    assert_eq!(
        owned_targets,
        BTreeSet::from(["user:alice".to_owned()]),
        "the personal owner is the only push target"
    );
    assert_eq!(
        reassigned_targets,
        BTreeSet::from(["user:alice".to_owned()]),
        "the assignee does not receive push for another person's conversation"
    );

    let cases = [
        ActorCase {
            label: "personal owner",
            actor: "user:alice",
            operator: true,
            departments: Vec::new(),
            sees_owned: true,
            sees_reassigned: true,
            all: 2,
            mine: 1,
            push_owned: true,
            push_reassigned: true,
        },
        ActorCase {
            label: "assignee after reassignment",
            actor: "user:bob",
            operator: true,
            departments: Vec::new(),
            sees_owned: false,
            sees_reassigned: false,
            all: 0,
            mine: 0,
            push_owned: false,
            push_reassigned: false,
        },
        ActorCase {
            label: "second operator",
            actor: "user:carol",
            operator: true,
            departments: Vec::new(),
            sees_owned: false,
            sees_reassigned: false,
            all: 0,
            mine: 0,
            push_owned: false,
            push_reassigned: false,
        },
        ActorCase {
            label: "operator in a department",
            actor: "user:dave",
            operator: true,
            departments: vec![support],
            sees_owned: false,
            sees_reassigned: false,
            all: 0,
            mine: 0,
            push_owned: false,
            push_reassigned: false,
        },
        ActorCase {
            label: "manager",
            actor: "user:manager",
            operator: false,
            departments: Vec::new(),
            sees_owned: false,
            sees_reassigned: false,
            all: 0,
            mine: 0,
            push_owned: false,
            push_reassigned: false,
        },
        ActorCase {
            label: "org token",
            actor: "token:org",
            operator: false,
            departments: Vec::new(),
            sees_owned: false,
            sees_reassigned: false,
            all: 0,
            mine: 0,
            push_owned: false,
            push_reassigned: false,
        },
    ];

    for case in &cases {
        let expected = expected_ids(owned, reassigned, case.sees_owned, case.sees_reassigned);
        let filter = FilterConversations {
            visibility: case.operator.then(|| ConversationVisibility {
                actor_id: case.actor.to_owned(),
                departments: case.departments.clone(),
            }),
            viewer: Some(case.actor.to_owned()),
            person: (case.actor != "token:org").then(|| case.actor.to_owned()),
            ..FilterConversations::default()
        };
        let listed: BTreeSet<String> = store
            .conversations()
            .list_filter(org.id, &filter, Page::with_limit(50))
            .expect("lists the conversations")
            .into_iter()
            .map(|conversation| conversation.id.to_string())
            .collect();
        assert_eq!(listed, expected, "list for {}", case.label);

        let counts = store
            .conversations()
            .counts(org.id, &filter, case.actor)
            .expect("counts the conversations");
        assert_eq!(counts.all, case.all, "all counter for {}", case.label);
        assert_eq!(counts.mine, case.mine, "mine counter for {}", case.label);

        let viewer = case.operator.then_some(case.actor);
        let events: BTreeSet<String> = store
            .org_events()
            .list_visible_since(org.id, viewer, None, 1_000)
            .expect("reads the visible events")
            .into_iter()
            .filter_map(|event| event.conversation_id.map(|id| id.to_string()))
            .collect();
        assert_eq!(events, expected, "SSE events for {}", case.label);

        assert_eq!(
            owned_targets.contains(case.actor),
            case.push_owned,
            "push target for the owned conversation and {}",
            case.label
        );
        assert_eq!(
            reassigned_targets.contains(case.actor),
            case.push_reassigned,
            "push target for the reassigned conversation and {}",
            case.label
        );
    }
}

#[test]
fn channels_without_member_owner_keep_existing_visibility() {
    let scenario = Scenario::new("ordinary");
    let store = scenario.store();
    let org = scenario.org("ordinary");
    let agent = store
        .agents()
        .create(
            org.id,
            poph_store::NewAgent {
                name: "Assistant".to_owned(),
                slug: "assistant".to_owned(),
                ..poph_store::NewAgent::default()
            },
        )
        .expect("creates the agent");
    let integration = store
        .create_integration(org.id, agent.id, "whatsapp".to_owned(), "active".to_owned())
        .expect("creates the integration");
    let integration_id: IntegrationId = integration.id.parse().expect("integration id");
    let support = scenario.department(&org, "Support");
    store
        .department_memberships()
        .replace(org.id, support, &["user:dave".to_owned()])
        .expect("adds the department member");
    let conversation = store
        .conversations()
        .create(
            org.id,
            poph_store::NewConversation {
                agent_id: agent.id,
                integration_id: Some(integration_id),
                channel: "whatsapp".to_owned(),
                external_peer: Some("5511999990200".to_owned()),
                target_department: Some(support),
            },
        )
        .expect("creates the conversation");
    store
        .conversations()
        .assign_audited(
            org.id,
            conversation.id,
            Some("user:bob".to_owned()),
            "user:manager".to_owned(),
        )
        .expect("assigns another operator");
    scenario.subscribe(&org, "user:bob", "https://push.example.test/bob");
    scenario.subscribe(&org, "user:dave", "https://push.example.test/dave");
    scenario.subscribe(&org, "user:carol", "https://push.example.test/carol");

    let dave = FilterConversations {
        visibility: Some(ConversationVisibility {
            actor_id: "user:dave".to_owned(),
            departments: vec![support],
        }),
        ..FilterConversations::default()
    };
    let dave_list = store
        .conversations()
        .list_filter(org.id, &dave, Page::with_limit(50))
        .expect("lists for the department operator");
    assert_eq!(dave_list.len(), 1);
    let dave_counts = store
        .conversations()
        .counts(org.id, &dave, "user:dave")
        .expect("counts for the department operator");
    assert_eq!(dave_counts.all, 1);
    let dave_events = store
        .org_events()
        .list_visible_since(org.id, Some("user:dave"), None, 1_000)
        .expect("reads events for the department operator");
    assert_eq!(dave_events.len(), 2);

    let carol = FilterConversations {
        visibility: Some(ConversationVisibility {
            actor_id: "user:carol".to_owned(),
            departments: Vec::new(),
        }),
        ..FilterConversations::default()
    };
    let carol_list = store
        .conversations()
        .list_filter(org.id, &carol, Page::with_limit(50))
        .expect("lists for the second operator");
    assert!(carol_list.is_empty());
    let carol_events = store
        .org_events()
        .list_visible_since(org.id, Some("user:carol"), None, 1_000)
        .expect("reads events for the second operator");
    assert!(carol_events.is_empty());

    let targets: BTreeSet<String> = store
        .push_subscriptions()
        .targets(org.id, conversation.id)
        .expect("reads the targets")
        .into_iter()
        .map(|target| target.subscription.actor_id)
        .collect();
    assert_eq!(
        targets,
        BTreeSet::from(["user:bob".to_owned(), "user:dave".to_owned()])
    );
}
