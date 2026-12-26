use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use poph_store::{
    Conversation, ConversationStatus, NewConversation, OutboxItem, Page, Received, Store,
};
use poph_types::{
    AgentId, ConversationId, EventSink, InboundEvent, Integration, IntegrationError,
    IntegrationEvent, IntegrationId, OrgId, OutboundCommand, Presence, SendFile, SendText,
    SetPresence, StateEvent,
};
use serde_json::Value;
use tokio::sync::mpsc;

use crate::entry_output::{Flow, OutputTransport, ReceivedMessage, SendFailure, SendFuture};
use crate::error::TransitionOutcome;

const QUEUE_EVENTS: usize = 1024;

const PAGES_SEARCH: u32 = 50;

const CAP_CACHE: usize = 4096;

pub struct SendByChannel {
    store: Arc<Store>,
    channel: Arc<dyn Integration>,
}

impl SendByChannel {
    pub fn new(store: Arc<Store>, channel: Arc<dyn Integration>) -> Self {
        Self { store, channel }
    }

    pub fn channel(&self) -> &Arc<dyn Integration> {
        &self.channel
    }
}

impl OutputTransport for SendByChannel {
    fn send(&self, item: OutboxItem) -> SendFuture {
        let store = Arc::clone(&self.store);
        let channel = Arc::clone(&self.channel);
        Box::pin(async move {
            let peer = peer_of_conversation(&store, &item)?;
            let idempotency = idempotency_key(&item);
            let command = command_item(&item, &peer, &idempotency)?;
            let result = match &command {
                OutboundCommand::Text(c) => channel.send_text(c.clone()).await,
                OutboundCommand::File(c) => channel.send_file(c.clone()).await,
                OutboundCommand::Presence(c) => channel.set_presence(c.clone()).await,
            };
            result.map_err(|error| failure(&error))
        })
    }
}

pub fn idempotency_key(item: &OutboxItem) -> String {
    format!("{}:{}", item.turn_id, item.seq)
}

fn peer_of_conversation(
    store: &Store,
    item: &OutboxItem,
) -> std::result::Result<String, SendFailure> {
    let conversation = store
        .conversations()
        .get(item.org_id, item.conversation_id)
        .map_err(|error| {
            SendFailure::definitive(format!("could not read the conversation: {error}"))
        })?;
    conversation.external_peer.clone().ok_or_else(|| {
        SendFailure::definitive(format!(
            "the conversation `{}` has no customer identifier in the channel (peer)",
            item.conversation_id
        ))
    })
}

pub fn command_item(
    item: &OutboxItem,
    peer: &str,
    idempotency: &str,
) -> std::result::Result<OutboundCommand, SendFailure> {
    let value: Value = serde_json::from_str(&item.content_json).map_err(|error| {
        SendFailure::definitive(format!("invalid output item payload: {error}"))
    })?;
    match item.kind.as_str() {
        "text" => {
            let text = value
                .get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| SendFailure::definitive("output item `text` without `texto`"))?;
            Ok(OutboundCommand::Text(SendText {
                idempotency: idempotency.to_owned(),
                peer: peer.to_owned(),
                text: text.to_owned(),
                reply: None,
            }))
        }
        "file" => {
            let field = |name: &str| {
                value
                    .get(name)
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .ok_or_else(|| {
                        SendFailure::definitive(format!("output item `file` without `{name}`"))
                    })
            };
            let size_bytes = value
                .get("size_bytes")
                .and_then(Value::as_u64)
                .ok_or_else(|| {
                    SendFailure::definitive("output item `file` without `size_bytes`")
                })?;
            Ok(OutboundCommand::File(SendFile {
                idempotency: idempotency.to_owned(),
                peer: peer.to_owned(),
                name: field("name")?,
                mime: field("mime")?,
                size_bytes,
                sha256: field("sha256")?,
                blob_ref: field("blob_ref")?,
                caption: value
                    .get("caption")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                reply: None,
            }))
        }
        "presence" => {
            let state = match value.get("state").and_then(Value::as_str) {
                Some("paused") => Presence::Paused,
                Some("typing") => Presence::Typing,
                other => {
                    return Err(SendFailure::definitive(format!(
                        "output item `presence` with unknown state: {other:?}"
                    )));
                }
            };
            Ok(OutboundCommand::Presence(SetPresence {
                peer: peer.to_owned(),
                state,
            }))
        }
        other => Err(SendFailure::definitive(format!(
            "output item with unknown type: `{other}`"
        ))),
    }
}

fn failure(error: &IntegrationError) -> SendFailure {
    if error.is_transient() {
        SendFailure::transient(error.to_string())
    } else {
        SendFailure::definitive(error.to_string())
    }
}

pub trait ResolverConversation: Send + Sync + 'static {
    fn resolver(&self, org: OrgId, event: &InboundEvent) -> TransitionOutcome<ConversationId>;
}

pub struct ConversationChannel {
    store: Arc<Store>,
    agent: AgentId,
    channel: String,
    integration: Option<IntegrationId>,
    cache: Mutex<HashMap<String, ConversationId>>,
}

impl ConversationChannel {
    pub fn new(
        store: Arc<Store>,
        agent: AgentId,
        channel: impl Into<String>,
        integration: Option<IntegrationId>,
    ) -> Self {
        Self {
            store,
            agent,
            channel: channel.into(),
            integration,
            cache: Mutex::new(HashMap::new()),
        }
    }

    pub fn em_cache(&self) -> usize {
        self.cache
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .len()
    }

    fn do_cache(&self, org: OrgId, peer: &str) -> Option<ConversationId> {
        let lembrada = {
            let cache = self
                .cache
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            cache.get(peer).copied()
        }?;
        let conversation = self.store.conversations().get(org, lembrada).ok();
        let vale = conversation.is_some_and(|conversation| {
            conversation.channel == self.channel
                && conversation.external_peer.as_deref() == Some(peer)
                && conversation.status == ConversationStatus::Open
        });
        if vale {
            return Some(lembrada);
        }
        if let Ok(mut cache) = self.cache.lock() {
            cache.remove(peer);
        }
        None
    }

    fn lembrar(&self, peer: &str, conversation: ConversationId) {
        let Ok(mut cache) = self.cache.lock() else {
            return;
        };
        if cache.len() >= CAP_CACHE {
            cache.clear();
        }
        cache.insert(peer.to_owned(), conversation);
    }
}

impl ResolverConversation for ConversationChannel {
    fn resolver(&self, org: OrgId, event: &InboundEvent) -> TransitionOutcome<ConversationId> {
        if let Some(conversation) = self.do_cache(org, &event.peer) {
            return Ok(conversation);
        }
        if let Some(conversation) = self.procurar(org, &event.peer)? {
            self.lembrar(&event.peer, conversation.id);
            return Ok(conversation.id);
        }
        let new = self.store.conversations().create(
            org,
            NewConversation {
                agent_id: self.agent,
                integration_id: self.integration,
                channel: self.channel.clone(),
                external_peer: Some(event.peer.clone()),
                target_department: None,
            },
        )?;
        self.lembrar(&event.peer, new.id);
        Ok(new.id)
    }
}

impl ConversationChannel {
    fn procurar(&self, org: OrgId, peer: &str) -> TransitionOutcome<Option<Conversation>> {
        let mut after = None;
        let mut found: Option<Conversation> = None;
        for _ in 0..PAGES_SEARCH {
            let page = Page { after, limit: 200 };
            let conversations = self.store.conversations().list(org, None, page)?;
            if conversations.is_empty() {
                break;
            }
            after = conversations
                .last()
                .map(|conversation| conversation.id.as_uuid());
            for conversation in conversations {
                if conversation.channel != self.channel
                    || conversation.external_peer.as_deref() != Some(peer)
                {
                    continue;
                }
                if conversation.status == ConversationStatus::Open {
                    return Ok(Some(conversation));
                }
                found.get_or_insert(conversation);
            }
            if after.is_none() {
                break;
            }
        }
        Ok(found)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EntryReport {
    pub received: u64,
    pub stored: u64,
    pub duplicated: u64,
    pub refused: u64,
    pub failures: u64,
    pub states: u64,
    pub with_attachment: u64,
}

#[derive(Debug, Default)]
struct Counters {
    received: AtomicU64,
    stored: AtomicU64,
    duplicated: AtomicU64,
    refused: AtomicU64,
    failures: AtomicU64,
    states: AtomicU64,
    with_attachment: AtomicU64,
}

impl Counters {
    fn report(&self) -> EntryReport {
        EntryReport {
            received: self.received.load(Ordering::Relaxed),
            stored: self.stored.load(Ordering::Relaxed),
            duplicated: self.duplicated.load(Ordering::Relaxed),
            refused: self.refused.load(Ordering::Relaxed),
            failures: self.failures.load(Ordering::Relaxed),
            states: self.states.load(Ordering::Relaxed),
            with_attachment: self.with_attachment.load(Ordering::Relaxed),
        }
    }
}

pub struct InboxChannel {
    flow: Flow,
    org: OrgId,
    resolver: Arc<dyn ResolverConversation>,
    sender: mpsc::Sender<InboundEvent>,
    counters: Arc<Counters>,
    last_state: Mutex<Option<StateEvent>>,
}

impl InboxChannel {
    pub fn start(flow: Flow, org: OrgId, resolver: Arc<dyn ResolverConversation>) -> Arc<Self> {
        let (sender, mut receiver) = mpsc::channel(QUEUE_EVENTS);
        let counters = Arc::new(Counters::default());
        let channel = Arc::new(Self {
            flow,
            org,
            resolver,
            sender,
            counters: Arc::clone(&counters),
            last_state: Mutex::new(None),
        });
        let gravador = Arc::clone(&channel);
        tokio::spawn(async move {
            while let Some(event) = receiver.recv().await {
                gravador.write(event);
            }
        });
        channel
    }

    pub fn counters(&self) -> EntryReport {
        self.counters.report()
    }

    pub fn last_state(&self) -> Option<StateEvent> {
        self.last_state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone()
    }

    pub fn write(&self, event: InboundEvent) -> Option<Received> {
        let conversation = match self.resolver.resolver(self.org, &event) {
            Ok(conversation) => conversation,
            Err(error) => {
                self.counters.failures.fetch_add(1, Ordering::Relaxed);
                tracing::warn!(
                    org = %self.org,
                    integration = %event.integration,
                    external_id = %event.external_id,
                    %error,
                    "could not resolve the conversation of the input event"
                );
                return None;
            }
        };
        if !event.attachments.is_empty() {
            self.counters
                .with_attachment
                .fetch_add(1, Ordering::Relaxed);
        }
        let received = ReceivedMessage {
            integration_id: event.integration,
            external_id: event.external_id.clone(),
            conversation,
            text: event.text.clone(),
            attachments_json: attachments_json(&event),
        };
        let reply = event
            .reply
            .as_ref()
            .map(poph_store::InboundReply::from_wire);
        match self
            .flow
            .receive_message_with_reply(self.org, received, reply)
        {
            Ok(stored) => match stored.situation {
                Received::New => {
                    self.counters.stored.fetch_add(1, Ordering::Relaxed);
                    Some(Received::New)
                }
                Received::Duplicate => {
                    self.counters.duplicated.fetch_add(1, Ordering::Relaxed);
                    Some(Received::Duplicate)
                }
            },
            Err(error) => {
                self.counters.failures.fetch_add(1, Ordering::Relaxed);
                tracing::warn!(
                    org = %self.org,
                    integration = %event.integration,
                    external_id = %event.external_id,
                    %error,
                    "could not store the input event in the inbox"
                );
                None
            }
        }
    }
}

impl EventSink for InboxChannel {
    fn receive(&self, event: IntegrationEvent) {
        match event {
            IntegrationEvent::Inbound(entry) => match self.sender.try_send(entry) {
                Ok(()) => {
                    self.counters.received.fetch_add(1, Ordering::Relaxed);
                }
                Err(error) => {
                    self.counters.refused.fetch_add(1, Ordering::Relaxed);
                    tracing::warn!(%error, "input queue full: channel event refused");
                }
            },
            IntegrationEvent::State(state) => {
                self.counters.states.fetch_add(1, Ordering::Relaxed);
                *self
                    .last_state
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner()) = Some(state);
            }
        }
    }
}

fn attachments_json(event: &InboundEvent) -> String {
    if event.attachments.is_empty() {
        return "[]".to_owned();
    }
    serde_json::to_string(&event.attachments).unwrap_or_else(|_| "[]".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use poph_store::OutboxState;
    use poph_types::{OutboxId, TurnId};

    fn item(kind: &str, content: Value) -> OutboxItem {
        OutboxItem {
            id: OutboxId::generate(),
            org_id: OrgId::generate(),
            conversation_id: ConversationId::generate(),
            turn_id: TurnId::generate(),
            seq: 3,
            kind: kind.to_owned(),
            content_json: content.to_string(),
            state: OutboxState::Pending,
            attempts: 0,
            last_error: None,
            created_at: 0,
            sent_at: None,
        }
    }

    #[test]
    fn text_becomes_send_text_with_a_key_of_outbox() {
        let item = item("text", serde_json::json!({"text": "hello"}));
        let command = command_item(&item, "5511", &idempotency_key(&item)).unwrap();
        let OutboundCommand::Text(text) = command else {
            panic!("expected send_text");
        };
        assert_eq!(text.peer, "5511");
        assert_eq!(text.text, "hello");
        assert_eq!(text.idempotency, format!("{}:3", item.turn_id));
    }

    #[test]
    fn file_becomes_send_file_with_o_blob() {
        let item = item(
            "file",
            serde_json::json!({
                "blob_ref": "org/sha",
                "file_id": "01a1f6a5-cd9b-7000-8000-000000000000",
                "name": "manual.pdf",
                "mime": "application/pdf",
                "size_bytes": 1234,
                "sha256": "a".repeat(64),
                "caption": "goes with it"
            }),
        );
        let command = command_item(&item, "5511", "t:1").unwrap();
        let OutboundCommand::File(file) = command else {
            panic!("expected send_file");
        };
        assert_eq!(file.name, "manual.pdf");
        assert_eq!(file.blob_ref, "org/sha");
        assert_eq!(file.size_bytes, 1234);
        assert_eq!(file.caption.as_deref(), Some("goes with it"));
    }

    #[test]
    fn presence_kind_unknown() {
        let command = command_item(
            &item("presence", serde_json::json!({"state": "typing"})),
            "5511",
            "t:2",
        )
        .unwrap();
        assert!(matches!(command, OutboundCommand::Presence(_)));

        let error = command_item(&item("text", serde_json::json!({})), "5511", "t:2").unwrap_err();
        assert!(!error.transient, "an unknown type must not be retried");
    }

    #[test]
    fn text_without_field_failure_definitive() {
        let error = command_item(
            &item("text", serde_json::json!({"other": 1})),
            "5511",
            "t:1",
        )
        .unwrap_err();
        assert!(!error.transient);
        assert!(error.reason.contains("`texto`"), "{}", error.reason);
    }

    #[test]
    fn attachment_event_stays_descrito_towards_message() {
        let event = InboundEvent {
            integration: IntegrationId::generate(),
            external_id: "abc".to_owned(),
            peer: "5511".to_owned(),
            sender: None,
            text: "segue".to_owned(),
            attachments: vec![poph_types::InboundAttachment::Blob {
                name: "manual.pdf".to_owned(),
                mime: "application/pdf".to_owned(),
                sha256: "a".repeat(64),
                size_bytes: 10,
            }],
            occurred_at: 1,
            metadata: Value::Null,
            reply: None,
        };
        let json = attachments_json(&event);
        assert!(json.contains("manual.pdf"), "{json}");

        let without = InboundEvent {
            attachments: Vec::new(),
            ..event
        };
        assert_eq!(attachments_json(&without), "[]");
    }
}
