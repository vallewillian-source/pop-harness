use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

use poph_store::{
    Agent, Conversation, ConversationStatus, ConversationVisibility, Direction,
    FilterConversations, IntegrationOwner, LineFilter, NewAgent, NewConversation, NewDepartment,
    NewMessage, NewOrg, OrderConversations, Org, Origin, Page, Role, Store,
};
use poph_types::{ConversationId, DepartmentId, IntegrationId, OrgId};
use serde_json::json;

struct Scenario {
    folder: PathBuf,
    store: Arc<Store>,
}

impl Scenario {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!(
            "poph-conversation-filters-{label}-{}-{n}",
            std::process::id()
        ));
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

    fn agent(&self, org: &Org, slug: &str) -> Agent {
        self.store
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

    fn conversation(&self, org: &Org, agent: &Agent, peer: Option<&str>) -> Conversation {
        self.store
            .conversations()
            .create(
                org.id,
                NewConversation {
                    agent_id: agent.id,
                    integration_id: None,
                    channel: "whatsapp".to_owned(),
                    external_peer: peer.map(str::to_owned),
                    target_department: None,
                },
            )
            .expect("creates the conversation")
    }

    fn integration(&self, org: &Org, owner: IntegrationOwner) -> IntegrationId {
        let created = self
            .store
            .create_org_integration(
                org.id,
                owner,
                "whatsapp".to_owned(),
                "active".to_owned(),
                json!({}),
                None,
            )
            .expect("creates the integration");
        created.id.parse().expect("integration id")
    }

    fn conversation_on(
        &self,
        org: &Org,
        agent_id: poph_types::AgentId,
        integration_id: Option<IntegrationId>,
        channel: &str,
        peer: &str,
    ) -> Conversation {
        self.store
            .conversations()
            .create(
                org.id,
                NewConversation {
                    agent_id,
                    integration_id,
                    channel: channel.to_owned(),
                    external_peer: Some(peer.to_owned()),
                    target_department: None,
                },
            )
            .expect("creates the conversation")
    }

    fn assign(&self, org: OrgId, conversation: ConversationId, actor: &str) {
        self.store
            .conversations()
            .assign_audited(
                org,
                conversation,
                Some(actor.to_owned()),
                "user:manager".to_owned(),
            )
            .expect("assigns the conversation");
    }

    fn inbound(&self, org: OrgId, conversation: ConversationId) {
        self.store
            .messages()
            .write(
                org,
                NewMessage {
                    conversation_id: conversation,
                    direction: Direction::Inbound,
                    role: Role::User,
                    origin: Origin::Agent,
                    author_name: None,
                    text: "hello".to_owned(),
                    attachments_json: "[]".to_owned(),
                    external_id: None,
                    turn_id: None,
                },
            )
            .expect("writes the inbound message");
    }

    fn list(&self, org: OrgId, filter: &FilterConversations) -> Vec<ConversationId> {
        self.store
            .conversations()
            .list_filter(org, filter, Page::with_limit(200))
            .expect("list with filter")
            .into_iter()
            .map(|c| c.id)
            .collect()
    }

    fn set_personal_owner(&self, conversation: ConversationId, owner: Option<&str>) {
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
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn filter_peer(peer: &str) -> FilterConversations {
    FilterConversations {
        external_peer: Some(peer.to_owned()),
        status: None,
        ..Default::default()
    }
}

#[test]
fn customer_filter_finds_only_its_conversations_in_org() {
    let c = Scenario::new("peer");
    let a = c.org("a");
    let b = c.org("b");
    let agent_a = c.agent(&a, "a");
    let agent_b = c.agent(&b, "b");

    let c1 = c.conversation(&a, &agent_a, Some("5511"));
    let c2 = c.conversation(&a, &agent_a, Some("5511"));
    let _c3 = c.conversation(&a, &agent_a, Some("5522"));
    let d1 = c.conversation(&b, &agent_b, Some("5511"));

    let from_a = c.list(a.id, &filter_peer("5511"));
    assert_eq!(
        from_a,
        vec![c1.id, c2.id],
        "only the two conversations of the client, in org A"
    );

    let from_b = c.list(b.id, &filter_peer("5511"));
    assert_eq!(
        from_b,
        vec![d1.id],
        "the client of another org does not appear in this org filter"
    );
    assert!(
        c.list(a.id, &filter_peer("9999")).is_empty(),
        "a client without a conversation returns an empty list"
    );
}

#[test]
fn situation_filter_and_both_together() {
    let c = Scenario::new("situation");
    let org = c.org("a");
    let agent = c.agent(&org, "a");
    let opened = c.conversation(&org, &agent, Some("5511"));
    let transferred = c.conversation(&org, &agent, Some("5511"));
    let closed = c.conversation(&org, &agent, Some("5522"));
    let transferred_from_other = c.conversation(&org, &agent, Some("5522"));

    c.store
        .conversations()
        .transfer(org.id, transferred.id, None, None, "{}".to_owned())
        .expect("transfere");
    c.store
        .conversations()
        .change_status(org.id, closed.id, 1, ConversationStatus::Closed, None)
        .expect("closes");
    c.store
        .conversations()
        .transfer(
            org.id,
            transferred_from_other.id,
            None,
            None,
            "{}".to_owned(),
        )
        .expect("transfere a quarta");

    let only_transferred = FilterConversations {
        status: Some(ConversationStatus::Transferred),
        external_peer: None,
        ..Default::default()
    };
    assert_eq!(
        c.list(org.id, &only_transferred),
        vec![transferred.id, transferred_from_other.id]
    );

    let only_closed = FilterConversations {
        status: Some(ConversationStatus::Closed),
        external_peer: None,
        ..Default::default()
    };
    assert_eq!(c.list(org.id, &only_closed), vec![closed.id]);

    let only_open = FilterConversations {
        status: Some(ConversationStatus::Open),
        external_peer: None,
        ..Default::default()
    };
    assert_eq!(c.list(org.id, &only_open), vec![opened.id]);

    let client_and_transferred = FilterConversations {
        status: Some(ConversationStatus::Transferred),
        external_peer: Some("5511".to_owned()),
        ..Default::default()
    };
    assert_eq!(
        c.list(org.id, &client_and_transferred),
        vec![transferred.id],
        "client and situation together return only the conversation matching both"
    );
}

#[test]
fn without_filter_listing_is_by_id_with_cursor() {
    let c = Scenario::new("without-filter");
    let org = c.org("a");
    let agent = c.agent(&org, "a");
    let ids: Vec<ConversationId> = (0..5)
        .map(|n| {
            c.conversation(&org, &agent, Some(format!("55{n}").as_str()))
                .id
        })
        .collect();

    let empty = FilterConversations::default();
    let first = c
        .store
        .conversations()
        .list_filter(org.id, &empty, Page::with_limit(2))
        .expect("page 1");
    assert_eq!(first.iter().map(|c| c.id).collect::<Vec<_>>(), ids[..2]);

    let second = c
        .store
        .conversations()
        .list_filter(
            org.id,
            &empty,
            Page {
                after: Some(ids[1].as_uuid()),
                limit: 2,
            },
        )
        .expect("page 2");
    assert_eq!(
        second.iter().map(|c| c.id).collect::<Vec<_>>(),
        ids[2..4],
        "the cursor is the last id of the previous page"
    );
}

#[test]
fn recent_order_uses_activity_breaks_ties_by_id_and_respects_limit() {
    let c = Scenario::new("recent");
    let org = c.org("a");
    let agent = c.agent(&org, "a");
    let c1 = c.conversation(&org, &agent, Some("5511"));
    let c2 = c.conversation(&org, &agent, Some("5522"));
    let c3 = c.conversation(&org, &agent, Some("5533"));

    c.store
        .conversations()
        .touch(org.id, c1.id, 9_000_000)
        .expect("touches c1");
    c.store
        .conversations()
        .touch(org.id, c3.id, 9_000_000)
        .expect("touches c3");

    let without = FilterConversations::default();
    let sorted: Vec<ConversationId> = c
        .store
        .conversations()
        .list_recents(org.id, &without, 50)
        .expect("recent")
        .iter()
        .map(|c| c.id)
        .collect();
    assert_eq!(
        sorted,
        vec![c3.id, c1.id, c2.id],
        "decreasing activity; a tie on the same activity goes by the larger id first"
    );

    let two = c
        .store
        .conversations()
        .list_recents(org.id, &without, 2)
        .expect("limit 2");
    assert_eq!(
        two.iter().map(|c| c.id).collect::<Vec<_>>(),
        vec![c3.id, c1.id]
    );

    let only_client = c
        .store
        .conversations()
        .list_recents(org.id, &filter_peer("5522"), 50)
        .expect("recent of the client");
    assert_eq!(
        only_client.iter().map(|c| c.id).collect::<Vec<_>>(),
        vec![c2.id],
        "the recent order also respects the client filter"
    );
}

#[test]
fn customer_query_plan_uses_new_index_and_does_not_scan_table() {
    let c = Scenario::new("plan");
    let org = c.org("a");
    let agent = c.agent(&org, "a");
    for n in 0..3 {
        c.conversation(&org, &agent, Some(format!("55{n}").as_str()));
    }

    let by_client = FilterConversations {
        external_peer: Some("5511".to_owned()),
        status: Some(ConversationStatus::Open),
        ..Default::default()
    };
    for order in [OrderConversations::Id, OrderConversations::Recent] {
        let plan = c
            .store
            .conversations()
            .listing_plan(org.id, &by_client, order)
            .expect("plan");
        let text = plan.join(" | ");
        assert!(
            text.contains("ix_conversations_org_peer_id"),
            "the plan does not use the new index ({order:?}): {text}"
        );
        assert!(
            text.contains("external_peer=?"),
            "the search does not use the client column ({order:?}): {text}"
        );
        if order == OrderConversations::Id {
            assert!(
                !text.contains("TEMP B-TREE"),
                "the order by id comes from the index, without temporary sorting: {text}"
            );
        }
        assert!(
            !text.contains("SCAN conversations"),
            "the query scans the whole table ({order:?}): {text}"
        );
    }
}

#[test]
fn customer_identifier_is_peer_without_space_or_id_when_empty() {
    let c = Scenario::new("identifier");
    let org = c.org("a");
    let agent = c.agent(&org, "a");

    let normal = c.conversation(&org, &agent, Some("5511999999999"));
    assert_eq!(normal.identifier_client(), "5511999999999");

    let with_spaces = c.conversation(&org, &agent, Some("  5511999999999  "));
    assert_eq!(
        with_spaces.identifier_client(),
        "5511999999999",
        "the identifier comes out without surrounding spaces"
    );

    let empty = c.conversation(&org, &agent, Some("   "));
    assert_eq!(
        empty.identifier_client(),
        empty.id.to_string(),
        "a peer with only spaces falls back to the conversation id"
    );

    let without_peer = c.conversation(&org, &agent, None);
    assert_eq!(
        without_peer.identifier_client(),
        without_peer.id.to_string()
    );

    let found_items = c.list(org.id, &filter_peer(&normal.identifier_client()));
    assert!(
        found_items.contains(&normal.id),
        "the room identifier finds the conversation through the client filter"
    );
}

#[test]
fn last_activity_filter_brings_only_stalled_conversations_of_org() {
    let c = Scenario::new("inatividade");
    let org = c.org("a");
    let other = c.org("b");
    let agent = c.agent(&org, "a");
    let agent_b = c.agent(&other, "b");
    let first = c.conversation(&org, &agent, Some("5511"));
    let second = c.conversation(&org, &agent, Some("5522"));
    let third = c.conversation(&org, &agent, Some("5533"));
    let foreign = c.conversation(&other, &agent_b, Some("5511"));
    assert!(foreign.created_at >= third.created_at);

    let stalled_until = FilterConversations {
        last_activity_before: Some(second.created_at + 1),
        ..Default::default()
    };
    assert_eq!(c.list(org.id, &stalled_until), vec![first.id, second.id]);

    let nothing = FilterConversations {
        last_activity_before: Some(first.created_at),
        ..Default::default()
    };
    assert!(c.list(org.id, &nothing).is_empty());

    let open_stalled = FilterConversations {
        status: Some(ConversationStatus::Open),
        external_peer: None,
        last_activity_before: Some(second.created_at + 1),
        ..Default::default()
    };
    assert_eq!(c.list(org.id, &open_stalled), vec![first.id, second.id]);

    c.store
        .conversations()
        .change_status(org.id, first.id, 1, ConversationStatus::Closed, None)
        .expect("closes the first");
    assert_eq!(c.list(org.id, &open_stalled), vec![second.id]);
}

fn id_set(ids: &[ConversationId]) -> BTreeSet<String> {
    ids.iter().map(|id| id.to_string()).collect()
}

fn expected_set(ids: &[ConversationId]) -> BTreeSet<String> {
    id_set(ids)
}

#[test]
fn line_filter_splits_company_and_personal_in_list_and_counts() {
    let c = Scenario::new("line");
    let org = c.org("a");
    let agent = c.agent(&org, "seller");
    let company_ai_line = c.integration(&org, IntegrationOwner::Agent(agent.id));
    let company_none_line = c.integration(&org, IntegrationOwner::None);
    let anchor = c
        .store
        .agents()
        .no_assistant_anchor(org.id)
        .expect("reads the anchor")
        .expect("anchor exists");
    let personal_a_line = c.integration(&org, IntegrationOwner::Member("user:alice".to_owned()));
    let personal_b_line = c.integration(&org, IntegrationOwner::Member("user:bob".to_owned()));

    let company_ai = c.conversation_on(&org, agent.id, Some(company_ai_line), "whatsapp", "5501");
    let company_none = c.conversation_on(&org, anchor, Some(company_none_line), "whatsapp", "5502");
    let company_without_line = c.conversation_on(&org, agent.id, None, "whatsapp", "5503");
    let personal_a = c.conversation_on(&org, anchor, Some(personal_a_line), "whatsapp", "5504");
    let personal_b_assigned_alice =
        c.conversation_on(&org, anchor, Some(personal_b_line), "whatsapp", "5505");
    let personal_b_assigned_carol =
        c.conversation_on(&org, anchor, Some(personal_b_line), "whatsapp", "5506");
    let internal = c.conversation_on(&org, agent.id, None, "internal", "5507");

    c.assign(org.id, company_ai.id, "user:alice");
    c.assign(org.id, personal_a.id, "user:bob");
    c.assign(org.id, personal_b_assigned_alice.id, "user:alice");
    c.assign(org.id, personal_b_assigned_carol.id, "user:carol");
    c.inbound(org.id, company_ai.id);
    c.inbound(org.id, personal_a.id);

    let department = c
        .store
        .departments()
        .create(
            org.id,
            NewDepartment {
                name: "Support".to_owned(),
                description: String::new(),
            },
        )
        .expect("creates the department");
    c.store
        .conversations()
        .transfer(
            org.id,
            company_none.id,
            Some(department.id),
            None,
            "{}".to_owned(),
        )
        .expect("transfers the company conversation to the queue");
    let carol_personal = c.conversation_on(&org, anchor, Some(personal_b_line), "whatsapp", "5508");
    c.store
        .conversations()
        .transfer(
            org.id,
            carol_personal.id,
            Some(department.id),
            None,
            "{}".to_owned(),
        )
        .expect("transfers the personal conversation to the queue");
    c.set_personal_owner(personal_a.id, Some("user:alice"));
    c.set_personal_owner(personal_b_assigned_alice.id, Some("user:bob"));
    c.set_personal_owner(personal_b_assigned_carol.id, Some("user:carol"));
    c.set_personal_owner(carol_personal.id, Some("user:carol"));

    let all = FilterConversations::default();
    assert_eq!(
        id_set(&c.list(org.id, &all)),
        expected_set(&[
            company_ai.id,
            company_none.id,
            company_without_line.id,
            personal_a.id,
            personal_b_assigned_alice.id,
            personal_b_assigned_carol.id,
            carol_personal.id,
        ]),
        "absent line lists every non-internal conversation, as before"
    );

    let company = FilterConversations {
        line: LineFilter::Company,
        ..Default::default()
    };
    assert_eq!(
        id_set(&c.list(org.id, &company)),
        expected_set(&[company_ai.id, company_none.id, company_without_line.id]),
        "company excludes every personal row"
    );

    let personal = FilterConversations {
        line: LineFilter::Personal { owner: None },
        ..Default::default()
    };
    assert_eq!(
        id_set(&c.list(org.id, &personal)),
        expected_set(&[
            personal_a.id,
            personal_b_assigned_alice.id,
            personal_b_assigned_carol.id,
            carol_personal.id,
        ]),
        "personal lists every personal conversation, on any line"
    );

    let personal_alice = FilterConversations {
        line: LineFilter::Personal {
            owner: Some("user:alice".to_owned()),
        },
        viewer: Some("user:alice".to_owned()),
        person: Some("user:alice".to_owned()),
        ..Default::default()
    };
    assert_eq!(
        id_set(&c.list(org.id, &personal_alice)),
        expected_set(&[personal_a.id]),
        "my personal conversations follow the conversation owner, not the line owner or the assignee"
    );

    let personal_bob = FilterConversations {
        line: LineFilter::Personal {
            owner: Some("user:bob".to_owned()),
        },
        viewer: Some("user:bob".to_owned()),
        person: Some("user:bob".to_owned()),
        ..Default::default()
    };
    assert_eq!(
        id_set(&c.list(org.id, &personal_bob)),
        expected_set(&[personal_b_assigned_alice.id]),
        "personal with owner bob is his owned conversation on his line"
    );

    let personal_carol = FilterConversations {
        line: LineFilter::Personal {
            owner: Some("user:carol".to_owned()),
        },
        viewer: Some("user:carol".to_owned()),
        person: Some("user:carol".to_owned()),
        ..Default::default()
    };
    assert_eq!(
        id_set(&c.list(org.id, &personal_carol)),
        expected_set(&[personal_b_assigned_carol.id, carol_personal.id]),
        "personal with owner carol includes her conversation on bob's line"
    );

    let alice_all_lines = FilterConversations {
        viewer: Some("user:alice".to_owned()),
        person: Some("user:alice".to_owned()),
        ..Default::default()
    };
    assert_eq!(
        id_set(&c.list(org.id, &alice_all_lines)),
        expected_set(&[
            company_ai.id,
            company_none.id,
            company_without_line.id,
            personal_a.id,
        ]),
        "alice sees company conversations and only her own personal conversation"
    );

    let manager_all_lines = FilterConversations {
        viewer: Some("user:manager".to_owned()),
        person: Some("user:manager".to_owned()),
        ..Default::default()
    };
    assert_eq!(
        id_set(&c.list(org.id, &manager_all_lines)),
        expected_set(&[company_ai.id, company_none.id, company_without_line.id]),
        "a manager sees company conversations and no other personal conversation"
    );

    let token_all_lines = FilterConversations {
        viewer: Some("token:org".to_owned()),
        person: None,
        ..Default::default()
    };
    assert_eq!(
        id_set(&c.list(org.id, &token_all_lines)),
        expected_set(&[company_ai.id, company_none.id, company_without_line.id]),
        "an org token sees only company conversations"
    );

    let company_counts = c
        .store
        .conversations()
        .counts(org.id, &company, "user:alice")
        .expect("reads the company counts");
    assert_eq!(
        company_counts.all, 3,
        "company counts exclude personal rows"
    );
    assert_eq!(company_counts.mine, 1);
    assert_eq!(company_counts.unread, 1);
    assert_eq!(company_counts.queue, 1);

    let personal_counts = c
        .store
        .conversations()
        .counts(org.id, &personal, "user:alice")
        .expect("reads the personal counts");
    assert_eq!(personal_counts.all, 4);
    assert_eq!(personal_counts.mine, 1);
    assert_eq!(personal_counts.unread, 1);
    assert_eq!(personal_counts.queue, 1);

    let personal_me_counts = c
        .store
        .conversations()
        .counts(org.id, &personal_alice, "user:alice")
        .expect("reads the personal counts for alice");
    assert_eq!(personal_me_counts.all, 1);
    assert_eq!(personal_me_counts.mine, 0);
    assert_eq!(personal_me_counts.unread, 1);

    let carol_visible = FilterConversations {
        line: LineFilter::Personal {
            owner: Some("user:carol".to_owned()),
        },
        viewer: Some("user:carol".to_owned()),
        person: Some("user:carol".to_owned()),
        visibility: Some(ConversationVisibility {
            actor_id: "user:carol".to_owned(),
            departments: Vec::<DepartmentId>::new(),
        }),
        ..Default::default()
    };
    assert_eq!(
        id_set(&c.list(org.id, &carol_visible)),
        expected_set(&[personal_b_assigned_carol.id, carol_personal.id]),
        "a personal owner sees her conversations before the department scope"
    );

    assert!(
        !id_set(&c.list(org.id, &all)).contains(&internal.id.to_string()),
        "the internal conversation stays out of every line"
    );
}
