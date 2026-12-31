use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

use poph_store::backup::{ImportTarget, omit_personal_contacts};
use poph_store::migrations::{HARNESS_MIGRATIONS, migrate};
use poph_store::{
    AddressBookName, ContactAccess, ContactListFilter, ContactObservation, ContactSyncState,
    InboundContact, IntegrationAgentChange, IntegrationOwner, NewAgent, NewDepartment, NewOrg,
    ObservationSource, Store, harness_target_version, record_inbound,
};
use poph_types::{AgentId, DepartmentId, IntegrationId, OrgId};
use rusqlite::Connection;
use serde_json::json;

const T0: i64 = 1_800_000_000_000;
const HOUR: i64 = 3_600_000;

struct Scenario {
    folder: PathBuf,
    store: Option<Store>,
}

impl Scenario {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let folder =
            std::env::temp_dir().join(format!("poph-contacts-{label}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("creates the test folder");
        let clock = Arc::new(AtomicI64::new(T0));
        let store = open_store(&folder, clock);
        Self {
            folder,
            store: Some(store),
        }
    }

    fn store(&self) -> &Store {
        self.store.as_ref().expect("live store")
    }

    fn org(&self, slug: &str) -> OrgId {
        self.store()
            .orgs()
            .create(NewOrg {
                name: format!("Org {slug}"),
                slug: slug.to_owned(),
                config_json: String::new(),
            })
            .expect("creates the org")
            .id
    }

    fn agent(&self, org: OrgId, slug: &str, default_department: Option<DepartmentId>) -> AgentId {
        self.store()
            .agents()
            .create(
                org,
                NewAgent {
                    name: format!("Agent {slug}"),
                    slug: slug.to_owned(),
                    default_department,
                    ..NewAgent::default()
                },
            )
            .expect("creates the agent")
            .id
    }

    fn department(&self, org: OrgId, name: &str) -> DepartmentId {
        self.store()
            .departments()
            .create(
                org,
                NewDepartment {
                    name: name.to_owned(),
                    description: String::new(),
                },
            )
            .expect("creates the department")
            .id
    }

    fn company_channel(&self, org: OrgId, agent: AgentId, instance: &str) -> IntegrationId {
        self.store()
            .create_org_integration(
                org,
                IntegrationOwner::Agent(agent),
                "whatsapp".to_owned(),
                "active".to_owned(),
                json!({ "evolution_instance_name": instance }),
                None,
            )
            .expect("creates the company channel")
            .id
            .parse()
            .expect("integration id")
    }

    fn personal_channel(&self, org: OrgId, owner: &str) -> IntegrationId {
        self.store()
            .create_org_integration(
                org,
                IntegrationOwner::Member(owner.to_owned()),
                "whatsapp".to_owned(),
                "active".to_owned(),
                json!({}),
                None,
            )
            .expect("creates the personal channel")
            .id
            .parse()
            .expect("integration id")
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        self.store = None;
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn open_store(folder: &Path, clock: Arc<AtomicI64>) -> Store {
    Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
        .expect("opens the database")
        .with_clock(Arc::new(move || clock.load(Ordering::SeqCst)))
}

fn db(scenario: &Scenario) -> Connection {
    let conn = Connection::open(scenario.folder.join("harness.db")).expect("opens the database");
    conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;")
        .expect("pragmas");
    conn
}

fn scalar(scenario: &Scenario, sql: &str, params: &[&str]) -> i64 {
    db(scenario)
        .query_row(sql, rusqlite::params_from_iter(params.iter()), |row| {
            row.get(0)
        })
        .expect("counts")
}

fn observation(key: &str, phone: Option<&str>, at: i64) -> ContactObservation {
    ContactObservation {
        external_key: key.to_owned(),
        phone: phone.map(str::to_owned),
        alias: None,
        address_book_name: AddressBookName::Keep,
        business_name: None,
        profile_name: None,
        details: None,
        source: ObservationSource::Snapshot,
        line_phone: None,
        observed_at: at,
    }
}

fn inbound<'a>(
    org: OrgId,
    integration: IntegrationId,
    key: &'a str,
    phone: Option<&'a str>,
    name: Option<&'a str>,
    at: i64,
) -> InboundContact<'a> {
    InboundContact {
        org_id: org,
        integration_id: integration,
        external_key: key,
        phone,
        alias: None,
        profile_name: name,
        line_phone: None,
        observed_at: at,
    }
}

fn list_channel(
    store: &Store,
    org: OrgId,
    access: &ContactAccess,
    integration: IntegrationId,
) -> poph_store::ContactList {
    store
        .contacts()
        .list(
            org,
            access,
            &ContactListFilter {
                integration_id: Some(integration),
                limit: 200,
                ..ContactListFilter::default()
            },
        )
        .expect("lists channel contacts")
}

fn list_org(store: &Store, org: OrgId, access: &ContactAccess) -> poph_store::ContactList {
    store
        .contacts()
        .list(
            org,
            access,
            &ContactListFilter {
                limit: 200,
                ..ContactListFilter::default()
            },
        )
        .expect("lists org contacts")
}

#[test]
fn migration_44_to_45_creates_contact_tables_and_preserves_counts() {
    let last = HARNESS_MIGRATIONS.last().expect("last migration");
    assert_eq!(last.name, "0049_push_subscription_person");
    assert_eq!(last.version, 49);
    assert_eq!(harness_target_version(), 49);

    let folder =
        std::env::temp_dir().join(format!("poph-contacts-migration-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).expect("folder");
    let path = folder.join("harness.db");
    let conn = Connection::open(&path).expect("old database");
    conn.pragma_update(None, "foreign_keys", "ON")
        .expect("pragma");
    let up_to_44: Vec<_> = HARNESS_MIGRATIONS
        .iter()
        .copied()
        .filter(|migration| migration.version <= 44)
        .collect();
    migrate(&conn, "harness.db", &path, &up_to_44, 1).expect("migrates to 44");
    conn.execute(
        "INSERT INTO orgs (id, name, slug, created_at, updated_at)
         VALUES ('org-old', 'Org', 'org-old', 1, 1)",
        [],
    )
    .expect("old org");
    conn.execute(
        "INSERT INTO agents (id, org_id, name, slug, provider, model, created_at, updated_at)
         VALUES ('agent-old', 'org-old', 'Agent', 'agent-old', 'antigravity2api', 'gemini', 1, 1)",
        [],
    )
    .expect("old agent");
    conn.execute(
        "INSERT INTO integrations (id, org_id, agent_id, kind, config_json, created_at, updated_at)
         VALUES ('integ-old', 'org-old', 'agent-old', 'whatsapp', '{}', 1, 1)",
        [],
    )
    .expect("old integration");
    conn.execute(
        "INSERT INTO conversations (id, org_id, agent_id, integration_id, channel, external_peer, created_at, updated_at)
         VALUES ('conv-old', 'org-old', 'agent-old', 'integ-old', 'whatsapp', '5511000000000', 1, 1)",
        [],
    )
    .expect("old conversation");
    conn.execute(
        "INSERT INTO messages (id, org_id, conversation_id, direction, role, text, created_at)
         VALUES ('msg-old', 'org-old', 'conv-old', 'in', 'user', 'hello', 1)",
        [],
    )
    .expect("old message");
    let counts_before: (i64, i64, i64, i64) = conn
        .query_row(
            "SELECT (SELECT COUNT(*) FROM orgs), (SELECT COUNT(*) FROM integrations),
                    (SELECT COUNT(*) FROM conversations), (SELECT COUNT(*) FROM messages)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .expect("counts");
    let report = migrate(&conn, "harness.db", &path, HARNESS_MIGRATIONS, 2).expect("migrates");
    assert_eq!(report.version_before, 44);
    assert_eq!(report.version_after, 49);
    assert_eq!(report.applied.len(), 5);
    assert_eq!(report.applied[0].name, "0045_contacts");
    assert_eq!(report.applied[1].name, "0046_message_replies");
    assert_eq!(report.applied[2].name, "0047_document_templates");
    assert_eq!(report.applied[3].name, "0048_active_contact");
    assert_eq!(report.applied[4].name, "0049_push_subscription_person");
    let counts_after: (i64, i64, i64, i64) = conn
        .query_row(
            "SELECT (SELECT COUNT(*) FROM orgs), (SELECT COUNT(*) FROM integrations),
                    (SELECT COUNT(*) FROM conversations), (SELECT COUNT(*) FROM messages)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .expect("counts");
    assert_eq!(counts_before, counts_after);
    for table in [
        "channel_contacts",
        "channel_contact_sync",
        "org_contacts",
        "org_contact_origins",
    ] {
        let sql: String = conn
            .query_row(
                "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = ?1",
                [table],
                |row| row.get(0),
            )
            .expect("contact table");
        assert!(sql.contains("STRICT"), "{table} should be STRICT");
        assert!(sql.contains("org_id"), "{table} should carry org_id");
    }
    drop(conn);
    let store = Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
        .expect("database opens at 49");
    assert_eq!(
        poph_store::file_version(store.harness_path()).expect("version"),
        Some(49)
    );
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn names_follow_saved_then_business_then_profile_and_ignore_older_observations() {
    let scenario = Scenario::new("names");
    let org = scenario.org("names");
    let agent = scenario.agent(org, "bia", None);
    let integration = scenario.company_channel(org, agent, "line");
    let store = scenario.store();
    let mut first = observation("5511000000001", Some("5511000000001"), T0);
    first.source = ObservationSource::AddressBookEvent;
    first.address_book_name = AddressBookName::Set("Saved".to_owned());
    first.business_name = Some("Company".to_owned());
    first.profile_name = Some("Profile".to_owned());
    store
        .contacts()
        .apply_observations(org, integration, &[first.clone()])
        .expect("applies");
    let listed = list_channel(store, org, &ContactAccess::wide("user:boss"), integration);
    let item = &listed.items[0];
    assert_eq!(item.name, "Saved");
    assert_eq!(item.letter, "S");

    let mut message = observation("5511000000001", Some("5511000000001"), T0 + HOUR);
    message.source = ObservationSource::Message;
    message.profile_name = Some("Message Name".to_owned());
    store
        .contacts()
        .apply_observations(org, integration, &[message])
        .expect("applies message");
    let listed = list_channel(store, org, &ContactAccess::wide("user:boss"), integration);
    assert_eq!(listed.items[0].name, "Saved");

    let mut snapshot = observation("5511000000001", Some("5511000000001"), T0 + HOUR);
    snapshot.profile_name = Some("Other Profile".to_owned());
    store
        .contacts()
        .apply_observations(org, integration, &[snapshot])
        .expect("applies snapshot");
    let listed = list_channel(store, org, &ContactAccess::wide("user:boss"), integration);
    assert_eq!(listed.items[0].name, "Saved");

    let mut older = observation("5511000000001", Some("5511000000001"), T0 - HOUR);
    older.source = ObservationSource::AddressBookEvent;
    older.address_book_name = AddressBookName::Set("Old Saved".to_owned());
    store
        .contacts()
        .apply_observations(org, integration, &[older])
        .expect("applies older");
    let listed = list_channel(store, org, &ContactAccess::wide("user:boss"), integration);
    assert_eq!(listed.items[0].name, "Saved");

    let mut clear = observation("5511000000001", Some("5511000000001"), T0 + 2 * HOUR);
    clear.source = ObservationSource::AddressBookEvent;
    clear.address_book_name = AddressBookName::Clear;
    store
        .contacts()
        .apply_observations(org, integration, &[clear])
        .expect("clears");
    let listed = list_channel(store, org, &ContactAccess::wide("user:boss"), integration);
    assert_eq!(listed.items[0].name, "Company");

    let mut second = observation("5511000000002", Some("5511000000002"), T0);
    second.source = ObservationSource::AddressBookEvent;
    second.address_book_name = AddressBookName::Set("Saved Two".to_owned());
    second.profile_name = Some("Profile Two".to_owned());
    store
        .contacts()
        .apply_observations(org, integration, &[second])
        .expect("applies second");
    let mut clear_second = observation("5511000000002", Some("5511000000002"), T0 + HOUR);
    clear_second.source = ObservationSource::AddressBookEvent;
    clear_second.address_book_name = AddressBookName::Clear;
    store
        .contacts()
        .apply_observations(org, integration, &[clear_second])
        .expect("clears second");
    let listed = list_channel(store, org, &ContactAccess::wide("user:boss"), integration);
    let second_item = listed
        .items
        .iter()
        .find(|item| item.phone.as_deref() == Some("5511000000002"))
        .expect("second contact");
    assert_eq!(second_item.name, "Profile Two");

    let mut same_number = observation("5511000000003", Some("5511000000003"), T0);
    same_number.source = ObservationSource::AddressBookEvent;
    same_number.address_book_name = AddressBookName::Set("+55 11 00000-0003".to_owned());
    same_number.profile_name = Some("Same Name".to_owned());
    store
        .contacts()
        .apply_observations(org, integration, &[same_number])
        .expect("applies number name");
    let listed = list_channel(store, org, &ContactAccess::wide("user:boss"), integration);
    let third = listed
        .items
        .iter()
        .find(|item| item.phone.as_deref() == Some("5511000000003"))
        .expect("third contact");
    assert_eq!(third.name, "Same Name");
}

#[test]
fn lid_that_gains_phone_merges_channel_and_org_in_any_order() {
    let scenario = Scenario::new("lid");
    let org = scenario.org("lid");
    let agent = scenario.agent(org, "bia", None);
    let integration = scenario.company_channel(org, agent, "line");
    let store = scenario.store();
    let lid = "123456789@lid";
    let phone = "5511999990001";
    {
        let conn = db(&scenario);
        record_inbound(
            &conn,
            inbound(org, integration, lid, None, Some("Lid Name"), T0),
        )
        .expect("records inbound");
    }
    let mut merge = observation(lid, Some(phone), T0 + HOUR);
    merge.alias = Some(lid.to_owned());
    merge.source = ObservationSource::AddressBookEvent;
    merge.address_book_name = AddressBookName::Set("Saved Lid".to_owned());
    store
        .contacts()
        .apply_observations(org, integration, &[merge.clone()])
        .expect("merges");
    store
        .contacts()
        .apply_observations(org, integration, &[merge])
        .expect("repeats");
    assert_eq!(
        scalar(&scenario, "SELECT COUNT(*) FROM channel_contacts", &[]),
        1
    );
    assert_eq!(
        scalar(&scenario, "SELECT COUNT(*) FROM org_contacts", &[]),
        1
    );
    assert_eq!(
        scalar(&scenario, "SELECT COUNT(*) FROM org_contact_origins", &[]),
        1
    );
    let channel = list_channel(store, org, &ContactAccess::wide("user:boss"), integration);
    assert_eq!(channel.items[0].phone.as_deref(), Some(phone));
    assert_eq!(channel.items[0].name, "Saved Lid");
    let updated_before: String = db(&scenario)
        .query_row(
            "SELECT updated_at || ':' || last_seen_at FROM channel_contacts",
            [],
            |row| row.get(0),
        )
        .expect("dates");
    store
        .contacts()
        .apply_observations(
            org,
            integration,
            &[observation(lid, Some(phone), T0 + HOUR)],
        )
        .expect("repeat unchanged");
    let updated_after: String = db(&scenario)
        .query_row(
            "SELECT updated_at || ':' || last_seen_at FROM channel_contacts",
            [],
            |row| row.get(0),
        )
        .expect("dates");
    assert_eq!(updated_before, updated_after);
    let org_list = list_org(store, org, &ContactAccess::wide("user:boss"));
    assert_eq!(org_list.total, 1);
    assert_eq!(org_list.items[0].name, "Saved Lid");
    assert_eq!(
        scalar(
            &scenario,
            "SELECT COUNT(*) FROM org_contacts WHERE identity = ?1",
            &[&format!("phone:{phone}")]
        ),
        1
    );

    let scenario2 = Scenario::new("lid-phone-first");
    let org = scenario2.org("lid-phone-first");
    let agent = scenario2.agent(org, "bia", None);
    let integration = scenario2.company_channel(org, agent, "line");
    let store = scenario2.store();
    let mut phone_first = observation(phone, Some(phone), T0);
    phone_first.alias = Some(lid.to_owned());
    phone_first.source = ObservationSource::Message;
    phone_first.profile_name = Some("Phone First".to_owned());
    store
        .contacts()
        .apply_observations(org, integration, &[phone_first])
        .expect("applies phone first");
    let mut lid_only = observation(lid, None, T0 + HOUR);
    lid_only.profile_name = Some("Lid Later".to_owned());
    store
        .contacts()
        .apply_observations(org, integration, &[lid_only])
        .expect("applies lid later");
    assert_eq!(
        scalar(&scenario2, "SELECT COUNT(*) FROM channel_contacts", &[]),
        1
    );
    assert_eq!(
        scalar(&scenario2, "SELECT COUNT(*) FROM org_contacts", &[]),
        1
    );
    assert_eq!(
        scalar(&scenario2, "SELECT COUNT(*) FROM org_contact_origins", &[]),
        1
    );
    let channel = list_channel(store, org, &ContactAccess::wide("user:boss"), integration);
    assert_eq!(channel.items.len(), 1);
    assert_eq!(channel.items[0].phone.as_deref(), Some(phone));
}

#[test]
fn same_person_in_two_channels_is_one_org_contact_with_two_origins() {
    let scenario = Scenario::new("two-channels");
    let org = scenario.org("two");
    let agent_one = scenario.agent(org, "one", None);
    let agent_two = scenario.agent(org, "two", None);
    let first = scenario.company_channel(org, agent_one, "first");
    let second = scenario.company_channel(org, agent_two, "second");
    let store = scenario.store();
    let phone = "5511999990002";
    {
        let conn = db(&scenario);
        record_inbound(
            &conn,
            inbound(org, first, phone, Some(phone), Some("Ana"), T0),
        )
        .expect("records first");
        record_inbound(
            &conn,
            inbound(org, second, phone, Some(phone), Some("Ana"), T0 + HOUR),
        )
        .expect("records second");
    }
    assert_eq!(
        scalar(&scenario, "SELECT COUNT(*) FROM org_contacts", &[]),
        1
    );
    assert_eq!(
        scalar(&scenario, "SELECT COUNT(*) FROM org_contact_origins", &[]),
        2
    );
    let orgs = list_org(store, org, &ContactAccess::wide("user:boss"));
    assert_eq!(orgs.total, 1);
    assert_eq!(orgs.items[0].origins.len(), 2);
    assert!(!orgs.items[0].origins[0].label.is_empty());
    store
        .delete_org_integration(org, first)
        .expect("deletes first channel");
    assert_eq!(
        scalar(
            &scenario,
            "SELECT COUNT(*) FROM channel_contacts WHERE integration_id = ?1",
            &[&first.to_string()]
        ),
        0
    );
    assert_eq!(
        scalar(
            &scenario,
            "SELECT COUNT(*) FROM channel_contact_sync WHERE integration_id = ?1",
            &[&first.to_string()]
        ),
        0
    );
    let orgs = list_org(store, org, &ContactAccess::wide("user:boss"));
    assert_eq!(orgs.total, 1);
    assert_eq!(orgs.items[0].origins.len(), 2);
    assert!(
        orgs.items[0]
            .origins
            .iter()
            .any(|origin| origin.integration_id.is_none())
    );
    store
        .delete_org_integration(org, second)
        .expect("deletes second channel");
    let orgs = list_org(store, org, &ContactAccess::wide("user:boss"));
    assert_eq!(orgs.total, 1);
    assert_eq!(orgs.items[0].origins.len(), 2);
    assert!(
        orgs.items[0]
            .origins
            .iter()
            .all(|origin| origin.integration_id.is_none())
    );
    let operator = list_org(store, org, &ContactAccess::operator("user:op", Vec::new()));
    assert_eq!(operator.total, 0);
}

#[test]
fn order_letters_and_offsets_cover_accents_emoji_numbers_and_empty() {
    let scenario = Scenario::new("order");
    let org = scenario.org("order");
    let agent = scenario.agent(org, "bia", None);
    let integration = scenario.company_channel(org, agent, "line");
    let store = scenario.store();
    const ELODIE: &str = "\u{00C9}lodie";
    let rows = [
        ("5511000000010", Some("5511000000010"), Some("Edward")),
        ("5511000000011", Some("5511000000011"), Some("ana")),
        ("5511000000012", Some("5511000000012"), Some("Bruno")),
        ("5511000000013", Some("5511000000013"), Some("123 Shop")),
        ("5511000000014", Some("5511000000014"), Some("😀 Emoji")),
        ("5511000000015", Some("5511000000015"), None),
        ("5511000000016", Some("5511000000016"), Some(ELODIE)),
    ];
    for (index, (key, phone, name)) in rows.iter().enumerate() {
        let mut observation = observation(key, *phone, T0 + index as i64);
        observation.profile_name = name.map(str::to_owned);
        store
            .contacts()
            .apply_observations(org, integration, &[observation])
            .expect("applies");
    }
    let listed = list_channel(store, org, &ContactAccess::wide("user:boss"), integration);
    assert_eq!(listed.total, 7);
    assert_eq!(listed.letters.len(), 4);
    assert_eq!(listed.letters[0].letter, "A");
    assert_eq!(listed.letters[0].count, 1);
    assert_eq!(listed.letters[0].offset, 0);
    assert_eq!(listed.letters[1].letter, "B");
    assert_eq!(listed.letters[1].count, 1);
    assert_eq!(listed.letters[1].offset, 1);
    assert_eq!(listed.letters[2].letter, "E");
    assert_eq!(listed.letters[2].count, 2);
    assert_eq!(listed.letters[2].offset, 2);
    assert_eq!(listed.letters[3].letter, "#");
    assert_eq!(listed.letters[3].count, 3);
    assert_eq!(listed.letters[3].offset, 4);
    assert_eq!(listed.items[0].name, "ana");
    assert_eq!(listed.items[1].name, "Bruno");
    assert_eq!(listed.items[2].name, "Edward");
    assert_eq!(listed.items[3].name, ELODIE);
    assert_eq!(listed.items[4].letter, "#");
    assert_eq!(listed.items[5].letter, "#");
    assert_eq!(listed.items[6].letter, "#");
    for letter in &listed.letters {
        let offset = usize::try_from(letter.offset).expect("offset");
        assert_eq!(listed.items[offset].letter, letter.letter);
        assert!(
            listed.items[..offset]
                .iter()
                .all(|item| item.letter != letter.letter)
        );
    }
    let searched = store
        .contacts()
        .list(
            org,
            &ContactAccess::wide("user:boss"),
            &ContactListFilter {
                integration_id: Some(integration),
                query: Some("elodie".to_owned()),
                limit: 200,
                ..ContactListFilter::default()
            },
        )
        .expect("searches");
    assert_eq!(searched.total, 1);
    assert_eq!(searched.items[0].name, ELODIE);
    let digits = store
        .contacts()
        .list(
            org,
            &ContactAccess::wide("user:boss"),
            &ContactListFilter {
                integration_id: Some(integration),
                query: Some("0000012".to_owned()),
                limit: 200,
                ..ContactListFilter::default()
            },
        )
        .expect("searches phone");
    assert_eq!(digits.total, 1);
    assert_eq!(digits.items[0].name, "Bruno");
}

#[test]
fn two_orgs_with_the_same_phone_do_not_mix() {
    let scenario = Scenario::new("two-orgs");
    let org_a = scenario.org("org-a");
    let org_b = scenario.org("org-b");
    let agent_a = scenario.agent(org_a, "agent-a", None);
    let agent_b = scenario.agent(org_b, "agent-b", None);
    let integration_a = scenario.company_channel(org_a, agent_a, "line-a");
    let integration_b = scenario.company_channel(org_b, agent_b, "line-b");
    let store = scenario.store();
    let phone = "5511999990009";
    {
        let conn = db(&scenario);
        record_inbound(
            &conn,
            inbound(org_a, integration_a, phone, Some(phone), Some("A"), T0),
        )
        .expect("records a");
        record_inbound(
            &conn,
            inbound(org_b, integration_b, phone, Some(phone), Some("B"), T0),
        )
        .expect("records b");
    }
    assert_eq!(
        scalar(
            &scenario,
            "SELECT COUNT(*) FROM org_contacts WHERE org_id = ?1",
            &[&org_a.to_string()]
        ),
        1
    );
    assert_eq!(
        scalar(
            &scenario,
            "SELECT COUNT(*) FROM org_contacts WHERE org_id = ?1",
            &[&org_b.to_string()]
        ),
        1
    );
    let a = list_org(store, org_a, &ContactAccess::wide("user:boss"));
    let b = list_org(store, org_b, &ContactAccess::wide("user:boss"));
    assert_eq!(a.total, 1);
    assert_eq!(b.total, 1);
    assert_ne!(a.items[0].id, b.items[0].id);
    assert_eq!(a.items[0].name, "A");
    assert_eq!(b.items[0].name, "B");
    assert_eq!(
        list_org(store, org_a, &ContactAccess::wide("user:boss")).items[0]
            .origins
            .len(),
        1
    );
}

#[test]
fn personal_line_is_invisible_to_manager_operator_and_reader_in_lists_and_events() {
    let scenario = Scenario::new("privacy");
    let org = scenario.org("privacy");
    let integration = scenario.personal_channel(org, "user:alice");
    let store = scenario.store();
    let phone = "5511999990011";
    {
        let conn = db(&scenario);
        record_inbound(
            &conn,
            inbound(org, integration, phone, Some(phone), Some("Personal"), T0),
        )
        .expect("records");
    }
    let owner = list_channel(store, org, &ContactAccess::wide("user:alice"), integration);
    assert_eq!(owner.total, 1);
    assert_eq!(owner.items.len(), 1);
    assert_eq!(owner.letters.len(), 1);
    for access in [
        ContactAccess::wide("user:manager"),
        ContactAccess::operator("user:operator", Vec::new()),
        ContactAccess::wide("user:reader"),
    ] {
        let listed = list_channel(store, org, &access, integration);
        assert_eq!(listed.total, 0);
        assert!(listed.items.is_empty());
        assert!(listed.letters.is_empty());
        let orgs = list_org(store, org, &access);
        assert_eq!(orgs.total, 0);
        assert!(orgs.items.is_empty());
        assert!(orgs.letters.is_empty());
    }
    let events = |viewer: Option<&str>| {
        store
            .org_events()
            .list_visible_since(org, viewer, None, 100)
            .expect("lists events")
            .into_iter()
            .filter(|event| event.kind == poph_store::EVENT_CONTACTS_CHANGED)
            .collect::<Vec<_>>()
    };
    assert!(events(Some("user:manager")).is_empty());
    assert!(events(Some("user:operator")).is_empty());
    assert!(events(Some("user:reader")).is_empty());
    assert!(events(None).is_empty());
    let visible_owner = events(Some("user:alice"));
    assert_eq!(visible_owner.len(), 1);
    let visible_manager_owner = store
        .org_events()
        .list_visible_since_as(org, None, Some("user:alice"), Some("user:alice"), None, 100)
        .expect("events for the manager who owns the line")
        .into_iter()
        .filter(|event| event.kind == poph_store::EVENT_CONTACTS_CHANGED)
        .count();
    assert_eq!(visible_manager_owner, 1);
    let payload: serde_json::Value =
        serde_json::from_str(&visible_owner[0].payload).expect("payload");
    assert_eq!(payload["scope"], "channel");
    assert_eq!(payload["integration_id"], integration.to_string());
    assert_eq!(payload.as_object().expect("object").len(), 2);
    let all = store
        .org_events()
        .list_since(org, None, 100)
        .expect("all events")
        .into_iter()
        .filter(|event| event.kind == poph_store::EVENT_CONTACTS_CHANGED)
        .count();
    assert_eq!(all, 1);
}

#[test]
fn owner_change_clears_the_channel_list_and_pauses_the_channel() {
    let scenario = Scenario::new("owner-change");
    let org = scenario.org("owner");
    let integration = scenario.personal_channel(org, "user:alice");
    let store = scenario.store();
    let phone = "5511999990022";
    {
        let conn = db(&scenario);
        record_inbound(
            &conn,
            inbound(org, integration, phone, Some(phone), Some("Lid"), T0),
        )
        .expect("records");
    }
    assert_eq!(
        list_channel(store, org, &ContactAccess::wide("user:alice"), integration).total,
        1
    );
    let current = store
        .get_org_integration(org, integration)
        .expect("reads channel");
    store
        .change_integration_agent(
            org,
            integration,
            IntegrationAgentChange {
                target: None,
                owner_target: Some(IntegrationOwner::Member("user:bob".to_owned())),
                department: None,
                expected_version: current.version,
                require_disconnected: false,
                status: None,
                configuration: None,
                secrets: None,
                actor_kind: "admin_token",
                actor_id: "token-1",
            },
        )
        .expect("changes owner");
    assert_eq!(
        scalar(
            &scenario,
            "SELECT COUNT(*) FROM channel_contacts WHERE integration_id = ?1",
            &[&integration.to_string()]
        ),
        0
    );
    let state: ContactSyncState = store
        .contacts()
        .sync_state(org, integration)
        .expect("sync state");
    assert!(state.paused);
    assert_eq!(state.state, "paused");
    assert_eq!(
        list_channel(store, org, &ContactAccess::wide("user:alice"), integration).total,
        0
    );
    assert_eq!(
        list_channel(store, org, &ContactAccess::wide("user:bob"), integration).total,
        0
    );
}

#[test]
fn channel_with_department_is_hidden_from_operator_outside_it() {
    let scenario = Scenario::new("department");
    let org = scenario.org("department");
    let department = scenario.department(org, "Support");
    let agent = scenario.agent(org, "bia", Some(department));
    let integration = scenario.company_channel(org, agent, "line");
    let store = scenario.store();
    let phone = "5511999990033";
    {
        let conn = db(&scenario);
        record_inbound(
            &conn,
            inbound(org, integration, phone, Some(phone), Some("Dept"), T0),
        )
        .expect("records");
    }
    let inside = list_channel(
        store,
        org,
        &ContactAccess::operator("user:inside", vec![department]),
        integration,
    );
    assert_eq!(inside.total, 1);
    let outside = list_channel(
        store,
        org,
        &ContactAccess::operator("user:outside", Vec::new()),
        integration,
    );
    assert_eq!(outside.total, 0);
    let org_inside = list_org(
        store,
        org,
        &ContactAccess::operator("user:inside", vec![department]),
    );
    assert_eq!(org_inside.total, 1);
    let org_outside = list_org(
        store,
        org,
        &ContactAccess::operator("user:outside", Vec::new()),
    );
    assert_eq!(org_outside.total, 0);
    let wide = list_org(store, org, &ContactAccess::wide("user:boss"));
    assert_eq!(wide.total, 1);
    let open_agent = scenario.agent(org, "open", None);
    let open_channel = scenario.company_channel(org, open_agent, "open");
    {
        let conn = db(&scenario);
        record_inbound(
            &conn,
            inbound(
                org,
                open_channel,
                phone,
                Some(phone),
                Some("Dept"),
                T0 + HOUR,
            ),
        )
        .expect("records in open channel");
    }
    let org_outside = list_org(
        store,
        org,
        &ContactAccess::operator("user:outside", Vec::new()),
    );
    assert_eq!(org_outside.total, 1);
    assert_eq!(org_outside.items[0].origins.len(), 1);
    assert_eq!(
        org_outside.items[0].origins[0].integration_id,
        Some(open_channel)
    );
    let org_inside = list_org(
        store,
        org,
        &ContactAccess::operator("user:inside", vec![department]),
    );
    assert_eq!(org_inside.total, 1);
    assert_eq!(org_inside.items[0].origins.len(), 2);
}

#[test]
fn sync_reservation_respects_pause_deadline_and_manual_request() {
    let scenario = Scenario::new("reserve");
    let org = scenario.org("reserve");
    let agent = scenario.agent(org, "bia", None);
    let integration = scenario.company_channel(org, agent, "line");
    let store = scenario.store();
    let first = store
        .contacts()
        .reserve_sync(org, integration, T0, 60_000)
        .expect("reserves")
        .expect("reservation");
    let second = store
        .contacts()
        .reserve_sync(org, integration, T0 + 1_000, 60_000)
        .expect("does not reserve twice");
    assert!(second.is_none());
    store
        .contacts()
        .finish_sync(
            org,
            integration,
            &first,
            poph_store::SyncCompletion {
                ok: true,
                total: 5,
                hidden: 1,
                error_code: None,
            },
            T0 + 2_000,
        )
        .expect("finishes");
    let state = store
        .contacts()
        .sync_state(org, integration)
        .expect("state");
    assert_eq!(state.state, "ok");
    assert_eq!(state.total, 5);
    assert_eq!(state.hidden, 1);
    assert_eq!(state.last_completed_at, Some(T0 + 2_000));
    let after_finish = store
        .contacts()
        .reserve_sync(org, integration, T0 + 3_000, 60_000)
        .expect("reserves again")
        .expect("reservation");
    store
        .contacts()
        .finish_sync(
            org,
            integration,
            &after_finish,
            poph_store::SyncCompletion {
                ok: false,
                total: 0,
                hidden: 0,
                error_code: Some("evolution_unavailable"),
            },
            T0 + 4_000,
        )
        .expect("finishes with error");
    let error_state = store
        .contacts()
        .sync_state(org, integration)
        .expect("state");
    assert_eq!(error_state.state, "error");
    assert_eq!(
        error_state.error_code.as_deref(),
        Some("evolution_unavailable")
    );
    store
        .contacts()
        .set_paused(org, integration, true, T0 + 5_000)
        .expect("pauses");
    let paused = store
        .contacts()
        .reserve_sync(org, integration, T0 + 6_000, 60_000)
        .expect("paused refuses");
    assert!(paused.is_none());
    store
        .contacts()
        .request_sync(org, integration, T0 + 7_000)
        .expect("requests");
    let manual = store
        .contacts()
        .reserve_sync(org, integration, T0 + 8_000, 60_000)
        .expect("manual request reserves");
    assert_eq!(
        manual.map(|reservation| reservation.lease_until),
        Some(T0 + 68_000)
    );
    let resumed = store
        .contacts()
        .sync_state(org, integration)
        .expect("state");
    assert!(!resumed.paused);
}

fn change_owner(scenario: &Scenario, org: OrgId, integration: IntegrationId, owner: &str) {
    let store = scenario.store();
    let current = store
        .get_org_integration(org, integration)
        .expect("reads integration");
    store
        .change_integration_agent(
            org,
            integration,
            IntegrationAgentChange {
                target: None,
                owner_target: Some(IntegrationOwner::Member(owner.to_owned())),
                department: None,
                expected_version: current.version,
                require_disconnected: false,
                status: None,
                configuration: None,
                secrets: None,
                actor_kind: "admin_token",
                actor_id: "token-1",
            },
        )
        .expect("changes owner");
}

fn message_observation(
    key: &str,
    phone: Option<&str>,
    profile: Option<&str>,
    at: i64,
) -> ContactObservation {
    let mut observation = observation(key, phone, at);
    observation.source = ObservationSource::Message;
    observation.profile_name = profile.map(str::to_owned);
    observation
}

fn address_observation(key: &str, phone: Option<&str>, name: &str, at: i64) -> ContactObservation {
    let mut observation = observation(key, phone, at);
    observation.source = ObservationSource::AddressBookEvent;
    observation.address_book_name = AddressBookName::Set(name.to_owned());
    observation
}

#[test]
fn personal_shared_origin_does_not_leak_into_org_reads_backup_or_events() {
    let scenario = Scenario::new("review-shared");
    let org = scenario.org("shared");
    let first = scenario.company_channel(org, scenario.agent(org, "first", None), "first");
    let second = scenario.company_channel(org, scenario.agent(org, "other", None), "other");
    let store = scenario.store();
    {
        let conn = db(&scenario);
        for integration in [first, second] {
            record_inbound(
                &conn,
                inbound(org, integration, "10001", Some("10001"), None, T0 - HOUR),
            )
            .expect("records inbound");
        }
    }
    change_owner(&scenario, org, first, "user:owner");
    store
        .contacts()
        .request_sync(org, first, T0 + 1)
        .expect("requests sync");
    store
        .contacts()
        .reserve_sync(org, first, T0 + 2, 60_000)
        .expect("reserves")
        .expect("reservation");
    let before_private = store.org_events().head(org).expect("head");
    store
        .contacts()
        .apply_observations(
            org,
            first,
            &[address_observation(
                "10001",
                Some("10001"),
                "PrivateMarker",
                T0 + HOUR,
            )],
        )
        .expect("applies private event");
    let org_list = list_org(store, org, &ContactAccess::wide("user:manager"));
    assert_eq!(org_list.total, 1);
    assert_ne!(org_list.items[0].name, "PrivateMarker");
    assert_eq!(org_list.items[0].origins.len(), 1);
    assert_eq!(org_list.items[0].origins[0].integration_id, Some(second));
    assert_eq!(
        list_channel(store, org, &ContactAccess::wide("user:manager"), first).total,
        0
    );
    assert_eq!(
        list_channel(store, org, &ContactAccess::wide("user:owner"), first).total,
        1
    );
    let mut file = store.org_snapshot(org, true).expect("snapshot");
    omit_personal_contacts(&mut file);
    assert_ne!(
        file.tables["org_contacts"][0]["name"],
        serde_json::Value::String("PrivateMarker".to_owned())
    );
    let events = store
        .org_events()
        .list_since(org, Some(before_private), 100)
        .expect("events");
    assert!(events.iter().all(|event| {
        !(event.kind == "contacts.changed" && event.payload.contains("\"scope\":\"org\""))
    }));
}

#[test]
fn reverse_owner_import_with_personal_contacts_is_refused_atomically() {
    let scenario = Scenario::new("review-owner-restore");
    let org = scenario.org("owner-restore");
    let integration = scenario.company_channel(org, scenario.agent(org, "agent", None), "line");
    let store = scenario.store();
    let previous = store.org_snapshot(org, false).expect("snapshot");
    change_owner(&scenario, org, integration, "user:owner");
    {
        let conn = db(&scenario);
        record_inbound(
            &conn,
            inbound(
                org,
                integration,
                "10001",
                Some("10001"),
                Some("PrivateMarker"),
                T0,
            ),
        )
        .expect("records public contact on personal line");
    }
    assert_eq!(
        list_channel(store, org, &ContactAccess::wide("user:owner"), integration).total,
        1
    );
    assert_eq!(
        list_channel(
            store,
            org,
            &ContactAccess::wide("user:manager"),
            integration
        )
        .total,
        0
    );
    let before_owner = store
        .get_org_integration(org, integration)
        .expect("integration")
        .owner_actor_id;
    let error = store
        .import_snapshot(previous, ImportTarget::Origin)
        .expect_err("owner reversal with contacts must be refused");
    let message = format!("{error:?}");
    assert!(message.contains("contacts"), "{message}");
    assert_eq!(
        store
            .get_org_integration(org, integration)
            .expect("integration")
            .owner_actor_id,
        before_owner
    );
    assert_eq!(
        list_channel(
            store,
            org,
            &ContactAccess::wide("user:manager"),
            integration
        )
        .total,
        0
    );
    assert_eq!(
        list_channel(store, org, &ContactAccess::wide("user:owner"), integration).total,
        1
    );
    assert_eq!(
        scalar(&scenario, "SELECT COUNT(*) FROM channel_contacts", &[]),
        1
    );
}

#[test]
fn stale_sync_reservation_cannot_finish_batch_or_cleanup() {
    let scenario = Scenario::new("review-lease");
    let org = scenario.org("lease");
    let integration = scenario.company_channel(org, scenario.agent(org, "agent", None), "line");
    let contacts = scenario.store().contacts();
    let first_token = contacts
        .reserve_sync(org, integration, T0, 10)
        .expect("reserves")
        .expect("first reservation");
    let second_token = contacts
        .reserve_sync(org, integration, T0 + 11, 100)
        .expect("takes expired lease")
        .expect("second reservation");
    contacts
        .finish_sync(org, integration, &first_token, Default::default(), T0 + 12)
        .expect("stale finish is ignored");
    assert!(
        contacts
            .reserve_sync(org, integration, T0 + 13, 100)
            .expect("tries to reserve")
            .is_none()
    );
    assert!(
        contacts
            .apply_sync_batch(
                org,
                integration,
                &first_token,
                &[message_observation("10001", Some("10001"), None, T0 + 13)],
            )
            .is_err()
    );
    assert_eq!(
        scalar(&scenario, "SELECT COUNT(*) FROM channel_contacts", &[]),
        0
    );
    assert!(
        contacts
            .apply_connected_line_with_reservation(
                org,
                integration,
                &first_token,
                Some("5511000000000"),
                T0 + 13,
            )
            .is_err()
    );
    contacts
        .apply_sync_batch(
            org,
            integration,
            &second_token,
            &[message_observation("10001", Some("10001"), None, T0 + 13)],
        )
        .expect("current reservation applies");
    assert_eq!(
        scalar(&scenario, "SELECT COUNT(*) FROM channel_contacts", &[]),
        1
    );
    contacts
        .finish_sync(org, integration, &second_token, Default::default(), T0 + 14)
        .expect("finishes");
    assert!(
        contacts
            .reserve_sync(org, integration, T0 + 15, 100)
            .expect("reserves after finish")
            .is_some()
    );
}

#[test]
fn stale_batch_after_owner_change_does_not_repopulate_and_messages_stay_separate() {
    let scenario = Scenario::new("review-stale-batch");
    let org = scenario.org("stale-batch");
    let integration = scenario.company_channel(org, scenario.agent(org, "agent", None), "line");
    let contacts = scenario.store().contacts();
    let stale = contacts
        .reserve_sync(org, integration, T0, 1_000)
        .expect("reserves")
        .expect("reservation");
    change_owner(&scenario, org, integration, "user:owner");
    let snapshot = observation("10001", Some("10001"), T0);
    let report = contacts
        .apply_observations(org, integration, std::slice::from_ref(&snapshot))
        .expect("stale snapshot is ignored");
    assert_eq!(report.processed, 0);
    assert!(
        contacts
            .apply_sync_batch(org, integration, &stale, &[snapshot])
            .is_err()
    );
    let state = contacts.sync_state(org, integration).expect("state");
    assert!(state.paused);
    assert_eq!(
        list_channel(
            scenario.store(),
            org,
            &ContactAccess::wide("user:owner"),
            integration
        )
        .total,
        0
    );
    {
        let conn = db(&scenario);
        record_inbound(
            &conn,
            inbound(
                org,
                integration,
                "10002",
                Some("10002"),
                Some("Inbound"),
                T0 + 1,
            ),
        )
        .expect("message path still writes");
    }
    assert!(contacts.sync_state(org, integration).expect("state").paused);
    assert_eq!(
        list_channel(
            scenario.store(),
            org,
            &ContactAccess::wide("user:owner"),
            integration
        )
        .total,
        1
    );
}

#[test]
fn sync_marks_reject_integration_from_another_org() {
    let scenario = Scenario::new("review-scope");
    let org = scenario.org("scope-a");
    let integration = scenario.company_channel(org, scenario.agent(org, "agent", None), "line");
    let other = scenario.org("scope-b");
    let contacts = scenario.store().contacts();
    assert!(contacts.set_paused(other, integration, true, T0).is_err());
    assert!(
        contacts
            .set_ignore_before(other, integration, 77, T0)
            .is_err()
    );
    let snapshot = scenario
        .store()
        .org_snapshot(other, false)
        .expect("snapshot");
    assert!(!snapshot.tables.contains_key("channel_contact_sync"));
    contacts
        .set_paused(org, integration, true, T0)
        .expect("valid pair works");
}

#[test]
fn lid_resolution_restore_reconciles_aliases_and_keeps_newest_names() {
    let scenario = Scenario::new("review-lid-restore");
    let org = scenario.org("lid-restore");
    let integration = scenario.company_channel(org, scenario.agent(org, "agent", None), "line");
    let store = scenario.store();
    let contacts = store.contacts();
    contacts
        .apply_observations(
            org,
            integration,
            &[message_observation("10002@lid", None, Some("Lid"), T0)],
        )
        .expect("applies lid message");
    contacts
        .apply_observations(
            org,
            integration,
            &[address_observation("10002@lid", None, "Old Lid", T0)],
        )
        .expect("saves old lid name");
    let previous = store.org_snapshot(org, true).expect("old snapshot");
    let mut resolved = message_observation("10001", Some("10001"), Some("Resolved"), T0 + 1);
    resolved.alias = Some("10002@lid".to_owned());
    contacts
        .apply_observations(org, integration, &[resolved])
        .expect("resolves lid");
    contacts
        .apply_observations(
            org,
            integration,
            &[address_observation(
                "10001",
                Some("10001"),
                "New Saved",
                T0 + 2,
            )],
        )
        .expect("saves new name");
    let latest = store.org_snapshot(org, true).expect("new snapshot");
    store
        .import_snapshot(previous.clone(), ImportTarget::Origin)
        .expect("restores old snapshot over resolved contact");
    assert_eq!(
        scalar(&scenario, "SELECT COUNT(*) FROM channel_contacts", &[]),
        1
    );
    assert_eq!(
        scalar(&scenario, "SELECT COUNT(*) FROM org_contacts", &[]),
        1
    );
    assert_eq!(
        scalar(&scenario, "SELECT COUNT(*) FROM org_contact_origins", &[]),
        1
    );
    assert_eq!(
        scalar(
            &scenario,
            "SELECT COUNT(*) FROM channel_contacts WHERE external_key = '10001' AND phone = '10001' AND alias = '10002@lid' AND address_book_name = 'New Saved'",
            &[]
        ),
        1
    );
    assert_eq!(
        scalar(
            &scenario,
            "SELECT COUNT(*) FROM org_contacts WHERE identity = 'phone:10001' AND name = 'New Saved'",
            &[]
        ),
        1
    );
    assert_eq!(
        scalar(
            &scenario,
            "SELECT COUNT(*) FROM org_contact_origins WHERE external_key = '10001'",
            &[]
        ),
        1
    );

    let destination = Scenario::new("review-lid-dest");
    destination
        .store()
        .import_snapshot(previous, ImportTarget::Origin)
        .expect("imports old snapshot into empty database");
    destination
        .store()
        .import_snapshot(latest, ImportTarget::Origin)
        .expect("imports resolved snapshot");
    assert_eq!(
        scalar(&destination, "SELECT COUNT(*) FROM channel_contacts", &[]),
        1
    );
    assert_eq!(
        scalar(
            &destination,
            "SELECT COUNT(*) FROM channel_contacts WHERE external_key = '10001' AND phone = '10001' AND alias = '10002@lid' AND address_book_name = 'New Saved'",
            &[]
        ),
        1
    );
    assert_eq!(
        scalar(
            &destination,
            "SELECT COUNT(*) FROM org_contacts WHERE identity = 'phone:10001' AND name = 'New Saved'",
            &[]
        ),
        1
    );
}

#[test]
fn removed_origins_survive_restore_with_distinct_labels() {
    let scenario = Scenario::new("review-removed");
    let org = scenario.org("removed");
    let first = scenario.company_channel(org, scenario.agent(org, "first", None), "first");
    let second = scenario.company_channel(org, scenario.agent(org, "other", None), "other");
    let store = scenario.store();
    for integration in [first, second] {
        store
            .contacts()
            .apply_observations(
                org,
                integration,
                &[message_observation("10001", Some("10001"), None, T0)],
            )
            .expect("applies");
        store
            .delete_org_integration(org, integration)
            .expect("deletes channel");
    }
    let file = store.org_snapshot(org, true).expect("snapshot");
    assert_eq!(file.tables["org_contact_origins"].len(), 2);
    let destination = Scenario::new("review-removed-dest");
    destination
        .store()
        .import_snapshot(file.clone(), ImportTarget::Origin)
        .expect("imports");
    let restored = destination
        .store()
        .org_snapshot(org, true)
        .expect("restored snapshot");
    assert_eq!(restored.tables["org_contact_origins"].len(), 2);
    let labels: std::collections::BTreeSet<String> = restored.tables["org_contact_origins"]
        .iter()
        .filter_map(|row| row.get("label").and_then(|value| value.as_str()))
        .map(str::to_owned)
        .collect();
    assert_eq!(labels.len(), 2);
    destination
        .store()
        .import_snapshot(file, ImportTarget::Origin)
        .expect("repeats import");
    let repeated = destination
        .store()
        .org_snapshot(org, true)
        .expect("repeated snapshot");
    assert_eq!(repeated.tables["org_contact_origins"].len(), 2);
    let repeated_labels: std::collections::BTreeSet<String> =
        repeated.tables["org_contact_origins"]
            .iter()
            .filter_map(|row| row.get("label").and_then(|value| value.as_str()))
            .map(str::to_owned)
            .collect();
    assert_eq!(repeated_labels, labels);
}

#[test]
fn message_clear_cannot_erase_saved_address_book_name() {
    let scenario = Scenario::new("review-source");
    let org = scenario.org("source");
    let integration = scenario.company_channel(org, scenario.agent(org, "agent", None), "line");
    let contacts = scenario.store().contacts();
    let saved = address_observation("10001", Some("10001"), "PrivateMarker", T0 + HOUR);
    let mut clear = message_observation("10001", Some("10001"), None, T0 + 2 * HOUR);
    clear.address_book_name = AddressBookName::Clear;
    contacts
        .apply_observations(org, integration, &[saved, clear])
        .expect("applies");
    assert_eq!(
        scalar(
            &scenario,
            "SELECT COUNT(*) FROM channel_contacts WHERE address_book_name IS NULL",
            &[]
        ),
        0
    );
    assert_eq!(
        scalar(
            &scenario,
            "SELECT COUNT(*) FROM channel_contacts WHERE address_book_name = 'PrivateMarker'",
            &[]
        ),
        1
    );
}

#[test]
fn pending_request_and_reservation_do_not_undo_restored_pause() {
    let scenario = Scenario::new("review-pending-request");
    let org = scenario.org("pending");
    let integration = scenario.company_channel(org, scenario.agent(org, "agent", None), "line");
    let store = scenario.store();
    let contacts = store.contacts();
    contacts
        .set_paused(org, integration, true, T0)
        .expect("pauses");
    let paused = store.org_snapshot(org, false).expect("paused snapshot");
    contacts
        .set_paused(org, integration, false, T0 + 1)
        .expect("resumes");
    contacts
        .request_sync(org, integration, T0 + 2)
        .expect("requests");
    let stale = contacts
        .reserve_sync(org, integration, T0 + 2, 500)
        .expect("reserves")
        .expect("reservation");
    store
        .import_snapshot(paused, ImportTarget::Origin)
        .expect("restores paused snapshot");
    let state = contacts.sync_state(org, integration).expect("state");
    assert!(state.paused);
    assert!(state.requested_at.is_none());
    assert_eq!(state.lease_until, None);
    assert!(
        contacts
            .reserve_sync(org, integration, T0 + 3, 1_000)
            .expect("tries to reserve")
            .is_none()
    );
    assert!(contacts.sync_state(org, integration).expect("state").paused);
    contacts
        .finish_sync(org, integration, &stale, Default::default(), T0 + 3)
        .expect("stale finish ignored");
    assert!(contacts.sync_state(org, integration).expect("state").paused);
}

#[test]
fn snapshot_does_not_change_last_contact_or_most_recent_origin() {
    let scenario = Scenario::new("review-dates");
    let org = scenario.org("dates");
    let first = scenario.company_channel(org, scenario.agent(org, "first", None), "first");
    let second = scenario.company_channel(org, scenario.agent(org, "other", None), "other");
    let store = scenario.store();
    let contacts = store.contacts();
    contacts
        .apply_observations(
            org,
            first,
            &[message_observation("10001", Some("10001"), None, T0)],
        )
        .expect("applies first");
    contacts
        .apply_observations(
            org,
            second,
            &[message_observation("10001", Some("10001"), None, T0 + 1)],
        )
        .expect("applies second");
    contacts
        .apply_observations(
            org,
            first,
            &[observation("10001", Some("10001"), T0 + HOUR)],
        )
        .expect("applies snapshot");
    let item = &list_org(store, org, &ContactAccess::wide("user:manager")).items[0];
    assert_eq!(item.last_contact_at, T0 + 1);
    assert_eq!(item.origins[0].integration_id, Some(second));
}

#[test]
fn owner_import_with_clean_channel_can_proceed() {
    let scenario = Scenario::new("review-clean-owner");
    let org = scenario.org("clean-owner");
    let integration = scenario.company_channel(org, scenario.agent(org, "agent", None), "line");
    let store = scenario.store();
    let company = store.org_snapshot(org, false).expect("company snapshot");
    change_owner(&scenario, org, integration, "user:owner");
    {
        let conn = db(&scenario);
        conn.execute(
            "DELETE FROM channel_contact_sync WHERE org_id = ?1 AND integration_id = ?2",
            rusqlite::params![org.to_string(), integration.to_string()],
        )
        .expect("clears sync state");
    }
    store
        .import_snapshot(company, ImportTarget::Origin)
        .expect("clean owner change is allowed");
    assert!(
        store
            .get_org_integration(org, integration)
            .expect("integration")
            .owner_actor_id
            .is_none()
    );
}

#[test]
fn owner_import_with_inflight_personal_reservation_is_refused() {
    let scenario = Scenario::new("review-owner-inflight");
    let org = scenario.org("owner-inflight");
    let integration = scenario.company_channel(org, scenario.agent(org, "agent", None), "line");
    let store = scenario.store();
    let company = store.org_snapshot(org, false).expect("company snapshot");
    change_owner(&scenario, org, integration, "user:owner");
    let contacts = store.contacts();
    contacts
        .request_sync(org, integration, T0)
        .expect("requests sync");
    let personal = contacts
        .reserve_sync(org, integration, T0, 1_000)
        .expect("reserves")
        .expect("personal reservation");
    let error = store
        .import_snapshot(company, ImportTarget::Origin)
        .expect_err("owner change with active sync state must be refused");
    let message = format!("{error:?}");
    assert!(message.contains("owner"), "{message}");
    assert!(
        store
            .get_org_integration(org, integration)
            .expect("integration")
            .owner_actor_id
            .is_some()
    );
    let mut row = observation("10001", Some("10001"), T0);
    row.profile_name = Some("PrivateMarker".to_owned());
    contacts
        .apply_sync_batch(org, integration, &personal, &[row])
        .expect("personal reservation still applies to its own channel");
    assert_eq!(
        list_channel(
            store,
            org,
            &ContactAccess::wide("user:manager"),
            integration
        )
        .total,
        0
    );
    assert_eq!(
        list_channel(store, org, &ContactAccess::wide("user:owner"), integration).items[0].name,
        "PrivateMarker"
    );
    let mut file = store.org_snapshot(org, true).expect("snapshot");
    assert_eq!(omit_personal_contacts(&mut file), 1);
    assert!(
        file.tables
            .get("channel_contacts")
            .is_none_or(|rows| rows.is_empty())
    );
}

#[test]
fn expired_reservation_completion_does_not_write_ok_state() {
    let scenario = Scenario::new("review-expired");
    let org = scenario.org("expired");
    let integration = scenario.company_channel(org, scenario.agent(org, "agent", None), "line");
    let contacts = scenario.store().contacts();
    let reservation = contacts
        .reserve_sync(org, integration, T0, 10)
        .expect("reserves")
        .expect("reservation");
    contacts
        .finish_sync(
            org,
            integration,
            &reservation,
            poph_store::SyncCompletion {
                ok: true,
                total: 42,
                ..Default::default()
            },
            T0 + 11,
        )
        .expect("stale finish is ignored");
    assert_eq!(
        scalar(
            &scenario,
            "SELECT COUNT(*) FROM channel_contact_sync WHERE state = 'ok'",
            &[]
        ),
        0
    );
    assert_eq!(
        scalar(
            &scenario,
            "SELECT total FROM channel_contact_sync WHERE org_id = ?1 AND integration_id = ?2",
            &[&org.to_string(), &integration.to_string()]
        ),
        0
    );
}

#[test]
fn import_reconciles_existing_lid_and_phone_contacts_before_merging() {
    let scenario = Scenario::new("review-lid-and-phone");
    let org = scenario.org("both");
    let integration = scenario.company_channel(org, scenario.agent(org, "agent", None), "line");
    let store = scenario.store();
    let contacts = store.contacts();
    contacts
        .apply_observations(
            org,
            integration,
            &[
                message_observation("10002@lid", None, None, T0),
                message_observation("10001", Some("10001"), None, T0 + 1),
            ],
        )
        .expect("creates separate lid and phone contacts");
    let before = store.org_snapshot(org, true).expect("before snapshot");
    assert_eq!(before.tables["channel_contacts"].len(), 2);
    let mut resolved = message_observation("10001", Some("10001"), None, T0 + 2);
    resolved.alias = Some("10002@lid".to_owned());
    contacts
        .apply_observations(org, integration, &[resolved])
        .expect("resolves lid");
    let after = store.org_snapshot(org, true).expect("after snapshot");
    assert_eq!(after.tables["channel_contacts"].len(), 1);

    let destination = Scenario::new("review-lid-and-phone-dest");
    destination
        .store()
        .import_snapshot(before.clone(), ImportTarget::Origin)
        .expect("imports both contacts");
    destination
        .store()
        .contacts()
        .apply_observations(
            org,
            integration,
            &[address_observation("10002@lid", None, "Newest", T0 + 3)],
        )
        .expect("saves newest name on lid contact");
    for _ in 0..2 {
        destination
            .store()
            .import_snapshot(after.clone(), ImportTarget::Origin)
            .expect("imports resolved snapshot");
        let restored = destination
            .store()
            .org_snapshot(org, true)
            .expect("restored snapshot");
        assert_eq!(restored.tables["channel_contacts"].len(), 1);
        assert_eq!(restored.tables["org_contacts"].len(), 1);
        assert_eq!(restored.tables["org_contact_origins"].len(), 1);
        assert_eq!(
            scalar(
                &destination,
                "SELECT COUNT(*) FROM channel_contacts WHERE external_key = '10001' AND alias = '10002@lid' AND address_book_name = 'Newest'",
                &[]
            ),
            1
        );
        assert_eq!(
            scalar(
                &destination,
                "SELECT COUNT(*) FROM org_contacts WHERE identity = 'phone:10001' AND name = 'Newest'",
                &[]
            ),
            1
        );
        assert_eq!(
            scalar(
                &destination,
                "SELECT COUNT(*) FROM org_contact_origins WHERE external_key = '10001' AND label = 'line'",
                &[]
            ),
            1
        );
    }

    let reverse = Scenario::new("review-lid-and-phone-reverse");
    reverse
        .store()
        .import_snapshot(after, ImportTarget::Origin)
        .expect("imports merged contact");
    reverse
        .store()
        .contacts()
        .apply_observations(
            org,
            integration,
            &[address_observation(
                "10001",
                Some("10001"),
                "Newest",
                T0 + 3,
            )],
        )
        .expect("saves newest name on phone contact");
    for _ in 0..2 {
        reverse
            .store()
            .import_snapshot(before.clone(), ImportTarget::Origin)
            .expect("imports separate lid and phone snapshot");
        let restored = reverse
            .store()
            .org_snapshot(org, true)
            .expect("reverse snapshot");
        assert_eq!(restored.tables["channel_contacts"].len(), 1);
        assert_eq!(restored.tables["org_contacts"].len(), 1);
        assert_eq!(restored.tables["org_contact_origins"].len(), 1);
        assert_eq!(
            scalar(
                &reverse,
                "SELECT COUNT(*) FROM channel_contacts WHERE external_key = '10001' AND alias = '10002@lid' AND address_book_name = 'Newest'",
                &[]
            ),
            1
        );
        assert_eq!(
            scalar(
                &reverse,
                "SELECT COUNT(*) FROM org_contacts WHERE identity = 'phone:10001' AND name = 'Newest'",
                &[]
            ),
            1
        );
    }
}

#[test]
fn import_reconciles_cross_channel_split_into_one_org_person() {
    let source = Scenario::new("review-cross");
    let org = source.org("cross");
    let a = source.company_channel(org, source.agent(org, "a", None), "first");
    let b = source.company_channel(org, source.agent(org, "b", None), "second");
    let destination = Scenario::new("review-cross-dest");
    destination
        .store()
        .import_snapshot(
            source.store().org_snapshot(org, false).expect("config"),
            ImportTarget::Origin,
        )
        .expect("imports channel config");
    let mut resolved = message_observation("10001", Some("10001"), None, T0 + 2);
    resolved.alias = Some("10002@lid".to_owned());
    source
        .store()
        .contacts()
        .apply_observations(org, a, &[resolved])
        .expect("resolves lid in source");
    let file = source.store().org_snapshot(org, true).expect("source file");
    let contacts = destination.store().contacts();
    contacts
        .apply_observations(
            org,
            b,
            &[message_observation("10001", Some("10001"), None, T0)],
        )
        .expect("creates person on channel b");
    contacts
        .apply_observations(
            org,
            a,
            &[
                message_observation("10002@lid", None, None, T0),
                address_observation("10001", Some("10001"), "Newest", T0 + 3),
            ],
        )
        .expect("creates split records on channel a");
    let before = destination
        .store()
        .org_snapshot(org, true)
        .expect("destination before");
    assert_eq!(before.tables["channel_contacts"].len(), 3);
    assert_eq!(before.tables["org_contacts"].len(), 2);
    for _ in 0..2 {
        destination
            .store()
            .import_snapshot(file.clone(), ImportTarget::Origin)
            .expect("imports source file");
        let restored = destination
            .store()
            .org_snapshot(org, true)
            .expect("restored snapshot");
        assert_eq!(restored.tables["channel_contacts"].len(), 2);
        assert_eq!(restored.tables["org_contacts"].len(), 1);
        assert_eq!(restored.tables["org_contacts"][0]["phone"], "10001");
        assert_eq!(restored.tables["org_contacts"][0]["name"], "Newest");
        assert_eq!(restored.tables["org_contact_origins"].len(), 2);
        assert_eq!(
            scalar(
                &destination,
                "SELECT COUNT(*) FROM org_contact_origins WHERE integration_id = ?1 AND external_key = '10001' AND label = 'first'",
                &[&a.to_string()]
            ),
            1
        );
        assert_eq!(
            scalar(
                &destination,
                "SELECT COUNT(*) FROM org_contact_origins WHERE integration_id = ?1 AND external_key = '10001' AND label = 'second'",
                &[&b.to_string()]
            ),
            1
        );
        assert_eq!(
            scalar(
                &destination,
                "SELECT COUNT(*) FROM channel_contacts WHERE integration_id = ?1 AND external_key = '10001' AND alias = '10002@lid' AND address_book_name = 'Newest'",
                &[&a.to_string()]
            ),
            1
        );
        assert_eq!(
            scalar(
                &destination,
                "SELECT COUNT(*) FROM channel_contacts WHERE integration_id = ?1 AND external_key = '10001' AND phone = '10001'",
                &[&b.to_string()]
            ),
            1
        );
    }
}
