use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use poph_retention::{
    DatabaseSweep, HarnessDatabase, Options, OrgReport, RetentionError, Situation, run_all, run_org,
};
use poph_store::{
    ExecutionStart, ExecutionState, NewConversation, NewFlow, RevisionPublication, Store,
    TransitionEffect,
};
use poph_types::{AgentId, EventActor, ExecutionStatus, OrgId};
use rusqlite::{Connection, params, types::Value};
use tempfile::TempDir;

const DAY_MS: i64 = 86_400_000;
const HOUR_MS: i64 = 3_600_000;
const NOW_MS: i64 = 1_795_131_511_000;
const RECENT_MS: i64 = NOW_MS - HOUR_MS;

const ORG_TABLES: &[&str] = &[
    "agents",
    "agent_instructions",
    "agent_product_categories",
    "departments",
    "product_categories",
    "products",
    "knowledge_groups",
    "knowledge_items",
    "agent_knowledge_groups",
    "file_library",
    "integrations",
    "conversations",
    "messages",
    "attachments",
    "carts",
    "cart_items",
    "inbox",
    "outbox",
    "turns",
];

const PROTECTED_TABLES: &[&str] = &[
    "agents",
    "agent_instructions",
    "agent_product_categories",
    "departments",
    "product_categories",
    "products",
    "knowledge_groups",
    "knowledge_items",
    "agent_knowledge_groups",
    "file_library",
    "integrations",
];

fn sha(n: u64) -> String {
    format!("{n:064x}")
}

fn new_id() -> String {
    OrgId::generate().to_string()
}

struct Scenario {
    store: Store,
    harness: PathBuf,
    blobs: PathBuf,
    _folder: TempDir,
}

impl Scenario {
    fn new() -> Self {
        let folder = TempDir::new().expect("temporary folder");
        let data = folder.path().join("data");
        let harness = data.join("harness.db");
        let rag = data.join("rag.db");
        let store = Store::open_at(&harness, &rag).expect("open the test database");
        Self {
            store,
            blobs: data.join("blobs"),
            harness,
            _folder: folder,
        }
    }

    fn connection(&self) -> Connection {
        let conn = Connection::open(&self.harness).expect("open the database");
        conn.pragma_update(None, "foreign_keys", "ON")
            .expect("foreign keys");
        conn.busy_timeout(Duration::from_secs(5)).expect("timeout");
        conn
    }

    fn warehouse(&self) -> HarnessDatabase<'_> {
        HarnessDatabase::new(&self.store, &self.blobs)
    }

    fn org_folder(&self, org: &str) -> PathBuf {
        self.blobs.join(org)
    }
}

fn org(c: &Connection, slug: &str, config: &str) -> String {
    let id = new_id();
    c.execute(
        "INSERT INTO orgs (id, name, slug, status, config_json, version, created_at, updated_at)
         VALUES (?1, ?2, ?2, 'active', ?3, 1, ?4, ?4)",
        params![id, slug, config, NOW_MS - 400 * DAY_MS],
    )
    .expect("org");
    id
}

fn insert_agent(c: &Connection, org: &str) -> String {
    let id = new_id();
    c.execute(
        "INSERT INTO agents (id, org_id, name, slug, provider, model, created_at, updated_at)
         VALUES (?1, ?2, 'Bia', ?3, 'antigravity2api', 'test-model', ?4, ?4)",
        params![id, org, format!("bia-{id}"), NOW_MS - 400 * DAY_MS],
    )
    .expect("agent");
    id
}

fn insert_conversation(c: &Connection, org: &str, agent: &str, created: i64) -> String {
    let id = new_id();
    c.execute(
        "INSERT INTO conversations (id, org_id, agent_id, channel, status, version, created_at, updated_at)
         VALUES (?1, ?2, ?3, 'cli', 'open', 1, ?4, ?4)",
        params![id, org, agent, created],
    )
    .expect("conversation");
    id
}

fn insert_message(
    c: &Connection,
    org: &str,
    conversation: &str,
    created: i64,
    turn: Option<&str>,
) -> String {
    let id = new_id();
    c.execute(
        "INSERT INTO messages (id, org_id, conversation_id, direction, role, text, created_at, turn_id)
         VALUES (?1, ?2, ?3, 'in', 'user', 'hi', ?4, ?5)",
        params![id, org, conversation, created, turn],
    )
    .expect("message");
    id
}

fn insert_attachment(c: &Connection, org: &str, message: &str, sha256: &str, created: i64) {
    c.execute(
        "INSERT INTO attachments (id, org_id, message_id, name, mime, size_bytes, sha256, blob_path, created_at)
         VALUES (?1, ?2, ?3, 'doc.pdf', 'application/pdf', 10, ?4, ?5, ?6)",
        params![new_id(), org, message, sha256, format!("{org}/{sha256}"), created],
    )
    .expect("attachment");
}

fn insert_turn(
    c: &Connection,
    org: &str,
    conversation: &str,
    agent: &str,
    state: &str,
    started: i64,
    finished: Option<i64>,
) -> String {
    let id = new_id();
    c.execute(
        "INSERT INTO turns (id, org_id, conversation_id, agent_id, state, started_at, finished_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![id, org, conversation, agent, state, started, finished],
    )
    .expect("turn");
    id
}

fn insert_output(
    c: &Connection,
    org: &str,
    conversation: &str,
    turn: &str,
    state: &str,
    created: i64,
    sent: Option<i64>,
) {
    let seq: i64 = c
        .query_row(
            "SELECT COUNT(*) FROM outbox WHERE turn_id = ?1",
            params![turn],
            |row| row.get(0),
        )
        .expect("seq");
    c.execute(
        "INSERT INTO outbox (id, org_id, conversation_id, turn_id, seq, kind, payload_json, state, attempts, created_at, sent_at)
         VALUES (?1, ?2, ?3, ?4, ?5, 'text', '{}', ?6, 0, ?7, ?8)",
        params![new_id(), org, conversation, turn, seq, state, created, sent],
    )
    .expect("output");
}

fn insert_input(c: &Connection, org: &str, received: i64, processed: Option<i64>) {
    c.execute(
        "INSERT INTO inbox (id, org_id, integration_id, external_message_id, payload_json, received_at, processed_at, attempts)
         VALUES (?1, ?2, ?3, ?4, '{}', ?5, ?6, 0)",
        params![new_id(), org, new_id(), new_id(), received, processed],
    )
    .expect("input");
}

fn insert_library_file(c: &Connection, org: &str, agent: &str, sha256: &str) {
    c.execute(
        "INSERT INTO file_library (id, org_id, agent_id, name, mime, size_bytes, sha256, blob_path, created_at)
         VALUES (?1, ?2, ?3, 'table.xlsx', 'application/vnd.ms-excel', 10, ?4, ?5, ?6)",
        params![new_id(), org, agent, sha256, format!("{org}/{sha256}"), NOW_MS - 400 * DAY_MS],
    )
    .expect("library");
}

fn insert_knowledge_and_products(c: &Connection, org: &str) {
    let group = new_id();
    c.execute(
        "INSERT INTO knowledge_groups (id, org_id, name, created_at, updated_at) VALUES (?1, ?2, 'Hours', ?3, ?3)",
        params![group, org, NOW_MS - 400 * DAY_MS],
    )
    .expect("knowledge group");
    c.execute(
        "INSERT INTO knowledge_items (id, org_id, group_id, title, content, created_at, updated_at)
         VALUES (?1, ?2, ?3, 'Mon to Fri', 'From 8am to 6pm', ?4, ?4)",
        params![new_id(), org, group, NOW_MS - 400 * DAY_MS],
    )
    .expect("knowledge item");
    let category = new_id();
    c.execute(
        "INSERT INTO product_categories (id, org_id, name, created_at, updated_at) VALUES (?1, ?2, 'Plans', ?3, ?3)",
        params![category, org, NOW_MS - 400 * DAY_MS],
    )
    .expect("category");
    c.execute(
        "INSERT INTO products (id, org_id, category_id, name, slug, price_text, created_at, updated_at)
         VALUES (?1, ?2, ?3, 'Plan A', ?4, '$10', ?5, ?5)",
        params![new_id(), org, category, format!("plan-{category}"), NOW_MS - 400 * DAY_MS],
    )
    .expect("product");
}

fn seed(c: &Connection, slug: &str, config: &str, old_age_days: i64) -> String {
    let old_ms = NOW_MS - old_age_days * DAY_MS;
    let org = org(c, slug, config);
    let agent_id = insert_agent(c, &org);

    insert_conversation(c, &org, &agent_id, old_ms);
    let only_old = insert_conversation(c, &org, &agent_id, old_ms);
    let mixed = insert_conversation(c, &org, &agent_id, old_ms);
    let recent = insert_conversation(c, &org, &agent_id, RECENT_MS);

    let m1 = insert_message(c, &org, &only_old, old_ms, None);
    insert_attachment(c, &org, &m1, &sha(1), old_ms);
    insert_message(c, &org, &only_old, old_ms + 1, None);
    let m3 = insert_message(c, &org, &mixed, old_ms, None);
    insert_attachment(c, &org, &m3, &sha(2), old_ms);
    let n1 = insert_message(c, &org, &mixed, RECENT_MS, None);
    insert_attachment(c, &org, &n1, &sha(3), RECENT_MS);
    insert_message(c, &org, &recent, RECENT_MS, None);

    let done = insert_turn(
        c,
        &org,
        &recent,
        &agent_id,
        "done",
        old_ms,
        Some(old_ms + 5),
    );
    insert_turn(c, &org, &recent, &agent_id, "running", old_ms, None);
    let pending = insert_turn(
        c,
        &org,
        &recent,
        &agent_id,
        "done",
        old_ms,
        Some(old_ms + 5),
    );
    let today = insert_turn(
        c,
        &org,
        &recent,
        &agent_id,
        "done",
        RECENT_MS,
        Some(RECENT_MS + 5),
    );
    insert_output(c, &org, &recent, &done, "sent", old_ms, Some(old_ms + 5));
    insert_output(c, &org, &recent, &pending, "pending", old_ms, None);
    insert_output(c, &org, &recent, &pending, "failed", old_ms, None);
    insert_output(c, &org, &recent, &today, "sent", RECENT_MS, Some(RECENT_MS));

    insert_input(c, &org, old_ms, Some(old_ms + 1));
    insert_input(c, &org, old_ms, None);
    insert_input(c, &org, RECENT_MS, Some(RECENT_MS));

    insert_library_file(c, &org, &agent_id, &sha(9));
    insert_knowledge_and_products(c, &org);
    org
}

fn snapshot(c: &Connection, org: &str, tables: &[&str]) -> BTreeMap<String, Vec<String>> {
    let mut map = BTreeMap::new();
    for table in tables {
        let mut query = c
            .prepare(&format!(
                "SELECT * FROM {table} WHERE org_id = ?1 ORDER BY rowid"
            ))
            .expect("snapshot query");
        let columns = query.column_count();
        let rows = query
            .query_map(params![org], |row| {
                let mut parts = Vec::with_capacity(columns);
                for i in 0..columns {
                    let value: Value = row.get(i)?;
                    parts.push(format!("{value:?}"));
                }
                Ok(parts.join("|"))
            })
            .expect("snapshot");
        let rows: Vec<String> = rows.map(|row| row.expect("snapshot row")).collect();
        map.insert((*table).to_owned(), rows);
    }
    map
}

fn count_rows(c: &Connection, table: &str, org: &str) -> i64 {
    c.query_row(
        &format!("SELECT COUNT(*) FROM {table} WHERE org_id = ?1"),
        params![org],
        |row| row.get(0),
    )
    .expect("count")
}

fn audit_entries(c: &Connection, org: &str) -> Vec<serde_json::Value> {
    let mut query = c
        .prepare(
            "SELECT detail_json FROM audit_log
              WHERE org_id = ?1 AND action = 'retention' ORDER BY created_at, id",
        )
        .expect("audit query");
    let rows = query
        .query_map(params![org], |row| row.get::<_, String>(0))
        .expect("audit");
    rows.map(|row| {
        let text = row.expect("audit row");
        serde_json::from_str(&text).expect("JSON detail")
    })
    .collect()
}

fn files_in(folder: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut map = BTreeMap::new();
    let Ok(entries) = fs::read_dir(folder) else {
        return map;
    };
    for entry in entries {
        let path = entry.expect("input").path();
        if path.is_file() {
            let file_name = path
                .file_name()
                .expect("name")
                .to_string_lossy()
                .into_owned();
            map.insert(file_name, fs::read(&path).expect("read the file"));
        }
    }
    map
}

fn write_blob_file(folder: &Path, file_name: &str, age_ms: i64) {
    fs::create_dir_all(folder).expect("org folder");
    let path = folder.join(file_name);
    fs::write(&path, file_name.as_bytes()).expect("write the file");
    let file = fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .expect("open the file");
    file.set_modified(UNIX_EPOCH + Duration::from_millis((NOW_MS - age_ms) as u64))
        .expect("set the file date");
}

fn options_for(default_days: u32, simulate: bool) -> Options {
    Options::new(NOW_MS, default_days, simulate, "system")
}

fn org_id(text: &str) -> OrgId {
    text.parse().expect("valid org id")
}

fn database_of(report: &OrgReport) -> DatabaseSweep {
    report
        .database
        .clone()
        .expect("a swept org has the database counts")
}

#[test]
fn sweeps_only_the_expired_with_exact_counts() {
    let scenario = Scenario::new();
    let c = scenario.connection();
    let org = seed(&c, "main", "{}", 40);
    let warehouse = scenario.warehouse();

    let report = run_org(&warehouse, org_id(&org), &options_for(30, false)).expect("sweep");

    assert_eq!(report.situation, Situation::Swept, "{:?}", report.reason);
    let database = database_of(&report);
    assert_eq!(database.messages, 3, "old messages");
    assert_eq!(database.attachments, 2, "attachments of the old messages");
    assert_eq!(
        database.turns, 1,
        "only the finished turn without a pending output"
    );
    assert_eq!(database.outbox, 1, "only the old sent output");
    assert_eq!(database.inbox, 1, "only the old processed input");
    assert_eq!(
        database.conversations, 2,
        "the empty one and the one left without messages"
    );
    assert_eq!(
        database.conversation_ids.len(),
        3,
        "the three affected conversations"
    );
    assert_eq!(
        database.referenced_hashes,
        vec![sha(3), sha(9)],
        "live attachment and library still have an owner"
    );

    assert_eq!(count_rows(&c, "messages", &org), 2);
    assert_eq!(count_rows(&c, "attachments", &org), 1);
    assert_eq!(count_rows(&c, "conversations", &org), 2);
    assert_eq!(
        count_rows(&c, "turns", &org),
        3,
        "running, pending and recent"
    );
    assert_eq!(
        count_rows(&c, "outbox", &org),
        3,
        "pending, failed and recently sent"
    );
    assert_eq!(
        count_rows(&c, "inbox", &org),
        2,
        "unprocessed and recently processed"
    );

    let again = run_org(&warehouse, org_id(&org), &options_for(30, false)).expect("again");
    let database2 = database_of(&again);
    assert_eq!(
        database2.messages
            + database2.attachments
            + database2.turns
            + database2.inbox
            + database2.outbox
            + database2.conversations,
        0
    );
}

#[test]
fn zero_retention_deletes_nothing_even_with_ten_year_old_data() {
    let scenario = Scenario::new();
    let c = scenario.connection();
    let org = seed(&c, "guarded", r#"{"retention":{"days":0}}"#, 3650);
    let before = snapshot(&c, &org, ORG_TABLES);

    let report =
        run_org(&scenario.warehouse(), org_id(&org), &options_for(30, false)).expect("sweep");

    assert_eq!(report.situation, Situation::Skipped);
    assert_eq!(report.database, None);
    assert_eq!(
        snapshot(&c, &org, ORG_TABLES),
        before,
        "nothing changed in the database"
    );
    assert!(
        audit_entries(&c, &org).is_empty(),
        "a skipped org generates no audit"
    );
}

#[test]
fn knowledge_products_and_library_stay_intact_under_the_most_aggressive_sweep() {
    let scenario = Scenario::new();
    let c = scenario.connection();
    let org = seed(&c, "aggressive", "{}", 400);
    let before = snapshot(&c, &org, PROTECTED_TABLES);
    assert!(!before["knowledge_items"].is_empty() && !before["products"].is_empty());

    run_org(&scenario.warehouse(), org_id(&org), &options_for(1, false)).expect("sweep");

    assert_eq!(
        snapshot(&c, &org, PROTECTED_TABLES),
        before,
        "registry and library intact"
    );
    assert!(
        count_rows(&c, "conversations", &org) >= 1,
        "the recent conversation stays"
    );
}

#[test]
fn simulation_changes_neither_database_nor_folder_and_counts_what_would_go() {
    let scenario = Scenario::new();
    let c = scenario.connection();
    let org = seed(&c, "simulated", "{}", 40);
    let folder = scenario.org_folder(&org);
    write_blob_file(&folder, &sha(1), 40 * DAY_MS);
    write_blob_file(&folder, &sha(2), 40 * DAY_MS);
    write_blob_file(&folder, &sha(3), 40 * DAY_MS);
    write_blob_file(&folder, &sha(7), 40 * DAY_MS);
    write_blob_file(&folder, "pending.tmp", 40 * DAY_MS);
    let before_database = snapshot(&c, &org, ORG_TABLES);
    let before_files = files_in(&folder);
    let warehouse = scenario.warehouse();

    let simulated = run_org(&warehouse, org_id(&org), &options_for(30, true)).expect("simulation");

    assert_eq!(simulated.situation, Situation::Swept);
    assert_eq!(simulated.deleted_files, 0);
    assert_eq!(
        snapshot(&c, &org, ORG_TABLES),
        before_database,
        "database identical after the simulation"
    );
    assert_eq!(
        files_in(&folder),
        before_files,
        "blob folder identical after the simulation"
    );
    let audit = audit_entries(&c, &org);
    assert_eq!(audit.len(), 1, "the simulation leaves one audit row");
    assert_eq!(audit[0]["simulacao"], true, "marked as simulation");
    assert_eq!(audit[0]["mensagens"], 3, "the audit brings what would go");

    let real = run_org(&warehouse, org_id(&org), &options_for(30, false)).expect("real");
    assert_eq!(database_of(&real), database_of(&simulated), "same counts");
    assert_eq!(
        real.orphan_files, simulated.orphan_files,
        "same orphan files"
    );
    assert_eq!(
        real.deleted_files, 4,
        "three orphan blobs and one temporary"
    );
    let remaining: Vec<String> = files_in(&folder).into_keys().collect();
    assert_eq!(remaining, vec![sha(3)], "only the live blob stays");
}

#[test]
fn orphan_blobs_go_referenced_stay_and_the_other_org_is_untouched() {
    let scenario = Scenario::new();
    let c = scenario.connection();
    let a = seed(&c, "a", "{}", 40);
    let b = seed(&c, "b", "{}", 40);
    let folder_a = scenario.org_folder(&a);
    write_blob_file(&folder_a, &sha(1), 40 * DAY_MS);
    write_blob_file(&folder_a, &sha(3), 40 * DAY_MS);
    write_blob_file(&folder_a, &sha(9), 40 * DAY_MS);
    write_blob_file(&folder_a, &sha(5), HOUR_MS / 2);
    write_blob_file(&folder_a, "leftover.tmp", 40 * DAY_MS);
    write_blob_file(&folder_a, "notes.txt", 40 * DAY_MS);
    let folder_b = scenario.org_folder(&b);
    write_blob_file(&folder_b, &sha(4), 40 * DAY_MS);
    let database_b_before = snapshot(&c, &b, ORG_TABLES);
    let files_b_before = files_in(&folder_b);

    let report =
        run_org(&scenario.warehouse(), org_id(&a), &options_for(30, false)).expect("sweep");

    assert_eq!(report.deleted_files, 2);
    assert_eq!(report.orphan_files, vec![sha(1), "leftover.tmp".to_owned()]);
    let remaining: Vec<String> = files_in(&folder_a).into_keys().collect();
    assert_eq!(
        remaining,
        vec![sha(3), sha(5), sha(9), "notes.txt".to_owned()],
        "live, recent and non-blob stay"
    );
    assert_eq!(
        files_in(&folder_b),
        files_b_before,
        "the other org folder intact"
    );
    assert_eq!(
        snapshot(&c, &b, ORG_TABLES),
        database_b_before,
        "the other org database intact"
    );
}

#[test]
fn isolation_between_orgs_in_a_global_sweep() {
    let scenario = Scenario::new();
    let c = scenario.connection();
    let ok = seed(&c, "ok", "{}", 40);
    let bad = seed(&c, "bad", r#"{"retention":{"days":-5}}"#, 40);
    let before_bad = snapshot(&c, &bad, ORG_TABLES);

    let report = run_all(&scenario.warehouse(), &options_for(30, false)).expect("global sweep");

    let ok_report = report.orgs.iter().find(|r| r.org_id == ok).expect("ok org");
    let bad_report = report
        .orgs
        .iter()
        .find(|r| r.org_id == bad)
        .expect("bad org");
    assert_eq!(ok_report.situation, Situation::Swept);
    assert_eq!(database_of(ok_report).messages, 3);
    assert_eq!(bad_report.situation, Situation::Failed);
    assert!(
        bad_report
            .reason
            .as_deref()
            .unwrap_or("")
            .contains("Nothing was deleted"),
        "{:?}",
        bad_report.reason
    );
    assert_eq!(
        snapshot(&c, &bad, ORG_TABLES),
        before_bad,
        "an org with an invalid config is not touched"
    );
    assert_eq!(count_rows(&c, "messages", &ok), 2, "the good org was swept");
}

#[test]
fn unknown_org_id_deletes_nothing() {
    let scenario = Scenario::new();
    let c = scenario.connection();
    let org = seed(&c, "exists", "{}", 40);
    let before = snapshot(&c, &org, ORG_TABLES);

    let error = run_org(
        &scenario.warehouse(),
        OrgId::generate(),
        &options_for(30, false),
    )
    .expect_err("a nonexistent org has to fail");

    assert!(matches!(error, RetentionError::OrgNotFound(_)), "{error:?}");
    assert_eq!(snapshot(&c, &org, ORG_TABLES), before);
}

#[test]
fn pending_items_are_never_deleted() {
    let scenario = Scenario::new();
    let c = scenario.connection();
    let org = seed(&c, "pending", "{}", 400);
    let agent_id = insert_agent(&c, &org);
    let conversation_id = insert_conversation(&c, &org, &agent_id, NOW_MS - 400 * DAY_MS);
    let t_running = insert_turn(
        &c,
        &org,
        &conversation_id,
        &agent_id,
        "running",
        NOW_MS - 400 * DAY_MS,
        None,
    );
    insert_output(
        &c,
        &org,
        &conversation_id,
        &t_running,
        "sending",
        NOW_MS - 400 * DAY_MS,
        None,
    );
    insert_input(&c, &org, NOW_MS - 400 * DAY_MS, None);
    let t_failed = insert_turn(
        &c,
        &org,
        &conversation_id,
        &agent_id,
        "failed",
        NOW_MS - 400 * DAY_MS,
        Some(NOW_MS - 400 * DAY_MS),
    );
    insert_output(
        &c,
        &org,
        &conversation_id,
        &t_failed,
        "failed",
        NOW_MS - 400 * DAY_MS,
        None,
    );
    let not_sent = |c: &Connection| -> i64 {
        c.query_row(
            "SELECT COUNT(*) FROM outbox WHERE org_id = ?1 AND state <> 'sent'",
            params![org],
            |row| row.get(0),
        )
        .expect("unsent outputs")
    };
    let unprocessed = |c: &Connection| -> i64 {
        c.query_row(
            "SELECT COUNT(*) FROM inbox WHERE org_id = ?1 AND processed_at IS NULL",
            params![org],
            |row| row.get(0),
        )
        .expect("unprocessed inputs")
    };
    let running = |c: &Connection| -> i64 {
        c.query_row(
            "SELECT COUNT(*) FROM turns WHERE org_id = ?1 AND state = 'running'",
            params![org],
            |row| row.get(0),
        )
        .expect("running turns")
    };
    let before = (not_sent(&c), unprocessed(&c), running(&c));
    assert_eq!(before, (4, 2, 2), "starting scenario");

    run_org(&scenario.warehouse(), org_id(&org), &options_for(1, false)).expect("sweep");

    let after = (not_sent(&c), unprocessed(&c), running(&c));
    assert_eq!(
        after, before,
        "pending outputs, inputs and running turns stay"
    );
}

#[test]
fn audit_matches_what_was_deleted() {
    let scenario = Scenario::new();
    let c = scenario.connection();
    let org = seed(&c, "audited", "{}", 40);
    let folder = scenario.org_folder(&org);
    write_blob_file(&folder, &sha(1), 40 * DAY_MS);

    let report =
        run_org(&scenario.warehouse(), org_id(&org), &options_for(30, false)).expect("sweep");
    let database = database_of(&report);

    let audit = audit_entries(&c, &org);
    assert_eq!(audit.len(), 1, "one row per swept org");
    let detail = &audit[0];
    assert_eq!(detail["simulacao"], false);
    assert_eq!(detail["mensagens"], database.messages);
    assert_eq!(detail["attachments"], database.attachments);
    assert_eq!(detail["turnos"], database.turns);
    assert_eq!(detail["inbox"], database.inbox);
    assert_eq!(detail["outbox"], database.outbox);
    assert_eq!(detail["conversas"], database.conversations);
    assert_eq!(detail["arquivos_apagados"], report.deleted_files);
    assert_eq!(detail["arquivos_sem_dono"], report.orphan_files.len());
}

const FLOW_TABLES: &[&str] = &[
    "flows",
    "flow_revisions",
    "agent_flows",
    "flow_executions",
    "flow_execution_steps",
    "case_events",
    "flow_effects",
];

#[test]
fn case_execution_step_event_and_effect_survive_the_sweep() {
    let scenario = Scenario::new();
    let c = scenario.connection();
    let org_text = org(&c, "flows-module", "{}");
    let org = org_id(&org_text);
    let agent: AgentId = insert_agent(&c, &org_text).parse().expect("agent id");

    let conversation = scenario
        .store
        .conversations()
        .create(
            org,
            NewConversation {
                agent_id: agent,
                integration_id: None,
                channel: "cli".to_owned(),
                external_peer: Some("fictional-customer".to_owned()),
                target_department: None,
            },
        )
        .expect("conversation with a Case");
    c.execute(
        "UPDATE conversations SET created_at = ?1, updated_at = ?1 WHERE org_id = ?2 AND id = ?3",
        params![NOW_MS - 400 * DAY_MS, org_text, conversation.id.to_string()],
    )
    .expect("age the conversation");

    let flow = scenario
        .store
        .flows()
        .create(
            org,
            NewFlow {
                slug: "schedule_visit".to_owned(),
                name: "Schedule visit".to_owned(),
                description: String::new(),
                draft_source: "flow()".to_owned(),
            },
        )
        .expect("flow");
    let revision = scenario
        .store
        .revisions()
        .publish_revision(
            org,
            flow.id,
            RevisionPublication {
                expected: flow.version,
                source: "flow()".to_owned(),
                definition_json: "{}".to_owned(),
                schema_version: Some(1),
                resolutions_json: "{}".to_owned(),
                actor_kind: "cli".to_owned(),
                actor_id: None,
            },
        )
        .expect("published revision");
    scenario
        .store
        .flows()
        .release(org, agent, flow.id)
        .expect("release the flow to the agent");
    let case = scenario
        .store
        .cases()
        .by_conversation(org, conversation.id)
        .expect("query")
        .expect("the conversation has a Case");
    scenario
        .store
        .executions()
        .start_execution(
            org,
            ExecutionStart {
                case: case.id,
                flow: flow.id,
                revision: revision.id,
                actor: EventActor::Agent,
                actor_ref: Some("fictional-agent"),
                jev_decision: None,
                initial_state: ExecutionState {
                    status: ExecutionStatus::Active,
                    current_node: "collection".to_owned(),
                    data_json: "{}".to_owned(),
                    acting_actors: Vec::new(),
                    result: None,
                    reason: None,
                },
                inbound_effects: vec![TransitionEffect {
                    key: "inbound/0".to_owned(),
                    kind: "message_to_customer".to_owned(),
                    payload_json: "{\"text\":\"hello\"}".to_owned(),
                }],
                idempotency_key: None,
            },
        )
        .expect("start the execution");

    let before = snapshot(&c, &org_text, FLOW_TABLES);
    assert_eq!(before["flow_executions"].len(), 1);
    assert_eq!(before["flow_execution_steps"].len(), 1);
    assert_eq!(before["flow_effects"].len(), 1);
    assert!(before["case_events"].len() >= 2, "opened + flow started");

    let simulation =
        run_org(&scenario.warehouse(), org, &options_for(30, true)).expect("simulation");
    assert_eq!(simulation.situation, Situation::Swept);
    assert_eq!(
        database_of(&simulation).conversations,
        1,
        "the empty conversation would go"
    );
    assert_eq!(
        snapshot(&c, &org_text, FLOW_TABLES),
        before,
        "the simulation deletes nothing from the module"
    );
    assert_eq!(
        count_rows(&c, "conversations", &org_text),
        1,
        "the simulation does not delete the conversation"
    );

    let real = run_org(&scenario.warehouse(), org, &options_for(30, false)).expect("sweep");
    assert_eq!(database_of(&real).conversations, 1);
    assert_eq!(count_rows(&c, "conversations", &org_text), 0);
    assert_eq!(
        snapshot(&c, &org_text, FLOW_TABLES),
        before,
        "Case, execution, step, event and effect cannot lose a row"
    );

    assert_eq!(count_rows(&c, "cases", &org_text), 1);
    let (situation, conversation_of_case): (String, Option<String>) = c
        .query_row(
            "SELECT status, conversation_id FROM cases WHERE org_id = ?1",
            params![org_text],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("Case after the sweep");
    assert_eq!(
        situation, "open",
        "the attendance Case does not close on its own"
    );
    assert_eq!(
        conversation_of_case, None,
        "a deleted conversation leaves the Case with a null link"
    );
    assert_eq!(count_rows(&c, "flow_executions", &org_text), 1);
    assert_eq!(count_rows(&c, "flow_execution_steps", &org_text), 1);
    assert_eq!(count_rows(&c, "flow_effects", &org_text), 1);
    assert_eq!(count_rows(&c, "flow_revisions", &org_text), 1);
    assert_eq!(count_rows(&c, "flows", &org_text), 1);
}
