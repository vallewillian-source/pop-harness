use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

use poph_store::{
    Agent, Conversation, ConversationStatus, FilterConversations, NewAgent, NewConversation,
    NewOrg, OrderConversations, Org, Page, Store,
};
use poph_types::{ConversationId, OrgId};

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

    fn list(&self, org: OrgId, filter: &FilterConversations) -> Vec<ConversationId> {
        self.store
            .conversations()
            .list_filter(org, filter, Page::with_limit(200))
            .expect("list with filter")
            .into_iter()
            .map(|c| c.id)
            .collect()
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
