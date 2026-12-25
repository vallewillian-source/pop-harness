use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use poph_store::{
    AddressBookName, ContactObservation, IntegrationOwner, NewAgent, NewConversation, NewOrg,
    ObservationSource, Store,
};
use poph_types::{IntegrationId, OrgId};
use serde_json::json;

const SLUG: &str = "contacts-org";
const PEER_A: &str = "5511000000001";
const PEER_OUT: &str = "5511000000002";
const PEER_C: &str = "5511000000003";
const T0: i64 = 1_700_000_000_000;
const HOUR: i64 = 3_600_000;

struct Seed {
    dir: PathBuf,
    org: OrgId,
    company: IntegrationId,
    personal: IntegrationId,
}

fn test_dir(label: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("poph-contacts-cli-{label}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("data")).expect("creates the test folder");
    dir
}

fn poph(dir: &Path, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_poph"));
    command
        .args(args)
        .current_dir(dir)
        .env_clear()
        .env("POPH_DATA_DIRECTORY", dir.join("data"));
    command.output().expect("runs poph")
}

fn text(output: &[u8]) -> String {
    String::from_utf8_lossy(output).into_owned()
}

fn connection(dir: &Path) -> rusqlite::Connection {
    let connection =
        rusqlite::Connection::open(dir.join("data").join("harness.db")).expect("opens the db");
    connection
        .execute_batch("PRAGMA foreign_keys = ON;")
        .expect("foreign keys on");
    connection
}

fn count(dir: &Path, sql: &str, params: &[rusqlite::types::Value]) -> i64 {
    connection(dir)
        .query_row(sql, rusqlite::params_from_iter(params.iter()), |row| {
            row.get(0)
        })
        .expect("counts")
}

fn org_value(org: OrgId) -> rusqlite::types::Value {
    rusqlite::types::Value::Text(org.to_string())
}

fn insert_message(
    dir: &Path,
    org: OrgId,
    conversation_id: &str,
    direction: &str,
    role: &str,
    at: i64,
) {
    connection(dir)
        .execute(
            "INSERT INTO messages (id, org_id, conversation_id, direction, role, text,
                                   attachments_json, external_id, turn_id, created_at, origin,
                                   author_name)
             VALUES (?1, ?2, ?3, ?4, ?5, 'fictitious', '[]', NULL, NULL, ?6, 'agent', NULL)",
            rusqlite::params![
                uuid::Uuid::now_v7().to_string(),
                org.to_string(),
                conversation_id,
                direction,
                role,
                at,
            ],
        )
        .expect("inserts the message");
}

fn seed(label: &str) -> Seed {
    let dir = test_dir(label);
    let data = dir.join("data");
    let store =
        Store::open_at(&data.join("harness.db"), &data.join("rag.db")).expect("opens the store");
    let org = store
        .orgs()
        .create(NewOrg {
            name: "Contacts Org".to_owned(),
            slug: SLUG.to_owned(),
            config_json: String::new(),
        })
        .expect("org")
        .id;
    let agent = store
        .agents()
        .create(
            org,
            NewAgent {
                name: "Ana".to_owned(),
                slug: "agent-ana".to_owned(),
                ..NewAgent::default()
            },
        )
        .expect("agent")
        .id;
    let company = store
        .create_org_integration(
            org,
            IntegrationOwner::Agent(agent),
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({ "evolution_instance_name": "fictitious-company", "phone": "5511999999999" }),
            None,
        )
        .expect("company integration")
        .id
        .parse()
        .expect("company integration id");
    let personal = store
        .create_org_integration(
            org,
            IntegrationOwner::Member("user:fictitious-owner".to_owned()),
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({ "evolution_instance_name": "fictitious-personal" }),
            None,
        )
        .expect("personal integration")
        .id
        .parse()
        .expect("personal integration id");
    let conversation = |integration: IntegrationId, peer: &str, name: Option<&str>| {
        let created = store
            .conversations()
            .create(
                org,
                NewConversation {
                    agent_id: agent,
                    integration_id: Some(integration),
                    channel: "whatsapp".to_owned(),
                    external_peer: Some(peer.to_owned()),
                    target_department: None,
                },
            )
            .expect("conversation");
        if let Some(name) = name {
            connection(&dir)
                .execute(
                    "UPDATE conversations SET client_name = ?1 WHERE id = ?2",
                    rusqlite::params![name, created.id.to_string()],
                )
                .expect("sets the client name");
        }
        created.id.to_string()
    };
    let conv_a = conversation(company, PEER_A, Some("Fictional Alice"));
    insert_message(&dir, org, &conv_a, "in", "user", T0);
    insert_message(&dir, org, &conv_a, "in", "user", T0 + 2 * HOUR);
    insert_message(&dir, org, &conv_a, "out", "assistant", T0 + 3 * HOUR);
    let conv_out = conversation(company, PEER_OUT, Some("Fictional Outbound"));
    insert_message(&dir, org, &conv_out, "out", "assistant", T0 + HOUR);
    let conv_c = conversation(personal, PEER_C, Some("Fictional Carol"));
    insert_message(&dir, org, &conv_c, "in", "user", T0 + HOUR);
    drop(store);
    Seed {
        dir,
        org,
        company,
        personal,
    }
}

fn assert_no_personal_data(stdout: &str) {
    for leaked in [PEER_A, PEER_OUT, PEER_C, "Fictional", SLUG, "fictitious"] {
        assert!(!stdout.contains(leaked), "output leaks {leaked}: {stdout}");
    }
}

#[test]
fn help_lists_backfill_and_purge_options() {
    let dir = test_dir("help");
    let backfill = poph(&dir, &["contacts", "backfill", "--help"]);
    assert_eq!(
        backfill.status.code(),
        Some(0),
        "{}",
        text(&backfill.stderr)
    );
    let stdout = text(&backfill.stdout);
    assert!(stdout.contains("--apply"), "{stdout}");
    assert!(stdout.contains("--integration"), "{stdout}");
    assert!(stdout.contains("--org"), "{stdout}");
    let purge = poph(&dir, &["contacts", "purge", "--help"]);
    assert_eq!(purge.status.code(), Some(0), "{}", text(&purge.stderr));
    let stdout = text(&purge.stdout);
    assert!(stdout.contains("--apply"), "{stdout}");
    assert!(stdout.contains("--integration"), "{stdout}");
    assert!(stdout.contains("--contact"), "{stdout}");
    assert!(stdout.contains("--org"), "{stdout}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn backfill_dry_run_writes_nothing_and_apply_is_idempotent() {
    let seed = seed("backfill");
    let dry = poph(&seed.dir, &["--org", SLUG, "contacts", "backfill"]);
    assert_eq!(dry.status.code(), Some(0), "{}", text(&dry.stderr));
    let stdout = text(&dry.stdout);
    assert!(stdout.contains("peers: 2"), "{stdout}");
    assert!(stdout.contains("channel contacts created: 2"), "{stdout}");
    assert!(
        stdout.contains("channel contacts already present: 0"),
        "{stdout}"
    );
    assert!(stdout.contains("org contacts changed: 1"), "{stdout}");
    assert!(
        stdout.contains("paused integrations skipped: 0"),
        "{stdout}"
    );
    assert_no_personal_data(&stdout);
    assert_eq!(
        count(&seed.dir, "SELECT COUNT(*) FROM channel_contacts", &[]),
        0
    );
    assert_eq!(
        count(&seed.dir, "SELECT COUNT(*) FROM org_contacts", &[]),
        0
    );

    let applied = poph(
        &seed.dir,
        &["--org", SLUG, "contacts", "backfill", "--apply"],
    );
    assert_eq!(applied.status.code(), Some(0), "{}", text(&applied.stderr));
    let stdout = text(&applied.stdout);
    assert!(stdout.contains("peers: 2"), "{stdout}");
    assert!(stdout.contains("channel contacts created: 2"), "{stdout}");
    assert!(stdout.contains("org contacts changed: 1"), "{stdout}");
    assert_no_personal_data(&stdout);

    let conn = connection(&seed.dir);
    let row: (i64, i64, String) = conn
        .query_row(
            "SELECT first_contact_at, last_contact_at, display_name FROM channel_contacts
              WHERE org_id = ?1 AND integration_id = ?2 AND external_key = ?3",
            rusqlite::params![seed.org.to_string(), seed.company.to_string(), PEER_A],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("reads the company channel contact");
    assert_eq!(row.0, T0);
    assert_eq!(row.1, T0 + 2 * HOUR);
    assert_eq!(row.2, "Fictional Alice");
    assert_eq!(
        count(
            &seed.dir,
            "SELECT COUNT(*) FROM org_contact_origins WHERE org_id = ?1 AND integration_id = ?2",
            &[
                org_value(seed.org),
                rusqlite::types::Value::Text(seed.company.to_string())
            ],
        ),
        1
    );
    assert_eq!(
        count(
            &seed.dir,
            "SELECT COUNT(*) FROM org_contact_origins WHERE org_id = ?1 AND integration_id = ?2",
            &[
                org_value(seed.org),
                rusqlite::types::Value::Text(seed.personal.to_string())
            ],
        ),
        0
    );
    assert_eq!(
        count(
            &seed.dir,
            "SELECT COUNT(*) FROM channel_contacts WHERE org_id = ?1 AND external_key = ?2",
            &[
                org_value(seed.org),
                rusqlite::types::Value::Text(PEER_OUT.to_owned())
            ],
        ),
        0
    );
    assert_eq!(
        count(&seed.dir, "SELECT COUNT(*) FROM org_contacts", &[]),
        1
    );

    let again = poph(
        &seed.dir,
        &["--org", SLUG, "contacts", "backfill", "--apply"],
    );
    assert_eq!(again.status.code(), Some(0), "{}", text(&again.stderr));
    let stdout = text(&again.stdout);
    assert!(stdout.contains("channel contacts created: 0"), "{stdout}");
    assert!(
        stdout.contains("channel contacts already present: 2"),
        "{stdout}"
    );
    assert!(stdout.contains("org contacts changed: 0"), "{stdout}");
    assert_eq!(
        count(&seed.dir, "SELECT COUNT(*) FROM channel_contacts", &[]),
        2
    );
    assert_eq!(
        count(&seed.dir, "SELECT COUNT(*) FROM org_contacts", &[]),
        1
    );
    let _ = fs::remove_dir_all(&seed.dir);
}

fn backfill_applied(seed: &Seed) {
    let output = poph(
        &seed.dir,
        &["--org", SLUG, "contacts", "backfill", "--apply"],
    );
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
}

#[test]
fn purge_by_integration_keeps_org_contact_and_conversations() {
    let seed = seed("purge-integration");
    backfill_applied(&seed);
    let store = Store::open_at(
        &seed.dir.join("data").join("harness.db"),
        &seed.dir.join("data").join("rag.db"),
    )
    .expect("reopens the store");
    store
        .contacts()
        .apply_observations(
            seed.org,
            seed.company,
            &[ContactObservation {
                external_key: PEER_A.to_owned(),
                phone: Some(PEER_A.to_owned()),
                alias: None,
                address_book_name: AddressBookName::Set("Saved Fictional".to_owned()),
                business_name: None,
                profile_name: None,
                details: None,
                source: ObservationSource::AddressBookEvent,
                line_phone: None,
                observed_at: T0 + 5 * HOUR,
            }],
        )
        .expect("plants the saved name");
    drop(store);

    let dry = poph(
        &seed.dir,
        &[
            "--org",
            SLUG,
            "contacts",
            "purge",
            "--integration",
            &seed.company.to_string(),
        ],
    );
    assert_eq!(dry.status.code(), Some(0), "{}", text(&dry.stderr));
    let stdout = text(&dry.stdout);
    assert!(stdout.contains("channel contacts: 1"), "{stdout}");
    assert!(stdout.contains("org contacts: 0"), "{stdout}");
    assert!(stdout.contains("org origins: 1"), "{stdout}");
    assert!(
        stdout.contains("saved names that would be lost: 1"),
        "{stdout}"
    );
    assert!(stdout.contains("QR code"), "{stdout}");
    assert_no_personal_data(&stdout);
    assert_eq!(
        count(&seed.dir, "SELECT COUNT(*) FROM channel_contacts", &[]),
        2
    );

    let applied = poph(
        &seed.dir,
        &[
            "--org",
            SLUG,
            "contacts",
            "purge",
            "--integration",
            &seed.company.to_string(),
            "--apply",
        ],
    );
    assert_eq!(applied.status.code(), Some(0), "{}", text(&applied.stderr));
    let stdout = text(&applied.stdout);
    assert!(stdout.contains("channel contacts deleted: 1"), "{stdout}");
    assert!(stdout.contains("org contacts deleted: 0"), "{stdout}");
    assert!(stdout.contains("org origins deleted: 1"), "{stdout}");
    assert!(stdout.contains("saved names lost: 1"), "{stdout}");
    assert_no_personal_data(&stdout);
    assert_eq!(
        count(
            &seed.dir,
            "SELECT COUNT(*) FROM channel_contacts WHERE org_id = ?1 AND integration_id = ?2",
            &[
                org_value(seed.org),
                rusqlite::types::Value::Text(seed.company.to_string())
            ],
        ),
        0
    );
    assert_eq!(
        count(
            &seed.dir,
            "SELECT COUNT(*) FROM channel_contacts WHERE org_id = ?1 AND integration_id = ?2",
            &[
                org_value(seed.org),
                rusqlite::types::Value::Text(seed.personal.to_string())
            ],
        ),
        1
    );
    assert_eq!(
        count(&seed.dir, "SELECT COUNT(*) FROM org_contacts", &[]),
        1
    );
    assert_eq!(
        count(&seed.dir, "SELECT COUNT(*) FROM org_contact_origins", &[]),
        0
    );
    assert_eq!(
        count(&seed.dir, "SELECT COUNT(*) FROM conversations", &[]),
        3
    );
    assert_eq!(count(&seed.dir, "SELECT COUNT(*) FROM messages", &[]), 5);
    let _ = fs::remove_dir_all(&seed.dir);
}

#[test]
fn purge_by_contact_then_org_wide_and_org_is_required() {
    let seed = seed("purge-contact");
    backfill_applied(&seed);
    let org_contact: String = connection(&seed.dir)
        .query_row(
            "SELECT id FROM org_contacts WHERE org_id = ?1",
            rusqlite::params![seed.org.to_string()],
            |row| row.get(0),
        )
        .expect("reads the org contact id");

    let without_org = poph(&seed.dir, &["contacts", "purge"]);
    assert_ne!(without_org.status.code(), Some(0));
    assert!(text(&without_org.stderr).contains("--org"));

    let dry = poph(
        &seed.dir,
        &[
            "--org",
            SLUG,
            "contacts",
            "purge",
            "--contact",
            &org_contact,
        ],
    );
    assert_eq!(dry.status.code(), Some(0), "{}", text(&dry.stderr));
    let stdout = text(&dry.stdout);
    assert!(stdout.contains("org contacts: 1"), "{stdout}");
    assert!(stdout.contains("org origins: 1"), "{stdout}");
    assert!(stdout.contains("channel contacts: 0"), "{stdout}");
    assert_no_personal_data(&stdout);

    let applied = poph(
        &seed.dir,
        &[
            "--org",
            SLUG,
            "contacts",
            "purge",
            "--contact",
            &org_contact,
            "--apply",
        ],
    );
    assert_eq!(applied.status.code(), Some(0), "{}", text(&applied.stderr));
    let stdout = text(&applied.stdout);
    assert!(stdout.contains("org contacts deleted: 1"), "{stdout}");
    assert!(stdout.contains("org origins deleted: 1"), "{stdout}");
    assert_no_personal_data(&stdout);
    assert_eq!(
        count(&seed.dir, "SELECT COUNT(*) FROM org_contacts", &[]),
        0
    );
    assert_eq!(
        count(&seed.dir, "SELECT COUNT(*) FROM channel_contacts", &[]),
        2
    );

    let wide = poph(&seed.dir, &["--org", SLUG, "contacts", "purge", "--apply"]);
    assert_eq!(wide.status.code(), Some(0), "{}", text(&wide.stderr));
    let stdout = text(&wide.stdout);
    assert!(stdout.contains("channel contacts deleted: 2"), "{stdout}");
    assert!(stdout.contains("org contacts deleted: 0"), "{stdout}");
    assert_eq!(
        count(&seed.dir, "SELECT COUNT(*) FROM channel_contacts", &[]),
        0
    );
    assert_eq!(
        count(&seed.dir, "SELECT COUNT(*) FROM conversations", &[]),
        3
    );
    assert_eq!(count(&seed.dir, "SELECT COUNT(*) FROM messages", &[]), 5);
    let _ = fs::remove_dir_all(&seed.dir);
}
