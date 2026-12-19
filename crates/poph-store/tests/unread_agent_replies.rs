use std::path::PathBuf;

use poph_store::{
    Direction, FilterConversations, HumanMessageOutcome, NewAgent, NewConversation, NewMessage,
    NewOrg, NewOutboxItem, Origin, Page, Role, Store,
};
use poph_types::{AgentId, ConversationId, MessageId, OrgId};

struct Scenario {
    folder: PathBuf,
    store: Store,
    org: OrgId,
    agent: AgentId,
}

impl Scenario {
    fn new(label: &str) -> Self {
        let folder = std::env::temp_dir().join(format!(
            "poph-unread-reply-{label}-{}-{}",
            std::process::id(),
            AgentId::generate()
        ));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).expect("creates the folder");
        let store = Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
            .expect("opens the database");
        let org = store
            .orgs()
            .create(NewOrg {
                name: "Org unread".to_owned(),
                slug: "org-unread".to_owned(),
                config_json: "{}".to_owned(),
            })
            .expect("creates the org")
            .id;
        let agent = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: "Agent unread".to_owned(),
                    slug: "agent-unread".to_owned(),
                    ..NewAgent::default()
                },
            )
            .expect("creates the agent")
            .id;
        Self {
            folder,
            store,
            org,
            agent,
        }
    }

    fn conversation(&self) -> ConversationId {
        self.store
            .conversations()
            .create(
                self.org,
                NewConversation {
                    agent_id: self.agent,
                    integration_id: None,
                    channel: "whatsapp".to_owned(),
                    external_peer: None,
                    target_department: None,
                },
            )
            .expect("opens the conversation")
            .id
    }

    fn inbound(&self, conversation: ConversationId, text: &str) -> MessageId {
        self.store
            .messages()
            .write(
                self.org,
                NewMessage {
                    conversation_id: conversation,
                    direction: Direction::Inbound,
                    role: Role::User,
                    origin: Origin::Agent,
                    author_name: None,
                    text: text.to_owned(),
                    attachments_json: "[]".to_owned(),
                    external_id: None,
                    turn_id: None,
                },
            )
            .expect("writes the customer message")
            .id
    }

    fn agent_reply(&self, conversation: ConversationId, text: &str) -> MessageId {
        let turn = self
            .store
            .turns()
            .start(self.org, conversation, None)
            .expect("starts the turn")
            .id;
        self.store
            .messages()
            .write_with_output(
                self.org,
                NewMessage {
                    conversation_id: conversation,
                    direction: Direction::Outbound,
                    role: Role::Assistant,
                    origin: Origin::Agent,
                    author_name: None,
                    text: text.to_owned(),
                    attachments_json: "[]".to_owned(),
                    external_id: None,
                    turn_id: Some(turn),
                },
                NewOutboxItem {
                    conversation_id: conversation,
                    turn_id: turn,
                    seq: 0,
                    kind: "text".to_owned(),
                    content_json: "{}".to_owned(),
                },
            )
            .expect("writes the reply")
            .0
            .id
    }

    fn human_message(
        &self,
        conversation: ConversationId,
        event_id: &str,
        author: &str,
        text: &str,
    ) -> MessageId {
        let sent = format!("*[Attendant]*: {text}");
        let outcome = self
            .store
            .messages()
            .register_response_human_message(
                self.org,
                conversation,
                poph_store::NewHumanMessage {
                    client_message_id: event_id,
                    raw_text: text,
                    sent_text: &sent,
                    author_id: author,
                    author_name: "Attendant",
                    attachment_ids: &[],
                },
            )
            .expect("writes the human message");
        let HumanMessageOutcome::Stored(human) = outcome else {
            panic!("expected a stored human message: {outcome:?}");
        };
        human.message.id
    }

    fn unread(&self, actor: &str, conversation: ConversationId) -> u64 {
        self.store
            .conversations()
            .read_states(self.org, actor.to_owned(), &[conversation])
            .expect("reads the read states")
            .get(&conversation)
            .map(|state| state.unread)
            .unwrap_or(0)
    }

    fn unread_conversations_count(&self, actor: &str) -> u64 {
        self.store
            .conversations()
            .counts(self.org, &FilterConversations::default(), actor)
            .expect("reads the counts")
            .unread
    }

    fn unread_conversations(&self, actor: &str) -> Vec<ConversationId> {
        self.store
            .conversations()
            .list_filter(
                self.org,
                &FilterConversations {
                    unread_by: Some(actor.to_owned()),
                    ..FilterConversations::default()
                },
                Page::default(),
            )
            .expect("lists the unread conversations")
            .into_iter()
            .map(|conversation| conversation.id)
            .collect()
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

#[test]
fn agent_reply_after_customer_inbound_counts_as_one_unread() {
    let scenario = Scenario::new("agent-reply");
    let conversation = scenario.conversation();
    scenario.inbound(conversation, "hello");
    scenario.agent_reply(conversation, "how can I help?");

    assert_eq!(scenario.unread("user:ana", conversation), 1);
    assert_eq!(scenario.unread_conversations_count("user:ana"), 1);
    assert_eq!(
        scenario.unread_conversations("user:ana"),
        vec![conversation]
    );
}

#[test]
fn two_customer_inbounds_and_an_agent_reply_count_as_two_unread() {
    let scenario = Scenario::new("two-inbounds");
    let conversation = scenario.conversation();
    scenario.inbound(conversation, "hello");
    scenario.inbound(conversation, "anyone there?");
    scenario.agent_reply(conversation, "just a moment");

    assert_eq!(scenario.unread("user:ana", conversation), 2);
}

#[test]
fn an_agent_reply_without_customer_inbound_is_not_unread() {
    let scenario = Scenario::new("reply-only");
    let conversation = scenario.conversation();
    scenario.agent_reply(conversation, "welcome");

    assert_eq!(scenario.unread("user:ana", conversation), 0);
    assert_eq!(scenario.unread_conversations_count("user:ana"), 0);
    assert!(scenario.unread_conversations("user:ana").is_empty());
}

#[test]
fn another_actors_human_message_stays_unread() {
    let scenario = Scenario::new("other-human");
    let conversation = scenario.conversation();
    scenario.human_message(conversation, "event-1", "user:bia", "on it");

    assert_eq!(scenario.unread("user:ana", conversation), 1);
    assert_eq!(scenario.unread("user:bia", conversation), 0);
}

#[test]
fn the_read_marker_still_hides_earlier_messages() {
    let scenario = Scenario::new("marker");
    let conversation = scenario.conversation();
    let first = scenario.inbound(conversation, "hello");
    scenario.agent_reply(conversation, "how can I help?");
    scenario
        .store
        .conversations()
        .mark_read(
            scenario.org,
            conversation,
            "user:ana".to_owned(),
            Some(first),
        )
        .expect("marks the first message as read");

    assert_eq!(
        scenario.unread("user:ana", conversation),
        0,
        "the marker covers the reply"
    );
    scenario.inbound(conversation, "still there?");
    scenario.agent_reply(conversation, "yes");
    assert_eq!(
        scenario.unread("user:ana", conversation),
        1,
        "only the new customer message counts after the marker"
    );
}
