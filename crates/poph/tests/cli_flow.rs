use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

use poph_store::{NewRecord, Store};
use poph_types::{AgentId, FlowId, OrgId};
use serde_json::Value;

const SCRIPT_V1: &str = r#"flow(
    id = "agendar_visita",
    name = "Schedule visit",
    description = "Schedules a technical visit at the client address.",
    start = "coleta",
    trigger = trigger(
        when = "The client wants to schedule, reschedule or cancel a technical visit.",
        not_when = "They only want to know the price or deadline, without asking for a visit.",
        examples = ["I wanted to schedule a visit", "can you come here tomorrow?"],
    ),
)

step(
    id = "coleta",
    name = "Collect data",
    instruction = "Ask for the address and the preferred period. One question at a time.",
    fields = [
        field("endereco", "Full address", kind = "texto", required = True),
        field("periodo", "Period", kind = "opcao", options = ["morning", "afternoon"], required = True),
    ],
    actions = [
        action("confirmar", "Complete data", requires = ["endereco", "periodo"], goes_to = "confirmacao"),
        action("desistir", "Client gave up", goes_to = end("desistencia", result = "Client gave up")),
    ],
)

step(
    id = "confirmacao",
    name = "Confirm visit",
    instruction = "Repeat the agreed address and period and ask the client to confirm.",
    actions = [
        action("ok", "Visit arranged", goes_to = end("concluida", result = "Visit scheduled")),
    ],
)
"#;

const SCRIPT_V2: &str = r#"flow(id = "agendar_visita", name = "Schedule visit", description = "Schedules a technical visit at the client address.", start = "coleta", trigger = trigger(when = "The client wants to schedule, reschedule or cancel a technical visit.", not_when = "They only want to know the price or deadline, without asking for a visit.", examples = ["I wanted to schedule a visit", "can you come here tomorrow?"]))

step(id = "coleta", name = "Collect data", instruction = "Ask for the address and the preferred period. One question at a time.", fields = [field("endereco", "Full address", kind = "texto", required = True), field("periodo", "Period", kind = "opcao", options = ["morning", "afternoon"], required = True)], actions = [action("confirmar", "Complete data", requires = ["endereco", "periodo"], goes_to = "confirmacao"), action("desistir", "Client gave up", goes_to = end("desistencia", result = "Client gave up"))])

step(id = "confirmacao", name = "Confirm visit", instruction = "Confirm the time and address with the client before closing.", actions = [action("ok", "Visit arranged", goes_to = end("concluida", result = "Visit scheduled"))])
"#;

const BROKEN_SCRIPT: &str = "flow(\n    id = \"quebrado\",\n    name = ,\n)\n";

struct Scenario {
    dir: PathBuf,
}

impl Scenario {
    fn new(label: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("poph-cli-flow-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("dados")).expect("cria a pasta de dados");
        Self { dir }
    }

    fn dados(&self) -> PathBuf {
        self.dir.join("dados")
    }

    fn poph(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_poph"))
            .args(args)
            .current_dir(&self.dir)
            .env_clear()
            .env("POPH_DATA_DIRECTORY", self.dados())
            .output()
            .expect("executa o poph")
    }

    fn write_file(&self, nome: &str, content: &str) -> PathBuf {
        let path = self.dir.join(nome);
        fs::write(&path, content).expect("grava o arquivo do teste");
        path
    }

    fn create_org(&self, slug: &str) -> String {
        let saida = self.poph(&[
            "--offline",
            "org",
            "create",
            "--name",
            &format!("Org {slug}"),
            "--slug",
            slug,
            "--json",
        ]);
        assert_eq!(exit_code(&saida), 0, "{}", texto(&saida.stderr));
        json(&saida)["org"]["id"]
            .as_str()
            .expect("id da org")
            .to_owned()
    }

    fn create_agent(&self, org: &str, nome: &str) -> String {
        let saida = self.poph(&["--org", org, "agent", "create", "--name", nome, "--json"]);
        assert_eq!(exit_code(&saida), 0, "{}", texto(&saida.stderr));
        json(&saida)["agent"]["id"]
            .as_str()
            .expect("id do agente")
            .to_owned()
    }

    fn store(&self) -> Store {
        Store::open_at(
            &self.dados().join("harness.db"),
            &self.dados().join("rag.db"),
        )
        .expect("abre o banco do teste")
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn exit_code(saida: &Output) -> i32 {
    saida.status.code().unwrap_or(-1)
}

fn texto(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn json(saida: &Output) -> Value {
    serde_json::from_str(&texto(&saida.stdout))
        .unwrap_or_else(|error| panic!("output is not JSON ({error}): {}", texto(&saida.stdout)))
}

fn keys(value: &Value) -> Vec<String> {
    let mut names: Vec<String> = value
        .as_object()
        .expect("objeto JSON")
        .keys()
        .cloned()
        .collect();
    names.sort();
    names
}

fn org_id(org_text: &str) -> OrgId {
    org_text.parse().expect("id de org")
}

fn publish_ok(scenario: &Scenario, org: &str, nome: &str, script: &str) {
    let file = scenario.write_file(nome, script);
    let saida = scenario.poph(&[
        "--org",
        org,
        "flow",
        "publish",
        file.to_str().expect("caminho"),
    ]);
    assert_eq!(exit_code(&saida), 0, "{}", texto(&saida.stderr));
}

#[test]
fn validate_good_script_exits_zero_and_json_has_stable_shape() {
    let scenario = Scenario::new("validar-bom");
    let file = scenario.write_file("bom.fluxo", SCRIPT_V1);
    let path = file.to_str().expect("caminho");

    let first = scenario.poph(&["flow", "validate", path, "--json"]);
    let second = scenario.poph(&["flow", "validate", path, "--json"]);

    assert_eq!(exit_code(&first), 0, "{}", texto(&first.stderr));
    let value = json(&first);
    assert_eq!(value["valid"], true);
    assert_eq!(value["versao_relatorio"], 1);
    assert!(value["ir"].is_object(), "a IR sai no JSON");
    assert_eq!(value["diagnostics"].as_array().expect("lista").len(), 0);
    assert_eq!(
        keys(&value),
        [
            "diagnostics",
            "ir",
            "resolutions",
            "valid",
            "versao_relatorio"
        ]
    );
    assert_eq!(keys(&json(&first)), keys(&json(&second)));
}

#[test]
fn validate_bad_script_exits_one_and_points_at_line_and_column() {
    let scenario = Scenario::new("validar-ruim");
    let file = scenario.write_file("ruim.fluxo", BROKEN_SCRIPT);
    let path = file.to_str().expect("caminho");

    let text_output = scenario.poph(&["flow", "validate", path]);
    assert_eq!(exit_code(&text_output), 1);
    let saida = texto(&text_output.stdout);
    assert!(saida.contains("invalid script"), "{saida}");
    assert!(saida.contains("line 3, column"), "{saida}");

    let as_json = scenario.poph(&["flow", "validate", path, "--json"]);
    assert_eq!(exit_code(&as_json), 1);
    let value = json(&as_json);
    assert_eq!(value["valid"], false);
    let first = &value["diagnostics"][0];
    assert_eq!(first["line"], 3);
    assert!(first["column"].as_u64().is_some(), "coluna presente");
    assert_eq!(first["severity"], "error");
}

#[test]
fn publish_lists_and_shows_the_flow() {
    let scenario = Scenario::new("publicar-listar");
    let org = scenario.create_org("clinica-sul");
    publish_ok(&scenario, &org, "v1.fluxo", SCRIPT_V1);

    let listing = scenario.poph(&["--org", &org, "flow", "list", "--json"]);
    assert_eq!(exit_code(&listing), 0, "{}", texto(&listing.stderr));
    let items = json(&listing)["items"].as_array().expect("itens").clone();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["slug"], "agendar_visita");
    assert_eq!(items[0]["current_revision"], 1);

    let shown = scenario.poph(&["--org", &org, "flow", "show", "agendar_visita", "--json"]);
    assert_eq!(exit_code(&shown), 0, "{}", texto(&shown.stderr));
    let value = json(&shown);
    assert_eq!(value["revision"]["number"], 1);
    assert_eq!(value["draft_source"], SCRIPT_V1);
}

#[test]
fn publish_new_revision_requires_version_and_leaves_revision_1_untouched() {
    let scenario = Scenario::new("revisao-2");
    let org = scenario.create_org("clinica-norte");
    publish_ok(&scenario, &org, "v1.fluxo", SCRIPT_V1);
    let shown = scenario.poph(&["--org", &org, "flow", "show", "agendar_visita", "--json"]);
    let versao = json(&shown)["version"].as_u64().expect("flow version");
    let v2_file = scenario.write_file("v2.fluxo", SCRIPT_V2);
    let v2_path = v2_file.to_str().expect("caminho");

    let without_if_match = scenario.poph(&["--org", &org, "flow", "publish", v2_path]);
    assert_eq!(exit_code(&without_if_match), 1);
    assert!(
        texto(&without_if_match.stderr).contains("--if-match"),
        "{}",
        texto(&without_if_match.stderr)
    );

    let stale = scenario.poph(&[
        "--org",
        &org,
        "flow",
        "publish",
        v2_path,
        "--if-match",
        &(versao + 7).to_string(),
    ]);
    assert_eq!(exit_code(&stale), 1);
    assert!(
        texto(&stale.stderr).contains("does not match"),
        "{}",
        texto(&stale.stderr)
    );

    let right = scenario.poph(&[
        "--org",
        &org,
        "flow",
        "publish",
        v2_path,
        "--if-match",
        &versao.to_string(),
    ]);
    assert_eq!(exit_code(&right), 0, "{}", texto(&right.stderr));
    assert!(
        texto(&right.stdout).contains("revision 2"),
        "{}",
        texto(&right.stdout)
    );

    let afterwards = scenario.poph(&["--org", &org, "flow", "show", "agendar_visita", "--json"]);
    assert_eq!(json(&afterwards)["draft_source"], SCRIPT_V2);

    let store = scenario.store();
    let fluxo = fluxo_id(&scenario, &org);
    let revision_1 = store
        .revisions()
        .get(org_id(&org), fluxo, 1)
        .expect("revision 1");
    assert_eq!(revision_1.fonte, SCRIPT_V1);
    let revision_2 = store
        .revisions()
        .get(org_id(&org), fluxo, 2)
        .expect("revision 2");
    assert_eq!(revision_2.fonte, SCRIPT_V2);
}

#[test]
fn publish_invalid_script_writes_nothing() {
    let scenario = Scenario::new("publicar-invalido");
    let org = scenario.create_org("clinica-oeste");
    let bad = scenario.write_file("ruim.fluxo", BROKEN_SCRIPT);

    let saida = scenario.poph(&[
        "--org",
        &org,
        "flow",
        "publish",
        bad.to_str().expect("caminho"),
    ]);
    assert_eq!(exit_code(&saida), 1);
    assert!(
        texto(&saida.stderr).contains("nothing was written"),
        "{}",
        texto(&saida.stderr)
    );

    let listing = scenario.poph(&["--org", &org, "flow", "list", "--json"]);
    assert_eq!(json(&listing)["items"].as_array().expect("itens").len(), 0);
}

#[test]
fn format_is_idempotent_and_writes_to_the_same_file() {
    let scenario = Scenario::new("format");
    let file = scenario.write_file("feio.fluxo", SCRIPT_V2);
    let path = file.to_str().expect("caminho");
    assert_ne!(
        fs::read_to_string(&file).expect("reads the file"),
        SCRIPT_V1,
        "the test input must be outside the canonical form"
    );

    let first = scenario.poph(&["flow", "format", path]);
    assert_eq!(exit_code(&first), 0, "{}", texto(&first.stderr));
    let canonical_form = texto(&first.stdout);
    assert!(!canonical_form.is_empty());
    assert_ne!(
        fs::read_to_string(&file).expect("reads the file"),
        canonical_form,
        "formatting without --write cannot touch the file"
    );

    let written = scenario.poph(&["flow", "format", path, "--write"]);
    assert_eq!(exit_code(&written), 0, "{}", texto(&written.stderr));
    assert_eq!(
        fs::read_to_string(&file).expect("reads the file"),
        canonical_form
    );

    let again = scenario.poph(&["flow", "format", path]);
    assert_eq!(texto(&again.stdout), canonical_form);
}

#[test]
fn format_script_that_does_not_compile_exits_one() {
    let scenario = Scenario::new("formatar-ruim");
    let file = scenario.write_file("ruim.fluxo", BROKEN_SCRIPT);
    let before = fs::read_to_string(&file).expect("reads");

    let saida = scenario.poph(&["flow", "format", file.to_str().expect("caminho"), "--write"]);

    assert_eq!(exit_code(&saida), 1);
    assert_eq!(
        fs::read_to_string(&file).expect("reads"),
        before,
        "does not write a bad script"
    );
}

#[test]
fn diff_shows_what_changed_and_the_cases_in_each_revision() {
    let scenario = Scenario::new("diff");
    let org = scenario.create_org("clinica-leste");
    publish_ok(&scenario, &org, "v1.fluxo", SCRIPT_V1);
    let versao = json(&scenario.poph(&["--org", &org, "flow", "show", "agendar_visita", "--json"]))
        ["version"]
        .as_u64()
        .expect("version");
    let v2 = scenario.write_file("v2.fluxo", SCRIPT_V2);
    let published = scenario.poph(&[
        "--org",
        &org,
        "flow",
        "publish",
        v2.to_str().expect("caminho"),
        "--if-match",
        &versao.to_string(),
    ]);
    assert_eq!(exit_code(&published), 0, "{}", texto(&published.stderr));

    let saida = scenario.poph(&["--org", &org, "flow", "diff", "agendar_visita", "--json"]);
    assert_eq!(exit_code(&saida), 0, "{}", texto(&saida.stderr));
    let value = json(&saida);
    assert_eq!(value["from"]["revision"], 1);
    assert_eq!(value["to"]["revision"], 2);
    assert_eq!(value["from"]["active_runs"], 0);
    assert_eq!(value["to"]["active_runs"], 0);
    let changes = value["changes"].as_array().expect("changes");
    assert!(!changes.is_empty(), "the instruction changed");

    let text_mode = scenario.poph(&["--org", &org, "flow", "diff", "agendar_visita"]);
    assert!(texto(&text_mode.stdout).contains("revision 1 → revision 2"));
}

#[test]
fn release_and_withdraw_change_agent_permission() {
    let scenario = Scenario::new("permissao");
    let org = scenario.create_org("clinica-centro");
    publish_ok(&scenario, &org, "v1.fluxo", SCRIPT_V1);
    let agente = scenario.create_agent(&org, "Ana Atendente");

    let release = scenario.poph(&[
        "--org",
        &org,
        "flow",
        "release",
        &agente,
        "--flow",
        "agendar_visita",
    ]);
    assert_eq!(exit_code(&release), 0, "{}", texto(&release.stderr));
    let released = scenario
        .store()
        .flows()
        .list_from_agent(org_id(&org), agente.parse::<AgentId>().expect("id"))
        .expect("lista");
    assert_eq!(released.len(), 1);

    let withdraw = scenario.poph(&[
        "--org",
        &org,
        "flow",
        "withdraw",
        &agente,
        "--flow",
        "agendar_visita",
    ]);
    assert_eq!(exit_code(&withdraw), 0, "{}", texto(&withdraw.stderr));
    let afterwards = scenario
        .store()
        .flows()
        .list_from_agent(org_id(&org), agente.parse::<AgentId>().expect("id"))
        .expect("lista");
    assert!(afterwards.is_empty());

    let missing = scenario.poph(&[
        "--org",
        &org,
        "flow",
        "release",
        "agent-that-does-not-exist",
        "--flow",
        "agendar_visita",
    ]);
    assert_eq!(exit_code(&missing), 1);
    assert!(texto(&missing.stderr).contains("no agent"));
}

#[test]
fn exit_codes_for_usage_and_error() {
    let scenario = Scenario::new("codigos");
    let org = scenario.create_org("clinica-sul-2");

    let without_org = scenario.poph(&["flow", "list"]);
    assert_eq!(exit_code(&without_org), 1);
    assert!(texto(&without_org.stderr).contains("--org"));

    let without_file = scenario.poph(&["flow", "validate", "nao-existe.fluxo"]);
    assert_eq!(exit_code(&without_file), 1);

    let bad_status = scenario.poph(&["--org", &org, "flow", "list", "--status", "ligado"]);
    assert_eq!(exit_code(&bad_status), 1);

    let usage = scenario.poph(&["flow", "delete-all"]);
    assert_eq!(exit_code(&usage), 2);
}

#[test]
fn list_empty_cases_and_show_missing_case() {
    let scenario = Scenario::new("ficha-vazia");
    let org = scenario.create_org("clinica-ficha");

    let listing = scenario.poph(&["--org", &org, "case", "list", "--json"]);
    assert_eq!(exit_code(&listing), 0, "{}", texto(&listing.stderr));
    let value = json(&listing);
    assert_eq!(value["items"].as_array().expect("itens").len(), 0);
    assert_eq!(value["versao_relatorio"], 1);

    let missing = scenario.poph(&[
        "--org",
        &org,
        "case",
        "show",
        &uuid::Uuid::now_v7().to_string(),
    ]);
    assert_eq!(exit_code(&missing), 1);
    assert!(texto(&missing.stderr).contains("no case"));
}

#[test]
fn case_with_filter_and_detail_appear_in_the_cli() {
    let scenario = Scenario::new("ficha-dados");
    let org = scenario.create_org("clinica-ficha-2");
    let agente = scenario.create_agent(&org, "Bia Atendente");
    let ficha = scenario
        .store()
        .cases()
        .create(
            org_id(&org),
            NewRecord {
                conversation_id: None,
                agent_id: agente.parse::<AgentId>().expect("id do agente"),
                canal: "whatsapp".to_owned(),
                peer_externo: Some("cliente-ficticio-cli".to_owned()),
            },
        )
        .expect("cria a Ficha")
        .id;

    let open_cases = scenario.poph(&["--org", &org, "case", "list", "--status", "open", "--json"]);
    assert_eq!(
        json(&open_cases)["items"].as_array().expect("itens").len(),
        1
    );

    let closed_cases = scenario.poph(&[
        "--org", &org, "case", "list", "--status", "closed", "--json",
    ]);
    assert_eq!(
        json(&closed_cases)["items"]
            .as_array()
            .expect("itens")
            .len(),
        0
    );

    let by_agent = scenario.poph(&["--org", &org, "case", "list", "--agent", &agente, "--json"]);
    assert_eq!(exit_code(&by_agent), 0, "{}", texto(&by_agent.stderr));
    assert_eq!(json(&by_agent)["items"].as_array().expect("itens").len(), 1);

    let detail = scenario.poph(&["--org", &org, "case", "show", &ficha.to_string(), "--json"]);
    assert_eq!(exit_code(&detail), 0, "{}", texto(&detail.stderr));
    let value = json(&detail);
    assert_eq!(value["id"], ficha.to_string());
    assert_eq!(value["status"], "open");
    assert!(value["executions"].is_array());
    assert!(value["permissions"]["flows_released_to_agent"].is_array());
}

fn fluxo_id(scenario: &Scenario, org: &str) -> FlowId {
    let fluxo = scenario
        .store()
        .flows()
        .by_slug(org_id(org), "agendar_visita")
        .expect("consulta o fluxo")
        .expect("o fluxo existe");
    fluxo.id
}
