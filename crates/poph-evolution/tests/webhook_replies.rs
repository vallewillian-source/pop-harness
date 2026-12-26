use std::path::PathBuf;

use base64::Engine as _;
use poph_evolution::webhook::{Decision, IgnoreReason, Policy, interpret, interpret_media};
use poph_types::{InboundEvent, InboundReply, IntegrationId, ReplyKind, ReplyThumbnail};
use serde_json::{Value, json};

const THUMB_B64: &str = "/9j/4AAQSkZJRgAB";

fn fixture(name: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/replies")
        .join(name);
    let raw = std::fs::read_to_string(path).expect("reply fixture");
    serde_json::from_str(&raw).expect("reply fixture is JSON")
}

fn thumb() -> Option<ReplyThumbnail> {
    Some(ReplyThumbnail {
        mime: "image/jpeg".to_owned(),
        data: THUMB_B64.to_owned(),
    })
}

fn inbound(body: &Value) -> InboundEvent {
    let policy = Policy {
        accept_from_me: true,
    };
    match interpret_media(IntegrationId::generate(), body, &policy) {
        Decision::Inbound(entry) => {
            assert_eq!(entry.event.validate(), Ok(()));
            entry.event
        }
        other => panic!("expected an inbound event, got {other:?}"),
    }
}

fn reply_of(name: &str) -> InboundReply {
    inbound(&fixture(name))
        .reply
        .expect("fixture carries a reply")
}

fn inline_body(data: Value) -> Value {
    json!({
        "event": "messages.upsert",
        "instance": "fixture-instance",
        "data": data,
    })
}

fn inline_text(context: Value) -> Value {
    inline_body(json!({
        "key": {"remoteJid": "5511000000001@s.whatsapp.net", "fromMe": false, "id": "INLINE-1"},
        "pushName": "Fixture Customer",
        "message": {"conversation": "Inline reply text"},
        "messageTimestamp": 1795177200,
        "contextInfo": context,
    }))
}

#[test]
fn text_reply_comes_from_data_context_info() {
    let event = inbound(&fixture("text_reply.json"));
    assert_eq!(
        event.reply,
        Some(InboundReply {
            external_id: "FIXTURE-QUOTED-TEXT-1".to_owned(),
            peer: None,
            from_account: false,
            author_address: Some("5511000000001".to_owned()),
            author_name: Some("Fixture Customer".to_owned()),
            kind: ReplyKind::Text,
            text: Some("Is Tuesday morning fine for the visit?".to_owned()),
            duration_ms: None,
            file_name: None,
            mime: None,
            thumbnail: None,
        })
    );
}

#[test]
fn text_reply_comes_from_message_context_info() {
    let reply = reply_of("text_reply_inner.json");
    assert_eq!(reply.external_id, "FIXTURE-QUOTED-TEXT-2");
    assert_eq!(reply.kind, ReplyKind::Text);
    assert_eq!(reply.text.as_deref(), Some("Morning or afternoon?"));
    assert!(!reply.from_account);
}

#[test]
fn image_reply_carries_caption_file_and_base64_thumbnail() {
    let reply = reply_of("image_reply.json");
    assert_eq!(reply.kind, ReplyKind::Image);
    assert_eq!(reply.text.as_deref(), Some("This is the gate"));
    assert_eq!(reply.file_name.as_deref(), Some("gate.jpg"));
    assert_eq!(reply.mime.as_deref(), Some("image/jpeg"));
    assert_eq!(reply.thumbnail, thumb());
}

#[test]
fn video_reply_reads_duration_and_indexed_thumbnail() {
    let reply = reply_of("video_reply.json");
    assert_eq!(reply.kind, ReplyKind::Video);
    assert_eq!(reply.text.as_deref(), Some("Yard video"));
    assert_eq!(reply.file_name.as_deref(), Some("yard.mp4"));
    assert_eq!(reply.mime.as_deref(), Some("video/mp4"));
    assert_eq!(reply.duration_ms, Some(31_000));
    assert_eq!(reply.thumbnail, thumb());
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(&reply.thumbnail.expect("thumbnail").data)
        .expect("thumbnail is base64");
    assert_eq!(
        decoded,
        vec![255, 216, 255, 224, 0, 16, 74, 70, 73, 70, 0, 1]
    );
}

#[test]
fn gif_reply_reads_buffer_thumbnail() {
    let reply = reply_of("gif_reply.json");
    assert_eq!(reply.kind, ReplyKind::Gif);
    assert_eq!(reply.text.as_deref(), Some("Looping clip"));
    assert_eq!(reply.duration_ms, Some(2_000));
    assert_eq!(reply.thumbnail, thumb());
}

#[test]
fn sticker_reply_carries_mime_and_thumbnail() {
    let reply = reply_of("sticker_reply.json");
    assert_eq!(reply.kind, ReplyKind::Sticker);
    assert_eq!(reply.mime.as_deref(), Some("image/webp"));
    assert_eq!(reply.text, None);
    assert_eq!(reply.thumbnail, thumb());
}

#[test]
fn voice_reply_reads_ptt_duration() {
    let reply = reply_of("voice_reply.json");
    assert_eq!(reply.kind, ReplyKind::Voice);
    assert_eq!(reply.duration_ms, Some(17_000));
    assert_eq!(reply.mime.as_deref(), Some("audio/ogg; codecs=opus"));
}

#[test]
fn audio_reply_reads_string_seconds_and_file_name() {
    let reply = reply_of("audio_reply.json");
    assert_eq!(reply.kind, ReplyKind::Audio);
    assert_eq!(reply.duration_ms, Some(42_000));
    assert_eq!(reply.file_name.as_deref(), Some("recording.mp3"));
    assert_eq!(reply.mime.as_deref(), Some("audio/mpeg"));
}

#[test]
fn document_reply_carries_caption_name_and_mime() {
    let reply = reply_of("document_reply.json");
    assert_eq!(reply.kind, ReplyKind::Document);
    assert_eq!(reply.text.as_deref(), Some("Signed contract"));
    assert_eq!(reply.file_name.as_deref(), Some("contract.pdf"));
    assert_eq!(reply.mime.as_deref(), Some("application/pdf"));
    assert_eq!(reply.thumbnail, None);
}

#[test]
fn document_with_caption_envelope_reply_is_read_inside() {
    let reply = reply_of("document_caption_reply.json");
    assert_eq!(reply.external_id, "FIXTURE-QUOTED-DOC-2");
    assert_eq!(reply.kind, ReplyKind::Text);
    assert_eq!(reply.text.as_deref(), Some("Please send the invoice"));
}

#[test]
fn ephemeral_envelope_reply_is_read_inside() {
    let reply = reply_of("ephemeral_reply.json");
    assert_eq!(reply.kind, ReplyKind::Image);
    assert_eq!(reply.text.as_deref(), Some("Label photo"));
    assert_eq!(reply.file_name.as_deref(), Some("label.png"));
    assert_eq!(reply.mime.as_deref(), Some("image/png"));
    assert_eq!(reply.thumbnail, None);
}

#[test]
fn lid_chat_reply_to_the_account_is_from_account() {
    let event = inbound(&fixture("lid_reply.json"));
    assert_eq!(event.peer, "5511000000099");
    let reply = event.reply.expect("reply");
    assert!(reply.from_account);
    assert_eq!(reply.author_address.as_deref(), Some("5511990000000"));
    assert_eq!(reply.author_name, None);
    assert_eq!(reply.peer, None);
    assert_eq!(reply.text.as_deref(), Some("Is morning fine?"));
}

#[test]
fn group_reply_names_the_participant_author() {
    let event = inbound(&fixture("group_reply.json"));
    assert_eq!(
        event.sender.as_deref(),
        Some("5511000000003@s.whatsapp.net")
    );
    let reply = event.reply.expect("reply");
    assert!(!reply.from_account);
    assert_eq!(reply.author_address.as_deref(), Some("5511000000002"));
    assert_eq!(reply.author_name, None);
    assert_eq!(reply.kind, ReplyKind::Image);
    assert_eq!(reply.thumbnail, thumb());
}

#[test]
fn group_reply_matching_own_lid_forms_is_from_account() {
    let reply = reply_of("group_own_reply.json");
    assert!(reply.from_account);
    assert_eq!(reply.author_address.as_deref(), Some("5511990000000"));
    assert_eq!(reply.text.as_deref(), Some("Our earlier note"));
}

#[test]
fn status_quote_fills_the_peer() {
    let reply = reply_of("status_reply.json");
    assert_eq!(reply.peer.as_deref(), Some("status@broadcast"));
    assert_eq!(reply.kind, ReplyKind::Image);
    assert_eq!(reply.author_address.as_deref(), Some("5511000000001"));
}

#[test]
fn other_chat_quote_fills_the_peer() {
    let reply = reply_of("other_chat_reply.json");
    assert_eq!(reply.peer.as_deref(), Some("5511000000009"));
    assert_eq!(reply.author_address.as_deref(), Some("5511000000001"));
    assert_eq!(reply.author_name.as_deref(), Some("Fixture Customer"));
}

#[test]
fn ad_announcement_without_stanza_id_has_no_reply() {
    let event = inbound(&fixture("ad_announcement.json"));
    assert_eq!(event.text, "I saw your ad");
    assert_eq!(event.reply, None);
}

#[test]
fn button_quote_is_read_as_text() {
    let reply = reply_of("button_reply.json");
    assert_eq!(reply.kind, ReplyKind::Text);
    assert_eq!(reply.text.as_deref(), Some("Book a visit"));
}

#[test]
fn quote_without_quoted_message_is_other() {
    let reply = reply_of("quoted_without_message.json");
    assert_eq!(reply.kind, ReplyKind::Other);
    assert_eq!(reply.external_id, "FIXTURE-QUOTED-BAR-1");
    assert_eq!(reply.author_address.as_deref(), Some("5511000000001"));
    assert_eq!(reply.text, None);
    assert_eq!(reply.thumbnail, None);
}

#[test]
fn malformed_stanza_keeps_the_message_without_reply() {
    let event = inbound(&fixture("malformed_stanza.json"));
    assert_eq!(event.text, "Still readable");
    assert_eq!(event.reply, None);
}

#[test]
fn malformed_thumbnail_drops_only_the_thumbnail() {
    let reply = reply_of("malformed_thumbnail.json");
    assert_eq!(reply.kind, ReplyKind::Image);
    assert_eq!(reply.text.as_deref(), Some("Gate again"));
    assert_eq!(reply.file_name.as_deref(), Some("gate-again.jpg"));
    assert_eq!(reply.thumbnail, None);
}

#[test]
fn device_reply_quoting_the_contact_is_not_from_account() {
    let reply = reply_of("device_reply.json");
    assert!(!reply.from_account);
    assert_eq!(reply.author_address.as_deref(), Some("5511000000001"));
    assert_eq!(reply.author_name, None);
    assert_eq!(reply.kind, ReplyKind::Image);
    assert_eq!(reply.thumbnail, thumb());
}

#[test]
fn legacy_interpret_also_reads_the_reply() {
    let body = fixture("text_reply.json");
    let decision = interpret(IntegrationId::generate(), &body, &Policy::default());
    let Decision::Inbound(entry) = decision else {
        panic!("expected an inbound event, got {decision:?}");
    };
    assert_eq!(
        entry.event.reply.as_ref().map(|reply| reply.kind),
        Some(ReplyKind::Text)
    );
}

#[test]
fn legacy_interpret_still_refuses_from_me_without_the_policy() {
    let body = fixture("device_reply.json");
    let decision = interpret(IntegrationId::generate(), &body, &Policy::default());
    assert_eq!(decision, Decision::Ignored(IgnoreReason::FromMe));
}

#[test]
fn plain_message_has_no_reply() {
    let body = inline_body(json!({
        "key": {"remoteJid": "5511000000001@s.whatsapp.net", "fromMe": false, "id": "INLINE-PLAIN"},
        "pushName": "Fixture Customer",
        "message": {"conversation": "No quote here"},
        "messageTimestamp": 1795177200,
    }));
    assert_eq!(inbound(&body).reply, None);
}

#[test]
fn context_info_string_is_no_reply() {
    let body = inline_text(json!("oops"));
    let event = inbound(&body);
    assert_eq!(event.text, "Inline reply text");
    assert_eq!(event.reply, None);
}

#[test]
fn empty_stanza_id_is_no_reply() {
    let body = inline_text(json!({
        "stanzaId": "  ",
        "participant": "5511000000001@s.whatsapp.net",
        "quotedMessage": {"conversation": "Ignored"},
    }));
    assert_eq!(inbound(&body).reply, None);
}

#[test]
fn quoted_message_string_is_a_bare_quote() {
    let body = inline_text(json!({
        "stanzaId": "INLINE-QUOTED-1",
        "participant": "5511000000001@s.whatsapp.net",
        "quotedMessage": "oops",
    }));
    let reply = inbound(&body).reply.expect("reply");
    assert_eq!(reply.kind, ReplyKind::Other);
    assert_eq!(reply.text, None);
}

#[test]
fn numeric_participant_is_ignored() {
    let body = inline_text(json!({
        "stanzaId": "INLINE-QUOTED-2",
        "participant": 5511000000001u64,
        "quotedMessage": {"conversation": "Still quoted"},
    }));
    let reply = inbound(&body).reply.expect("reply");
    assert!(!reply.from_account);
    assert_eq!(reply.author_address, None);
    assert_eq!(reply.text.as_deref(), Some("Still quoted"));
}

#[test]
fn long_quoted_text_is_capped_at_600_characters() {
    let body = inline_text(json!({
        "stanzaId": "INLINE-QUOTED-3",
        "participant": "5511000000001@s.whatsapp.net",
        "quotedMessage": {"conversation": "a".repeat(700)},
    }));
    let reply = inbound(&body).reply.expect("reply");
    let text = reply.text.expect("text");
    assert_eq!(text.chars().count(), 600);
}

#[test]
fn oversize_thumbnail_is_dropped() {
    let encoded = base64::engine::general_purpose::STANDARD.encode(vec![7u8; 20_480]);
    let body = inline_text(json!({
        "stanzaId": "INLINE-QUOTED-4",
        "participant": "5511000000001@s.whatsapp.net",
        "quotedMessage": {"imageMessage": {
            "mimetype": "image/jpeg",
            "jpegThumbnail": encoded,
        }},
    }));
    let reply = inbound(&body).reply.expect("reply");
    assert_eq!(reply.kind, ReplyKind::Image);
    assert_eq!(reply.thumbnail, None);
}

#[test]
fn indexed_thumbnail_out_of_range_is_dropped() {
    let body = inline_text(json!({
        "stanzaId": "INLINE-QUOTED-5",
        "participant": "5511000000001@s.whatsapp.net",
        "quotedMessage": {"imageMessage": {
            "mimetype": "image/jpeg",
            "jpegThumbnail": {"0": 999},
        }},
    }));
    let reply = inbound(&body).reply.expect("reply");
    assert_eq!(reply.thumbnail, None);
}

#[test]
fn view_once_envelope_reply_is_read_inside() {
    let body = inline_body(json!({
        "key": {"remoteJid": "5511000000001@s.whatsapp.net", "fromMe": false, "id": "INLINE-VIEW-1"},
        "pushName": "Fixture Customer",
        "message": {"viewOnceMessage": {"message": {"imageMessage": {
            "mimetype": "image/jpeg",
            "fileLength": "102400",
            "contextInfo": {
                "stanzaId": "INLINE-QUOTED-6",
                "participant": "5511000000001@s.whatsapp.net",
                "quotedMessage": {"conversation": "The disappearing photo note"},
            },
        }}}},
        "messageTimestamp": 1795177200,
    }));
    let reply = inbound(&body).reply.expect("reply");
    assert_eq!(reply.kind, ReplyKind::Text);
    assert_eq!(reply.text.as_deref(), Some("The disappearing photo note"));
}
