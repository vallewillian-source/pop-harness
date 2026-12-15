use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::{Duration, UNIX_EPOCH};

use poph_files::avatar;
use poph_files::blob::sha256_hex;
use poph_retention::avatars::sweep;
use poph_store::migrations::HARNESS_MIGRATIONS;
use poph_store::{
    AVATAR_FAILURE_BACKOFF_MS, AVATAR_LEASE_MS, AvatarAges, AvatarChange, AvatarImage, AvatarKey,
    AvatarLimits, AvatarSource, AvatarStoredHash, Conversation, EVENT_CONVERSATION_AVATAR,
    IntegrationChange, NewAgent, NewConversation, NewOrg, OrgEvent, Store, file_version,
};
use poph_types::{AgentId, ConversationId, IntegrationId, OrgId};
use rusqlite::{Connection, params};

const T0: i64 = 1_800_000_000_000;
const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;
const PEER: &str = "5511000000000";
const PEER_OTHER: &str = "5511000000001";
const PHONE: &str = "5511000000009";
const SHA_A: &str = "a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90";
const SHA_B: &str = "0f0e0d0c0b0a09080706050403020100ffeeddccbbaa99887766554433221100";
const SHA_C: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const SHA_D: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

struct Scenario {
    folder: PathBuf,
    avatars: PathBuf,
    store: Option<Store>,
    clock: Arc<AtomicI64>,
}

impl Scenario {
    fn new(label: &str, now: i64) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let folder =
            std::env::temp_dir().join(format!("poph-avatars-{label}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("creates the test folder");
        let clock = Arc::new(AtomicI64::new(now));
        let store = open_store(&folder, Arc::clone(&clock));
        Self {
            avatars: folder.join("avatars"),
            folder,
            store: Some(store),
            clock,
        }
    }

    fn store(&self) -> &Store {
        self.store.as_ref().expect("live store")
    }

    fn set_now(&self, now: i64) {
        self.clock.store(now, Ordering::SeqCst);
    }

    fn reopen(&mut self) {
        self.store.take();
        self.store = Some(open_store(&self.folder, Arc::clone(&self.clock)));
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = self.store.take();
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn open_store(folder: &Path, clock: Arc<AtomicI64>) -> Store {
    Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
        .expect("opens the database")
        .with_clock(Arc::new(move || clock.load(Ordering::SeqCst)))
}

struct Fixture {
    org: OrgId,
    agent: AgentId,
    integration: IntegrationId,
}

fn prepare(store: &Store, slug: &str, phone: &str) -> Fixture {
    let org = store
        .orgs()
        .create(NewOrg {
            name: format!("Org {slug}"),
            slug: slug.to_owned(),
            config_json: String::new(),
        })
        .expect("creates the org")
        .id;
    let agent = store
        .agents()
        .create(
            org,
            NewAgent {
                name: "Ana".to_owned(),
                slug: format!("agent-{slug}"),
                ..NewAgent::default()
            },
        )
        .expect("creates the agent")
        .id;
    let admin = store
        .create_integration(org, agent, "whatsapp".to_owned(), "active".to_owned())
        .expect("creates the integration");
    let integration: IntegrationId = admin.id.parse().expect("integration id");
    store
        .update_integration(
            org,
            agent,
            integration,
            IntegrationChange {
                version: admin.version,
                status: None,
                state: Some("connected"),
                configuration: Some(&serde_json::json!({ "phone": phone })),
                secrets: None,
            },
        )
        .expect("connects the integration");
    Fixture {
        org,
        agent,
        integration,
    }
}

fn conversation(store: &Store, fixture: &Fixture, peer: &str) -> Conversation {
    conversation_in(
        store,
        fixture.org,
        fixture.agent,
        fixture.integration,
        "whatsapp",
        peer,
    )
}

fn conversation_in(
    store: &Store,
    org: OrgId,
    agent: AgentId,
    integration: IntegrationId,
    channel: &str,
    peer: &str,
) -> Conversation {
    store
        .conversations()
        .create(
            org,
            NewConversation {
                agent_id: agent,
                integration_id: Some(integration),
                channel: channel.to_owned(),
                external_peer: Some(peer.to_owned()),
                target_department: None,
            },
        )
        .expect("creates the conversation")
}

fn db(store: &Store) -> Connection {
    let connection = Connection::open(store.harness_path()).expect("opens the database");
    connection
        .busy_timeout(Duration::from_secs(2))
        .expect("busy timeout");
    connection
}

fn scalar(store: &Store, sql: &str, arguments: impl rusqlite::Params) -> i64 {
    let connection = db(store);
    connection
        .query_row(sql, arguments, |row| row.get(0))
        .expect("scalar")
}

fn set_conversation(store: &Store, id: ConversationId, status: &str, updated_at: i64) {
    let connection = db(store);
    connection
        .execute(
            "UPDATE conversations SET status = ?2, updated_at = ?3 WHERE id = ?1",
            params![id.to_string(), status, updated_at],
        )
        .expect("updates the conversation");
}

fn event_count(store: &Store, org: OrgId) -> usize {
    avatar_events(store, org).len()
}

fn avatar_events(store: &Store, org: OrgId) -> Vec<OrgEvent> {
    store
        .org_events()
        .list_since(org, None, 1000)
        .expect("lists events")
        .into_iter()
        .filter(|event| event.kind == EVENT_CONVERSATION_AVATAR)
        .collect()
}

fn image<'a>(sha256: &'a str, size_bytes: u64, source: AvatarSource) -> AvatarImage<'a> {
    AvatarImage {
        sha256,
        mime: "image/jpeg",
        size_bytes,
        width: 512,
        height: 512,
        source,
    }
}

fn version_of(sha256: &str) -> String {
    sha256[..16].to_owned()
}

fn set_mtime(path: &Path, ms: i64) {
    let file = fs::OpenOptions::new()
        .write(true)
        .open(path)
        .expect("opens the file");
    file.set_modified(UNIX_EPOCH + Duration::from_millis(u64::try_from(ms).unwrap()))
        .expect("sets the modification time");
}

fn mode_of(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).expect("metadata").permissions().mode() & 0o777
}

#[test]
fn migration_registers_table_columns_indexes_and_upgrades() {
    let scenario = Scenario::new("migration", T0);
    let store = scenario.store();
    let tables = store.tables().expect("lists tables");
    assert!(tables.iter().any(|table| table == "contact_avatars"));
    let columns = store.columns("contact_avatars").expect("columns");
    assert_eq!(
        columns,
        vec![
            "org_id",
            "integration_id",
            "kind",
            "identity_key",
            "state",
            "sha256",
            "mime",
            "size_bytes",
            "width",
            "height",
            "version",
            "source",
            "fetched_at",
            "valid_until",
            "refresh_after",
            "next_attempt_at",
            "failures",
            "last_error",
            "lease_until",
            "requested_at",
            "created_at",
            "updated_at",
        ]
    );
    let connection = db(store);
    let mut statement = connection
        .prepare(
            "SELECT name FROM sqlite_master
              WHERE type = 'index' AND tbl_name = 'contact_avatars' ORDER BY name",
        )
        .expect("indexes");
    let indexes: Vec<String> = statement
        .query_map([], |row| row.get(0))
        .expect("query")
        .collect::<rusqlite::Result<Vec<_>>>()
        .expect("collect");
    assert!(
        indexes
            .iter()
            .any(|name| name == "ix_contact_avatars_requested")
    );
    assert!(
        indexes
            .iter()
            .any(|name| name == "ix_contact_avatars_valid_until")
    );
    let migration = HARNESS_MIGRATIONS
        .iter()
        .find(|migration| migration.name == "0038_contact_avatars")
        .expect("the avatar migration is registered");
    assert_eq!(migration.version, 38);
    assert_eq!(
        file_version(store.harness_path()).expect("version"),
        Some(poph_store::harness_target_version())
    );
    assert!(
        store
            .broken_foreign_keys()
            .expect("foreign keys")
            .is_empty()
    );
    let report = store.migrate().expect("migrates again");
    assert!(report.already_up_to_date());
    let fixture = prepare(store, "backup", PHONE);
    let conversation = conversation(store, &fixture, PEER);
    store
        .avatars()
        .record_ready(
            fixture.org,
            &AvatarKey::contact(fixture.integration, PEER),
            &image(SHA_A, 128, AvatarSource::Stored),
            AvatarAges::default(),
            T0,
        )
        .expect("stores");
    let snapshot = store
        .org_snapshot(fixture.org, true)
        .expect("backup snapshot");
    assert!(!snapshot.tables.contains_key("contact_avatars"));
    assert!(!conversation.id.to_string().is_empty());
}

#[test]
fn day_lifecycle_serves_refreshes_and_stops_at_twenty_days() {
    let scenario = Scenario::new("lifecycle", T0);
    let store = scenario.store();
    let fixture = prepare(store, "lifecycle", PHONE);
    let conversation = conversation(store, &fixture, PEER);
    let key = AvatarKey::contact(fixture.integration, PEER);
    assert_eq!(
        store
            .avatars()
            .record_ready(
                fixture.org,
                &key,
                &image(SHA_A, 128, AvatarSource::Stored),
                AvatarAges::default(),
                T0,
            )
            .expect("records"),
        AvatarChange::Changed
    );
    let versions = store
        .avatars()
        .versions_for(fixture.org, std::slice::from_ref(&conversation))
        .expect("versions");
    assert_eq!(
        versions
            .get(&conversation.id)
            .and_then(|value| value.contact.as_deref()),
        Some(version_of(SHA_A).as_str())
    );
    assert!(
        !store
            .avatars()
            .needs_refresh(fixture.org, &key, T0)
            .expect("due")
    );

    scenario.set_now(T0 + 13 * DAY);
    assert!(
        !store
            .avatars()
            .needs_refresh(fixture.org, &key, T0 + 13 * DAY)
            .expect("due")
    );
    assert!(
        store
            .avatars()
            .versions_for(fixture.org, std::slice::from_ref(&conversation))
            .expect("versions")
            .contains_key(&conversation.id)
    );

    let day_14 = T0 + 14 * DAY;
    scenario.set_now(day_14);
    assert!(
        store
            .avatars()
            .needs_refresh(fixture.org, &key, day_14)
            .expect("due")
    );
    assert!(
        store
            .avatars()
            .versions_for(fixture.org, std::slice::from_ref(&conversation))
            .expect("versions")
            .contains_key(&conversation.id)
    );
    let events_before = event_count(store, fixture.org);
    assert!(
        store
            .avatars()
            .claim(fixture.org, &key, day_14)
            .expect("claim")
    );
    assert_eq!(
        store
            .avatars()
            .record_ready(
                fixture.org,
                &key,
                &image(SHA_A, 128, AvatarSource::Live),
                AvatarAges::default(),
                day_14,
            )
            .expect("records"),
        AvatarChange::Same
    );
    assert_eq!(event_count(store, fixture.org), events_before);
    assert_eq!(
        scalar(
            store,
            "SELECT valid_until FROM contact_avatars
              WHERE org_id = ?1 AND integration_id = ?2 AND kind = 'contact'
                AND identity_key = ?3",
            params![
                fixture.org.to_string(),
                fixture.integration.to_string(),
                PEER
            ]
        ),
        day_14 + 20 * DAY
    );
    assert_eq!(
        scalar(
            store,
            "SELECT refresh_after FROM contact_avatars
              WHERE org_id = ?1 AND integration_id = ?2 AND kind = 'contact'
                AND identity_key = ?3",
            params![
                fixture.org.to_string(),
                fixture.integration.to_string(),
                PEER
            ]
        ),
        day_14 + 14 * DAY
    );
    assert_eq!(
        scalar(
            store,
            "SELECT count(*) FROM contact_avatars
              WHERE org_id = ?1 AND integration_id = ?2 AND kind = 'contact'
                AND identity_key = ?3 AND version = ?4 AND source = 'live'",
            params![
                fixture.org.to_string(),
                fixture.integration.to_string(),
                PEER,
                version_of(SHA_A)
            ]
        ),
        1
    );
    scenario.set_now(T0 + 20 * DAY);
    assert!(
        store
            .avatars()
            .versions_for(fixture.org, std::slice::from_ref(&conversation))
            .expect("versions")
            .contains_key(&conversation.id)
    );
    scenario.set_now(day_14 + 20 * DAY);
    assert!(
        store
            .avatars()
            .versions_for(fixture.org, &[conversation])
            .expect("versions")
            .is_empty()
    );
}

#[test]
fn hard_expiry_at_twenty_days_ignores_stored_source_and_url_extension() {
    let scenario = Scenario::new("hard-expiry", T0);
    let store = scenario.store();
    let fixture = prepare(store, "hard", PHONE);
    let conversation = conversation(store, &fixture, PEER);
    let key = AvatarKey::contact(fixture.integration, PEER);
    store
        .avatars()
        .record_ready(
            fixture.org,
            &key,
            &image(SHA_A, 128, AvatarSource::Stored),
            AvatarAges::default(),
            T0,
        )
        .expect("records");
    let connection = db(store);
    connection
        .execute(
            "UPDATE contact_avatars
                SET valid_until = ?5
              WHERE org_id = ?1 AND integration_id = ?2 AND kind = 'contact'
                AND identity_key = ?3 AND sha256 = ?4",
            params![
                fixture.org.to_string(),
                fixture.integration.to_string(),
                PEER,
                SHA_A,
                T0 + 60 * DAY
            ],
        )
        .expect("extends the stored URL validity");
    drop(connection);
    scenario.set_now(T0 + 20 * DAY);
    assert!(
        store
            .avatars()
            .versions_for(fixture.org, std::slice::from_ref(&conversation))
            .expect("versions")
            .is_empty()
    );
    assert!(
        store
            .avatars()
            .needs_refresh(fixture.org, &key, T0 + 20 * DAY)
            .expect("due")
    );
    assert_eq!(
        scalar(
            store,
            "SELECT count(*) FROM contact_avatars WHERE source = 'stored' AND version = ?1",
            params![version_of(SHA_A)]
        ),
        1
    );
    scenario.set_now(T0 + 19 * DAY + 23 * HOUR);
    assert!(
        store
            .avatars()
            .versions_for(fixture.org, std::slice::from_ref(&conversation))
            .expect("versions")
            .contains_key(&conversation.id)
    );
}

#[test]
fn clock_moved_back_ten_minutes_counts_as_expired() {
    let scenario = Scenario::new("clock", T0);
    let store = scenario.store();
    let fixture = prepare(store, "clock", PHONE);
    let conversation = conversation(store, &fixture, PEER);
    let key = AvatarKey::contact(fixture.integration, PEER);
    store
        .avatars()
        .record_ready(
            fixture.org,
            &key,
            &image(SHA_A, 128, AvatarSource::Stored),
            AvatarAges::default(),
            T0,
        )
        .expect("records");
    let behind = T0 - 10 * MINUTE;
    scenario.set_now(behind);
    assert!(
        store
            .avatars()
            .versions_for(fixture.org, std::slice::from_ref(&conversation))
            .expect("versions")
            .is_empty()
    );
    assert!(
        store
            .avatars()
            .needs_refresh(fixture.org, &key, behind)
            .expect("due")
    );
    scenario.set_now(T0 - 4 * MINUTE);
    assert!(
        store
            .avatars()
            .versions_for(fixture.org, std::slice::from_ref(&conversation))
            .expect("versions")
            .contains_key(&conversation.id)
    );
}

#[test]
fn absent_negative_entry_lasts_three_days() {
    let scenario = Scenario::new("absent", T0);
    let store = scenario.store();
    let fixture = prepare(store, "absent", PHONE);
    let conversation = conversation(store, &fixture, PEER);
    let key = AvatarKey::contact(fixture.integration, PEER);
    assert_eq!(
        store
            .avatars()
            .record_absent(fixture.org, &key, AvatarAges::default(), T0)
            .expect("records"),
        AvatarChange::Same
    );
    assert_eq!(
        scalar(
            store,
            "SELECT count(*) FROM contact_avatars
              WHERE state = 'absent' AND version IS NULL AND valid_until = ?1",
            params![T0 + 3 * DAY]
        ),
        1
    );
    assert!(
        !store
            .avatars()
            .needs_refresh(fixture.org, &key, T0 + 2 * DAY + 23 * HOUR)
            .expect("due")
    );
    assert!(
        store
            .avatars()
            .versions_for(fixture.org, &[conversation])
            .expect("versions")
            .is_empty()
    );
    assert!(
        store
            .avatars()
            .needs_refresh(fixture.org, &key, T0 + 3 * DAY)
            .expect("due")
    );
}

#[test]
fn failure_backoff_sequence_resets_and_keeps_valid_image() {
    let scenario = Scenario::new("backoff", T0);
    let store = scenario.store();
    let fixture = prepare(store, "backoff", PHONE);
    let conversation = conversation(store, &fixture, PEER);
    let key = AvatarKey::contact(fixture.integration, PEER);
    store
        .avatars()
        .record_ready(
            fixture.org,
            &key,
            &image(SHA_A, 128, AvatarSource::Stored),
            AvatarAges::default(),
            T0,
        )
        .expect("records");
    let events_before = event_count(store, fixture.org);
    let mut now = T0 + 14 * DAY;
    let mut expected = vec![15 * MINUTE, HOUR, 6 * HOUR, 24 * HOUR, 24 * HOUR];
    let mut failures = 0_u32;
    for wait in expected.drain(..) {
        scenario.set_now(now);
        assert!(
            store
                .avatars()
                .claim(fixture.org, &key, now)
                .expect("claim")
        );
        let failure = store
            .avatars()
            .record_failed(fixture.org, &key, "timeout", now)
            .expect("fails");
        failures += 1;
        assert_eq!(failure.failures, failures);
        assert_eq!(failure.next_attempt_at, now + wait);
        assert_eq!(
            AVATAR_FAILURE_BACKOFF_MS[usize::try_from(failures - 1).unwrap().min(3)],
            wait
        );
        assert!(
            !store
                .avatars()
                .needs_refresh(fixture.org, &key, now + wait - 1)
                .expect("due")
        );
        assert!(
            store
                .avatars()
                .needs_refresh(fixture.org, &key, now + wait)
                .expect("due")
        );
        assert!(
            store
                .avatars()
                .versions_for(fixture.org, std::slice::from_ref(&conversation))
                .expect("versions")
                .contains_key(&conversation.id)
        );
        now += wait;
    }
    assert_eq!(event_count(store, fixture.org), events_before);
    scenario.set_now(T0 + 20 * DAY);
    assert!(
        store
            .avatars()
            .versions_for(fixture.org, std::slice::from_ref(&conversation))
            .expect("versions")
            .is_empty()
    );
    let reset_at = T0 + 20 * DAY;
    assert!(
        store
            .avatars()
            .claim(fixture.org, &key, reset_at)
            .expect("claim")
    );
    assert_eq!(
        store
            .avatars()
            .record_ready(
                fixture.org,
                &key,
                &image(SHA_B, 256, AvatarSource::Live),
                AvatarAges::default(),
                reset_at,
            )
            .expect("records"),
        AvatarChange::Changed
    );
    assert_eq!(
        scalar(
            store,
            "SELECT failures FROM contact_avatars WHERE org_id = ?1 AND integration_id = ?2
                AND kind = 'contact' AND identity_key = ?3",
            params![
                fixture.org.to_string(),
                fixture.integration.to_string(),
                PEER
            ]
        ),
        0
    );
    assert_eq!(
        scalar(
            store,
            "SELECT count(*) FROM contact_avatars
              WHERE org_id = ?1 AND integration_id = ?2 AND kind = 'contact'
                AND identity_key = ?3 AND state = 'ready' AND failures = 0
                AND next_attempt_at IS NULL AND lease_until IS NULL
                AND last_error IS NULL",
            params![
                fixture.org.to_string(),
                fixture.integration.to_string(),
                PEER
            ]
        ),
        1
    );
    let later = reset_at + 14 * DAY;
    assert!(
        store
            .avatars()
            .claim(fixture.org, &key, later)
            .expect("claim")
    );
    let failure = store
        .avatars()
        .record_failed(fixture.org, &key, "offline", later)
        .expect("fails");
    assert_eq!(failure.failures, 1);
    assert_eq!(failure.next_attempt_at, later + 15 * MINUTE);
}

#[test]
fn lease_blocks_second_claim_and_expires_after_sixty_seconds() {
    let mut scenario = Scenario::new("lease", T0);
    let fixture = {
        let store = scenario.store();
        prepare(store, "lease", PHONE)
    };
    let key = AvatarKey::contact(fixture.integration, PEER);
    assert!(
        scenario
            .store()
            .avatars()
            .claim(fixture.org, &key, T0)
            .expect("claim")
    );
    assert!(
        !scenario
            .store()
            .avatars()
            .claim(fixture.org, &key, T0 + 1)
            .expect("claim")
    );
    assert!(
        !scenario
            .store()
            .avatars()
            .needs_refresh(fixture.org, &key, T0 + MINUTE - 1)
            .expect("due")
    );
    scenario.reopen();
    assert!(
        !scenario
            .store()
            .avatars()
            .claim(fixture.org, &key, T0 + AVATAR_LEASE_MS - 1)
            .expect("claim")
    );
    assert!(
        scenario
            .store()
            .avatars()
            .claim(fixture.org, &key, T0 + AVATAR_LEASE_MS)
            .expect("claim")
    );
    assert!(
        !scenario
            .store()
            .avatars()
            .needs_refresh(fixture.org, &key, T0 + AVATAR_LEASE_MS)
            .expect("due")
    );
    assert!(
        scenario
            .store()
            .avatars()
            .needs_refresh(fixture.org, &key, T0 + 2 * AVATAR_LEASE_MS)
            .expect("due")
    );
}

#[test]
fn claim_wins_once_under_concurrent_callers() {
    let folder = std::env::temp_dir().join(format!("poph-avatars-race-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).expect("folder");
    let clock = Arc::new(AtomicI64::new(T0));
    let store = Arc::new(open_store(&folder, Arc::clone(&clock)));
    let fixture = prepare(&store, "race", PHONE);
    let key = AvatarKey::contact(fixture.integration, PEER);
    let barrier = Arc::new(Barrier::new(8));
    let mut handles = Vec::new();
    for _ in 0..8 {
        let store = Arc::clone(&store);
        let key = key.clone();
        let barrier = Arc::clone(&barrier);
        let org = fixture.org;
        handles.push(thread::spawn(move || {
            barrier.wait();
            store.avatars().claim(org, &key, T0).expect("claim")
        }));
    }
    let mut wins = 0;
    for handle in handles {
        if handle.join().expect("thread") {
            wins += 1;
        }
    }
    assert_eq!(wins, 1);
    drop(store);
    let _ = fs::remove_dir_all(&folder);
}
#[test]
fn same_and_changed_bytes_emit_events_per_eligible_conversation() {
    let scenario = Scenario::new("events", T0);
    let store = scenario.store();
    let fixture = prepare(store, "events", PHONE);
    let other = prepare(store, "events-other", PHONE);
    let mut eligible = Vec::new();
    for index in 0..7 {
        let item = conversation(store, &fixture, PEER);
        set_conversation(store, item.id, "open", T0 - index * 1000);
        eligible.push(item);
    }
    let transferred = conversation(store, &fixture, PEER);
    set_conversation(store, transferred.id, "transferred", T0 - 500);
    let closed = conversation(store, &fixture, PEER);
    set_conversation(store, closed.id, "closed", T0 - 200);
    let old = conversation(store, &fixture, PEER);
    set_conversation(store, old.id, "open", T0 - 31 * DAY);
    let other_peer = conversation(store, &fixture, PEER_OTHER);
    let _ = conversation(store, &other, PEER);
    let _ = other_peer;
    let key = AvatarKey::contact(fixture.integration, PEER);
    assert_eq!(
        store
            .avatars()
            .record_ready(
                fixture.org,
                &key,
                &image(SHA_A, 128, AvatarSource::Stored),
                AvatarAges::default(),
                T0,
            )
            .expect("records"),
        AvatarChange::Changed
    );
    let events = avatar_events(store, fixture.org);
    assert_eq!(events.len(), 5);
    let eligible_ids: HashSet<String> = eligible
        .iter()
        .map(|item| item.id.to_string())
        .chain(std::iter::once(transferred.id.to_string()))
        .collect();
    for event in &events {
        let conversation = event.conversation_id.expect("conversation").to_string();
        assert!(eligible_ids.contains(&conversation));
        assert_eq!(
            event.payload,
            format!(r#"{{"kind":"contact","version":"{}"}}"#, version_of(SHA_A))
        );
    }
    assert!(avatar_events(store, other.org).is_empty());
    let before_same = event_count(store, fixture.org);
    scenario.set_now(T0 + 14 * DAY);
    assert_eq!(
        store
            .avatars()
            .record_ready(
                fixture.org,
                &key,
                &image(SHA_A, 128, AvatarSource::Live),
                AvatarAges::default(),
                T0 + 14 * DAY,
            )
            .expect("records"),
        AvatarChange::Same
    );
    assert_eq!(event_count(store, fixture.org), before_same);
    scenario.set_now(T0 + 15 * DAY);
    assert_eq!(
        store
            .avatars()
            .record_ready(
                fixture.org,
                &key,
                &image(SHA_B, 256, AvatarSource::Stored),
                AvatarAges::default(),
                T0 + 15 * DAY,
            )
            .expect("records"),
        AvatarChange::Changed
    );
    let changed_events = avatar_events(store, fixture.org);
    assert_eq!(changed_events.len(), before_same + 5);
    for event in changed_events.iter().skip(before_same) {
        assert_eq!(
            event.payload,
            format!(r#"{{"kind":"contact","version":"{}"}}"#, version_of(SHA_B))
        );
    }
    let before_absent = event_count(store, fixture.org);
    assert_eq!(
        store
            .avatars()
            .record_absent(fixture.org, &key, AvatarAges::default(), T0 + 16 * DAY,)
            .expect("records"),
        AvatarChange::Changed
    );
    let absent_events = avatar_events(store, fixture.org);
    assert_eq!(absent_events.len(), before_absent + 5);
    for event in absent_events.iter().skip(before_absent) {
        assert_eq!(event.payload, r#"{"kind":"contact","version":null}"#);
    }
    assert_eq!(
        store
            .avatars()
            .record_absent(fixture.org, &key, AvatarAges::default(), T0 + 17 * DAY,)
            .expect("records"),
        AvatarChange::Same
    );
    assert_eq!(event_count(store, fixture.org), absent_events.len());
    assert_eq!(
        store
            .avatars()
            .record_failed(fixture.org, &key, "offline", T0 + 17 * DAY)
            .expect("fails")
            .failures,
        1
    );
    assert_eq!(event_count(store, fixture.org), absent_events.len());
    assert_eq!(
        store
            .avatars()
            .record_ready(
                fixture.org,
                &key,
                &image(SHA_D, 512, AvatarSource::Stored),
                AvatarAges::default(),
                T0 + 17 * DAY,
            )
            .expect("records"),
        AvatarChange::Changed
    );
    let returned_events = avatar_events(store, fixture.org);
    assert_eq!(returned_events.len(), absent_events.len() + 5);
    for event in returned_events.iter().skip(absent_events.len()) {
        assert_eq!(
            event.payload,
            format!(r#"{{"kind":"contact","version":"{}"}}"#, version_of(SHA_D))
        );
    }
    let account = AvatarKey::account(fixture.integration, PHONE);
    assert_eq!(
        store
            .avatars()
            .record_ready(
                fixture.org,
                &account,
                &image(SHA_C, 64, AvatarSource::Live),
                AvatarAges::default(),
                T0 + 17 * DAY,
            )
            .expect("records"),
        AvatarChange::Changed
    );
    assert_eq!(event_count(store, fixture.org), returned_events.len());
    assert_eq!(
        store
            .avatars()
            .record_absent(fixture.org, &account, AvatarAges::default(), T0 + 18 * DAY,)
            .expect("records"),
        AvatarChange::Changed
    );
    assert_eq!(event_count(store, fixture.org), returned_events.len());
}

#[test]
fn conversations_for_event_bounds_and_windows() {
    let scenario = Scenario::new("bounds", T0);
    let store = scenario.store();
    let fixture = prepare(store, "bounds", PHONE);
    let mut expected = Vec::new();
    for index in 0..6 {
        let item = conversation(store, &fixture, PEER);
        set_conversation(store, item.id, "open", T0 - index * 1000);
        if index < 5 {
            expected.push(item.id);
        }
    }
    let transferred = conversation(store, &fixture, PEER);
    set_conversation(store, transferred.id, "transferred", T0 - 6000);
    let closed = conversation(store, &fixture, PEER);
    set_conversation(store, closed.id, "closed", T0 - 50);
    let old = conversation(store, &fixture, PEER);
    set_conversation(store, old.id, "open", T0 - 30 * DAY - 1);
    let boundary = conversation(store, &fixture, PEER);
    set_conversation(store, boundary.id, "open", T0 - 30 * DAY);
    let other_peer = conversation(store, &fixture, PEER_OTHER);
    set_conversation(store, other_peer.id, "open", T0);
    let _ = transferred;
    let _ = closed;
    let _ = boundary;
    let _ = other_peer;
    let found = store
        .avatars()
        .conversations_for_event(fixture.org, fixture.integration, PEER)
        .expect("conversations");
    assert_eq!(found.len(), 5);
    assert_eq!(found, expected);
    let fresh = prepare(store, "bounds-fresh", PHONE);
    let recent = conversation(store, &fresh, PEER);
    set_conversation(store, recent.id, "open", T0);
    let exact = conversation(store, &fresh, PEER);
    set_conversation(store, exact.id, "transferred", T0 - 30 * DAY);
    let too_old = conversation(store, &fresh, PEER);
    set_conversation(store, too_old.id, "open", T0 - 30 * DAY - 1);
    let bounded = store
        .avatars()
        .conversations_for_event(fresh.org, fresh.integration, PEER)
        .expect("conversations");
    assert_eq!(bounded.len(), 2);
    assert_eq!(bounded, vec![recent.id, exact.id]);
}

#[test]
fn versions_for_is_one_query_and_returns_contact_and_account_versions() {
    let scenario = Scenario::new("versions", T0);
    let store = scenario.store();
    let fixture = prepare(store, "versions", PHONE);
    let whatsapp = conversation(store, &fixture, PEER);
    let site = conversation_in(
        store,
        fixture.org,
        fixture.agent,
        fixture.integration,
        "cli",
        PEER,
    );
    let empty_peer = conversation(store, &fixture, "");
    store
        .avatars()
        .record_ready(
            fixture.org,
            &AvatarKey::contact(fixture.integration, PEER),
            &image(SHA_A, 128, AvatarSource::Stored),
            AvatarAges::default(),
            T0,
        )
        .expect("contact");
    store
        .avatars()
        .record_ready(
            fixture.org,
            &AvatarKey::account(fixture.integration, PHONE),
            &image(SHA_B, 256, AvatarSource::Live),
            AvatarAges::default(),
            T0,
        )
        .expect("account");
    let before = store.reads_done();
    let versions = store
        .avatars()
        .versions_for(
            fixture.org,
            &[
                whatsapp.clone(),
                site.clone(),
                empty_peer.clone(),
                whatsapp.clone(),
            ],
        )
        .expect("versions");
    assert_eq!(store.reads_done(), before + 1);
    assert_eq!(versions.len(), 1);
    let entry = versions.get(&whatsapp.id).expect("entry");
    assert_eq!(entry.contact.as_deref(), Some(version_of(SHA_A).as_str()));
    assert_eq!(entry.account.as_deref(), Some(version_of(SHA_B).as_str()));
    assert!(!versions.contains_key(&site.id));
    assert!(!versions.contains_key(&empty_peer.id));
    let fixture_other = prepare(store, "versions-other", "5511999999999");
    let foreign = conversation(store, &fixture_other, PEER);
    assert!(
        store
            .avatars()
            .versions_for(fixture.org, &[foreign])
            .expect("versions")
            .is_empty()
    );
}

#[test]
fn org_and_integration_isolation_with_separate_rows_and_folders() {
    let scenario = Scenario::new("isolation", T0);
    let store = scenario.store();
    let first = prepare(store, "iso-a", PHONE);
    let second = prepare(store, "iso-b", PHONE);
    let admin = store
        .create_integration(
            first.org,
            first.agent,
            "whatsapp".to_owned(),
            "active".to_owned(),
        )
        .expect("integration");
    let second_integration: IntegrationId = admin.id.parse().expect("integration id");
    store
        .update_integration(
            first.org,
            first.agent,
            second_integration,
            IntegrationChange {
                version: admin.version,
                status: None,
                state: Some("connected"),
                configuration: Some(&serde_json::json!({ "phone": PHONE })),
                secrets: None,
            },
        )
        .expect("connects");
    let first_conversation = conversation(store, &first, PEER);
    let sibling_conversation = conversation_in(
        store,
        first.org,
        first.agent,
        second_integration,
        "whatsapp",
        PEER,
    );
    let second_conversation = conversation(store, &second, PEER);
    let bytes_a = b"avatar-image-a";
    let bytes_b = b"avatar-image-b";
    let sha_a = sha256_hex(bytes_a);
    let sha_b = sha256_hex(bytes_b);
    let stored_a = avatar::write(&scenario.avatars, first.org, bytes_a).expect("writes a");
    let stored_sibling = avatar::write(&scenario.avatars, first.org, bytes_b).expect("writes b");
    let stored_b = avatar::write(&scenario.avatars, second.org, bytes_a).expect("writes b org");
    assert_eq!(
        stored_a.path,
        scenario.avatars.join(first.org.to_string()).join(&sha_a)
    );
    assert_eq!(
        stored_sibling.path,
        scenario.avatars.join(first.org.to_string()).join(&sha_b)
    );
    assert_eq!(
        stored_b.path,
        scenario.avatars.join(second.org.to_string()).join(&sha_a)
    );
    assert_ne!(stored_a.path, stored_b.path);
    assert_eq!(mode_of(&scenario.avatars), 0o700);
    assert_eq!(
        mode_of(&scenario.avatars.join(first.org.to_string())),
        0o700
    );
    assert_eq!(mode_of(&stored_a.path), 0o600);
    assert_eq!(mode_of(&stored_b.path), 0o600);
    store
        .avatars()
        .record_ready(
            first.org,
            &AvatarKey::contact(first.integration, PEER),
            &AvatarImage {
                sha256: &sha_a,
                mime: "image/jpeg",
                size_bytes: bytes_a.len() as u64,
                width: 64,
                height: 64,
                source: AvatarSource::Stored,
            },
            AvatarAges::default(),
            T0,
        )
        .expect("first row");
    store
        .avatars()
        .record_ready(
            first.org,
            &AvatarKey::contact(second_integration, PEER),
            &AvatarImage {
                sha256: &sha_b,
                mime: "image/png",
                size_bytes: bytes_b.len() as u64,
                width: 64,
                height: 64,
                source: AvatarSource::Stored,
            },
            AvatarAges::default(),
            T0,
        )
        .expect("sibling row");
    store
        .avatars()
        .record_ready(
            second.org,
            &AvatarKey::contact(second.integration, PEER),
            &AvatarImage {
                sha256: &sha_a,
                mime: "image/jpeg",
                size_bytes: bytes_a.len() as u64,
                width: 64,
                height: 64,
                source: AvatarSource::Stored,
            },
            AvatarAges::default(),
            T0,
        )
        .expect("second row");
    assert_eq!(
        scalar(
            store,
            "SELECT count(*) FROM contact_avatars WHERE kind = 'contact'",
            []
        ),
        3
    );
    let first_versions = store
        .avatars()
        .versions_for(first.org, std::slice::from_ref(&first_conversation))
        .expect("first versions");
    assert_eq!(
        first_versions
            .get(&first_conversation.id)
            .and_then(|item| item.contact.as_deref()),
        Some(version_of(&sha_a).as_str())
    );
    let sibling_versions = store
        .avatars()
        .versions_for(first.org, std::slice::from_ref(&sibling_conversation))
        .expect("sibling versions");
    assert_eq!(
        sibling_versions
            .get(&sibling_conversation.id)
            .and_then(|item| item.contact.as_deref()),
        Some(version_of(&sha_b).as_str())
    );
    let second_versions = store
        .avatars()
        .versions_for(second.org, std::slice::from_ref(&second_conversation))
        .expect("second versions");
    assert_eq!(
        second_versions
            .get(&second_conversation.id)
            .and_then(|item| item.contact.as_deref()),
        Some(version_of(&sha_a).as_str())
    );
    assert_eq!(
        store
            .avatars()
            .referenced_hashes(first.org)
            .expect("hashes"),
        vec![sha_a.clone(), sha_b.clone()]
    );
    let preview = store
        .avatars()
        .preview_delete(first.org, Some(first.integration))
        .expect("preview");
    assert_eq!(preview.entries, 1);
    assert_eq!(preview.hashes, vec![sha_a.clone()]);
    assert_eq!(
        scalar(
            store,
            "SELECT count(*) FROM contact_avatars WHERE org_id = ?1",
            params![first.org.to_string()]
        ),
        2
    );
    let deleted = store
        .avatars()
        .delete_for(first.org, Some(first.integration))
        .expect("delete");
    assert_eq!(deleted.entries, 1);
    assert_eq!(deleted.hashes, vec![sha_a.clone()]);
    assert!(stored_a.path.exists());
    assert_eq!(
        store
            .avatars()
            .referenced_hashes(first.org)
            .expect("hashes"),
        vec![sha_b.clone()]
    );
    let shared = avatar::write(&scenario.avatars, first.org, bytes_a).expect("shared");
    assert_eq!(shared.sha256, sha_a);
    let deleted_rest = store
        .avatars()
        .delete_for(first.org, None)
        .expect("delete all");
    assert_eq!(deleted_rest.entries, 1);
    assert_eq!(deleted_rest.hashes, vec![sha_b.clone()]);
    assert!(stored_a.path.exists());
    assert!(stored_sibling.path.exists());
    assert!(stored_b.path.exists());
}

#[test]
fn cascade_on_integration_and_org_delete_and_sweep_entries() {
    let scenario = Scenario::new("cascade", T0);
    let store = scenario.store();
    let first = prepare(store, "cascade-a", PHONE);
    let second = prepare(store, "cascade-b", PHONE);
    let conversation_a = conversation(store, &first, PEER);
    let conversation_b = conversation(store, &second, PEER);
    let key_a = AvatarKey::contact(first.integration, PEER);
    let key_b = AvatarKey::contact(second.integration, PEER);
    store
        .avatars()
        .record_ready(
            first.org,
            &key_a,
            &image(SHA_A, 128, AvatarSource::Stored),
            AvatarAges::default(),
            T0,
        )
        .expect("a");
    store
        .avatars()
        .record_ready(
            second.org,
            &key_b,
            &image(SHA_B, 128, AvatarSource::Stored),
            AvatarAges::default(),
            T0,
        )
        .expect("b");
    store
        .delete_integration(first.org, first.agent, first.integration)
        .expect("deletes integration");
    assert_eq!(
        scalar(
            store,
            "SELECT count(*) FROM contact_avatars WHERE org_id = ?1",
            params![first.org.to_string()]
        ),
        0
    );
    assert_eq!(
        scalar(
            store,
            "SELECT count(*) FROM conversations WHERE id = ?1 AND integration_id IS NULL",
            params![conversation_a.id.to_string()]
        ),
        1
    );
    assert!(
        store
            .avatars()
            .versions_for(first.org, &[conversation_a])
            .expect("versions")
            .is_empty()
    );
    store.orgs().delete_forced(second.org).expect("deletes org");
    assert_eq!(
        scalar(
            store,
            "SELECT count(*) FROM contact_avatars WHERE org_id = ?1",
            params![second.org.to_string()]
        ),
        0
    );
    let _ = conversation_b;
    let fresh = prepare(store, "sweep", PHONE);
    let kept_conversation = conversation(store, &fresh, PEER);
    let kept_key = AvatarKey::contact(fresh.integration, PEER);
    store
        .avatars()
        .record_ready(
            fresh.org,
            &kept_key,
            &image(SHA_A, 128, AvatarSource::Stored),
            AvatarAges::default(),
            T0 + 8 * DAY,
        )
        .expect("kept");
    let no_conversation_key = AvatarKey::contact(fresh.integration, PEER_OTHER);
    store
        .avatars()
        .record_ready(
            fresh.org,
            &no_conversation_key,
            &image(SHA_B, 128, AvatarSource::Stored),
            AvatarAges::default(),
            T0,
        )
        .expect("no conversation");
    let expired_conversation = conversation(store, &fresh, "5511000000002");
    store
        .avatars()
        .record_ready(
            fresh.org,
            &AvatarKey::contact(fresh.integration, "5511000000002"),
            &image(SHA_C, 128, AvatarSource::Stored),
            AvatarAges::default(),
            T0,
        )
        .expect("expired");
    scenario.set_now(T0 + 20 * DAY + 6 * DAY);
    let counts = store.avatars().sweep_entries(false).expect("sweep preview");
    assert_eq!(counts.without_conversation, 1);
    assert_eq!(counts.expired, 0);
    assert_eq!(
        scalar(
            store,
            "SELECT count(*) FROM contact_avatars WHERE org_id = ?1",
            params![fresh.org.to_string()]
        ),
        3
    );
    scenario.set_now(T0 + 20 * DAY + 7 * DAY);
    let counts = store.avatars().sweep_entries(true).expect("sweep apply");
    assert_eq!(counts.without_conversation, 1);
    assert_eq!(counts.expired, 1);
    assert_eq!(counts.total(), 2);
    assert_eq!(
        scalar(
            store,
            "SELECT count(*) FROM contact_avatars WHERE org_id = ?1",
            params![fresh.org.to_string()]
        ),
        1
    );
    assert!(
        !store
            .avatars()
            .versions_for(fresh.org, &[kept_conversation])
            .expect("versions")
            .is_empty()
    );
    let _ = expired_conversation;
    let connection = db(store);
    connection
        .execute_batch("PRAGMA foreign_keys = OFF;")
        .expect("pragmas");
    connection
        .execute(
            "DELETE FROM integrations WHERE org_id = ?1 AND id = ?2",
            params![fresh.org.to_string(), fresh.integration.to_string()],
        )
        .expect("vanishes integration");
    drop(connection);
    let counts = store.avatars().sweep_entries(true).expect("sweep vanished");
    assert_eq!(counts.vanished_integrations, 1);
    assert_eq!(
        scalar(
            store,
            "SELECT count(*) FROM contact_avatars WHERE org_id = ?1",
            params![fresh.org.to_string()]
        ),
        0
    );
}

#[test]
fn sweep_removes_old_orphan_files_but_never_referenced_or_recent_files() {
    let scenario = Scenario::new("files-sweep", T0);
    let store = scenario.store();
    let fixture = prepare(store, "files", PHONE);
    let conversation = conversation(store, &fixture, PEER);
    let key = AvatarKey::contact(fixture.integration, PEER);
    let referenced_bytes = b"referenced-avatar";
    let orphan_bytes = b"orphan-avatar";
    let recent_bytes = b"recent-avatar";
    let no_conversation_bytes = b"no-conversation-avatar";
    let stored_ref = avatar::write(&scenario.avatars, fixture.org, referenced_bytes).expect("ref");
    let stored_orphan =
        avatar::write(&scenario.avatars, fixture.org, orphan_bytes).expect("orphan");
    let stored_recent =
        avatar::write(&scenario.avatars, fixture.org, recent_bytes).expect("recent");
    let stored_noconv =
        avatar::write(&scenario.avatars, fixture.org, no_conversation_bytes).expect("noconv");
    store
        .avatars()
        .record_ready(
            fixture.org,
            &key,
            &AvatarImage {
                sha256: &stored_ref.sha256,
                mime: "image/jpeg",
                size_bytes: referenced_bytes.len() as u64,
                width: 64,
                height: 64,
                source: AvatarSource::Stored,
            },
            AvatarAges::default(),
            T0,
        )
        .expect("ref row");
    store
        .avatars()
        .record_ready(
            fixture.org,
            &AvatarKey::contact(fixture.integration, PEER_OTHER),
            &AvatarImage {
                sha256: &stored_noconv.sha256,
                mime: "image/jpeg",
                size_bytes: no_conversation_bytes.len() as u64,
                width: 64,
                height: 64,
                source: AvatarSource::Stored,
            },
            AvatarAges::default(),
            T0,
        )
        .expect("noconv row");
    set_mtime(&stored_ref.path, T0 - 2 * HOUR);
    set_mtime(&stored_orphan.path, T0 - 2 * HOUR);
    set_mtime(&stored_recent.path, T0 - 30 * MINUTE);
    set_mtime(&stored_noconv.path, T0 - 2 * HOUR);
    let preview = sweep(store, &scenario.avatars, true).expect("sweep preview");
    assert_eq!(preview.entries.without_conversation, 1);
    assert_eq!(preview.orphan_files, 2);
    assert_eq!(preview.deleted_files, 0);
    assert!(stored_orphan.path.exists());
    assert!(stored_noconv.path.exists());
    let report = sweep(store, &scenario.avatars, false).expect("sweep");
    assert_eq!(report.entries.without_conversation, 1);
    assert_eq!(report.orphan_files, 2);
    assert_eq!(report.deleted_files, 2);
    assert!(stored_ref.path.exists());
    assert!(stored_recent.path.exists());
    assert!(!stored_orphan.path.exists());
    assert!(!stored_noconv.path.exists());
    assert_eq!(
        store
            .avatars()
            .referenced_hashes(fixture.org)
            .expect("hashes"),
        vec![stored_ref.sha256.clone()]
    );
    assert!(!conversation.id.to_string().is_empty());
}

#[test]
fn quota_eviction_uses_least_recently_requested_order() {
    let scenario = Scenario::new("quota", T0);
    let store = scenario.store();
    let fixture = prepare(store, "quota", PHONE);
    let peers = [
        "5511000000001",
        "5511000000002",
        "5511000000003",
        "5511000000004",
    ];
    let shas = [SHA_A, SHA_B, SHA_C, SHA_D];
    for (index, (peer, sha)) in peers.iter().zip(shas.iter()).enumerate() {
        let _ = conversation(store, &fixture, peer);
        store
            .avatars()
            .record_ready(
                fixture.org,
                &AvatarKey::contact(fixture.integration, *peer),
                &image(sha, 100 * (index as u64 + 1), AvatarSource::Stored),
                AvatarAges::default(),
                T0 + index as i64 * MINUTE,
            )
            .expect("record");
    }
    let limits = AvatarLimits {
        per_org_entries: 2,
        per_org_bytes: u64::MAX,
        total_bytes: u64::MAX,
    };
    let evicted = store.avatars().enforce_quota(&limits).expect("quota");
    assert_eq!(evicted.entries, 2);
    let evicted_hashes: Vec<String> = evicted
        .hashes
        .iter()
        .map(|item| item.sha256.clone())
        .collect();
    assert_eq!(evicted_hashes, vec![SHA_A.to_owned(), SHA_B.to_owned()]);
    let remaining: Vec<String> = {
        let connection = db(store);
        let mut statement = connection
            .prepare("SELECT identity_key FROM contact_avatars ORDER BY identity_key")
            .expect("prepare");
        statement
            .query_map([], |row| row.get(0))
            .expect("query")
            .collect::<rusqlite::Result<Vec<String>>>()
            .expect("collect")
    };
    assert_eq!(remaining, vec![peers[2].to_owned(), peers[3].to_owned()]);
    assert_eq!(
        store.avatars().usage(Some(fixture.org)).expect("usage"),
        poph_store::AvatarUsage {
            entries: 2,
            bytes: 700,
        }
    );
    let fresh = prepare(store, "quota-touch", PHONE);
    for (index, (peer, sha)) in peers.iter().zip(shas.iter()).enumerate() {
        let _ = conversation(store, &fresh, peer);
        store
            .avatars()
            .record_ready(
                fresh.org,
                &AvatarKey::contact(fresh.integration, *peer),
                &image(sha, 100, AvatarSource::Stored),
                AvatarAges::default(),
                T0 + index as i64 * MINUTE,
            )
            .expect("record");
    }
    assert!(
        store
            .avatars()
            .touch_requested(
                fresh.org,
                &AvatarKey::contact(fresh.integration, peers[0]),
                T0 + 10 * MINUTE,
            )
            .expect("touch")
    );
    let evicted = store
        .avatars()
        .enforce_quota(&AvatarLimits {
            per_org_entries: 2,
            per_org_bytes: u64::MAX,
            total_bytes: u64::MAX,
        })
        .expect("quota");
    assert_eq!(evicted.entries, 2);
    let evicted_second: Vec<String> = evicted
        .hashes
        .iter()
        .map(|item| item.sha256.clone())
        .collect();
    assert_eq!(evicted_second, vec![SHA_B.to_owned(), SHA_C.to_owned()]);
}

#[test]
fn quota_per_org_bytes_evicts_least_recent_requested() {
    let scenario = Scenario::new("quota-bytes", T0);
    let store = scenario.store();
    let fixture = prepare(store, "quota-bytes", PHONE);
    let peers = ["5511000000021", "5511000000022", "5511000000023"];
    let shas = [SHA_A, SHA_B, SHA_C];
    for (index, (peer, sha)) in peers.iter().zip(shas.iter()).enumerate() {
        let _ = conversation(store, &fixture, peer);
        store
            .avatars()
            .record_ready(
                fixture.org,
                &AvatarKey::contact(fixture.integration, *peer),
                &image(sha, 100, AvatarSource::Stored),
                AvatarAges::default(),
                T0 + index as i64 * MINUTE,
            )
            .expect("record");
    }
    let evicted = store
        .avatars()
        .enforce_quota(&AvatarLimits {
            per_org_entries: 100,
            per_org_bytes: 250,
            total_bytes: u64::MAX,
        })
        .expect("quota");
    assert_eq!(evicted.entries, 1);
    assert_eq!(evicted.hashes[0].sha256, SHA_A);
    assert_eq!(
        store.avatars().usage(Some(fixture.org)).expect("usage"),
        poph_store::AvatarUsage {
            entries: 2,
            bytes: 200,
        }
    );
}

#[test]
fn quota_total_bytes_evicts_least_recent_globally() {
    let scenario = Scenario::new("quota-global", T0);
    let store = scenario.store();
    let first = prepare(store, "quota-global-a", PHONE);
    let second = prepare(store, "quota-global-b", PHONE);
    for (fixture, peer, sha, now) in [
        (&first, "5511000000011", SHA_A, T0),
        (&second, "5511000000012", SHA_B, T0 + MINUTE),
        (&first, "5511000000013", SHA_C, T0 + 2 * MINUTE),
        (&second, "5511000000014", SHA_D, T0 + 3 * MINUTE),
    ] {
        let _ = conversation(store, fixture, peer);
        store
            .avatars()
            .record_ready(
                fixture.org,
                &AvatarKey::contact(fixture.integration, peer),
                &image(sha, 100, AvatarSource::Stored),
                AvatarAges::default(),
                now,
            )
            .expect("record");
    }
    let evicted = store
        .avatars()
        .enforce_quota(&AvatarLimits {
            per_org_entries: 100,
            per_org_bytes: u64::MAX,
            total_bytes: 250,
        })
        .expect("quota");
    assert_eq!(evicted.entries, 2);
    let evicted_hashes: Vec<String> = evicted
        .hashes
        .iter()
        .map(|item| item.sha256.clone())
        .collect();
    assert_eq!(evicted_hashes, vec![SHA_A.to_owned(), SHA_B.to_owned()]);
    assert_eq!(
        store.avatars().usage(None).expect("usage"),
        poph_store::AvatarUsage {
            entries: 2,
            bytes: 200,
        }
    );
}

#[test]
fn quota_eviction_keeps_shared_hash_referenced_by_surviving_row() {
    let scenario = Scenario::new("quota-shared", T0);
    let store = scenario.store();
    let fixture = prepare(store, "quota-shared", PHONE);
    let first_peer = "5511000000041";
    let second_peer = "5511000000042";
    let first_conversation = conversation(store, &fixture, first_peer);
    let second_conversation = conversation(store, &fixture, second_peer);
    let bytes = b"shared-avatar-bytes";
    let sha = sha256_hex(bytes);
    let stored = avatar::write(&scenario.avatars, fixture.org, bytes).expect("writes");
    let image = AvatarImage {
        sha256: &sha,
        mime: "image/jpeg",
        size_bytes: bytes.len() as u64,
        width: 64,
        height: 64,
        source: AvatarSource::Stored,
    };
    store
        .avatars()
        .record_ready(
            fixture.org,
            &AvatarKey::contact(fixture.integration, first_peer),
            &image,
            AvatarAges::default(),
            T0,
        )
        .expect("first");
    store
        .avatars()
        .record_ready(
            fixture.org,
            &AvatarKey::contact(fixture.integration, second_peer),
            &image,
            AvatarAges::default(),
            T0 + MINUTE,
        )
        .expect("second");
    let evicted = store
        .avatars()
        .enforce_quota(&AvatarLimits {
            per_org_entries: 1,
            per_org_bytes: u64::MAX,
            total_bytes: u64::MAX,
        })
        .expect("quota");
    assert_eq!(evicted.entries, 1);
    assert!(evicted.hashes.is_empty());
    assert_eq!(
        store
            .avatars()
            .referenced_hashes(fixture.org)
            .expect("hashes"),
        vec![sha.clone()]
    );
    assert!(stored.path.exists());
    let surviving = store
        .avatars()
        .versions_for(fixture.org, std::slice::from_ref(&second_conversation))
        .expect("versions");
    assert_eq!(
        surviving
            .get(&second_conversation.id)
            .and_then(|entry| entry.contact.as_deref()),
        Some(version_of(&sha).as_str())
    );
    assert!(
        store
            .avatars()
            .versions_for(fixture.org, std::slice::from_ref(&first_conversation))
            .expect("versions")
            .is_empty()
    );
    let last = store
        .avatars()
        .enforce_quota(&AvatarLimits {
            per_org_entries: 1,
            per_org_bytes: u64::MAX,
            total_bytes: 0,
        })
        .expect("quota");
    assert_eq!(last.entries, 1);
    assert_eq!(
        last.hashes,
        vec![AvatarStoredHash {
            org_id: fixture.org,
            sha256: sha.clone(),
        }]
    );
    for item in &last.hashes {
        let removed =
            avatar::remove(&scenario.avatars, item.org_id, &item.sha256).expect("removes");
        assert!(removed);
    }
    assert!(!stored.path.exists());
    assert!(
        store
            .avatars()
            .referenced_hashes(fixture.org)
            .expect("hashes")
            .is_empty()
    );
}

#[test]
fn quota_eviction_of_two_shared_hash_rows_reports_hash_once() {
    let scenario = Scenario::new("quota-shared-both", T0);
    let store = scenario.store();
    let fixture = prepare(store, "quota-shared-both", PHONE);
    let first_peer = "5511000000051";
    let second_peer = "5511000000052";
    let _ = conversation(store, &fixture, first_peer);
    let _ = conversation(store, &fixture, second_peer);
    let bytes = b"shared-both-avatar-bytes";
    let sha = sha256_hex(bytes);
    let stored = avatar::write(&scenario.avatars, fixture.org, bytes).expect("writes");
    let image = AvatarImage {
        sha256: &sha,
        mime: "image/jpeg",
        size_bytes: bytes.len() as u64,
        width: 64,
        height: 64,
        source: AvatarSource::Stored,
    };
    store
        .avatars()
        .record_ready(
            fixture.org,
            &AvatarKey::contact(fixture.integration, first_peer),
            &image,
            AvatarAges::default(),
            T0,
        )
        .expect("first");
    store
        .avatars()
        .record_ready(
            fixture.org,
            &AvatarKey::contact(fixture.integration, second_peer),
            &image,
            AvatarAges::default(),
            T0 + MINUTE,
        )
        .expect("second");
    let evicted = store
        .avatars()
        .enforce_quota(&AvatarLimits {
            per_org_entries: 0,
            per_org_bytes: u64::MAX,
            total_bytes: u64::MAX,
        })
        .expect("quota");
    assert_eq!(evicted.entries, 2);
    assert_eq!(
        evicted.hashes,
        vec![AvatarStoredHash {
            org_id: fixture.org,
            sha256: sha.clone(),
        }]
    );
    assert!(
        store
            .avatars()
            .referenced_hashes(fixture.org)
            .expect("hashes")
            .is_empty()
    );
    assert!(stored.path.exists());
    assert!(avatar::remove(&scenario.avatars, fixture.org, &sha).expect("removes"));
    assert!(!stored.path.exists());
}

#[test]
fn lookup_and_keys_needing_refresh_cover_clock_skew_hard_cap_lease_backoff_and_absent() {
    let scenario = Scenario::new("helpers-rules", T0);
    let store = scenario.store();
    let fixture = prepare(store, "helpers-rules", PHONE);
    let other = prepare(store, "helpers-rules-other", "5511999999999");
    let ready_key = AvatarKey::contact(fixture.integration, PEER);
    let missing_key = AvatarKey::contact(fixture.integration, "5511000000100");
    let future_key = AvatarKey::contact(fixture.integration, "5511000000101");
    let capped_key = AvatarKey::contact(fixture.integration, "5511000000102");
    let leased_key = AvatarKey::contact(fixture.integration, "5511000000103");
    let failed_key = AvatarKey::contact(fixture.integration, "5511000000104");
    let failed_image_key = AvatarKey::contact(fixture.integration, "5511000000105");
    let absent_key = AvatarKey::contact(fixture.integration, "5511000000106");
    store
        .avatars()
        .record_ready(
            fixture.org,
            &ready_key,
            &image(SHA_A, 128, AvatarSource::Stored),
            AvatarAges::default(),
            T0,
        )
        .expect("ready");
    store
        .avatars()
        .record_ready(
            fixture.org,
            &future_key,
            &image(SHA_B, 128, AvatarSource::Stored),
            AvatarAges::default(),
            T0 + 10 * MINUTE,
        )
        .expect("future");
    store
        .avatars()
        .record_ready(
            fixture.org,
            &capped_key,
            &image(SHA_C, 128, AvatarSource::Stored),
            AvatarAges::default(),
            T0,
        )
        .expect("capped");
    {
        let connection = db(store);
        connection
            .execute(
                "UPDATE contact_avatars SET valid_until = ?5
                  WHERE org_id = ?1 AND integration_id = ?2 AND kind = 'contact'
                    AND identity_key = ?3 AND sha256 = ?4",
                params![
                    fixture.org.to_string(),
                    fixture.integration.to_string(),
                    "5511000000102",
                    SHA_C,
                    T0 + 60 * DAY
                ],
            )
            .expect("extends valid_until");
    }
    assert!(
        store
            .avatars()
            .claim(fixture.org, &leased_key, T0)
            .expect("claims lease")
    );
    store
        .avatars()
        .record_failed(fixture.org, &failed_key, "timeout", T0)
        .expect("failed");
    store
        .avatars()
        .record_ready(
            fixture.org,
            &failed_image_key,
            &image(SHA_D, 128, AvatarSource::Stored),
            AvatarAges::default(),
            T0,
        )
        .expect("failed image ready");
    store
        .avatars()
        .record_failed(fixture.org, &failed_image_key, "timeout", T0 + HOUR)
        .expect("failed with image");
    store
        .avatars()
        .record_absent(fixture.org, &absent_key, AvatarAges::default(), T0)
        .expect("absent");

    let ready = store
        .avatars()
        .lookup(fixture.org, &ready_key, T0)
        .expect("lookup ready");
    assert!(!ready.needs_refresh);
    let entry = ready.entry.expect("ready entry");
    assert_eq!(entry.version, version_of(SHA_A));
    assert_eq!(entry.sha256, SHA_A);
    assert_eq!(entry.mime, "image/jpeg");
    assert_eq!(entry.valid_until, T0 + 20 * DAY);

    let missing = store
        .avatars()
        .lookup(fixture.org, &missing_key, T0)
        .expect("lookup missing");
    assert!(missing.entry.is_none());
    assert!(missing.needs_refresh);
    let foreign_scope = store
        .avatars()
        .lookup(other.org, &ready_key, T0)
        .expect("lookup foreign org");
    assert!(foreign_scope.entry.is_none());
    assert!(foreign_scope.needs_refresh);

    let future_skew = store
        .avatars()
        .lookup(fixture.org, &future_key, T0)
        .expect("lookup future");
    assert!(future_skew.entry.is_none());
    assert!(future_skew.needs_refresh);
    let future_allowed = store
        .avatars()
        .lookup(fixture.org, &future_key, T0 + 5 * MINUTE)
        .expect("lookup future allowed");
    assert!(future_allowed.entry.is_some());
    assert!(!future_allowed.needs_refresh);

    let stale = store
        .avatars()
        .lookup(fixture.org, &ready_key, T0 + 14 * DAY)
        .expect("lookup stale");
    assert!(stale.entry.is_some());
    assert!(stale.needs_refresh);
    let capped_before = store
        .avatars()
        .lookup(fixture.org, &capped_key, T0 + 20 * DAY - 1)
        .expect("lookup capped before");
    assert!(capped_before.entry.is_some());
    assert!(capped_before.needs_refresh);
    let capped = store
        .avatars()
        .lookup(fixture.org, &capped_key, T0 + 20 * DAY)
        .expect("lookup capped");
    assert!(capped.entry.is_none());
    assert!(capped.needs_refresh);

    let leased = store
        .avatars()
        .lookup(fixture.org, &leased_key, T0)
        .expect("lookup leased");
    assert!(leased.entry.is_none());
    assert!(!leased.needs_refresh);
    assert!(
        store
            .avatars()
            .keys_needing_refresh(fixture.org, std::slice::from_ref(&leased_key), T0)
            .expect("leased keys")
            .is_empty()
    );
    let lease_expired = store
        .avatars()
        .lookup(fixture.org, &leased_key, T0 + AVATAR_LEASE_MS)
        .expect("lookup lease expired");
    assert!(lease_expired.entry.is_none());
    assert!(lease_expired.needs_refresh);

    let failed = store
        .avatars()
        .lookup(fixture.org, &failed_key, T0 + MINUTE)
        .expect("lookup failed");
    assert!(failed.entry.is_none());
    assert!(!failed.needs_refresh);
    assert!(
        store
            .avatars()
            .keys_needing_refresh(
                fixture.org,
                std::slice::from_ref(&failed_key),
                T0 + 15 * MINUTE - 1
            )
            .expect("failed not due")
            .is_empty()
    );
    let failed_due = store
        .avatars()
        .lookup(fixture.org, &failed_key, T0 + 15 * MINUTE)
        .expect("lookup failed due");
    assert!(failed_due.entry.is_none());
    assert!(failed_due.needs_refresh);

    let failed_image = store
        .avatars()
        .lookup(fixture.org, &failed_image_key, T0 + HOUR)
        .expect("lookup failed image");
    assert_eq!(
        failed_image.entry.expect("kept image").version,
        version_of(SHA_D)
    );
    assert!(!failed_image.needs_refresh);
    assert!(
        store
            .avatars()
            .keys_needing_refresh(
                fixture.org,
                std::slice::from_ref(&failed_image_key),
                T0 + HOUR + 15 * MINUTE - 1
            )
            .expect("failed image not due")
            .is_empty()
    );
    let failed_image_due = store
        .avatars()
        .lookup(fixture.org, &failed_image_key, T0 + HOUR + 15 * MINUTE)
        .expect("lookup failed image due");
    assert!(failed_image_due.entry.is_some());
    assert!(failed_image_due.needs_refresh);

    let absent = store
        .avatars()
        .lookup(fixture.org, &absent_key, T0 + 2 * DAY + 23 * HOUR)
        .expect("lookup absent");
    assert!(absent.entry.is_none());
    assert!(!absent.needs_refresh);
    assert!(
        store
            .avatars()
            .keys_needing_refresh(
                fixture.org,
                std::slice::from_ref(&absent_key),
                T0 + 3 * DAY - 1
            )
            .expect("absent not due")
            .is_empty()
    );
    let absent_due = store
        .avatars()
        .lookup(fixture.org, &absent_key, T0 + 3 * DAY)
        .expect("lookup absent due");
    assert!(absent_due.entry.is_none());
    assert!(absent_due.needs_refresh);

    let due = store
        .avatars()
        .keys_needing_refresh(
            fixture.org,
            &[
                ready_key.clone(),
                ready_key.clone(),
                missing_key.clone(),
                missing_key.clone(),
                future_key.clone(),
                future_key.clone(),
            ],
            T0,
        )
        .expect("due keys");
    assert_eq!(due, vec![missing_key.clone(), future_key.clone()]);
    let due_all = store
        .avatars()
        .keys_needing_refresh(
            fixture.org,
            &[
                ready_key.clone(),
                missing_key.clone(),
                future_key.clone(),
                capped_key.clone(),
                leased_key.clone(),
                failed_key.clone(),
                failed_image_key.clone(),
                absent_key.clone(),
            ],
            T0 + 20 * DAY,
        )
        .expect("due at day 20");
    assert_eq!(
        due_all,
        vec![
            ready_key.clone(),
            missing_key,
            future_key,
            capped_key,
            leased_key,
            failed_key,
            failed_image_key,
            absent_key,
        ]
    );
}

#[test]
fn keys_needing_refresh_chunks_over_two_hundred_keys_and_touch_updates_only_the_org() {
    let scenario = Scenario::new("helpers-batch", T0);
    let store = scenario.store();
    let fixture = prepare(store, "helpers-batch", PHONE);
    let other = prepare(store, "helpers-batch-other", "5511999999999");
    let mut org_keys = Vec::new();
    for index in 0..400 {
        let peer = format!("55110000{index:05}");
        let key = AvatarKey::contact(fixture.integration, peer);
        store
            .avatars()
            .record_ready(
                fixture.org,
                &key,
                &image(SHA_A, 128, AvatarSource::Stored),
                AvatarAges::default(),
                T0,
            )
            .expect("records batch entry");
        org_keys.push(key);
    }
    let shared_peer = "5511000088888";
    let shared_a = AvatarKey::contact(fixture.integration, shared_peer);
    let shared_b = AvatarKey::contact(other.integration, shared_peer);
    store
        .avatars()
        .record_ready(
            fixture.org,
            &shared_a,
            &image(SHA_B, 128, AvatarSource::Stored),
            AvatarAges::default(),
            T0,
        )
        .expect("shared a");
    store
        .avatars()
        .record_ready(
            other.org,
            &shared_b,
            &image(SHA_B, 128, AvatarSource::Stored),
            AvatarAges::default(),
            T0,
        )
        .expect("shared b");
    org_keys.push(shared_a.clone());
    let mut missing_keys = Vec::new();
    for index in 0..5 {
        let peer = format!("55110001{index:05}");
        let key = AvatarKey::contact(fixture.integration, peer);
        missing_keys.push(key.clone());
        org_keys.push(key);
    }
    let mut query_keys = org_keys.clone();
    query_keys.push(shared_b.clone());
    assert!(query_keys.len() > 200);
    let before = store.reads_done();
    let due = store
        .avatars()
        .keys_needing_refresh(fixture.org, &query_keys, T0)
        .expect("chunked due");
    assert_eq!(store.reads_done(), before + 1);
    let mut expected_due = missing_keys.clone();
    expected_due.push(shared_b.clone());
    assert_eq!(due, expected_due);
    let due_later = store
        .avatars()
        .keys_needing_refresh(fixture.org, &query_keys, T0 + 15 * DAY)
        .expect("chunked due later");
    assert_eq!(due_later.len(), query_keys.len());
    assert_eq!(due_later.first(), query_keys.first());
    assert_eq!(due_later.last(), query_keys.last());

    let mut touch_keys = org_keys.clone();
    touch_keys.push(shared_a.clone());
    touch_keys.push(shared_b.clone());
    assert_eq!(
        store
            .avatars()
            .touch_requested_many(fixture.org, &touch_keys, T0 + 5 * MINUTE)
            .expect("chunked touch"),
        401
    );
    assert_eq!(
        scalar(
            store,
            "SELECT COUNT(*) FROM contact_avatars
              WHERE org_id = ?1 AND requested_at = ?2 AND updated_at = ?2",
            params![fixture.org.to_string(), T0 + 5 * MINUTE]
        ),
        401
    );
    assert_eq!(
        scalar(
            store,
            "SELECT COUNT(*) FROM contact_avatars
              WHERE org_id = ?1 AND requested_at = ?2 AND updated_at = ?2",
            params![other.org.to_string(), T0]
        ),
        1
    );
    assert_eq!(
        store
            .avatars()
            .lookup(fixture.org, &shared_a, T0 + 5 * MINUTE)
            .expect("lookup a")
            .entry
            .expect("entry a")
            .version,
        version_of(SHA_B)
    );
    assert_eq!(
        store
            .avatars()
            .lookup(other.org, &shared_b, T0 + 5 * MINUTE)
            .expect("lookup b")
            .entry
            .expect("entry b")
            .version,
        version_of(SHA_B)
    );
}
