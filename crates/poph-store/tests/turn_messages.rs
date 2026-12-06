use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use poph_store::migrations::migrate;
use poph_store::{HARNESS_MIGRATIONS, Store};
use poph_types::{AgentId, ConversationId, MessageId, OrgId, TurnId};
use rusqlite::Connection;

fn folder(label: &str) -> PathBuf {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "poph-turn-messages-{label}-{}-{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).expect("creates the test folder");
    path
}

fn seed(conn: &Connection, label: &str) -> (String, String, String) {
    let org = uuid::Uuid::now_v7().to_string();
    let agent = uuid::Uuid::now_v7().to_string();
    let conversation = uuid::Uuid::now_v7().to_string();
    conn.execute(
        "INSERT INTO orgs (id, name, slug, created_at, updated_at) VALUES (?1, ?2, ?3, 1, 1)",
        rusqlite::params![org, format!("Org {label}"), format!("org-{label}")],
    )
    .expect("org");
    conn.execute(
        "INSERT INTO agents (id, org_id, name, slug, provider, model, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, 'antigravity2api', 'gemini', 1, 1)",
        rusqlite::params![
            agent,
            org,
            format!("Agent {label}"),
            format!("agent-{label}")
        ],
    )
    .expect("agent");
    conn.execute(
        "INSERT INTO conversations
            (id, org_id, agent_id, channel, status, created_at, updated_at, version)
         VALUES (?1, ?2, ?3, 'whatsapp', 'open', 1, 1, 1)",
        rusqlite::params![conversation, org, agent],
    )
    .expect("conversation");
    (org, agent, conversation)
}

#[test]
fn start_with_messages_stores_what_the_turn_answered() {
    let folder = folder("roundtrip");
    let store = Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
        .expect("opens the store");
    let org = store
        .orgs()
        .create(poph_store::NewOrg {
            name: "Org".to_owned(),
            slug: "org-turn-messages".to_owned(),
            config_json: "{}".to_owned(),
        })
        .expect("org")
        .id;
    let agent = store
        .agents()
        .create(
            org,
            poph_store::NewAgent {
                name: "Agent".to_owned(),
                slug: "agent-turn-messages".to_owned(),
                ..poph_store::NewAgent::default()
            },
        )
        .expect("agent")
        .id;
    let conversation = store
        .conversations()
        .create(
            org,
            poph_store::NewConversation {
                agent_id: agent,
                integration_id: None,
                channel: "cli".to_owned(),
                external_peer: None,
                target_department: None,
            },
        )
        .expect("conversation")
        .id;

    let first = MessageId::generate();
    let second = MessageId::generate();
    let with_group = store
        .turns()
        .start_with_messages(org, conversation, Some(agent), &[first, second])
        .expect("turn with group");
    assert_eq!(
        store
            .turns()
            .answered(org, with_group.id)
            .expect("answered"),
        vec![first, second]
    );

    let without_group = store
        .turns()
        .start(org, conversation, Some(agent))
        .expect("turn without group");
    assert!(
        store
            .turns()
            .answered(org, without_group.id)
            .expect("answered")
            .is_empty()
    );
    assert_eq!(
        store.turns().get(org, with_group.id).expect("turn").state,
        poph_store::TurnState::Running
    );
}

#[test]
fn upgrade_gives_old_turns_an_empty_group() {
    let folder = folder("upgrade");
    let harness = folder.join("harness.db");
    let conversation_id;
    let org_id;
    let agent_id;
    let turn_id = TurnId::generate().to_string();
    {
        let connection = Connection::open(&harness).expect("opens the old database");
        let before = HARNESS_MIGRATIONS
            .iter()
            .position(|migration| migration.name == "0030_turn_messages")
            .expect("the turn messages migration is registered");
        migrate(
            &connection,
            "harness.db",
            &harness,
            &HARNESS_MIGRATIONS[..before],
            1,
        )
        .expect("migrates up to the previous version");
        let (org, agent, conversation) = seed(&connection, "old");
        org_id = org;
        agent_id = agent;
        conversation_id = conversation;
        connection
            .execute(
                "INSERT INTO turns
                    (id, org_id, conversation_id, agent_id, state, started_at)
                 VALUES (?1, ?2, ?3, ?4, 'done', 10)",
                rusqlite::params![turn_id, org_id, conversation_id, agent_id],
            )
            .expect("old turn");
    }

    let store = Store::open_at(&harness, &folder.join("rag.db")).expect("upgrades the database");
    let org: OrgId = org_id.parse().expect("org id");
    let turn: TurnId = turn_id.parse().expect("turn id");
    assert!(
        store
            .turns()
            .answered(org, turn)
            .expect("answered")
            .is_empty(),
        "a turn created before the column answered nothing it knows about"
    );
    assert_eq!(
        store
            .turns()
            .get(org, turn)
            .expect("the old turn survives")
            .conversation_id,
        conversation_id
            .parse::<ConversationId>()
            .expect("conversation")
    );
    assert_eq!(
        store.turns().get(org, turn).expect("turn").agent_id,
        Some(agent_id.parse::<AgentId>().expect("agent"))
    );
}
