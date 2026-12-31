use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

use poph_store::backup::{ImportTarget, omit_personal_contacts};
use poph_store::backup_document;
use poph_store::{
    AddressBookName, ContactAccess, ContactListFilter, ContactObservation, IntegrationOwner,
    NewAgent, NewOrg, ObservationSource, Store,
};
use poph_types::{AgentId, IntegrationId, OrgId};
use rusqlite::Connection;
use serde_json::{Value, json};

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
        let folder = std::env::temp_dir().join(format!(
            "poph-contacts-backup-{label}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("creates the test folder");
        let clock = Arc::new(AtomicI64::new(T0));
        let store = open_store(&folder, Arc::clone(&clock));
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

    fn agent(&self, org: OrgId, slug: &str) -> AgentId {
        self.store()
            .agents()
            .create(
                org,
                NewAgent {
                    name: format!("Agent {slug}"),
                    slug: slug.to_owned(),
                    ..NewAgent::default()
                },
            )
            .expect("creates the agent")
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

fn message(key: &str, phone: Option<&str>, profile: &str, at: i64) -> ContactObservation {
    let mut observation = observation(key, phone, at);
    observation.source = ObservationSource::Message;
    observation.profile_name = Some(profile.to_owned());
    observation
}

fn channel_name(store: &Store, org: OrgId, integration: IntegrationId, actor: &str) -> String {
    store
        .contacts()
        .list(
            org,
            &ContactAccess::wide(actor),
            &ContactListFilter {
                integration_id: Some(integration),
                limit: 200,
                ..ContactListFilter::default()
            },
        )
        .expect("lists")
        .items
        .first()
        .map(|item| item.name.clone())
        .unwrap_or_default()
}

#[test]
fn saved_name_survives_export_import_and_snapshot_batch() {
    let origin = Scenario::new("saved-origin");
    let org = origin.org("saved");
    let agent = origin.agent(org, "bia");
    let integration = origin.company_channel(org, agent, "line");
    let mut first = observation("5511999990101", Some("5511999990101"), T0);
    first.source = ObservationSource::AddressBookEvent;
    first.profile_name = Some("Profile Name".to_owned());
    first.address_book_name = AddressBookName::Set("Saved Name".to_owned());
    origin
        .store()
        .contacts()
        .apply_observations(org, integration, &[first])
        .expect("applies");
    let snapshot = origin.store().org_snapshot(org, true).expect("snapshot");
    assert_eq!(
        snapshot.tables["channel_contacts"][0]["address_book_name"],
        "Saved Name"
    );

    let destination = Scenario::new("saved-import");
    destination
        .store()
        .import_snapshot(snapshot, ImportTarget::Origin)
        .expect("imports");
    assert_eq!(
        channel_name(destination.store(), org, integration, "user:boss"),
        "Saved Name"
    );
    assert_eq!(
        channel_name(destination.store(), org, integration, "user:boss"),
        "Saved Name"
    );

    let mut snapshot_batch = observation("5511999990101", Some("5511999990101"), T0 + HOUR);
    snapshot_batch.profile_name = Some("Another Profile".to_owned());
    destination
        .store()
        .contacts()
        .apply_observations(org, integration, &[snapshot_batch])
        .expect("applies snapshot");
    assert_eq!(
        channel_name(destination.store(), org, integration, "user:boss"),
        "Saved Name"
    );
    assert_eq!(
        scalar(
            &destination,
            "SELECT COUNT(*) FROM channel_contacts WHERE address_book_name = 'Saved Name' AND display_name = 'Saved Name'",
            &[]
        ),
        1
    );

    let mut copy_origin = Scenario::new("saved-copy-origin");
    let copy_org = copy_origin.org("copy");
    let copy_agent = copy_origin.agent(copy_org, "bia");
    let copy_integration = copy_origin.company_channel(copy_org, copy_agent, "line");
    let mut copy_observation = observation("5511999990102", Some("5511999990102"), T0);
    copy_observation.source = ObservationSource::AddressBookEvent;
    copy_observation.profile_name = Some("Copy Profile".to_owned());
    copy_observation.address_book_name = AddressBookName::Set("Copy Saved".to_owned());
    copy_origin
        .store()
        .contacts()
        .apply_observations(copy_org, copy_integration, &[copy_observation])
        .expect("applies copy");
    copy_origin.store.take();
    let copy_folder = std::env::temp_dir().join(format!(
        "poph-contacts-backup-copy-{}-{}",
        std::process::id(),
        org
    ));
    let _ = fs::remove_dir_all(&copy_folder);
    fs::create_dir_all(&copy_folder).expect("copy folder");
    let source_path = copy_origin.folder.join("harness.db");
    let copy_path = copy_folder.join("harness.db");
    {
        let conn = Connection::open(&source_path).expect("opens source");
        conn.execute(
            "VACUUM INTO ?1",
            rusqlite::params![copy_path.to_string_lossy().to_string()],
        )
        .expect("copies the database");
    }
    let copy_store =
        Store::open_at(&copy_path, &copy_folder.join("rag.db")).expect("opens copied database");
    let mut after_copy = observation("5511999990102", Some("5511999990102"), T0 + 2 * HOUR);
    after_copy.profile_name = Some("New Copy Profile".to_owned());
    copy_store
        .contacts()
        .apply_observations(copy_org, copy_integration, &[after_copy])
        .expect("applies after copy");
    let named = copy_store
        .contacts()
        .list(
            copy_org,
            &ContactAccess::wide("user:boss"),
            &ContactListFilter {
                integration_id: Some(copy_integration),
                limit: 200,
                ..ContactListFilter::default()
            },
        )
        .expect("lists copy");
    assert_eq!(named.items[0].name, "Copy Saved");
    let conn = Connection::open(&copy_path).expect("opens copy");
    let saved: String = conn
        .query_row(
            "SELECT address_book_name FROM channel_contacts WHERE external_key = '5511999990102'",
            [],
            |row| row.get(0),
        )
        .expect("saved name");
    assert_eq!(saved, "Copy Saved");
    drop(conn);
    drop(copy_store);
    let _ = fs::remove_dir_all(&copy_folder);
}

#[test]
fn line_phone_after_restore_fills_nulls_or_removes_only_previous_line() {
    let origin = Scenario::new("line-null-origin");
    let org = origin.org("line-null");
    let agent = origin.agent(org, "bia");
    let integration = origin.company_channel(org, agent, "line");
    let mut none_one = observation("5511999990201", Some("5511999990201"), T0);
    none_one.source = ObservationSource::Message;
    none_one.profile_name = Some("One".to_owned());
    let mut none_two = observation("5511999990202", Some("5511999990202"), T0);
    none_two.source = ObservationSource::Message;
    none_two.profile_name = Some("Two".to_owned());
    origin
        .store()
        .contacts()
        .apply_observations(org, integration, &[none_one, none_two])
        .expect("applies");
    let snapshot = origin.store().org_snapshot(org, true).expect("snapshot");
    let destination = Scenario::new("line-null-import");
    destination
        .store()
        .import_snapshot(snapshot, ImportTarget::Origin)
        .expect("imports");
    let report = destination
        .store()
        .contacts()
        .apply_connected_line(org, integration, Some("5511000000099"), T0 + HOUR)
        .expect("applies line");
    assert_eq!(report.deleted, 0);
    assert_eq!(report.filled, 2);
    assert_eq!(report.ignore_before, None);
    assert_eq!(
        scalar(
            &destination,
            "SELECT COUNT(*) FROM channel_contacts WHERE line_phone = '5511000000099'",
            &[]
        ),
        2
    );

    let origin_b = Scenario::new("line-old-origin");
    let org_b = origin_b.org("line-old");
    let agent_b = origin_b.agent(org_b, "bia");
    let integration_b = origin_b.company_channel(org_b, agent_b, "line");
    let mut old_one = observation("5511999990211", Some("5511999990211"), T0);
    old_one.source = ObservationSource::Message;
    old_one.profile_name = Some("Old One".to_owned());
    old_one.line_phone = Some("5511000000011".to_owned());
    let mut old_two = observation("5511999990212", Some("5511999990212"), T0);
    old_two.source = ObservationSource::Message;
    old_two.profile_name = Some("Old Two".to_owned());
    old_two.line_phone = Some("5511000000022".to_owned());
    let mut null_row = observation("5511999990213", Some("5511999990213"), T0);
    null_row.source = ObservationSource::Message;
    null_row.profile_name = Some("Null".to_owned());
    origin_b
        .store()
        .contacts()
        .apply_observations(org_b, integration_b, &[old_one, old_two, null_row])
        .expect("applies old");
    let snapshot_b = origin_b
        .store()
        .org_snapshot(org_b, true)
        .expect("snapshot");
    let destination_b = Scenario::new("line-old-import");
    destination_b
        .store()
        .import_snapshot(snapshot_b.clone(), ImportTarget::Origin)
        .expect("imports");
    let report_b = destination_b
        .store()
        .contacts()
        .apply_connected_line(org_b, integration_b, Some("5511000000022"), T0 + HOUR)
        .expect("applies connected line");
    assert_eq!(report_b.deleted, 1);
    assert_eq!(report_b.filled, 1);
    assert_eq!(report_b.ignore_before, Some(T0 + HOUR));
    assert_eq!(
        scalar(&destination_b, "SELECT COUNT(*) FROM channel_contacts", &[]),
        2
    );
    assert_eq!(
        scalar(
            &destination_b,
            "SELECT COUNT(*) FROM channel_contacts WHERE external_key = '5511999990211'",
            &[]
        ),
        0
    );
    assert_eq!(
        scalar(
            &destination_b,
            "SELECT COUNT(*) FROM channel_contacts WHERE external_key = '5511999990213' AND line_phone = '5511000000022'",
            &[]
        ),
        1
    );

    let destination_c = Scenario::new("line-unknown-import");
    destination_c
        .store()
        .import_snapshot(snapshot_b, ImportTarget::Origin)
        .expect("imports");
    let report_c = destination_c
        .store()
        .contacts()
        .apply_connected_line(org_b, integration_b, None, T0 + HOUR)
        .expect("applies unknown line");
    assert_eq!(report_c.deleted, 0);
    assert_eq!(report_c.filled, 0);
    assert_eq!(
        scalar(&destination_c, "SELECT COUNT(*) FROM channel_contacts", &[]),
        3
    );
    let report_empty = destination_c
        .store()
        .contacts()
        .apply_connected_line(org_b, integration_b, Some(""), T0 + HOUR)
        .expect("applies empty line");
    assert_eq!(report_empty.deleted, 0);
    assert_eq!(
        scalar(&destination_c, "SELECT COUNT(*) FROM channel_contacts", &[]),
        3
    );
}

#[test]
fn paused_and_ignore_before_survive_restore_with_and_without_conversations() {
    let origin = Scenario::new("marks-origin");
    let org = origin.org("marks");
    let agent = origin.agent(org, "bia");
    let paused_channel = origin.company_channel(org, agent, "paused");
    let other_channel = origin.company_channel(org, agent, "other");
    let mut paused_contact = observation("5511999990301", Some("5511999990301"), T0);
    paused_contact.source = ObservationSource::Message;
    paused_contact.profile_name = Some("Paused".to_owned());
    let mut other_contact = observation("5511999990302", Some("5511999990302"), T0);
    other_contact.source = ObservationSource::Message;
    other_contact.profile_name = Some("Other".to_owned());
    origin
        .store()
        .contacts()
        .apply_observations(org, paused_channel, &[paused_contact])
        .expect("applies paused");
    origin
        .store()
        .contacts()
        .apply_observations(org, other_channel, &[other_contact])
        .expect("applies other");
    origin
        .store()
        .contacts()
        .set_paused(org, paused_channel, true, T0 + HOUR)
        .expect("pauses");
    origin
        .store()
        .contacts()
        .set_ignore_before(org, paused_channel, 777, T0 + HOUR)
        .expect("sets cut");
    let without = origin.store().org_snapshot(org, false).expect("snapshot");
    assert!(!without.tables.contains_key("channel_contacts"));
    assert!(!without.tables.contains_key("org_contacts"));
    assert!(!without.tables.contains_key("org_contact_origins"));
    let rows = without.tables["channel_contact_sync"].clone();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["integration_id"], paused_channel.to_string());
    assert_eq!(rows[0]["paused"], 1);
    assert_eq!(rows[0]["ignore_before"], 777);
    let keys: std::collections::BTreeSet<&str> = rows[0]
        .as_object()
        .expect("object")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        std::collections::BTreeSet::from(["org_id", "integration_id", "paused", "ignore_before"])
    );

    let only_marks = Scenario::new("marks-only-empty");
    let empty_org = only_marks.org("empty-marks");
    let empty_agent = only_marks.agent(empty_org, "bia");
    let empty_channel = only_marks.company_channel(empty_org, empty_agent, "empty");
    only_marks
        .store()
        .contacts()
        .set_paused(empty_org, empty_channel, false, T0)
        .expect("creates sync row");
    let empty_snapshot = only_marks
        .store()
        .org_snapshot(empty_org, false)
        .expect("snapshot");
    assert!(!empty_snapshot.tables.contains_key("channel_contact_sync"));

    let destination = Scenario::new("marks-import-without");
    destination
        .store()
        .import_snapshot(without.clone(), ImportTarget::Origin)
        .expect("imports without conversations");
    let paused_state = destination
        .store()
        .contacts()
        .sync_state(org, paused_channel)
        .expect("state");
    assert!(paused_state.paused);
    assert_eq!(paused_state.state, "paused");
    assert_eq!(paused_state.ignore_before, Some(777));
    let other_state = destination
        .store()
        .contacts()
        .sync_state(org, other_channel)
        .expect("state");
    assert!(!other_state.paused);
    assert_eq!(other_state.state, "never");
    assert_eq!(other_state.ignore_before, None);
    assert!(
        destination
            .store()
            .contacts()
            .list(
                org,
                &ContactAccess::wide("user:boss"),
                &ContactListFilter {
                    integration_id: Some(paused_channel),
                    limit: 200,
                    ..ContactListFilter::default()
                },
            )
            .expect("lists")
            .total
            == 0
    );

    let with = origin
        .store()
        .org_snapshot(org, true)
        .expect("snapshot with");
    let destination_with = Scenario::new("marks-import-with");
    destination_with
        .store()
        .import_snapshot(with, ImportTarget::Origin)
        .expect("imports with conversations");
    let paused_with = destination_with
        .store()
        .contacts()
        .sync_state(org, paused_channel)
        .expect("state");
    assert!(paused_with.paused);
    assert_eq!(paused_with.ignore_before, Some(777));

    let mut clears = without.clone();
    clears
        .tables
        .get_mut("channel_contact_sync")
        .expect("rows")
        .push(json!({
            "org_id": org.to_string(),
            "integration_id": paused_channel.to_string(),
            "paused": 0,
            "ignore_before": 5
        }));
    destination_with
        .store()
        .import_snapshot(clears, ImportTarget::Origin)
        .expect("reimports marks");
    let after = destination_with
        .store()
        .contacts()
        .sync_state(org, paused_channel)
        .expect("state");
    assert!(after.paused);
    assert_eq!(after.ignore_before, Some(777));
}

#[test]
fn import_recognizes_contacts_by_channel_key_and_identity_and_merges_newest_saved_name() {
    let source = Scenario::new("merge-source");
    let org = source.org("merge");
    let agent = source.agent(org, "bia");
    let integration = source.company_channel(org, agent, "line");
    let phone = "5511999990401";
    let mut old_message = observation(phone, Some(phone), T0);
    old_message.source = ObservationSource::Message;
    old_message.profile_name = Some("Base".to_owned());
    let mut old_saved = observation(phone, Some(phone), T0);
    old_saved.source = ObservationSource::AddressBookEvent;
    old_saved.address_book_name = AddressBookName::Set("Old Name".to_owned());
    source
        .store()
        .contacts()
        .apply_observations(org, integration, &[old_message, old_saved])
        .expect("applies old");
    let old_snapshot = source
        .store()
        .org_snapshot(org, true)
        .expect("old snapshot");
    let mut newer = observation(phone, Some(phone), T0 + HOUR);
    newer.source = ObservationSource::AddressBookEvent;
    newer.profile_name = Some("Base".to_owned());
    newer.address_book_name = AddressBookName::Set("New Name".to_owned());
    source
        .store()
        .contacts()
        .apply_observations(org, integration, &[newer])
        .expect("applies new");
    let new_snapshot = source
        .store()
        .org_snapshot(org, true)
        .expect("new snapshot");

    let mut destination_snapshot = old_snapshot.clone();
    {
        let channel = &mut destination_snapshot
            .tables
            .get_mut("channel_contacts")
            .expect("channel rows")[0];
        channel["id"] = json!("dest-channel-1");
        let org_contact = &mut destination_snapshot
            .tables
            .get_mut("org_contacts")
            .expect("org rows")[0];
        org_contact["id"] = json!("dest-org-1");
        let origin = &mut destination_snapshot
            .tables
            .get_mut("org_contact_origins")
            .expect("origin rows")[0];
        origin["id"] = json!("dest-origin-1");
        origin["org_contact_id"] = json!("dest-org-1");
    }
    let destination = Scenario::new("merge-destination");
    destination
        .store()
        .import_snapshot(destination_snapshot, ImportTarget::Origin)
        .expect("imports old with other ids");
    assert_eq!(
        scalar(
            &destination,
            "SELECT COUNT(*) FROM channel_contacts WHERE id = 'dest-channel-1'",
            &[]
        ),
        1
    );
    let updates = destination
        .store()
        .check_import_updates(&new_snapshot, ImportTarget::Origin)
        .expect("checks updates");
    assert!(updates.total >= 3, "{updates:?}");
    assert!(updates.tables.contains_key("channel_contacts"));
    assert!(updates.tables.contains_key("org_contacts"));
    assert!(updates.tables.contains_key("org_contact_origins"));
    let shown = updates.examples.join(" ");
    assert!(!shown.contains("Old Name"), "{shown}");
    assert!(!shown.contains("New Name"), "{shown}");
    assert!(!shown.contains(phone), "{shown}");
    let refused = destination
        .store()
        .import_protected_snapshot(new_snapshot.clone(), ImportTarget::Origin, false)
        .expect("protected import");
    assert!(refused.is_err());
    assert_eq!(
        scalar(
            &destination,
            "SELECT COUNT(*) FROM channel_contacts WHERE address_book_name = 'Old Name'",
            &[]
        ),
        1
    );
    destination
        .store()
        .import_snapshot(new_snapshot, ImportTarget::Origin)
        .expect("imports new");
    assert_eq!(
        scalar(&destination, "SELECT COUNT(*) FROM channel_contacts", &[]),
        1
    );
    assert_eq!(
        scalar(&destination, "SELECT COUNT(*) FROM org_contacts", &[]),
        1
    );
    assert_eq!(
        scalar(
            &destination,
            "SELECT COUNT(*) FROM org_contact_origins",
            &[]
        ),
        1
    );
    assert_eq!(
        scalar(
            &destination,
            "SELECT COUNT(*) FROM channel_contacts WHERE id = 'dest-channel-1' AND address_book_name = 'New Name' AND display_name = 'New Name'",
            &[]
        ),
        1
    );
    assert_eq!(
        scalar(
            &destination,
            "SELECT COUNT(*) FROM org_contacts WHERE id = 'dest-org-1' AND name = 'New Name'",
            &[]
        ),
        1
    );
    assert_eq!(
        scalar(
            &destination,
            "SELECT COUNT(*) FROM org_contact_origins WHERE id = 'dest-origin-1' AND org_contact_id = 'dest-org-1'",
            &[]
        ),
        1
    );
    destination
        .store()
        .import_snapshot(old_snapshot, ImportTarget::Origin)
        .expect("imports the older file again");
    assert_eq!(
        scalar(
            &destination,
            "SELECT COUNT(*) FROM channel_contacts WHERE id = 'dest-channel-1' AND address_book_name = 'New Name' AND display_name = 'New Name'",
            &[]
        ),
        1
    );
    assert_eq!(
        scalar(
            &destination,
            "SELECT COUNT(*) FROM org_contacts WHERE id = 'dest-org-1' AND name = 'New Name'",
            &[]
        ),
        1
    );
}

#[test]
fn personal_contacts_are_omitted_and_counted_for_api_files() {
    let scenario = Scenario::new("omit");
    let org = scenario.org("omit");
    let agent = scenario.agent(org, "bia");
    let company = scenario.company_channel(org, agent, "company");
    let personal = scenario.personal_channel(org, "user:alice");
    scenario
        .store()
        .contacts()
        .apply_observations(
            org,
            company,
            &[message(
                "5511999990501",
                Some("5511999990501"),
                "Company Contact",
                T0,
            )],
        )
        .expect("applies company");
    scenario
        .store()
        .contacts()
        .apply_observations(
            org,
            personal,
            &[message(
                "5511999990502",
                Some("5511999990502"),
                "Personal Contact",
                T0,
            )],
        )
        .expect("applies personal");
    assert_eq!(
        scenario
            .store()
            .org_snapshot(org, true)
            .expect("raw snapshot")
            .tables["channel_contacts"]
            .len(),
        2
    );
    let mut snapshot = scenario.store().org_snapshot(org, true).expect("snapshot");
    let omitted = omit_personal_contacts(&mut snapshot);
    assert_eq!(omitted, 1);
    let channels = &snapshot.tables["channel_contacts"];
    assert_eq!(channels.len(), 1);
    assert_eq!(channels[0]["integration_id"], company.to_string());
    let document = backup_document::document(
        &snapshot,
        true,
        T0,
        &BTreeMap::new(),
        omitted,
        0,
        &|_blob| None,
    );
    assert_eq!(document["personal_contacts_omitted"], 1);
    assert_eq!(
        document["tables"]["channel_contacts"]
            .as_array()
            .expect("rows")
            .len(),
        1
    );
    let text = document.to_string();
    assert!(!text.contains("5511999990502"), "personal phone leaked");
    assert!(!text.contains("Personal Contact"), "personal name leaked");
    assert!(text.contains("Company Contact"));

    let without = scenario
        .store()
        .org_snapshot(org, false)
        .expect("without conversations");
    assert!(!without.tables.contains_key("channel_contacts"));
    assert!(!without.tables.contains_key("org_contacts"));
    assert!(!without.tables.contains_key("org_contact_origins"));
    let mut without_mut = without;
    assert_eq!(omit_personal_contacts(&mut without_mut), 0);
    let document_without =
        backup_document::document(&without_mut, false, T0, &BTreeMap::new(), 0, 0, &|_blob| {
            None
        });
    assert!(document_without["tables"].get("channel_contacts").is_none());
    assert!(document_without["tables"].get("org_contacts").is_none());
    let _ = personal;
}

#[test]
fn old_file_without_contact_tables_still_imports() {
    let source = Scenario::new("old-file");
    let org = source.org("old-file");
    let agent = source.agent(org, "bia");
    let integration = source.company_channel(org, agent, "line");
    let mut snapshot = source.store().org_snapshot(org, true).expect("snapshot");
    for table in [
        "channel_contacts",
        "channel_contact_sync",
        "org_contacts",
        "org_contact_origins",
    ] {
        snapshot.tables.remove(table);
    }
    let document =
        backup_document::document(&snapshot, true, T0, &BTreeMap::new(), 0, 0, &|_blob| None);
    let mut legacy: Value = document;
    legacy["format_version"] = json!(1);
    let read =
        backup_document::read_document(legacy.to_string().as_bytes()).expect("reads old document");
    let destination = Scenario::new("old-file-destination");
    destination
        .store()
        .import_snapshot(read.snapshot, ImportTarget::Origin)
        .expect("imports old file");
    let state = destination
        .store()
        .contacts()
        .sync_state(org, integration)
        .expect("state");
    assert_eq!(state.state, "never");
    assert!(!state.paused);
    assert_eq!(
        scalar(&destination, "SELECT COUNT(*) FROM channel_contacts", &[]),
        0
    );
}
