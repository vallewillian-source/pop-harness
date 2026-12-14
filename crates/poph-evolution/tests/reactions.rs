use std::path::PathBuf;

use poph_evolution::webhook::{
    Decision, IgnoreReason, Policy, ReactionEvent, ReactorKind, TimestampPrecision, interpret,
};
use poph_types::IntegrationId;
use serde_json::{Value, json};

fn fixture(name: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/reactions")
        .join(name);
    let raw = std::fs::read_to_string(path).expect("reaction fixture");
    serde_json::from_str(&raw).expect("reaction fixture is JSON")
}

fn delivery(record: &Value) -> Value {
    json!({
        "event": "messages.upsert",
        "instance": "pop-atende",
        "data": record,
    })
}

fn decision_for(integration: IntegrationId, record: &Value, policy: &Policy) -> Decision {
    interpret(integration, &delivery(record), policy)
}

fn reaction_for(integration: IntegrationId, record: &Value) -> ReactionEvent {
    match decision_for(integration, record, &Policy::default()) {
        Decision::Reaction(event) => event,
        other => panic!("expected a reaction, got {other:?}"),
    }
}

fn set_sender_timestamp(record: &mut Value, timestamp: Value) {
    record["message"]["reactionMessage"]["senderTimestampMs"] = timestamp;
}

fn set_target_chat(record: &mut Value, chat: &str) {
    record["message"]["reactionMessage"]["key"]["remoteJid"] = json!(chat);
}

#[test]
fn add_from_the_capture_is_an_account_reaction() {
    let integration = IntegrationId::generate();
    let event = reaction_for(integration, &fixture("add.json"));
    assert_eq!(event.integration, integration);
    assert_eq!(event.envelope_id, "MSG-REACTION-ADD");
    assert_eq!(event.target_id, "MSG-TARGET-0001");
    assert!(event.target_from_me);
    assert_eq!(event.emoji, "👍");
    assert_eq!(event.reactor_kind, ReactorKind::Account);
    assert_eq!(event.reactor_phone, None);
    assert_eq!(event.reactor_lid, None);
    assert_eq!(event.chat, "5511000000000");
    assert_eq!(event.chat_alias, None);
    assert_eq!(event.participant, None);
    assert_eq!(event.push_name.as_deref(), Some("Test"));
    assert_eq!(event.ts_ms, 1_797_226_636_157);
    assert_eq!(event.precision, TimestampPrecision::Milliseconds);
}

#[test]
fn change_is_kept_without_stripping_the_variation_selector() {
    let event = reaction_for(IntegrationId::generate(), &fixture("change.json"));
    assert_eq!(event.emoji, "❤️");
    assert_eq!(
        event.emoji.chars().map(u32::from).collect::<Vec<_>>(),
        vec![0x2764, 0xFE0F]
    );
    assert_eq!(event.ts_ms, 1_797_226_636_743);
    assert_eq!(event.precision, TimestampPrecision::Milliseconds);
}

#[test]
fn removal_with_an_empty_text_is_a_removal() {
    let event = reaction_for(IntegrationId::generate(), &fixture("remove.json"));
    assert_eq!(event.emoji, "");
    assert_eq!(event.envelope_id, "MSG-REACTION-REMOVE");
}

#[test]
fn removal_with_an_absent_text_is_a_removal() {
    let event = reaction_for(IntegrationId::generate(), &fixture("absent_text.json"));
    assert_eq!(event.emoji, "");
}

#[test]
fn removal_with_a_null_text_is_a_removal() {
    let mut record = fixture("absent_text.json");
    record["message"]["reactionMessage"]["text"] = Value::Null;
    let event = reaction_for(IntegrationId::generate(), &record);
    assert_eq!(event.emoji, "");
}

#[test]
fn own_reaction_on_someone_elses_message_is_account() {
    let mut record = fixture("add.json");
    record["message"]["reactionMessage"]["key"]["fromMe"] = json!(false);
    let event = reaction_for(IntegrationId::generate(), &record);
    assert_eq!(event.reactor_kind, ReactorKind::Account);
    assert!(!event.target_from_me);
}

#[test]
fn contact_reaction_on_our_message_is_a_contact() {
    let mut record = fixture("add.json");
    record["key"]["fromMe"] = json!(false);
    record["pushName"] = json!("Ana Customer");
    let event = reaction_for(IntegrationId::generate(), &record);
    assert_eq!(event.reactor_kind, ReactorKind::Contact);
    assert_eq!(event.reactor_phone.as_deref(), Some("5511000000000"));
    assert_eq!(event.reactor_lid, None);
    assert_eq!(event.chat, "5511000000000");
    assert!(event.target_from_me);
    assert_eq!(event.push_name.as_deref(), Some("Ana Customer"));
}

#[test]
fn group_reaction_carries_the_participant_and_both_forms() {
    let event = reaction_for(IntegrationId::generate(), &fixture("group.json"));
    assert_eq!(event.reactor_kind, ReactorKind::Participant);
    assert_eq!(event.chat, "120363000000000000@g.us");
    assert_eq!(event.chat_alias, None);
    assert_eq!(
        event.participant.as_deref(),
        Some("5511000000001@s.whatsapp.net")
    );
    assert_eq!(event.reactor_phone.as_deref(), Some("5511000000001"));
    assert_eq!(event.reactor_lid.as_deref(), Some("100000000000001@lid"));
    assert_eq!(event.push_name.as_deref(), Some("Participant One"));
    assert!(!event.target_from_me);
}

#[test]
fn group_participant_may_be_primary_lid_with_a_phone_alt() {
    let mut record = fixture("group.json");
    record["key"]["participant"] = json!("100000000000001@lid");
    record["key"]["participantAlt"] = json!("5511000000001@s.whatsapp.net");
    let event = reaction_for(IntegrationId::generate(), &record);
    assert_eq!(event.participant.as_deref(), Some("100000000000001@lid"));
    assert_eq!(event.reactor_phone.as_deref(), Some("5511000000001"));
    assert_eq!(event.reactor_lid.as_deref(), Some("100000000000001@lid"));
}

#[test]
fn group_reaction_without_a_participant_is_ignored() {
    let mut record = fixture("group.json");
    record["key"].as_object_mut().unwrap().remove("participant");
    assert_eq!(
        decision_for(IntegrationId::generate(), &record, &Policy::default()),
        Decision::Ignored(IgnoreReason::MissingSender)
    );
}

#[test]
fn lid_chat_with_an_alt_uses_the_phone_peer_and_keeps_the_alias() {
    let event = reaction_for(IntegrationId::generate(), &fixture("lid_alt.json"));
    assert_eq!(event.chat, "5511000000000");
    assert_eq!(event.chat_alias.as_deref(), Some("100000000000001@lid"));
    assert_eq!(event.reactor_kind, ReactorKind::Contact);
    assert_eq!(event.reactor_phone.as_deref(), Some("5511000000000"));
    assert_eq!(event.reactor_lid.as_deref(), Some("100000000000001@lid"));
    assert_eq!(event.target_id, "MSG-TARGET-0202");
}

#[test]
fn lid_chat_without_an_alt_keeps_the_lid_peer() {
    let event = reaction_for(IntegrationId::generate(), &fixture("lid.json"));
    assert_eq!(event.chat, "100000000000001@lid");
    assert_eq!(event.chat_alias.as_deref(), Some("100000000000001@lid"));
    assert_eq!(event.reactor_phone, None);
    assert_eq!(event.reactor_lid.as_deref(), Some("100000000000001@lid"));
}

#[test]
fn ephemeral_wrapper_is_unwrapped() {
    let event = reaction_for(IntegrationId::generate(), &fixture("ephemeral.json"));
    assert_eq!(event.envelope_id, "MSG-REACTION-EPHEMERAL");
    assert_eq!(event.target_id, "MSG-TARGET-0300");
    assert_eq!(event.emoji, "👍");
}

#[test]
fn view_once_wrapper_is_unwrapped() {
    let record = fixture("ephemeral.json");
    let mut wrapped = fixture("add.json");
    wrapped["message"] = json!({
        "viewOnceMessageV2": record["message"]["ephemeralMessage"].clone()
    });
    let event = reaction_for(IntegrationId::generate(), &wrapped);
    assert_eq!(event.target_id, "MSG-TARGET-0300");
}

#[test]
fn sender_timestamp_as_a_string_is_milliseconds() {
    let mut record = fixture("add.json");
    set_sender_timestamp(&mut record, json!("1797226636157"));
    let event = reaction_for(IntegrationId::generate(), &record);
    assert_eq!(event.ts_ms, 1_797_226_636_157);
    assert_eq!(event.precision, TimestampPrecision::Milliseconds);
}

#[test]
fn sender_timestamp_as_low_and_high_is_milliseconds() {
    let mut record = fixture("add.json");
    set_sender_timestamp(
        &mut record,
        json!({"low": 1_930_306_429u64, "high": 418u64}),
    );
    let event = reaction_for(IntegrationId::generate(), &record);
    assert_eq!(event.ts_ms, 1_797_226_636_157);
    assert_eq!(event.precision, TimestampPrecision::Milliseconds);
}

#[test]
fn absent_sender_timestamp_falls_back_to_envelope_seconds() {
    let mut record = fixture("add.json");
    record["message"]["reactionMessage"]
        .as_object_mut()
        .unwrap()
        .remove("senderTimestampMs");
    let event = reaction_for(IntegrationId::generate(), &record);
    assert_eq!(event.ts_ms, 1_797_226_636_000);
    assert_eq!(event.precision, TimestampPrecision::Seconds);
}

#[test]
fn unusable_sender_timestamp_falls_back_to_envelope_seconds() {
    let mut record = fixture("add.json");
    set_sender_timestamp(&mut record, json!("not-a-timestamp"));
    let event = reaction_for(IntegrationId::generate(), &record);
    assert_eq!(event.ts_ms, 1_797_226_636_000);
    assert_eq!(event.precision, TimestampPrecision::Seconds);
}

#[test]
fn missing_both_timestamps_is_ignored() {
    let mut record = fixture("add.json");
    record["message"]["reactionMessage"]
        .as_object_mut()
        .unwrap()
        .remove("senderTimestampMs");
    record.as_object_mut().unwrap().remove("messageTimestamp");
    assert_eq!(
        decision_for(IntegrationId::generate(), &record, &Policy::default()),
        Decision::Ignored(IgnoreReason::MissingTimestamp)
    );
}

#[test]
fn status_broadcast_and_newsletter_keep_their_reasons() {
    for (jid, reason) in [
        ("status@broadcast", IgnoreReason::StatusBroadcast),
        ("1234567890@newsletter", IgnoreReason::NewsletterSender),
    ] {
        let mut record = fixture("add.json");
        record["key"]["remoteJid"] = json!(jid);
        set_target_chat(&mut record, jid);
        assert_eq!(
            decision_for(IntegrationId::generate(), &record, &Policy::default()),
            Decision::Ignored(reason)
        );
    }
}

#[test]
fn target_chat_different_from_the_envelope_is_ignored() {
    let mut record = fixture("add.json");
    set_target_chat(&mut record, "5511000000999@s.whatsapp.net");
    assert_eq!(
        decision_for(IntegrationId::generate(), &record, &Policy::default()),
        Decision::Ignored(IgnoreReason::ChatMismatch)
    );
}

#[test]
fn target_alt_links_the_envelope_chat() {
    let mut record = fixture("add.json");
    set_target_chat(&mut record, "100000000000001@lid");
    record["message"]["reactionMessage"]["key"]["remoteJidAlt"] =
        json!("5511000000000@s.whatsapp.net");
    let event = reaction_for(IntegrationId::generate(), &record);
    assert_eq!(event.target_id, "MSG-TARGET-0001");
}

#[test]
fn envelope_lid_without_the_target_phone_alt_is_ignored() {
    let mut record = fixture("add.json");
    record["key"]["remoteJid"] = json!("100000000000001@lid");
    set_target_chat(&mut record, "5511000000000@s.whatsapp.net");
    assert_eq!(
        decision_for(IntegrationId::generate(), &record, &Policy::default()),
        Decision::Ignored(IgnoreReason::ChatMismatch)
    );
}

#[test]
fn malformed_reaction_payloads_are_ignored() {
    let integration = IntegrationId::generate();
    let mut not_an_object = fixture("add.json");
    not_an_object["message"] = json!({"reactionMessage": "not-an-object"});
    assert_eq!(
        decision_for(integration, &not_an_object, &Policy::default()),
        Decision::Ignored(IgnoreReason::MalformedReaction)
    );

    let mut without_key = fixture("add.json");
    without_key["message"] = json!({
        "reactionMessage": {"text": "👍", "senderTimestampMs": 1_797_226_636_157u64}
    });
    assert_eq!(
        decision_for(integration, &without_key, &Policy::default()),
        Decision::Ignored(IgnoreReason::MalformedReaction)
    );

    let mut without_target_id = fixture("add.json");
    without_target_id["message"]["reactionMessage"]["key"]
        .as_object_mut()
        .unwrap()
        .remove("id");
    assert_eq!(
        decision_for(integration, &without_target_id, &Policy::default()),
        Decision::Ignored(IgnoreReason::MalformedReaction)
    );

    let mut without_target_chat = fixture("add.json");
    without_target_chat["message"]["reactionMessage"]["key"]
        .as_object_mut()
        .unwrap()
        .remove("remoteJid");
    assert_eq!(
        decision_for(integration, &without_target_chat, &Policy::default()),
        Decision::Ignored(IgnoreReason::MalformedReaction)
    );

    let mut non_string_text = fixture("add.json");
    non_string_text["message"]["reactionMessage"]["text"] = json!(1);
    assert_eq!(
        decision_for(integration, &non_string_text, &Policy::default()),
        Decision::Ignored(IgnoreReason::MalformedReaction)
    );
}

#[test]
fn from_me_text_is_still_ignored_while_a_reaction_is_decided() {
    let integration = IntegrationId::generate();
    let mut text = fixture("add.json");
    text["message"] = json!({"conversation": "an outgoing message"});
    let policy = Policy {
        accept_from_me: false,
    };
    assert_eq!(
        decision_for(integration, &text, &policy),
        Decision::Ignored(IgnoreReason::FromMe)
    );
    let event = match decision_for(integration, &fixture("add.json"), &policy) {
        Decision::Reaction(event) => event,
        other => panic!("expected a reaction, got {other:?}"),
    };
    assert_eq!(event.reactor_kind, ReactorKind::Account);
}

#[test]
fn find_messages_records_map_to_reaction_records() {
    let page = fixture("find_page.json");
    let records: Vec<_> = page["records"]
        .as_array()
        .expect("records")
        .iter()
        .filter_map(poph_evolution::reaction_record)
        .collect();
    assert_eq!(records.len(), 3);
    assert_eq!(records[0].envelope_id, "MSG-REACTION-REMOVE");
    assert_eq!(records[0].emoji, "");
    assert_eq!(records[1].envelope_id, "MSG-REACTION-ADD");
    assert_eq!(records[1].emoji, "👍");
    assert_eq!(records[1].ts_ms, 1_797_226_636_157);
    assert_eq!(records[2].envelope_id, "MSG-REACTION-CHANGE");
    assert_eq!(records[2].emoji, "❤️");
    assert_eq!(records[0].target_id, "MSG-TARGET-0001");
    assert_eq!(records[0].chat, "5511000000000");
    assert_eq!(records[0].reactor_kind, ReactorKind::Account);
}
