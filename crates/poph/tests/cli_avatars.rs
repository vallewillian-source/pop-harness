use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use poph_files::blob::sha256_hex;
use poph_store::{
    AvatarAges, AvatarImage, AvatarKey, AvatarSource, Conversation, NewAgent, NewConversation,
    NewOrg, Store,
};
use poph_types::{HarnessConfig, IntegrationId, OrgId};

const PEER: &str = "5511000000000";

fn test_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("poph-cli-avatars-{label}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("creates the test folder");
    dir
}

fn poph(dir: &Path, args: &[&str], variables: &[(&str, &str)]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_poph"));
    command.args(args).current_dir(dir).env_clear();
    for (key, value) in variables {
        command.env(key, value);
    }
    command.output().expect("runs poph")
}

fn text(output: &[u8]) -> String {
    String::from_utf8_lossy(output).into_owned()
}

fn seed(dir: &Path) -> (OrgId, Store, PathBuf, String) {
    let mut config = HarnessConfig::default();
    config.data.directory = dir.join("data");
    let store = Store::open(&config).expect("opens the store");
    let org = store
        .orgs()
        .create(NewOrg {
            name: "Avatar Org".to_owned(),
            slug: "avatar-org".to_owned(),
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
    let admin = store
        .create_integration(org, agent, "whatsapp".to_owned(), "active".to_owned())
        .expect("integration");
    let integration: IntegrationId = admin.id.parse().expect("integration id");
    let conversation: Conversation = store
        .conversations()
        .create(
            org,
            NewConversation {
                agent_id: agent,
                integration_id: Some(integration),
                channel: "whatsapp".to_owned(),
                external_peer: Some(PEER.to_owned()),
                target_department: None,
            },
        )
        .expect("conversation");
    let _ = conversation;
    let folder = config.avatars_folder();
    let bytes = b"avatar-bytes";
    let sha256 = sha256_hex(bytes);
    let written = poph_files::avatar::write(&folder, org, bytes).expect("writes");
    store
        .avatars()
        .record_ready(
            org,
            &AvatarKey::contact(integration, PEER),
            &AvatarImage {
                sha256: &sha256,
                mime: "image/jpeg",
                size_bytes: bytes.len() as u64,
                width: 64,
                height: 64,
                source: AvatarSource::Stored,
            },
            AvatarAges::default(),
            store.now(),
        )
        .expect("records");
    (org, store, written.path, sha256)
}

#[test]
fn purge_help_lists_apply_and_integration() {
    let dir = test_dir("help");
    let output = poph(&dir, &["avatars", "purge", "--help"], &[]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    let stdout = text(&output.stdout);
    assert!(stdout.contains("--apply"), "{stdout}");
    assert!(stdout.contains("--integration"), "{stdout}");
    assert!(stdout.contains("--org"), "{stdout}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn purge_dry_run_prints_counts_only_and_apply_removes_rows_and_files() {
    let dir = test_dir("purge");
    let (org, store, file_path, sha256) = seed(&dir);
    let data = dir.join("data");
    let data_text = data.display().to_string();
    let variables = [("POPH_DATA_DIRECTORY", data_text.as_str())];
    drop(store);
    let dry = poph(
        &dir,
        &["--org", "avatar-org", "avatars", "purge"],
        &variables,
    );
    assert_eq!(dry.status.code(), Some(0), "{}", text(&dry.stderr));
    let stdout = text(&dry.stdout);
    assert!(stdout.contains("entries: 1"), "{stdout}");
    assert!(stdout.contains("files: 1"), "{stdout}");
    assert!(!stdout.contains(PEER), "{stdout}");
    assert!(!stdout.contains(&sha256), "{stdout}");
    assert!(!stdout.contains("avatar-org"), "{stdout}");
    let store = Store::open_at(&data.join("harness.db"), &data.join("rag.db")).expect("reopen");
    assert_eq!(store.avatars().usage(Some(org)).expect("usage").entries, 1);
    assert!(file_path.exists());
    drop(store);
    let applied = poph(
        &dir,
        &["--org", "avatar-org", "avatars", "purge", "--apply"],
        &variables,
    );
    assert_eq!(applied.status.code(), Some(0), "{}", text(&applied.stderr));
    let stdout = text(&applied.stdout);
    assert!(stdout.contains("entries deleted: 1"), "{stdout}");
    assert!(stdout.contains("files deleted: 1"), "{stdout}");
    assert!(!stdout.contains(PEER), "{stdout}");
    assert!(!stdout.contains(&sha256), "{stdout}");
    let store = Store::open_at(&data.join("harness.db"), &data.join("rag.db")).expect("reopen");
    assert_eq!(store.avatars().usage(Some(org)).expect("usage").entries, 0);
    assert!(!file_path.exists());
    let _ = fs::remove_dir_all(&dir);
}
