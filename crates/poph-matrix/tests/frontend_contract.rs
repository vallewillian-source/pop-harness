use std::path::{Path, PathBuf};

use poph_matrix::ConversationToRoom;
use poph_matrix::asset::ATTACHMENT_BLOCK;
use poph_matrix::expiration::{CATEGORY_FIELD, EXPIRED_BLOCK, NAME_FIELD, SENT_AT_FIELD};
use poph_matrix::rooms::{FRONTEND_INTEGRATIONS, METADATA_KIND, ROOM_KIND, RoomMetadata};
use poph_types::{AgentId, ConversationId, DepartmentId, OrgId};

const CONTRACT: &str = "../../../frontend/src/sofacoding/atendimentoRoom.ts";

const ATTACHMENT_CONTRACT: &str = "../../../frontend/src/sofacoding/expiredAttachment.ts";

const EXPIRED_CONTRACT: &str = "../../../frontend/src/sofacoding/expiredAttachmentMarker.ts";

const INTERFACE_METADATA: &str = "AtendimentoMetadata";

fn attachment_contract_path() -> PathBuf {
    match std::env::var_os("POPH_ELEMENT_ATTACHMENT_CONTRACT") {
        Some(path) => PathBuf::from(path),
        None => Path::new(env!("CARGO_MANIFEST_DIR")).join(ATTACHMENT_CONTRACT),
    }
}

fn contract_path() -> PathBuf {
    match std::env::var_os("POPH_ELEMENT_CONTRACT") {
        Some(path) => PathBuf::from(path),
        None => Path::new(env!("CARGO_MANIFEST_DIR")).join(CONTRACT),
    }
}

fn read_contract() -> String {
    let path = contract_path();
    std::fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!(
            "Element contract not found at `{}` ({error}). This test checks the module against the \
             Element frontend `atendimentoRoom.ts`. Point the file in POPH_ELEMENT_CONTRACT.",
            path.display()
        )
    })
}

fn constant_value(source: &str, name: &str) -> Option<String> {
    let line_beginning = format!("export const {name} =");
    source.lines().find_map(|line| {
        let rest = line.trim().strip_prefix(line_beginning.as_str())?;
        let rest = &rest[rest.find('"')? + 1..];
        let end = rest.find('"')?;
        Some(rest[..end].to_owned())
    })
}

fn constante_do_element(source: &str, name: &str) -> String {
    constant_value(source, name).unwrap_or_else(|| {
        panic!(
            "I did not find `export const {name} = \"…\";` in atendimentoRoom.ts: Element renamed that \
             constant or changed how it is declared. If it was on purpose, adjust the name read in \
             tests/frontend_contract.rs and the use in the module; otherwise, restore the name in the frontend."
        )
    })
}

fn interface_block<'a>(source: &'a str, name: &str) -> &'a str {
    let marker = format!("export interface {name} {{");
    let beginning = source.find(&marker).unwrap_or_else(|| {
        panic!(
            "the interface `{name}` disappeared from atendimentoRoom.ts: the module no longer has anything to check. \
             If it was renamed, adjust INTERFACE_METADATA in tests/frontend_contract.rs."
        )
    });
    let rest = &source[beginning..];
    let end = rest
        .find("\n}")
        .unwrap_or_else(|| panic!("the interface `{name}` does not close in atendimentoRoom.ts"));
    &rest[..end]
}

fn interface_fields(block: &str) -> Vec<String> {
    block
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.starts_with("//") || line.starts_with('*') || !line.contains(':') {
                return None;
            }
            let field = line.split_once(':')?.0.trim();
            let field = field.strip_suffix('?').unwrap_or(field);
            if field.is_empty() || field.contains(' ') {
                return None;
            }
            Some(field.to_owned())
        })
        .collect()
}

fn union_values(block: &str, field: &str) -> Vec<String> {
    for line in block.lines() {
        let Some(after) = line.trim().strip_prefix(field) else {
            continue;
        };
        let Some(after) = after.strip_prefix('?').unwrap_or(after).strip_prefix(':') else {
            continue;
        };
        let values: Vec<String> = after
            .split('|')
            .filter_map(|part| {
                let part = part.trim().trim_end_matches(';').trim();
                part.strip_prefix('"')?.strip_suffix('"').map(str::to_owned)
            })
            .collect();
        if !values.is_empty() {
            return values;
        }
    }
    Vec::new()
}

fn complete_conversation() -> ConversationToRoom {
    ConversationToRoom {
        org: OrgId::generate(),
        conversation: ConversationId::generate(),
        client: "5511999999999".to_owned(),
        client_name: Some("Maria".to_owned()),
        agent: AgentId::generate(),
        agent_name: Some("Agent".to_owned()),
        channel: "whatsapp".to_owned(),
        department: Some(DepartmentId::generate()),
        closed: false,
        backfill_cutoff: None,
    }
}

fn metadata_of(closed: bool) -> serde_json::Value {
    let mut givens = complete_conversation();
    givens.closed = closed;
    serde_json::to_value(RoomMetadata::of_conversation(&givens)).expect("metadata serializes")
}

#[test]
#[ignore = "needs the Element atendimentoRoom.ts file: set POPH_ELEMENT_CONTRACT and run with --ignored"]
fn room_and_metadata_kind_are_the_element_ones() {
    let source = read_contract();

    let element_kind = constante_do_element(&source, "ATENDIMENTO_ROOM_TYPE");
    assert_eq!(
        ROOM_KIND, element_kind,
        "different room kind: the module creates the room with `{ROOM_KIND}` (ROOM_KIND in \
         crates/poph-matrix/src/rooms.rs) and Element looks for `{element_kind}` \
         (ATENDIMENTO_ROOM_TYPE in atendimentoRoom.ts). Make the two sides equal."
    );

    let element_event = constante_do_element(&source, "ATENDIMENTO_METADATA_EVENT_TYPE");
    assert_eq!(
        METADATA_KIND, element_event,
        "different metadata event: the module writes `{METADATA_KIND}` (METADATA_KIND in \
         crates/poph-matrix/src/rooms.rs) and Element reads `{element_event}` \
         (ATENDIMENTO_METADATA_EVENT_TYPE in atendimentoRoom.ts). Make the two sides equal."
    );
}

#[test]
#[ignore = "needs the Element atendimentoRoom.ts file: set POPH_ELEMENT_CONTRACT and run with --ignored"]
fn every_metadata_field_exists_in_element_interface() {
    let source = read_contract();
    let fields = interface_fields(interface_block(&source, INTERFACE_METADATA));
    assert!(
        fields.len() >= 8,
        "the `{INTERFACE_METADATA}` interface of atendimentoRoom.ts changed shape: I only found {fields:?}"
    );

    let metadata = metadata_of(false);
    let object = metadata.as_object().expect("metadata is an object");
    for field in object.keys() {
        assert!(
            fields.contains(field),
            "the module writes `{field}` in the room metadata (RoomMetadata in \
             crates/poph-matrix/src/rooms.rs), but `{INTERFACE_METADATA}` in atendimentoRoom.ts does not \
             declare that field. Rename the field on one of the sides or include it in the frontend \
             interface. Fields Element declares: {fields:?}"
        );
    }

    for required in [
        "conversation_id",
        "agent_id",
        "integration_type",
        "channel",
        "client_identifier",
        "client_name",
        "department_id",
        "status",
    ] {
        assert!(
            metadata.get(required).is_some(),
            "the module stopped writing `{required}` in the room metadata (RoomMetadata in \
             crates/poph-matrix/src/rooms.rs), and Element expects that field"
        );
        assert!(
            fields.iter().any(|field| field == required),
            "Element stopped declaring `{required}` in `{INTERFACE_METADATA}` \
             (atendimentoRoom.ts), but the module still writes it"
        );
    }
}

#[test]
#[ignore = "needs the Element atendimentoRoom.ts file: set POPH_ELEMENT_CONTRACT and run with --ignored"]
fn integrations_and_module_status_are_in_element_unions() {
    let source = read_contract();
    let block = interface_block(&source, INTERFACE_METADATA);

    let integrations = union_values(block, "integration_type");
    assert!(
        !integrations.is_empty(),
        "I did not find the `integration_type` union in `{INTERFACE_METADATA}` (atendimentoRoom.ts)"
    );
    assert_eq!(
        integrations, FRONTEND_INTEGRATIONS,
        "the integration types diverged: the module accepts {FRONTEND_INTEGRATIONS:?} \
         (FRONTEND_INTEGRATIONS in rooms.rs) and Element declares {integrations:?}. Make the two sides equal."
    );

    let mut element_status = union_values(block, "status");
    element_status.sort();
    assert!(
        !element_status.is_empty(),
        "I did not find the `status` union in `{INTERFACE_METADATA}` (atendimentoRoom.ts)"
    );
    let mut module_status: Vec<String> = [false, true]
        .into_iter()
        .map(|closed| {
            metadata_of(closed)["status"]
                .as_str()
                .expect("the metadata status is text")
                .to_owned()
        })
        .collect();
    module_status.sort();
    module_status.dedup();
    assert_eq!(
        module_status, element_status,
        "the conversation states diverged: the module writes {module_status:?} (RoomMetadata in \
         rooms.rs) and Element declares {element_status:?} (`status` in `{INTERFACE_METADATA}`, \
         atendimentoRoom.ts). Make the two sides equal."
    );
}

#[test]
fn attachment_block_key_is_same_as_frontend() {
    let path = attachment_contract_path();
    let Ok(source) = std::fs::read_to_string(&path) else {
        println!(
            "attachment contract NOT checked: `{}` does not exist (set POPH_ELEMENT_ATTACHMENT_CONTRACT \
             to the path of sofacoding/expiredAttachment.ts)",
            path.display()
        );
        return;
    };
    let key = constant_value(&source, "ATTACHMENT_BLOCK_KEY").unwrap_or_else(|| {
        panic!(
            "I did not find `export const ATTACHMENT_BLOCK_KEY = \"…\";` in `{}`: Element renamed \
             the constant or changed how it is declared. If it was on purpose, adjust the name read in \
             tests/frontend_contract.rs and the use in the module; otherwise, restore the name in the frontend.",
            path.display()
        )
    });
    assert_eq!(
        ATTACHMENT_BLOCK, key,
        "different attachment block key: the module publishes `{ATTACHMENT_BLOCK}` (ATTACHMENT_BLOCK in \
         crates/poph-matrix/src/asset.rs) and Element reads `{key}` (ATTACHMENT_BLOCK_KEY in \
         sofacoding/expiredAttachment.ts). Make the two sides equal."
    );
}

fn expiration_contract_path() -> PathBuf {
    match std::env::var_os("POPH_ELEMENT_EXPIRED_CONTRACT") {
        Some(path) => PathBuf::from(path),
        None => Path::new(env!("CARGO_MANIFEST_DIR")).join(EXPIRED_CONTRACT),
    }
}

#[test]
fn expiration_key_and_fields_are_the_frontend_ones() {
    let path = expiration_contract_path();
    let Ok(source) = std::fs::read_to_string(&path) else {
        println!(
            "expiration contract NOT checked: `{}` does not exist (set \
             POPH_ELEMENT_EXPIRED_CONTRACT to the path of sofacoding/expiredAttachmentMarker.ts)",
            path.display()
        );
        return;
    };

    let key = constant_value(&source, "ATTACHMENT_EXPIRED_KEY").unwrap_or_else(|| {
        panic!(
            "I did not find `export const ATTACHMENT_EXPIRED_KEY = \"…\";` in `{}`: Element renamed \
             the constant or changed how it is declared. If it was on purpose, adjust the name read in \
             tests/frontend_contract.rs and the use in the module; otherwise, restore the name in the frontend.",
            path.display()
        )
    });
    assert_eq!(
        EXPIRED_BLOCK, key,
        "different expiration block key: the module publishes `{EXPIRED_BLOCK}` (EXPIRED_BLOCK \
         in crates/poph-matrix/src/expiration.rs) and Element reads `{key}` (ATTACHMENT_EXPIRED_KEY in \
         sofacoding/expiredAttachmentMarker.ts). Make the two sides equal."
    );

    for field in [CATEGORY_FIELD, NAME_FIELD, SENT_AT_FIELD] {
        let read = format!("payload.{field}");
        assert!(
            source.contains(&read),
            "the module writes the `{field}` field in the expiration block \
             (crates/poph-matrix/src/expiration.rs), but `{}` does not read `{read}`: the \
             \"no longer available\" notice would come out without that data. Make the field name equal on both sides.",
            path.display()
        );
    }
}
