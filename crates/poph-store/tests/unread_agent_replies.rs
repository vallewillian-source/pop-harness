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
                None,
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

    fn close_by_admin(&self, conversation: ConversationId, actor: &str) {
        let version = self
            .store
            .conversations()
            .get(self.org, conversation)
            .expect("reads the conversation")
            .version;
        self.store
            .conversations()
            .close_audited(self.org, conversation, version, actor.to_owned())
            .expect("closes the conversation");
    }

    fn close_by_agent(&self, conversation: ConversationId) {
        let closed = self
            .store
            .conversations()
            .close_by_agent(self.org, conversation, self.agent, "resolved".to_owned())
            .expect("closes by agent");
        assert!(closed, "the agent close must close the conversation");
    }

    fn timed_message(
        &self,
        conversation: ConversationId,
        direction: &str,
        role: &str,
        origin: &str,
        at: i64,
    ) {
        let conn = rusqlite::Connection::open(self.folder.join("harness.db"))
            .expect("opens the database to insert the timed message");
        conn.execute(
            "INSERT INTO messages (id, org_id, conversation_id, direction, role, text,
                                   attachments_json, external_id, turn_id, created_at, origin,
                                   author_name)
             VALUES (?1, ?2, ?3, ?4, ?5, 'hello', '[]', NULL, NULL, ?6, ?7, NULL)",
            rusqlite::params![
                uuid::Uuid::now_v7().to_string(),
                self.org.to_string(),
                conversation.to_string(),
                direction,
                role,
                at,
                origin,
            ],
        )
        .expect("inserts the timed message");
    }

    fn close_inactive(&self, conversation: ConversationId, cutoff: i64, now: i64) -> bool {
        self.store
            .auto_close()
            .close_inactive(
                self.org,
                conversation,
                cutoff,
                &["whatsapp".to_owned()],
                60,
                now,
            )
            .expect("closes inactive")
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

#[test]
fn manual_close_marks_all_messages_read_for_every_actor() {
    let scenario = Scenario::new("manual-close");
    let conversation = scenario.conversation();
    let first = scenario.inbound(conversation, "hello");
    scenario.inbound(conversation, "anyone there?");
    scenario.agent_reply(conversation, "just a moment");
    scenario
        .store
        .conversations()
        .mark_read(
            scenario.org,
            conversation,
            "user:ana".to_owned(),
            Some(first),
        )
        .expect("marks the first message as read for ana");
    let other = scenario.conversation();
    let seen = scenario.inbound(other, "seen elsewhere");
    scenario
        .store
        .conversations()
        .mark_read(scenario.org, other, "user:bia".to_owned(), Some(seen))
        .expect("marks the other conversation as read for bia");

    assert_eq!(scenario.unread("user:ana", conversation), 1);
    assert_eq!(scenario.unread("user:bia", conversation), 2);
    assert_eq!(scenario.unread("user:carol", conversation), 2);
    assert_eq!(
        scenario.unread_conversations_count("user:ana"),
        2,
        "ana has not read the other conversation either"
    );

    scenario.close_by_admin(conversation, "user:closer");

    assert_eq!(
        scenario.unread("user:ana", conversation),
        0,
        "the manual close marks the rest as read for the partial marker"
    );
    assert_eq!(
        scenario.unread("user:bia", conversation),
        0,
        "the manual close marks all as read for a known actor without a marker here"
    );
    assert_eq!(
        scenario.unread("user:carol", conversation),
        0,
        "a closed conversation has no unread even without any marker"
    );
    assert_eq!(scenario.unread("user:closer", conversation), 0);
    assert_eq!(
        scenario.unread_conversations_count("user:ana"),
        1,
        "only the other conversation stays unread for ana"
    );
    assert_eq!(scenario.unread_conversations_count("user:bia"), 0);
    assert_eq!(
        scenario.unread_conversations_count("user:carol"),
        1,
        "only the other conversation stays unread for carol"
    );
    assert_eq!(scenario.unread_conversations("user:ana"), vec![other]);
    assert_eq!(scenario.unread_conversations("user:carol"), vec![other]);

    scenario.inbound(conversation, "one more thing");
    assert_eq!(
        scenario.unread("user:ana", conversation),
        1,
        "only the message received after the close counts as unread"
    );
    assert_eq!(
        scenario.unread("user:bia", conversation),
        1,
        "the post-close message is unread for the actor known in the org"
    );
}

#[test]
fn agent_close_marks_all_messages_read_and_post_close_message_stays_unread() {
    let scenario = Scenario::new("agent-close");
    let conversation = scenario.conversation();
    let other = scenario.conversation();
    let seen = scenario.inbound(other, "seen elsewhere");
    scenario
        .store
        .conversations()
        .mark_read(scenario.org, other, "user:ana".to_owned(), Some(seen))
        .expect("marks the other conversation as read for ana");
    scenario.inbound(conversation, "hello");
    scenario.agent_reply(conversation, "how can I help?");

    assert_eq!(scenario.unread("user:ana", conversation), 1);

    scenario.close_by_agent(conversation);

    assert_eq!(scenario.unread("user:ana", conversation), 0);
    assert_eq!(scenario.unread_conversations_count("user:ana"), 0);
    assert!(scenario.unread_conversations("user:ana").is_empty());

    scenario.inbound(conversation, "still there?");
    assert_eq!(
        scenario.unread("user:ana", conversation),
        1,
        "only the message received after the close counts as unread"
    );
    assert_eq!(scenario.unread_conversations_count("user:ana"), 1);
}

#[test]
fn auto_close_marks_all_messages_read() {
    let scenario = Scenario::new("auto-close-read");
    let conversation = scenario.conversation();
    let now = 1_700_000_000_000;
    let cutoff = now - 3_600_000;
    scenario.timed_message(conversation, "in", "user", "agent", cutoff - 120_000);
    scenario.timed_message(conversation, "out", "assistant", "agent", cutoff - 60_000);

    assert_eq!(scenario.unread("user:ana", conversation), 1);
    assert_eq!(scenario.unread_conversations_count("user:ana"), 1);

    assert!(
        scenario.close_inactive(conversation, cutoff, now),
        "the inactive conversation must close"
    );

    assert_eq!(scenario.unread("user:ana", conversation), 0);
    assert_eq!(scenario.unread_conversations("user:carol").len(), 0);
    assert_eq!(scenario.unread_conversations_count("user:ana"), 0);
    assert!(scenario.unread_conversations("user:ana").is_empty());
}
