use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

use serde_json::Value;

struct Scenario {
    dir: PathBuf,
}

impl Scenario {
    fn new(label: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("poph-cli-retencao-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("dados")).expect("cria a pasta de dados");
        Self { dir }
    }

    fn data(&self) -> PathBuf {
        self.dir.join("dados")
    }

    fn poph(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_poph"))
            .args(args)
            .current_dir(&self.dir)
            .env_clear()
            .env("POPH_DATA_DIRECTORY", self.data())
            .output()
            .expect("executa o poph")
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
            .expect("id da org")
            .to_owned()
    }

    fn configure(&self, slug: &str, config: &str) {
        let output = self.poph(&[
            "--offline",
            "org",
            "update",
            "--if-match",
            "1",
            slug,
            "--config-json",
            config,
        ]);
        assert_eq!(exit_code(&output), 0, "{}", text(&output.stderr));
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

#[test]
fn dry_run_json_has_stable_shape_and_deletes_nothing() {
    let scenario = Scenario::new("dry-json");
    scenario.create_org("clinica-norte");

    let output = scenario.poph(&["retention", "run", "--dry-run", "--json"]);

    assert_eq!(exit_code(&output), 0, "{}", text(&output.stderr));
    let value = json(&output);
    assert_eq!(value["report_version"], 1);
    assert_eq!(value["simulation"], true);
    let orgs = value["orgs"].as_array().expect("lista de orgs");
    assert_eq!(orgs.len(), 1);
    assert_eq!(orgs[0]["slug"], "clinica-norte");
    assert_eq!(orgs[0]["situation"], "swept");
    assert_eq!(orgs[0]["days"], 30, "instance default");
    assert_eq!(orgs[0]["database"]["messages"], 0);
    assert!(
        orgs[0]["database"]["conversation_ids"]
            .as_array()
            .expect("lista")
            .is_empty()
    );
}

#[test]
fn run_without_orgs_exits_zero_and_warns() {
    let scenario = Scenario::new("without-orgs");

    let output = scenario.poph(&["retention", "run"]);

    assert_eq!(exit_code(&output), 0, "{}", text(&output.stderr));
    assert!(text(&output.stdout).contains("No org to sweep"));
}

#[test]
fn org_with_invalid_config_exits_one_and_says_nothing_was_deleted() {
    let scenario = Scenario::new("config-invalida");
    scenario.create_org("ruim");
    scenario.configure("ruim", r#"{"retention":{"days":-3}}"#);

    let output = scenario.poph(&["retention", "run"]);

    assert_eq!(
        exit_code(&output),
        1,
        "a configuration error must exit with 1"
    );
    let output_text = text(&output.stdout);
    assert!(output_text.contains("Org ruim: erro"), "{output_text}");
    assert!(output_text.contains("Nothing was deleted"), "{output_text}");
}

#[test]
fn missing_org_exits_one_with_clear_message() {
    let scenario = Scenario::new("inexistente");
    scenario.create_org("existe");

    let output = scenario.poph(&["--org", "nao-existe", "retention", "run"]);

    assert_eq!(exit_code(&output), 1);
    assert!(
        text(&output.stderr).contains("no org with slug `nao-existe`"),
        "{}",
        text(&output.stderr)
    );
}

#[test]
fn show_reports_default_and_org_zero_retention() {
    let scenario = Scenario::new("show");
    scenario.create_org("keep-all");
    scenario.create_org("padrao");
    scenario.configure("keep-all", r#"{"retention":{"days":0}}"#);

    let output = scenario.poph(&["retention", "show"]);

    assert_eq!(exit_code(&output), 0, "{}", text(&output.stderr));
    let output_text = text(&output.stdout);
    assert!(
        output_text.contains("Org keep-all: never delete (set in the org)"),
        "{output_text}"
    );
    assert!(
        output_text.contains("Org padrao: 30 days (instance default)"),
        "{output_text}"
    );
}

#[test]
fn show_json_with_invalid_org_exits_one() {
    let scenario = Scenario::new("show-json");
    scenario.create_org("ruim");
    scenario.configure("ruim", r#"{"retention":{"days":"trinta"}}"#);

    let output = scenario.poph(&["retention", "show", "--json"]);

    assert_eq!(exit_code(&output), 1);
    let value = json(&output);
    assert_eq!(value["report_version"], 1);
    assert_eq!(value["default_days"], 30);
    assert_eq!(value["orgs"][0]["slug"], "ruim");
    assert!(value["orgs"][0]["days"].is_null());
    assert!(
        value["orgs"][0]["error"]
            .as_str()
            .expect("mensagem de erro")
            .contains("Nothing was deleted")
    );
}

const MODULE_TABLES: &[&str] = &[
    "flows",
    "flow_revisions",
    "agent_flows",
    "flow_executions",
    "flow_execution_steps",
    "case_events",
    "flow_effects",
    "cases",
];

const DAY_MS: i64 = 86_400_000;

fn now_ms() -> i64 {
    let since = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock after 1970");
    i64::try_from(since.as_millis()).expect("instante em ms")
}

fn snapshot(connection: &rusqlite::Connection, tables: &[&str]) -> Vec<(String, Vec<String>)> {
    let mut snapshot_rows = Vec::new();
    for table in tables {
        let mut query = connection
            .prepare(&format!("SELECT * FROM {table} ORDER BY rowid"))
            .expect("consulta da foto");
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
            .expect("linhas da foto")
            .collect::<Result<Vec<_>, _>>()
            .expect("leitura da foto");
        snapshot_rows.push(((*table).to_owned(), rows));
    }
    snapshot_rows
}

fn connection(data: &std::path::Path) -> rusqlite::Connection {
    let connection = rusqlite::Connection::open(data.join("harness.db")).expect("abre o banco");
    connection
        .execute_batch("PRAGMA foreign_keys = ON;")
        .expect("chaves estrangeiras");
    connection
}

#[test]
fn run_keeps_case_execution_step_event_and_effect() {
    use poph_store::{
        ExecutionStart, ExecutionState, NewConversation, NewFlow, RevisionPublication, Store,
        TransitionEffect,
    };
    use poph_types::{EventActor, ExecutionStatus};

    let scenario = Scenario::new("cases");
    let slug = "clinica-fichas";
    scenario.create_org(slug);
    let data = scenario.data();

    {
        let store = Store::open_at(&data.join("harness.db"), &data.join("rag.db"))
            .expect("abre o banco do teste");
        let org = store
            .orgs()
            .by_slug(slug)
            .expect("org created by the CLI")
            .id;
        let agent = store
            .agents()
            .create(
                org,
                poph_store::NewAgent {
                    name: "Fictional agent".to_owned(),
                    slug: "agente-ficticio".to_owned(),
                    ..poph_store::NewAgent::default()
                },
            )
            .expect("agente");
        let flow = store
            .flows()
            .create(
                org,
                NewFlow {
                    slug: "schedule_visit".to_owned(),
                    name: "Schedule a visit".to_owned(),
                    description: String::new(),
                    draft_source: "flow()".to_owned(),
                },
            )
            .expect("fluxo");
        let revision = store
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
            .expect("revision");
        store
            .flows()
            .release(org, agent.id, flow.id)
            .expect("libera o fluxo");
        let conversation = store
            .conversations()
            .create(
                org,
                NewConversation {
                    agent_id: agent.id,
                    integration_id: None,
                    channel: "cli".to_owned(),
                    external_peer: Some("cliente-ficticio".to_owned()),
                    target_department: None,
                },
            )
            .expect("conversation with a Case");
        let case = store
            .cases()
            .by_conversation(org, conversation.id)
            .expect("consulta")
            .expect("a conversa tem Ficha");
        store
            .executions()
            .start_execution(
                org,
                ExecutionStart {
                    case: case.id,
                    flow: flow.id,
                    revision: revision.id,
                    actor: EventActor::Agent,
                    actor_ref: Some("agente-ficticio"),
                    jev_decision: None,
                    initial_state: ExecutionState {
                        status: ExecutionStatus::Active,
                        current_node: "collect".to_owned(),
                        data_json: "{}".to_owned(),
                        acting_actors: Vec::new(),
                        result: None,
                        reason: None,
                    },
                    inbound_effects: vec![TransitionEffect {
                        key: "entrada/0".to_owned(),
                        kind: "message_to_customer".to_owned(),
                        payload_json: "{\"text\":\"hello\"}".to_owned(),
                    }],
                    idempotency_key: None,
                },
            )
            .expect("opens the execution");
        let connection = connection(&data);
        connection
            .execute(
                "UPDATE conversations SET created_at = ?1, updated_at = ?1",
                rusqlite::params![now_ms() - 400 * DAY_MS],
            )
            .expect("envelhece a conversa");
    }

    let before = {
        let connection = connection(&data);
        snapshot(&connection, MODULE_TABLES)
    };

    let simulation = scenario.poph(&["--org", slug, "retention", "run", "--dry-run", "--json"]);
    assert_eq!(exit_code(&simulation), 0, "{}", text(&simulation.stderr));
    assert_eq!(json(&simulation)["orgs"][0]["database"]["conversations"], 1);
    {
        let connection = connection(&data);
        assert_eq!(
            snapshot(&connection, MODULE_TABLES),
            before,
            "the simulation cannot touch the Flows and Cases module"
        );
        let conversations: i64 = connection
            .query_row("SELECT COUNT(*) FROM conversations", [], |row| row.get(0))
            .expect("conta conversas");
        assert_eq!(
            conversations, 1,
            "the simulation does not delete the conversation"
        );
    }

    let real = scenario.poph(&["--org", slug, "retention", "run", "--json"]);
    assert_eq!(exit_code(&real), 0, "{}", text(&real.stderr));
    assert_eq!(json(&real)["orgs"][0]["database"]["conversations"], 1);
    {
        let connection = connection(&data);
        let conversations: i64 = connection
            .query_row("SELECT COUNT(*) FROM conversations", [], |row| row.get(0))
            .expect("conta conversas");
        assert_eq!(conversations, 0, "a conversa vazia e antiga sai");
        let (situation, conversation): (String, Option<String>) = connection
            .query_row("SELECT status, conversation_id FROM cases", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .expect("Ficha depois da varredura");
        assert_eq!(situation, "open");
        assert_eq!(conversation, None, "the Case survives without the link");
        let without_link: Vec<(String, Vec<String>)> = snapshot(&connection, MODULE_TABLES)
            .into_iter()
            .filter(|(table, _)| table != "cases")
            .collect();
        assert_eq!(
            without_link,
            before
                .into_iter()
                .filter(|(table, _)| table != "cases")
                .collect::<Vec<_>>(),
            "Case, execution, step, event and effect cannot lose a row"
        );
    }
}
