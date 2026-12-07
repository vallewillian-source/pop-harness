use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

use poph_store::Store;
use poph_types::OrgId;
use serde_json::Value;

const MEMBERS: &str = r#"{
  "members": [
    {"user_id": "usr_ana", "email": "ana@example.com", "display_name": "Ana Souza", "roles": ["write"]},
    {"user_id": "usr_bia", "email": "bia@example.com", "display_name": "Bia Lima", "roles": ["admin"]},
    {"user_id": "usr_caio", "email": "caio@example.com", "display_name": "   ", "roles": ["read"]}
  ]
}"#;

struct Scenario {
    dir: PathBuf,
}

impl Scenario {
    fn new(label: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "poph-cli-actor-profile-{label}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("data")).expect("creates the data folder");
        Self { dir }
    }

    fn data_dir(&self) -> PathBuf {
        self.dir.join("data")
    }

    fn harness(&self) -> PathBuf {
        self.data_dir().join("harness.db")
    }

    fn poph(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_poph"))
            .args(args)
            .current_dir(&self.dir)
            .env_clear()
            .env("POPH_DATA_DIRECTORY", self.data_dir())
            .output()
            .expect("runs poph")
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

    fn write_members(&self, name: &str, body: &str) -> PathBuf {
        let path = self.dir.join(name);
        fs::write(&path, body).expect("writes the members file");
        path
    }

    fn store(&self) -> Store {
        Store::open_at(&self.harness(), &self.data_dir().join("rag.db"))
            .expect("opens the database")
    }

    fn names(&self, org: &str, actor_ids: &[&str]) -> HashMap<String, String> {
        let org: OrgId = org.parse().expect("org id");
        let actor_ids: Vec<String> = actor_ids.iter().map(|id| (*id).to_owned()).collect();
        self.store()
            .actor_profiles()
            .names_for(org, &actor_ids)
            .expect("reads the actor profiles")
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

fn import(scenario: &Scenario, org: &str, file: &str, extra: &[&str]) -> Output {
    let mut args = vec![
        "actor-profile",
        "import",
        "--org",
        org,
        "--file",
        file,
        "--json",
    ];
    args.extend_from_slice(extra);
    scenario.poph(&args)
}

#[test]
fn import_creates_names_and_second_run_is_idempotent() {
    let scenario = Scenario::new("idempotent");
    let org = scenario.create_org("test-store");
    let file = scenario.write_members("members.json", MEMBERS);
    let file = file.to_str().expect("members path");

    let first = import(&scenario, "test-store", file, &[]);
    assert_eq!(exit_code(&first), 0, "{}", text(&first.stderr));
    let first = json(&first);
    assert_eq!(first["created"], 2, "{first}");
    assert_eq!(first["updated"], 0, "{first}");
    assert_eq!(first["unchanged"], 0, "{first}");
    assert_eq!(first["skipped"], 1, "{first}");
    assert_eq!(first["dry_run"], false, "{first}");

    let names = scenario.names(&org, &["user:usr_ana", "user:usr_bia", "user:usr_caio"]);
    assert_eq!(
        names,
        HashMap::from([
            ("user:usr_ana".to_owned(), "Ana Souza".to_owned()),
            ("user:usr_bia".to_owned(), "Bia Lima".to_owned()),
        ])
    );

    let second = import(&scenario, "test-store", file, &[]);
    assert_eq!(exit_code(&second), 0, "{}", text(&second.stderr));
    let second = json(&second);
    assert_eq!(second["created"], 0, "{second}");
    assert_eq!(second["updated"], 0, "{second}");
    assert_eq!(second["unchanged"], 2, "{second}");
    assert_eq!(second["skipped"], 1, "{second}");

    let renamed = MEMBERS.replace("Ana Souza", "Ana Ribeiro");
    let file = scenario.write_members("members-renamed.json", &renamed);
    let file = file.to_str().expect("members path");
    let third = import(&scenario, "test-store", file, &[]);
    assert_eq!(exit_code(&third), 0, "{}", text(&third.stderr));
    let third = json(&third);
    assert_eq!(third["created"], 0, "{third}");
    assert_eq!(third["updated"], 1, "{third}");
    assert_eq!(third["unchanged"], 1, "{third}");
    assert_eq!(third["skipped"], 1, "{third}");
    assert_eq!(
        scenario.names(&org, &["user:usr_ana"]),
        HashMap::from([("user:usr_ana".to_owned(), "Ana Ribeiro".to_owned())])
    );
}

#[test]
fn dry_run_writes_nothing_and_reports_what_would_change() {
    let scenario = Scenario::new("dry-run");
    let org = scenario.create_org("test-store");
    let file = scenario.write_members("members.json", MEMBERS);
    let file = file.to_str().expect("members path");

    let dry = import(&scenario, "test-store", file, &["--dry-run"]);
    assert_eq!(exit_code(&dry), 0, "{}", text(&dry.stderr));
    let dry = json(&dry);
    assert_eq!(dry["dry_run"], true, "{dry}");
    assert_eq!(dry["created"], 2, "{dry}");
    assert_eq!(dry["updated"], 0, "{dry}");
    assert!(
        scenario
            .names(&org, &["user:usr_ana", "user:usr_bia"])
            .is_empty()
    );

    let written = import(&scenario, "test-store", file, &[]);
    assert_eq!(exit_code(&written), 0, "{}", text(&written.stderr));
    assert_eq!(scenario.names(&org, &["user:usr_ana"]).len(), 1);

    let dry_again = import(&scenario, "test-store", file, &["--dry-run"]);
    assert_eq!(exit_code(&dry_again), 0, "{}", text(&dry_again.stderr));
    let dry_again = json(&dry_again);
    assert_eq!(dry_again["created"], 0, "{dry_again}");
    assert_eq!(dry_again["updated"], 0, "{dry_again}");
    assert_eq!(dry_again["unchanged"], 2, "{dry_again}");
    assert_eq!(dry_again["changes"], serde_json::json!([]));
}

#[test]
fn bad_json_missing_file_and_unknown_org_fail_with_code_one() {
    let scenario = Scenario::new("failures");
    scenario.create_org("test-store");

    let broken = scenario.write_members("broken.json", "{\"members\": [");
    let output = import(&scenario, "test-store", broken.to_str().expect("path"), &[]);
    assert_eq!(exit_code(&output), 1);
    assert!(
        text(&output.stderr).contains("invalid members file"),
        "{}",
        text(&output.stderr)
    );

    let wrong_shape = scenario.write_members("wrong-shape.json", "{\"names\": []}");
    let output = import(
        &scenario,
        "test-store",
        wrong_shape.to_str().expect("path"),
        &[],
    );
    assert_eq!(exit_code(&output), 1);
    assert!(
        text(&output.stderr).contains("members"),
        "{}",
        text(&output.stderr)
    );

    let valid = scenario.write_members("members.json", MEMBERS);
    let valid = valid.to_str().expect("path");

    let missing = scenario.dir.join("missing.json");
    let output = import(
        &scenario,
        "test-store",
        missing.to_str().expect("path"),
        &[],
    );
    assert_eq!(exit_code(&output), 1);
    assert!(
        text(&output.stderr).contains("could not read"),
        "{}",
        text(&output.stderr)
    );

    let output = import(&scenario, "unknown-org", valid, &[]);
    assert_eq!(exit_code(&output), 1);
    assert!(
        text(&output.stderr).contains("no org with slug"),
        "{}",
        text(&output.stderr)
    );

    let output = scenario.poph(&["actor-profile", "import", "--file", valid, "--json"]);
    assert_eq!(exit_code(&output), 1);
    assert!(
        text(&output.stderr).contains("pass --org"),
        "{}",
        text(&output.stderr)
    );
}

#[test]
fn help_lists_the_subcommand_and_its_flags() {
    let scenario = Scenario::new("help");

    let group = scenario.poph(&["actor-profile", "--help"]);
    assert_eq!(exit_code(&group), 0, "{}", text(&group.stderr));
    assert!(
        text(&group.stdout).contains("import"),
        "{}",
        text(&group.stdout)
    );

    let import_help = scenario.poph(&["actor-profile", "import", "--help"]);
    assert_eq!(exit_code(&import_help), 0, "{}", text(&import_help.stderr));
    let help = text(&import_help.stdout);
    assert!(help.contains("--file"), "{help}");
    assert!(help.contains("--dry-run"), "{help}");
    assert!(help.contains("--org"), "{help}");
}
