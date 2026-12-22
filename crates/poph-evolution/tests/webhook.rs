use poph_evolution::webhook::{Decision, IgnoreReason, Policy, check_secret, interpret};
use poph_evolution::{WebhookError, embedded_attachment};
use poph_types::{InboundAttachment, IntegrationId, Secret, StateEvent};
use serde_json::{Value, json};

fn integration() -> IntegrationId {
    IntegrationId::generate()
}

fn body(event: &str, data: Value) -> Value {
    json!({
        "event": event,
        "instance": "pop-atende",
        "data": data,
    })
}

fn envelope(content: Value) -> Value {
    json!({
        "key": {
            "id": "3EB0A1B2C3D4",
            "remoteJid": "5511999999999@s.whatsapp.net",
            "fromMe": false,
        },
        "message": content,
        "messageTimestamp": 1_795_000_000u64,
        "messageType": "conversation",
    })
}

#[test]
fn plain_text_becomes_a_normalized_event() {
    let body = body(
        "messages.upsert",
        envelope(json!({"conversation": "I want a pest control quote"})),
    );
    let Decision::Inbound(inbound) = interpret(integration(), &body, &Policy::default()) else {
        panic!("expected an inbound");
    };
    assert_eq!(inbound.event.external_id, "3EB0A1B2C3D4");
    assert_eq!(inbound.event.peer, "5511999999999");
    assert_eq!(inbound.event.text, "I want a pest control quote");
    assert_eq!(inbound.event.occurred_at, 1_795_000_000_000);
    assert_eq!(inbound.event.attachments.len(), 0);
    assert!(inbound.attachments.is_empty());
    assert_eq!(inbound.event.validate(), Ok(()));
}

#[test]
fn extended_text_is_also_read() {
    let body = body(
        "messages.upsert",
        envelope(json!({"extendedTextMessage": {"text": "what about the deadline?"}})),
    );
    let Decision::Inbound(inbound) = interpret(integration(), &body, &Policy::default()) else {
        panic!("expected an inbound");
    };
    assert_eq!(inbound.event.text, "what about the deadline?");
}

#[test]
fn image_without_caption_enters_as_attachment_to_download() {
    let body = body(
        "messages.upsert",
        envelope(json!({"imageMessage": {
            "mimetype": "image/jpeg",
            "fileLength": 204_800,
        }})),
    );
    let Decision::Inbound(inbound) = interpret(integration(), &body, &Policy::default()) else {
        panic!("expected an inbound");
    };
    assert_eq!(inbound.event.text, "");
    assert_eq!(inbound.attachments.len(), 1);
    assert_eq!(inbound.attachments[0].mime, "image/jpeg");
    assert_eq!(inbound.attachments[0].declared_size, Some(204_800));
    assert_eq!(inbound.attachments[0].name, "image-3EB0A1B2C3D4.jpg");
}

#[test]
fn image_with_caption_carries_the_text() {
    let body = body(
        "messages.upsert",
        envelope(json!({"imageMessage": {
            "mimetype": "image/png",
            "caption": "this is the product label",
        }})),
    );
    let Decision::Inbound(inbound) = interpret(integration(), &body, &Policy::default()) else {
        panic!("expected an inbound");
    };
    assert_eq!(inbound.event.text, "this is the product label");
    assert_eq!(inbound.attachments.len(), 1);
}

#[test]
fn pdf_enters_with_its_original_name() {
    let body = body(
        "messages.upsert",
        envelope(json!({"documentMessage": {
            "mimetype": "application/pdf",
            "fileName": "quote.pdf",
            "fileLength": "524288",
        }})),
    );
    let Decision::Inbound(inbound) = interpret(integration(), &body, &Policy::default()) else {
        panic!("expected an inbound");
    };
    assert_eq!(inbound.attachments.len(), 1);
    assert_eq!(inbound.attachments[0].name, "quote.pdf");
    assert_eq!(inbound.attachments[0].declared_size, Some(524_288));
}

#[test]
fn unsupported_document_type_becomes_file_history_text() {
    let body = body(
        "messages.upsert",
        envelope(json!({"documentMessage": {
            "mimetype": "application/zip",
            "fileName": "package.zip",
        }})),
    );
    let Decision::Inbound(inbound) = interpret(integration(), &body, &Policy::default()) else {
        panic!("expected an inbound");
    };
    assert_eq!(
        inbound.event.text,
        poph_types::UnsupportedContent::File.history_text()
    );
    assert!(inbound.attachments.is_empty());
    assert!(inbound.event.attachments.is_empty());
}

#[test]
fn unsupported_document_with_caption_keeps_the_caption_and_history_text() {
    let body = body(
        "messages.upsert",
        envelope(json!({"documentMessage": {
            "mimetype": "application/zip",
            "fileName": "package.zip",
            "caption": "the archive",
        }})),
    );
    let Decision::Inbound(inbound) = interpret(integration(), &body, &Policy::default()) else {
        panic!("expected an inbound");
    };
    assert_eq!(
        inbound.event.text,
        format!(
            "the archive\n{}",
            poph_types::UnsupportedContent::File.history_text()
        )
    );
    assert!(inbound.attachments.is_empty());
}

#[test]
fn unsupported_attachment_becomes_history_text_without_download() {
    let cases: [(Value, poph_types::UnsupportedContent); 11] = [
        (
            json!({"audioMessage": {"mimetype": "audio/ogg"}}),
            poph_types::UnsupportedContent::Audio,
        ),
        (
            json!({"videoMessage": {"mimetype": "video/mp4"}}),
            poph_types::UnsupportedContent::Video,
        ),
        (
            json!({"ptvMessage": {"mimetype": "video/mp4"}}),
            poph_types::UnsupportedContent::Video,
        ),
        (
            json!({"stickerMessage": {"mimetype": "image/webp"}}),
            poph_types::UnsupportedContent::Sticker,
        ),
        (
            json!({"contactMessage": {"displayName": "John Doe"}}),
            poph_types::UnsupportedContent::Contact,
        ),
        (
            json!({"contactsArrayMessage": {}}),
            poph_types::UnsupportedContent::Contact,
        ),
        (
            json!({"locationMessage": {"degreesLatitude": 1}}),
            poph_types::UnsupportedContent::Location,
        ),
        (
            json!({"liveLocationMessage": {"degreesLatitude": 1}}),
            poph_types::UnsupportedContent::Location,
        ),
        (
            json!({"pollCreationMessage": {"name": "Which day?"}}),
            poph_types::UnsupportedContent::Poll,
        ),
        (
            json!({"pollCreationMessageV2": {"name": "Which day?"}}),
            poph_types::UnsupportedContent::Poll,
        ),
        (
            json!({"pollCreationMessageV3": {"name": "Which day?"}}),
            poph_types::UnsupportedContent::Poll,
        ),
    ];
    for (message, kind) in cases {
        let body = body("messages.upsert", envelope(message.clone()));
        match interpret(integration(), &body, &Policy::default()) {
            Decision::Inbound(inbound) => {
                assert_eq!(inbound.event.text, kind.history_text(), "{message}");
                assert!(
                    inbound.attachments.is_empty(),
                    "does not download media: {message}"
                );
                assert!(inbound.event.attachments.is_empty(), "{message}");
            }
            other => panic!("expected history text for {message}, got {other:?}"),
        }
    }
}

#[test]
fn video_caption_does_not_enter_history_as_in_python() {
    let body = body(
        "messages.upsert",
        envelope(json!({"videoMessage": {"mimetype": "video/mp4", "caption": "look at this"}})),
    );
    match interpret(integration(), &body, &Policy::default()) {
        Decision::Inbound(inbound) => assert_eq!(
            inbound.event.text,
            poph_types::UnsupportedContent::Video.history_text()
        ),
        other => panic!("expected an inbound, got {other:?}"),
    }
}

#[test]
fn unsupported_attachment_from_the_device_becomes_history_text() {
    let cases: [(Value, poph_types::UnsupportedContent); 11] = [
        (
            json!({"audioMessage": {"mimetype": "audio/ogg"}}),
            poph_types::UnsupportedContent::Audio,
        ),
        (
            json!({"videoMessage": {"mimetype": "video/mp4"}}),
            poph_types::UnsupportedContent::Video,
        ),
        (
            json!({"ptvMessage": {"mimetype": "video/mp4"}}),
            poph_types::UnsupportedContent::Video,
        ),
        (
            json!({"stickerMessage": {"mimetype": "image/webp"}}),
            poph_types::UnsupportedContent::Sticker,
        ),
        (
            json!({"contactMessage": {"displayName": "John Doe"}}),
            poph_types::UnsupportedContent::Contact,
        ),
        (
            json!({"contactsArrayMessage": {}}),
            poph_types::UnsupportedContent::Contact,
        ),
        (
            json!({"locationMessage": {"degreesLatitude": 1}}),
            poph_types::UnsupportedContent::Location,
        ),
        (
            json!({"liveLocationMessage": {"degreesLatitude": 1}}),
            poph_types::UnsupportedContent::Location,
        ),
        (
            json!({"pollCreationMessage": {"name": "Which day?"}}),
            poph_types::UnsupportedContent::Poll,
        ),
        (
            json!({"pollCreationMessageV2": {"name": "Which day?"}}),
            poph_types::UnsupportedContent::Poll,
        ),
        (
            json!({"pollCreationMessageV3": {"name": "Which day?"}}),
            poph_types::UnsupportedContent::Poll,
        ),
    ];
    let policy = Policy {
        accept_from_me: true,
    };
    for (message, kind) in cases {
        let mut data = envelope(message.clone());
        data["key"]["fromMe"] = json!(true);
        let body = body("messages.upsert", data);
        let Decision::Inbound(inbound) = interpret(integration(), &body, &policy) else {
            panic!("expected an inbound for {message}");
        };
        assert_eq!(inbound.event.text, kind.history_text(), "{message}");
        assert!(inbound.attachments.is_empty(), "{message}");
    }
}

#[test]
fn device_image_without_caption_becomes_placeholder_text() {
    let mut data = envelope(json!({"imageMessage": {
        "mimetype": "image/png",
        "fileLength": 204_800,
    }}));
    data["key"]["fromMe"] = json!(true);
    let body = body("messages.upsert", data);
    let policy = Policy {
        accept_from_me: true,
    };
    let Decision::Inbound(inbound) = interpret(integration(), &body, &policy) else {
        panic!("expected an inbound");
    };
    assert_eq!(
        inbound.event.text,
        poph_types::UnsupportedContent::File.history_text()
    );
    assert!(!inbound.event.text.is_empty());
    assert_eq!(inbound.attachments.len(), 1);
}

#[test]
fn device_image_with_caption_keeps_the_caption() {
    let mut data = envelope(json!({"imageMessage": {
        "mimetype": "image/jpeg",
        "caption": "the label of the product",
    }}));
    data["key"]["fromMe"] = json!(true);
    let body = body("messages.upsert", data);
    let policy = Policy {
        accept_from_me: true,
    };
    let Decision::Inbound(inbound) = interpret(integration(), &body, &policy) else {
        panic!("expected an inbound");
    };
    assert_eq!(inbound.event.text, "the label of the product");
}

#[test]
fn device_document_without_caption_becomes_placeholder_text() {
    let mut data = envelope(json!({"documentMessage": {
        "mimetype": "application/pdf",
        "fileName": "quote.pdf",
        "fileLength": "524288",
    }}));
    data["key"]["fromMe"] = json!(true);
    let body = body("messages.upsert", data);
    let policy = Policy {
        accept_from_me: true,
    };
    let Decision::Inbound(inbound) = interpret(integration(), &body, &policy) else {
        panic!("expected an inbound");
    };
    assert_eq!(
        inbound.event.text,
        poph_types::UnsupportedContent::File.history_text()
    );
    assert!(!inbound.event.text.is_empty());
    assert_eq!(inbound.attachments.len(), 1);
}

#[test]
fn device_document_with_caption_keeps_the_caption() {
    let mut data = envelope(json!({"documentMessage": {
        "mimetype": "application/pdf",
        "fileName": "quote.pdf",
        "caption": "the signed quote",
    }}));
    data["key"]["fromMe"] = json!(true);
    let body = body("messages.upsert", data);
    let policy = Policy {
        accept_from_me: true,
    };
    let Decision::Inbound(inbound) = interpret(integration(), &body, &policy) else {
        panic!("expected an inbound");
    };
    assert_eq!(inbound.event.text, "the signed quote");
}

#[test]
fn event_without_known_content_stays_discarded() {
    for message in [
        json!({"pollUpdateMessage": {"pollCreationMessageKey": {}}}),
        json!({"albumMessage": {"expectedImageCount": 2}}),
        json!({"typeThatDoesNotExistYet": {"x": 1}}),
    ] {
        let body = body("messages.upsert", envelope(message.clone()));
        assert_eq!(
            interpret(integration(), &body, &Policy::default()),
            Decision::Ignored(IgnoreReason::NoContent),
            "{message}"
        );
    }
}

#[test]
fn echo_of_our_own_message_is_discarded() {
    let mut data = envelope(json!({"conversation": "bot reply"}));
    data["key"]["fromMe"] = json!(true);
    let body = body("messages.upsert", data);
    assert_eq!(
        interpret(integration(), &body, &Policy::default()),
        Decision::Ignored(IgnoreReason::FromMe)
    );
    let policy = Policy {
        accept_from_me: true,
    };
    assert!(matches!(
        interpret(integration(), &body, &policy),
        Decision::Inbound(_)
    ));
}

#[test]
fn group_uses_the_jid_as_destination_and_separates_the_sender() {
    let mut data = envelope(json!({"conversation": "good morning, everyone"}));
    data["key"]["remoteJid"] = json!("120363000000000000@g.us");
    data["key"]["participant"] = json!("5511888888888@s.whatsapp.net");
    let body = body("messages.upsert", data);
    let Decision::Inbound(inbound) = interpret(integration(), &body, &Policy::default()) else {
        panic!("expected an inbound");
    };
    assert_eq!(inbound.event.peer, "120363000000000000@g.us");
    assert_eq!(
        inbound.event.sender.as_deref(),
        Some("5511888888888@s.whatsapp.net")
    );
}

#[test]
fn jid_with_device_loses_the_suffix() {
    let mut data = envelope(json!({"conversation": "hi"}));
    data["key"]["remoteJid"] = json!("5511999999999:12@s.whatsapp.net");
    let body = body("messages.upsert", data);
    let Decision::Inbound(inbound) = interpret(integration(), &body, &Policy::default()) else {
        panic!("expected an inbound");
    };
    assert_eq!(inbound.event.peer, "5511999999999");
}

#[test]
fn message_without_id_or_sender_is_discarded() {
    let mut without_id = envelope(json!({"conversation": "hi"}));
    without_id["key"].as_object_mut().unwrap().remove("id");
    assert_eq!(
        interpret(
            integration(),
            &body("messages.upsert", without_id),
            &Policy::default()
        ),
        Decision::Ignored(IgnoreReason::MissingId)
    );

    let mut without_sender = envelope(json!({"conversation": "hi"}));
    without_sender["key"]
        .as_object_mut()
        .unwrap()
        .remove("remoteJid");
    assert_eq!(
        interpret(
            integration(),
            &body("messages.upsert", without_sender),
            &Policy::default()
        ),
        Decision::Ignored(IgnoreReason::MissingSender)
    );
}

#[test]
fn message_without_a_valid_time_is_discarded() {
    let mut data = envelope(json!({"conversation": "hi"}));
    data["messageTimestamp"] = json!("not-a-number");
    assert_eq!(
        interpret(
            integration(),
            &body("messages.upsert", data),
            &Policy::default()
        ),
        Decision::Ignored(IgnoreReason::MissingTimestamp)
    );
}

#[test]
fn unknown_event_is_ignored_with_its_name() {
    let body = body(
        "presence.update",
        json!({"id": "5511999999999@s.whatsapp.net"}),
    );
    assert_eq!(
        interpret(integration(), &body, &Policy::default()),
        Decision::Ignored(IgnoreReason::UnknownEvent("presence.update".to_owned()))
    );
}

#[test]
fn connection_state_becomes_a_state_event() {
    let opened = body("connection.update", json!({"state": "open"}));
    assert!(matches!(
        interpret(integration(), &opened, &Policy::default()),
        Decision::State(StateEvent::Connected { .. })
    ));
    let closed = body("connection.update", json!({"state": "close"}));
    assert!(matches!(
        interpret(integration(), &closed, &Policy::default()),
        Decision::State(StateEvent::Disconnected { .. })
    ));
    let qr = body(
        "qrcode.updated",
        json!({"qrcode": {"base64": "data:image/png;base64,AAAA"}}),
    );
    let Decision::State(StateEvent::Qr { code, .. }) =
        interpret(integration(), &qr, &Policy::default())
    else {
        panic!("expected a QR");
    };
    assert_eq!(code, "data:image/png;base64,AAAA");
}

#[test]
fn webhook_secret_is_checked() {
    let secret = Secret::new("webhook-secret".to_owned());
    assert_eq!(check_secret(&secret, Some("webhook-secret")), Ok(()));
    assert_eq!(
        check_secret(&secret, Some("other")),
        Err(WebhookError::SecretMismatch)
    );
    assert_eq!(
        check_secret(&secret, None),
        Err(WebhookError::SecretMissing)
    );
    assert_eq!(
        check_secret(&Secret::new(String::new()), Some("anything")),
        Err(WebhookError::NoSecretConfigured)
    );
}

#[test]
fn embedded_attachment_carries_the_content_in_base64() {
    let attachment = embedded_attachment("note.pdf", "application/pdf", b"%PDF-1.4");
    let InboundAttachment::Bytes {
        name,
        mime,
        data_base64: encoded_data,
    } = attachment
    else {
        panic!("expected bytes");
    };
    assert_eq!(name, "note.pdf");
    assert_eq!(mime, "application/pdf");
    assert!(!encoded_data.is_empty());
}

#[test]
fn redelivery_of_the_same_webhook_produces_the_same_external_id() {
    let integration = integration();
    let body = body(
        "messages.upsert",
        envelope(json!({"conversation": "hi, I need help"})),
    );
    let Decision::Inbound(first) = interpret(integration, &body, &Policy::default()) else {
        panic!("expected an inbound");
    };
    let Decision::Inbound(second) = interpret(integration, &body, &Policy::default()) else {
        panic!("expected an inbound");
    };
    assert_eq!(first.event.external_id, second.event.external_id);
    assert_eq!(first.event.peer, second.event.peer);
    assert_eq!(first.event.occurred_at, second.event.occurred_at);
}

fn message_with_name(name: Value, from_me: bool, jid: &str) -> Value {
    let mut data = envelope(json!({"conversation": "hi"}));
    data["key"]["remoteJid"] = json!(jid);
    data["key"]["fromMe"] = json!(from_me);
    data["pushName"] = name;
    data
}

fn push_name_of(data: Value) -> Option<String> {
    let body = body("messages.upsert", data);
    let Decision::Inbound(inbound) = interpret(integration(), &body, &Policy::default()) else {
        panic!("expected an inbound");
    };
    inbound
        .event
        .metadata
        .get("push_name")
        .and_then(Value::as_str)
        .map(str::to_owned)
}

#[test]
fn push_name_of_an_individual_contact_goes_to_metadata_without_surrounding_spaces() {
    let data = message_with_name(
        json!("  Ana Customer  "),
        false,
        "5511999999999@s.whatsapp.net",
    );
    assert_eq!(push_name_of(data).as_deref(), Some("Ana Customer"));
}

#[test]
fn push_name_of_a_message_from_our_own_device_is_not_kept() {
    let body = body(
        "messages.upsert",
        message_with_name(json!("Store Owner"), true, "5511999999999@s.whatsapp.net"),
    );
    let policy = Policy {
        accept_from_me: true,
    };
    let Decision::Inbound(inbound) = interpret(integration(), &body, &policy) else {
        panic!("expected an inbound");
    };
    assert!(inbound.event.metadata.get("push_name").is_none());
}

#[test]
fn group_push_name_is_not_kept_because_it_is_the_sender_name() {
    let data = message_with_name(json!("Group Member"), false, "120363000000@g.us");
    assert_eq!(push_name_of(data), None);
}

#[test]
fn without_push_name_or_with_only_spaces_the_field_does_not_exist() {
    let without_name = message_with_name(Value::Null, false, "5511999999999@s.whatsapp.net");
    assert_eq!(push_name_of(without_name), None);
    let only_spaces = message_with_name(json!("   "), false, "5511999999999@s.whatsapp.net");
    assert_eq!(push_name_of(only_spaces), None);
}

#[test]
fn lid_with_remote_jid_alt_uses_the_alt_phone_as_peer() {
    let mut data = envelope(json!({"conversation": "hi"}));
    data["key"]["remoteJid"] = json!("123456789012345@lid");
    data["key"]["remoteJidAlt"] = json!("5511999999999@s.whatsapp.net");
    let body = body("messages.upsert", data);
    let Decision::Inbound(inbound) = interpret(integration(), &body, &Policy::default()) else {
        panic!("expected an inbound");
    };
    assert_eq!(inbound.event.peer, "5511999999999");
    assert_eq!(
        inbound.event.metadata["remote_jid"],
        json!("123456789012345@lid")
    );
}

#[test]
fn lid_without_remote_jid_alt_keeps_the_full_lid_jid_as_peer() {
    let mut data = envelope(json!({"conversation": "hi"}));
    data["key"]["remoteJid"] = json!("123456789012345@lid");
    let payload = body("messages.upsert", data.clone());
    let Decision::Inbound(inbound) = interpret(integration(), &payload, &Policy::default()) else {
        panic!("expected an inbound");
    };
    assert_eq!(inbound.event.peer, "123456789012345@lid");
    assert!(inbound.event.peer.contains("@lid"));
    assert!(
        !inbound
            .event
            .peer
            .chars()
            .all(|character| character.is_ascii_digit())
    );

    let mut empty_alt = data;
    empty_alt["key"]["remoteJidAlt"] = json!("");
    let payload = body("messages.upsert", empty_alt);
    let Decision::Inbound(inbound) = interpret(integration(), &payload, &Policy::default()) else {
        panic!("expected an inbound");
    };
    assert_eq!(inbound.event.peer, "123456789012345@lid");
}

#[test]
fn newsletter_and_status_broadcast_are_ignored() {
    for jid in ["1234567890@newsletter", "status@broadcast"] {
        let mut data = envelope(json!({"conversation": "hi"}));
        data["key"]["remoteJid"] = json!(jid);
        let body = body("messages.upsert", data);
        assert!(
            matches!(
                interpret(integration(), &body, &Policy::default()),
                Decision::Ignored(_)
            ),
            "{jid}"
        );
    }
}

#[test]
fn refused_connection_state_is_disconnected() {
    let refused = body("connection.update", json!({"state": "refused"}));
    assert!(matches!(
        interpret(integration(), &refused, &Policy::default()),
        Decision::State(StateEvent::Disconnected { .. })
    ));
}
