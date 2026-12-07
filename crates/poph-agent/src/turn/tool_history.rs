use std::collections::{BTreeMap, HashMap};

use poph_core::llm::{Message, Part, ToolCall};
use poph_store::{Message as StoredMessage, Page, Role, Store, Turn};
use poph_types::{ConversationId, OrgId, TurnId};

use super::tools::{CAP_SUMMARY_TOOL, MARK_OF_CUTOFF};
use crate::context::{COST_BY_MESSAGE, estimate_tokens};

const PAGE_OF_TURNS: u32 = 50;

const KEEP_OF_TURNS: usize = 40;

const LENGTH_OF_SHORT_ID: usize = 16;

#[derive(serde::Deserialize)]
struct StoredTurn {
    #[serde(default)]
    calls: Vec<RecordedCall>,
}

#[derive(serde::Deserialize)]
struct RecordedCall {
    #[serde(default)]
    name: String,
    #[serde(default)]
    round: u32,
    #[serde(default)]
    order: u32,
    #[serde(default)]
    state: String,
    #[serde(default)]
    reason: Option<String>,
    #[serde(default)]
    arguments: String,
    #[serde(default)]
    result: String,
}

pub struct Plan {
    exchanges: HashMap<TurnId, Vec<Message>>,
}

impl Plan {
    pub fn before(&mut self, message: &StoredMessage) -> Option<Vec<Message>> {
        if message.role != Role::Assistant {
            return None;
        }
        let turn = message.turn_id?;
        self.exchanges.remove(&turn)
    }
}

pub fn plan(turns: &[Turn], stored: &[StoredMessage], available: u64) -> Plan {
    let by_id: HashMap<TurnId, &Turn> = turns.iter().map(|turn| (turn.id, turn)).collect();
    let mut exchanges: HashMap<TurnId, Vec<Message>> = HashMap::new();
    let mut used = 0u64;
    for message in stored.iter().rev() {
        if message.role != Role::Assistant {
            continue;
        }
        let Some(id) = message.turn_id else {
            continue;
        };
        if exchanges.contains_key(&id) {
            continue;
        }
        let Some(turn) = by_id.get(&id) else {
            continue;
        };
        let Some(messages) = exchange(turn) else {
            continue;
        };
        let cost = cost_of(&messages);
        if used + cost > available {
            break;
        }
        used += cost;
        exchanges.insert(id, messages);
    }
    Plan { exchanges }
}

pub fn exchange(turn: &Turn) -> Option<Vec<Message>> {
    let calls = calls_of(turn);
    if calls.is_empty() {
        return None;
    }
    let mut by_round: BTreeMap<u32, Vec<&RecordedCall>> = BTreeMap::new();
    for call in &calls {
        by_round.entry(call.round).or_default().push(call);
    }
    let mut messages = Vec::with_capacity(calls.len() * 2);
    for (_, calls) in by_round {
        let ids: Vec<String> = calls
            .iter()
            .map(|call| call_id(turn.id, call.order))
            .collect();
        messages.push(Message::Assistant {
            text: String::new(),
            calls: calls
                .iter()
                .zip(&ids)
                .map(|(call, id)| ToolCall {
                    id: id.clone(),
                    name: call.name.clone(),
                    arguments: arguments(call),
                })
                .collect(),
        });
        for (call, id) in calls.iter().zip(ids) {
            messages.push(Message::TransitionOutcome {
                id,
                content: content(call),
            });
        }
    }
    Some(messages)
}

pub fn tool_results(turns: &[Turn]) -> Vec<String> {
    turns
        .iter()
        .flat_map(calls_of)
        .filter(|call| call.state.trim() == "executed")
        .map(|call| call.result)
        .filter(|result| !result.trim().is_empty())
        .collect()
}

pub fn conversation_turns(store: &Store, org: OrgId, conversation: ConversationId) -> Vec<Turn> {
    let mut window: Vec<Turn> = Vec::new();
    let mut after = None;
    loop {
        let page = Page {
            after,
            limit: PAGE_OF_TURNS,
        };
        let Ok(batch) = store.turns().list(org, conversation, page) else {
            return window;
        };
        let complete = batch.len() < PAGE_OF_TURNS as usize;
        window.extend(batch);
        let excess = window.len().saturating_sub(KEEP_OF_TURNS);
        if excess > 0 {
            window.drain(..excess);
        }
        if complete {
            return window;
        }
        let Some(last) = window.last() else {
            return window;
        };
        after = Some(last.id.into());
    }
}

pub fn cost_of(messages: &[Message]) -> u64 {
    messages
        .iter()
        .map(|message| estimate_tokens(&text_of_cost(message)) + COST_BY_MESSAGE)
        .sum()
}

fn text_of_cost(message: &Message) -> String {
    match message {
        Message::System(text) => text.clone(),
        Message::User(parts) => parts
            .iter()
            .map(|part| match part {
                Part::Text(text) => text.clone(),
                Part::Image { mime, .. } => mime.clone(),
            })
            .collect(),
        Message::Assistant { text, calls } => {
            let mut content = text.clone();
            for call in calls {
                content.push_str(&call.name);
                content.push_str(&call.arguments.to_string());
            }
            content
        }
        Message::TransitionOutcome { content, .. } => content.clone(),
    }
}

fn calls_of(turn: &Turn) -> Vec<RecordedCall> {
    let Ok(stored) = serde_json::from_str::<StoredTurn>(&turn.tools_json) else {
        return Vec::new();
    };
    let mut calls: Vec<RecordedCall> = stored
        .calls
        .into_iter()
        .filter(|call| !call.name.trim().is_empty())
        .collect();
    calls.sort_by_key(|call| call.order);
    calls
}

fn call_id(turn: TurnId, order: u32) -> String {
    let text: Vec<char> = turn
        .to_string()
        .chars()
        .filter(|char| *char != '-')
        .collect();
    let short: String = text
        .iter()
        .take(12)
        .chain(text.iter().skip(20).take(LENGTH_OF_SHORT_ID - 12))
        .collect();
    format!("h{short}_{order}")
}

fn arguments(call: &RecordedCall) -> serde_json::Value {
    match serde_json::from_str::<serde_json::Value>(call.arguments.trim()) {
        Ok(serde_json::Value::Object(map)) => serde_json::Value::Object(map),
        _ => serde_json::json!({}),
    }
}

fn content(call: &RecordedCall) -> String {
    let text = if call.state.trim() == "refused" {
        let reason = call
            .reason
            .as_deref()
            .map(str::trim)
            .filter(|reason| !reason.is_empty())
            .unwrap_or("refused");
        format!("error: {reason}")
    } else {
        call.result.trim().to_owned()
    };
    cut(&text)
}

fn cut(text: &str) -> String {
    if text.chars().count() <= CAP_SUMMARY_TOOL {
        return text.to_owned();
    }
    let mut output: String = text.chars().take(CAP_SUMMARY_TOOL).collect();
    output.push_str(MARK_OF_CUTOFF);
    output
}

#[cfg(test)]
mod tests {
    use poph_store::{Direction, Origin, TurnState};
    use poph_types::MessageId;

    use super::*;

    fn recorded(
        name: &str,
        round: u32,
        order: u32,
        state: &str,
        reason: Option<&str>,
        arguments: &str,
        result: &str,
    ) -> serde_json::Value {
        serde_json::json!({
            "name": name,
            "round": round,
            "order": order,
            "state": state,
            "reason": reason,
            "duration_ms": 1,
            "arguments": arguments,
            "result": result,
        })
    }

    fn turn_with(id: TurnId, calls: Vec<serde_json::Value>) -> Turn {
        Turn {
            id,
            org_id: OrgId::generate(),
            conversation_id: ConversationId::generate(),
            agent_id: None,
            state: TurnState::Completed,
            jev_json: "{}".to_owned(),
            passages_json: "[]".to_owned(),
            tools_json: serde_json::json!({"names": [], "calls": calls}).to_string(),
            times_json: "{}".to_owned(),
            input_tokens: 0,
            output_tokens: 0,
            cost_micros: 0,
            error: None,
            started_at: 0,
            finished_at: None,
        }
    }

    fn stored(id: MessageId, role: Role, text: &str, turn: Option<TurnId>) -> StoredMessage {
        StoredMessage {
            id,
            org_id: OrgId::generate(),
            conversation_id: ConversationId::generate(),
            direction: if role == Role::User {
                Direction::Inbound
            } else {
                Direction::Outbound
            },
            role,
            origin: Origin::Agent,
            author_name: None,
            text: text.to_owned(),
            attachments_json: "[]".to_owned(),
            external_id: None,
            turn_id: turn,
            created_at: 0,
        }
    }

    fn calls_of_messages(messages: &[Message]) -> (Vec<String>, Vec<String>) {
        let mut calls = Vec::new();
        let mut results = Vec::new();
        for message in messages {
            match message {
                Message::Assistant { calls: made, .. } => {
                    calls.extend(made.iter().map(|call| call.id.clone()))
                }
                Message::TransitionOutcome { id, .. } => results.push(id.clone()),
                _ => {}
            }
        }
        (calls, results)
    }

    #[test]
    fn exchange_keeps_round_order_and_matching_ids() {
        let turn = TurnId::generate();
        let only = self::turn_with(
            turn,
            vec![
                recorded(
                    "transfer_to_department",
                    0,
                    1,
                    "executed",
                    None,
                    "{\"department\":\"suporte\"}",
                    "transfer_id=TR-X",
                ),
                recorded("list_slots", 0, 2, "executed", None, "{}", "09:00"),
                recorded(
                    "search_knowledge",
                    1,
                    3,
                    "executed",
                    None,
                    "{}",
                    "deadline 5 days",
                ),
            ],
        );
        let messages = exchange(&only).expect("exchange");
        assert_eq!(messages.len(), 5);
        assert!(matches!(
            &messages[0],
            Message::Assistant { text, calls } if text.is_empty() && calls.len() == 2
        ));
        let (called, results) = calls_of_messages(&messages);
        assert_eq!(called, results, "each call has one result with the same id");
        assert!(matches!(
            &messages[3],
            Message::Assistant { calls, .. } if calls.len() == 1
        ));
        assert_eq!(called[0], format!("h{}_{}", short_of(turn), 1));
        let first = match &messages[0] {
            Message::Assistant { calls, .. } => calls[0].name.clone(),
            other => panic!("assistant expected: {other:?}"),
        };
        assert_eq!(first, "transfer_to_department");
        let third = match &messages[3] {
            Message::Assistant { calls, .. } => calls[0].name.clone(),
            other => panic!("assistant expected: {other:?}"),
        };
        assert_eq!(third, "search_knowledge");
    }

    #[test]
    fn arguments_null_empty_or_scalar_become_object() {
        let turns = turn_with(
            TurnId::generate(),
            vec![
                recorded("http_tool", 0, 1, "executed", None, "null", "ok"),
                recorded("http_tool", 0, 2, "executed", None, "", "ok"),
                recorded("http_tool", 0, 3, "executed", None, "\"text\"", "ok"),
                recorded("http_tool", 0, 4, "executed", None, "{\"a\":1}", "ok"),
            ],
        );
        let messages = exchange(&turns).expect("exchange");
        let arguments: Vec<serde_json::Value> = match &messages[0] {
            Message::Assistant { calls, .. } => {
                calls.iter().map(|call| call.arguments.clone()).collect()
            }
            other => panic!("assistant expected: {other:?}"),
        };
        assert_eq!(arguments[0], serde_json::json!({}));
        assert_eq!(arguments[1], serde_json::json!({}));
        assert_eq!(arguments[2], serde_json::json!({}));
        assert_eq!(arguments[3], serde_json::json!({"a": 1}));
    }

    #[test]
    fn refused_call_content_keeps_the_reason() {
        let only = turn_with(
            TurnId::generate(),
            vec![recorded(
                "cart_add_item",
                0,
                1,
                "refused",
                Some("not_enabled"),
                "{}",
                "error: the tool is not enabled",
            )],
        );
        let messages = exchange(&only).expect("exchange");
        let content = match &messages[1] {
            Message::TransitionOutcome { content, .. } => content.clone(),
            other => panic!("result expected: {other:?}"),
        };
        assert_eq!(content, "error: not_enabled");
    }

    #[test]
    fn content_is_capped_with_the_mark() {
        let only = turn_with(
            TurnId::generate(),
            vec![recorded(
                "list_slots",
                0,
                1,
                "executed",
                None,
                "{}",
                &"a".repeat(CAP_SUMMARY_TOOL * 2),
            )],
        );
        let messages = exchange(&only).expect("exchange");
        let content = match &messages[1] {
            Message::TransitionOutcome { content, .. } => content.clone(),
            other => panic!("result expected: {other:?}"),
        };
        assert_eq!(
            content.chars().count(),
            CAP_SUMMARY_TOOL + MARK_OF_CUTOFF.chars().count()
        );
        assert!(content.ends_with(MARK_OF_CUTOFF));
    }

    #[test]
    fn first_turn_and_messages_without_turn_are_not_rebuilt() {
        let turns = Vec::new();
        let only = stored(
            MessageId::generate(),
            Role::Assistant,
            "hello",
            Some(TurnId::generate()),
        );
        let mut plan = plan(&turns, &[only], 1_000);
        assert!(plan.exchanges.is_empty());
        let without = stored(MessageId::generate(), Role::Assistant, "hello", None);
        assert!(plan.before(&without).is_none());
        let user = stored(
            MessageId::generate(),
            Role::User,
            "question",
            Some(TurnId::generate()),
        );
        assert!(plan.before(&user).is_none());
    }

    #[test]
    fn plan_keeps_the_newest_exchange_when_room_is_short() {
        let mut ids = [TurnId::generate(), TurnId::generate()];
        ids.sort();
        let older = turn_with(
            ids[0],
            vec![recorded(
                "transfer_to_department",
                0,
                1,
                "executed",
                None,
                "{}",
                &"a".repeat(400),
            )],
        );
        let newer = turn_with(
            ids[1],
            vec![recorded(
                "list_slots",
                0,
                1,
                "executed",
                None,
                "{}",
                &"b".repeat(400),
            )],
        );
        let older_reply = stored(
            MessageId::generate(),
            Role::Assistant,
            "first answer",
            Some(ids[0]),
        );
        let newer_reply = stored(
            MessageId::generate(),
            Role::Assistant,
            "second answer",
            Some(ids[1]),
        );
        let messages = vec![older_reply, newer_reply];
        let cost = cost_of(&exchange(&newer).expect("newer exchange"));
        let mut plan = plan(&[older, newer], &messages, cost);
        assert!(plan.exchanges.len() == 1);
        assert!(plan.before(&messages[0]).is_none(), "the oldest is out");
        let kept = plan.before(&messages[1]).expect("the newest stays");
        assert!(matches!(
            &kept[0],
            Message::Assistant { calls, .. } if calls[0].name == "list_slots"
        ));
    }

    #[test]
    fn plan_rebuilds_each_turn_once() {
        let turn = TurnId::generate();
        let only = turn_with(
            turn,
            vec![recorded(
                "list_slots",
                0,
                1,
                "executed",
                None,
                "{}",
                "09:00",
            )],
        );
        let first = stored(MessageId::generate(), Role::Assistant, "a", Some(turn));
        let second = stored(MessageId::generate(), Role::Assistant, "b", Some(turn));
        let mut plan = plan(&[only], &[first.clone(), second.clone()], 1_000);
        assert!(plan.before(&first).is_some());
        assert!(plan.before(&second).is_none());
    }

    #[test]
    fn ids_are_deterministic_and_differ_between_turns() {
        let alpha = TurnId::generate();
        let beta = TurnId::generate();
        assert_eq!(call_id(alpha, 1), call_id(alpha, 1));
        assert_ne!(call_id(alpha, 1), call_id(alpha, 2));
        assert_ne!(call_id(alpha, 1), call_id(beta, 1));
        assert!(call_id(alpha, 1).len() < 32);
    }

    fn short_of(turn: TurnId) -> String {
        let text: Vec<char> = turn
            .to_string()
            .chars()
            .filter(|char| *char != '-')
            .collect();
        text.iter()
            .take(12)
            .chain(text.iter().skip(20).take(LENGTH_OF_SHORT_ID - 12))
            .collect()
    }
}
