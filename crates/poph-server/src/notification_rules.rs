use poph_store::{OrgEvent, PushTarget};
use poph_types::{ConversationId, OrgId};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PushKind {
    Message,
    Assignment,
}

impl PushKind {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Message => "message.created",
            Self::Assignment => "assignment.changed",
        }
    }

    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Message => "New message",
            Self::Assignment => "New assignment",
        }
    }
}

pub(crate) fn wanted(event: &OrgEvent, payload: &Value, target: &PushTarget) -> Option<PushKind> {
    match event.kind.as_str() {
        poph_store::EVENT_MESSAGE_CREATED => {
            let direction = payload.get("direction").and_then(Value::as_str);
            if target.channel != "internal" && direction != Some("in") {
                return None;
            }
            let author = payload.get("author_id").and_then(Value::as_str);
            if author == Some(target.subscription.actor_id.as_str()) {
                return None;
            }
            Some(PushKind::Message)
        }
        poph_store::EVENT_ASSIGNMENT_CHANGED => {
            let assignee = payload.get("assignee_id").and_then(Value::as_str)?;
            if assignee != target.subscription.actor_id {
                return None;
            }
            let actor = payload.get("actor_id").and_then(Value::as_str);
            if actor == Some(target.subscription.actor_id.as_str()) {
                return None;
            }
            Some(PushKind::Assignment)
        }
        _ => None,
    }
}

pub(crate) fn notification(
    org: OrgId,
    conversation: ConversationId,
    target: &PushTarget,
    kind: PushKind,
) -> Value {
    let department = target.department.clone();
    let body = match department.as_deref() {
        Some(name) => format!("{name} · {}", channel_label(&target.channel)),
        None => channel_label(&target.channel),
    };
    json!({
        "version": 1,
        "kind": kind.as_str(),
        "title": kind.title(),
        "body": body,
        "org_id": org.to_string(),
        "conversation_id": conversation.to_string(),
        "department": department,
        "channel": target.channel,
        "url": format!("/orgs/{org}/inbox/{conversation}"),
    })
}

pub(crate) fn channel_label(channel: &str) -> String {
    match channel {
        "whatsapp" => "WhatsApp".to_owned(),
        "internal" => "Internal chat".to_owned(),
        "site" => "Site chat".to_owned(),
        "email" => "Email".to_owned(),
        other => {
            let mut characters = other.chars();
            match characters.next() {
                Some(first) => first.to_uppercase().collect::<String>() + characters.as_str(),
                None => "Channel".to_owned(),
            }
        }
    }
}

pub(crate) fn decide(event: &OrgEvent, payload: &Value, target: &PushTarget) -> Option<Value> {
    let conversation = event.conversation_id?;
    let kind = wanted(event, payload, target)?;
    Some(notification(event.org_id, conversation, target, kind))
}

pub(crate) fn test_notification(org: OrgId) -> Value {
    json!({
        "version": 1,
        "kind": "test",
        "title": "Test notification",
        "body": "This is a test",
        "org_id": org.to_string(),
        "conversation_id": null,
        "department": null,
        "channel": null,
        "url": format!("/orgs/{org}/inbox"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use poph_store::PushSubscription;
    use poph_types::PushSubscriptionId;

    fn target(actor: &str, channel: &str) -> PushTarget {
        PushTarget {
            subscription: PushSubscription {
                id: PushSubscriptionId::generate(),
                org_id: OrgId::generate(),
                actor_id: actor.to_owned(),
                endpoint: "https://push.example.test/1".to_owned(),
                p256dh: String::new(),
                auth: String::new(),
                created_at: 0,
            },
            channel: channel.to_owned(),
            department: None,
            assignee_id: None,
        }
    }

    fn org_event(kind: &str) -> OrgEvent {
        OrgEvent {
            seq: 1,
            org_id: OrgId::generate(),
            conversation_id: Some(ConversationId::generate()),
            kind: kind.to_owned(),
            payload: "{}".to_owned(),
            created_at: 0,
        }
    }

    #[test]
    fn channel_labels_are_human_readable() {
        assert_eq!(channel_label("whatsapp"), "WhatsApp");
        assert_eq!(channel_label("internal"), "Internal chat");
        assert_eq!(channel_label("site"), "Site chat");
        assert_eq!(channel_label("email"), "Email");
        assert_eq!(channel_label("telegram"), "Telegram");
        assert_eq!(channel_label(""), "Channel");
    }

    #[test]
    fn notification_body_omits_the_department_when_absent() {
        let mut without_target = target("user:ana", "whatsapp");
        without_target.department = None;
        let without = notification(
            OrgId::generate(),
            ConversationId::generate(),
            &without_target,
            PushKind::Message,
        );
        assert_eq!(without["version"], 1);
        assert_eq!(without["kind"], "message.created");
        assert_eq!(without["title"], "New message");
        assert_eq!(without["body"], "WhatsApp");
        assert_eq!(without["department"], Value::Null);
        assert_eq!(without["channel"], "whatsapp");
        let mut with_target = target("user:ana", "whatsapp");
        with_target.department = Some("Support".to_owned());
        let with = notification(
            OrgId::generate(),
            ConversationId::generate(),
            &with_target,
            PushKind::Assignment,
        );
        assert_eq!(with["kind"], "assignment.changed");
        assert_eq!(with["title"], "New assignment");
        assert_eq!(with["body"], "Support · WhatsApp");
        assert_eq!(with["department"], "Support");
    }

    #[test]
    fn assignment_notifies_only_the_new_assignee_never_the_actor() {
        let event = org_event(poph_store::EVENT_ASSIGNMENT_CHANGED);
        let payload = json!({
            "conversation_id": event.conversation_id.expect("conversation").to_string(),
            "assignee_id": "user:bia",
            "actor_id": "user:carol",
            "previous_assignee_id": "user:ana",
        });
        assert!(decide(&event, &payload, &target("user:bia", "whatsapp")).is_some());
        assert!(decide(&event, &payload, &target("user:ana", "whatsapp")).is_none());
        assert!(decide(&event, &payload, &target("user:carol", "whatsapp")).is_none());
        assert!(decide(&event, &payload, &target("user:dan", "whatsapp")).is_none());
    }

    #[test]
    fn unassignment_and_self_assignment_notify_nobody() {
        let event = org_event(poph_store::EVENT_ASSIGNMENT_CHANGED);
        let unassigned = json!({
            "conversation_id": event.conversation_id.expect("conversation").to_string(),
            "assignee_id": null,
            "actor_id": "user:admin",
            "previous_assignee_id": "user:ana",
        });
        assert!(decide(&event, &unassigned, &target("user:ana", "whatsapp")).is_none());
        assert!(decide(&event, &unassigned, &target("user:bia", "whatsapp")).is_none());
        let absent = json!({
            "conversation_id": event.conversation_id.expect("conversation").to_string(),
            "actor_id": "user:admin",
        });
        assert!(decide(&event, &absent, &target("user:ana", "whatsapp")).is_none());
        let self_assigned = json!({
            "conversation_id": event.conversation_id.expect("conversation").to_string(),
            "assignee_id": "user:bia",
            "actor_id": "user:bia",
        });
        assert!(decide(&event, &self_assigned, &target("user:bia", "whatsapp")).is_none());
    }

    #[test]
    fn messages_notify_targets_except_the_author() {
        let event = org_event(poph_store::EVENT_MESSAGE_CREATED);
        let inbound = json!({"direction": "in", "author_id": null});
        assert!(decide(&event, &inbound, &target("user:ana", "whatsapp")).is_some());
        let outbound = json!({"direction": "out", "author_id": "user:ana"});
        assert!(decide(&event, &outbound, &target("user:ana", "whatsapp")).is_none());
        let own_internal = json!({"direction": "out", "author_id": "user:ana"});
        assert!(decide(&event, &own_internal, &target("user:ana", "internal")).is_none());
        let other_internal = json!({"direction": "out", "author_id": "user:bia"});
        assert!(decide(&event, &other_internal, &target("user:ana", "internal")).is_some());
        let non_notifying = org_event(poph_store::EVENT_CONVERSATION_UPDATED);
        assert!(decide(&non_notifying, &inbound, &target("user:ana", "whatsapp")).is_none());
    }

    #[test]
    fn device_messages_never_notify_whatsapp_targets() {
        let event = org_event(poph_store::EVENT_MESSAGE_CREATED);
        let payload = json!({"direction": "out", "origin": "device", "author_id": null});
        assert!(decide(&event, &payload, &target("user:ana", "whatsapp")).is_none());
        assert!(decide(&event, &payload, &target("user:bia", "whatsapp")).is_none());
    }

    #[test]
    fn decide_requires_a_conversation() {
        let mut event = org_event(poph_store::EVENT_MESSAGE_CREATED);
        event.conversation_id = None;
        let inbound = json!({"direction": "in", "author_id": null});
        assert!(decide(&event, &inbound, &target("user:ana", "whatsapp")).is_none());
    }
}
