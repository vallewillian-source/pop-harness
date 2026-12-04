use std::fs;
use std::path::PathBuf;

use poph_store::{Direction, NewAgent, NewConversation, NewMessage, NewOrg, Origin, Role, Store};
use poph_types::{HarnessConfig, OrgId};

fn variable(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .filter(|value| !value.trim().is_empty())
}

fn number(name: &str, default: u64) -> u64 {
    match variable(name) {
        Some(value) => value
            .trim()
            .parse()
            .unwrap_or_else(|_| panic!("{name} must be an integer")),
        None => default,
    }
}

fn create_org(store: &Store) -> OrgId {
    store
        .orgs()
        .create(NewOrg {
            name: "Measurement store".to_owned(),
            slug: "loja".to_owned(),
            config_json: String::new(),
        })
        .expect("creates the org")
        .id
}

#[test]
#[ignore = "seeding of the MX-30 measurement; run by scripts/measure-memory.sh"]
fn seeds_conversations_for_memory_measurement() {
    let dir = PathBuf::from(variable("MX30_DIR").expect("MX30_DIR is required"));
    let rooms = number("MX30_ROOMS", 100);
    let messages_per_room = number("MX30_MESSAGES_PER_ROOM", 1);
    let enabled = number("MX30_ENABLED", 1) == 1;

    let data = dir.join("dados");
    fs::create_dir_all(&data).expect("data folder");

    let mut config = HarnessConfig::default();
    config.data.directory = data;
    let store = Store::open(&config).expect("opens the measurement database");

    let org = create_org(&store);
    if enabled {
        store
            .matrix()
            .enable(org)
            .expect("enables the org in the module");
    }
    let agent = store
        .agents()
        .create(
            org,
            NewAgent {
                name: "Bia".to_owned(),
                slug: "bia".to_owned(),
                ..NewAgent::default()
            },
        )
        .expect("creates the agent")
        .id;

    for index in 0..rooms {
        let conversation = store
            .conversations()
            .create(
                org,
                NewConversation {
                    agent_id: agent,
                    integration_id: None,
                    channel: "whatsapp".to_owned(),
                    external_peer: Some(format!("5511{:09}", index)),
                    target_department: None,
                },
            )
            .expect("creates the conversation")
            .id;
        for n in 0..messages_per_room {
            store
                .messages()
                .write(
                    org,
                    NewMessage {
                        conversation_id: conversation,
                        direction: Direction::Inbound,
                        role: Role::User,
                        origin: Origin::Agent,
                        author_name: None,
                        text: format!("mensagem {n} do cliente {index}"),
                        attachments_json: "[]".to_owned(),
                        external_id: None,
                        turn_id: None,
                    },
                )
                .expect("grava a mensagem do cliente");
        }
    }
    eprintln!(
        "seeded {rooms} conversations with {messages_per_room} message(s) each (enabled={enabled})"
    );
}
