use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

use serde_json::Value;

const MINUTE_MS: i64 = 60_000;

struct Scenario {
    dir: PathBuf,
}

impl Scenario {
    fn new(label: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("poph-auto-close-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("data")).expect("creates the data folder");
        Self { dir }
    }

    fn data(&self) -> PathBuf {
        self.dir.join("data")
    }

    fn poph(&self, args: &[&str]) -> Output {
        self.poph_with_env(args, &[])
    }

    fn poph_with_env(&self, args: &[&str], carries: &[(&str, &str)]) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_poph"));
        command
            .args(args)
            .current_dir(&self.dir)
            .env_clear()
            .env("POPH_DATA_DIRECTORY", self.data());
        for (key, value) in carries {
            command.env(key, value);
        }
        command.output().expect("runs poph")
    }

    fn create_org(&self, slug: &str) -> String {
        let output = self.poph(&[
            "--offline",
            "org",
            "create",
            "--name",
            &format!("Org {slug}"),
            "--slug",
            slug,
            "--json",
        ]);
        assert_eq!(exit_code(&output), 0, "{}", text(&output.stderr));
        json(&output)["org"]["id"]
            .as_str()
            .expect("org id")
            .to_owned()
    }

    fn write_config(&self, auto_close: &str) -> PathBuf {
        let path = self.dir.join("poph.toml");
        let content = format!(
            "[data]\ndirectory = {:?}\n\n[auto_close]\n{auto_close}",
            self.data().display().to_string()
        );
        fs::write(&path, content).expect("writes the config file");
        path
    }

    fn seed_conversation(
        &self,
        slug: &str,
        peer: &str,
        channel: &str,
        customer_at: i64,
        reply_at: Option<i64>,
        status: Option<&str>,
    ) -> String {
        use poph_store::{NewConversation, Store};

        let store = Store::open_at(&self.data().join("harness.db"), &self.data().join("rag.db"))
            .expect("opens the store");
        let org = store.orgs().by_slug(slug).expect("org from the CLI").id;
        let agent = store
            .agents()
            .create(
                org,
                poph_store::NewAgent {
                    name: "Fictional agent".to_owned(),
                    slug: format!("agent-{peer}"),
                    ..poph_store::NewAgent::default()
                },
            )
            .expect("creates the agent");
        let conversation = store
            .conversations()
            .create(
                org,
                NewConversation {
                    agent_id: agent.id,
                    integration_id: None,
                    channel: channel.to_owned(),
                    external_peer: Some(peer.to_owned()),
                    target_department: None,
                },
            )
            .expect("creates the conversation");
        let connection = connection(&self.data());
        let insert = "INSERT INTO messages (id, org_id, conversation_id, direction, role, text,
                                   attachments_json, external_id, turn_id, created_at, origin,
                                   author_name)
             VALUES (?1, ?2, ?3, ?4, ?5, 'hello', '[]', NULL, NULL, ?6, ?7, NULL)";
        connection
            .execute(
                insert,
                rusqlite::params![
                    uuid::Uuid::now_v7().to_string(),
                    org.to_string(),
                    conversation.id.to_string(),
                    "in",
                    "user",
                    customer_at,
                    "agent",
                ],
            )
            .expect("inserts the customer message");
        if let Some(reply_at) = reply_at {
            connection
                .execute(
                    insert,
                    rusqlite::params![
                        uuid::Uuid::now_v7().to_string(),
                        org.to_string(),
                        conversation.id.to_string(),
                        "out",
                        "assistant",
                        reply_at,
                        "agent",
                    ],
                )
                .expect("inserts the agent reply");
        }
        if let Some(status) = status {
            connection
                .execute(
                    "UPDATE conversations SET status = ?1 WHERE id = ?2",
                    rusqlite::params![status, conversation.id.to_string()],
                )
                .expect("sets the conversation status");
        }
        conversation.id.to_string()
    }

    fn seed_eligible(
        &self,
        slug: &str,
        peer: &str,
        age_minutes: i64,
        status: Option<&str>,
    ) -> String {
        let customer_at = now_ms() - age_minutes * MINUTE_MS - MINUTE_MS / 2;
        let reply_at = customer_at + 10 * MINUTE_MS;
        self.seed_conversation(slug, peer, "whatsapp", customer_at, Some(reply_at), status)
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn exit_code(output: &Output) -> i32 {
    output.status.code().unwrap_or(-1)
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn json(output: &Output) -> Value {
    serde_json::from_str(&text(&output.stdout))
        .unwrap_or_else(|error| panic!("output is not JSON ({error}): {}", text(&output.stdout)))
}

fn now_ms() -> i64 {
    let since = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock after 1970");
    i64::try_from(since.as_millis()).expect("instant in ms")
}

fn connection(data: &std::path::Path) -> rusqlite::Connection {
    let connection =
        rusqlite::Connection::open(data.join("harness.db")).expect("opens the database");
    connection
        .execute_batch("PRAGMA foreign_keys = ON;")
        .expect("foreign keys on");
    connection
}

fn snapshot(data: &std::path::Path) -> Vec<(String, Vec<String>)> {
    let connection = connection(data);
    let mut tables = Vec::new();
    for table in ["conversations", "audit_log", "org_events"] {
        let mut query = connection
            .prepare(&format!("SELECT * FROM {table} ORDER BY rowid"))
            .expect("prepares the snapshot query");
        let columns = query.column_count();
        let rows = query
            .query_map([], |row| {
                let mut parts = Vec::with_capacity(columns);
                for i in 0..columns {
                    let value: rusqlite::types::Value = row.get(i)?;
                    parts.push(format!("{value:?}"));
                }
                Ok(parts.join("|"))
            })
            .expect("reads the snapshot")
            .collect::<Result<Vec<_>, _>>()
            .expect("collects the snapshot");
        tables.push((table.to_owned(), rows));
    }
    tables
}

fn data_version(data: &std::path::Path) -> i64 {
    let connection = connection(data);
    connection
        .query_row("PRAGMA data_version", [], |row| row.get(0))
        .expect("reads the data version")
}

fn item_ids(value: &Value) -> Vec<String> {
    value["orgs"]
        .as_array()
        .expect("org list")
        .iter()
        .flat_map(|org| {
            org["items"]
                .as_array()
                .expect("item list")
                .iter()
                .map(|item| item["id"].as_str().expect("item id").to_owned())
                .collect::<Vec<String>>()
        })
        .collect()
}

#[test]
fn auto_close_preview_lists_the_same_ids_as_candidates_and_writes_nothing() {
    use poph_store::Store;

    let scenario = Scenario::new("same-ids");
    scenario.create_org("north-clinic");
    let open_id = scenario.seed_eligible("north-clinic", "peer-open", 180, None);
    let transferred_id =
        scenario.seed_eligible("north-clinic", "peer-moved", 200, Some("transferred"));
    let recent_customer = now_ms() - 10 * MINUTE_MS;
    let recent_id = scenario.seed_conversation(
        "north-clinic",
        "peer-recent",
        "whatsapp",
        recent_customer,
        None,
        None,
    );

    let expected_ids = {
        let store = Store::open_at(
            &scenario.data().join("harness.db"),
            &scenario.data().join("rag.db"),
        )
        .expect("opens the store");
        let org = store
            .orgs()
            .by_slug("north-clinic")
            .expect("org from the CLI")
            .id;
        let cutoff = now_ms() - 60 * MINUTE_MS;
        store
            .auto_close()
            .candidates(org, cutoff, &["whatsapp".to_owned()], 500)
            .expect("lists candidates")
            .into_iter()
            .map(|candidate| candidate.id.to_string())
            .collect::<Vec<String>>()
    };
    assert_eq!(
        expected_ids.len(),
        2,
        "the seeded fixture has two candidates"
    );

    let before_rows = snapshot(&scenario.data());
    let before_version = data_version(&scenario.data());

    let output = scenario.poph(&["auto-close", "preview", "--json"]);

    assert_eq!(exit_code(&output), 0, "{}", text(&output.stderr));
    let value = json(&output);
    assert_eq!(value["report_version"], 1);
    assert_eq!(value["total"], 2);
    assert_eq!(value["capped"], false);
    let mut preview_ids = item_ids(&value);
    preview_ids.sort();
    let mut sorted_expected = expected_ids.clone();
    sorted_expected.sort();
    assert_eq!(preview_ids, sorted_expected);
    assert!(
        !preview_ids.contains(&recent_id),
        "a recent customer stays out"
    );
    let org = &value["orgs"][0];
    assert_eq!(org["slug"], "north-clinic");
    assert_eq!(org["count"], 2);
    for item in org["items"].as_array().expect("items") {
        assert_eq!(item["channel"], "whatsapp");
        let mut keys: Vec<&str> = item
            .as_object()
            .expect("item object")
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            ["channel", "id", "last_customer_age_minutes", "status"]
        );
        if item["id"] == open_id.as_str() {
            assert_eq!(item["status"], "open");
            assert_eq!(item["last_customer_age_minutes"], 180);
        }
        if item["id"] == transferred_id.as_str() {
            assert_eq!(item["status"], "transferred");
            assert_eq!(item["last_customer_age_minutes"], 200);
        }
    }

    assert_eq!(
        data_version(&scenario.data()),
        before_version,
        "the preview must not change the database"
    );
    assert_eq!(
        snapshot(&scenario.data()),
        before_rows,
        "conversations, audit_log and org_events stay unchanged"
    );
}

#[test]
fn auto_close_preview_respects_max_per_cycle_from_the_config_file() {
    let scenario = Scenario::new("cap");
    scenario.create_org("south-clinic");
    scenario.seed_eligible("south-clinic", "peer-newer", 180, None);
    let oldest_id = scenario.seed_eligible("south-clinic", "peer-oldest", 200, None);
    let config = scenario.write_config("inactivity_minutes = 60\nmax_per_cycle = 1\n");

    let output = scenario.poph(&[
        "--config",
        config.to_str().expect("config path"),
        "auto-close",
        "preview",
        "--json",
    ]);

    assert_eq!(exit_code(&output), 0, "{}", text(&output.stderr));
    let value = json(&output);
    let mut top: Vec<&str> = value
        .as_object()
        .expect("report object")
        .keys()
        .map(String::as_str)
        .collect();
    top.sort_unstable();
    assert_eq!(
        top,
        [
            "capped",
            "config",
            "cutoff_ms",
            "orgs",
            "report_version",
            "total"
        ]
    );
    assert_eq!(value["config"]["enabled"], false);
    assert_eq!(value["config"]["interval_minutes"], 20);
    assert_eq!(value["config"]["inactivity_minutes"], 60);
    assert_eq!(value["config"]["max_per_cycle"], 1);
    assert_eq!(value["config"]["channels"], serde_json::json!(["whatsapp"]));
    assert_eq!(value["total"], 1);
    assert_eq!(value["capped"], true);
    let org = &value["orgs"][0];
    assert_eq!(org["count"], 1);
    assert_eq!(org["items"][0]["id"], oldest_id.as_str());
    assert_eq!(org["items"][0]["last_customer_age_minutes"], 200);
}

#[test]
fn auto_close_preview_uses_environment_overrides_over_the_config_file() {
    let scenario = Scenario::new("env-override");
    scenario.create_org("east-clinic");
    scenario.seed_eligible("east-clinic", "peer-mid", 75, None);
    let config = scenario.write_config("inactivity_minutes = 60\n");

    let output = scenario.poph_with_env(
        &[
            "--config",
            config.to_str().expect("config path"),
            "auto-close",
            "preview",
            "--json",
        ],
        &[
            ("POPH_AUTO_CLOSE_ENABLED", "true"),
            ("POPH_AUTO_CLOSE_INACTIVITY_MINUTES", "90"),
        ],
    );

    assert_eq!(exit_code(&output), 0, "{}", text(&output.stderr));
    let value = json(&output);
    assert_eq!(value["config"]["enabled"], true);
    assert_eq!(value["config"]["inactivity_minutes"], 90);
    assert_eq!(
        value["total"], 0,
        "75 minutes is inside the 90 minute window"
    );
    assert_eq!(value["orgs"][0]["count"], 0);
}

#[test]
fn auto_close_preview_with_one_org_shows_only_that_org_in_text() {
    let scenario = Scenario::new("one-org");
    scenario.create_org("first-clinic");
    scenario.create_org("second-clinic");
    scenario.seed_eligible("first-clinic", "peer-first", 180, None);
    let second_id = scenario.seed_eligible("second-clinic", "peer-second", 180, None);

    let output = scenario.poph(&["--org", "second-clinic", "auto-close", "preview"]);

    assert_eq!(exit_code(&output), 0, "{}", text(&output.stderr));
    let shown = text(&output.stdout);
    assert!(shown.contains("nothing will be closed"), "{shown}");
    assert!(shown.contains("enabled=false"), "{shown}");
    assert!(shown.contains("inactivity_minutes=60"), "{shown}");
    assert!(
        shown.contains("Org second-clinic: 1 would be closed now"),
        "{shown}"
    );
    assert!(shown.contains(&second_id), "{shown}");
    assert!(!shown.contains("first-clinic"), "{shown}");
    assert!(shown.contains("Total: 1 would be closed now."), "{shown}");
}

#[test]
fn auto_close_preview_unknown_org_exits_one_with_a_clear_error() {
    let scenario = Scenario::new("unknown-org");
    scenario.create_org("known-clinic");

    let output = scenario.poph(&["--org", "missing-clinic", "auto-close", "preview", "--json"]);

    assert_eq!(exit_code(&output), 1);
    assert!(
        text(&output.stderr).contains("no org with slug `missing-clinic`"),
        "{}",
        text(&output.stderr)
    );
}
