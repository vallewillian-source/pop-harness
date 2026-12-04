use std::sync::Arc;

use poph_store::{Message, Store};
use poph_types::{AgentId, ConversationId, OrgId};

use crate::error::TransitionOutcome;

const CAP_OF_READ: u32 = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Window {
    pub messages: Vec<Message>,
    pub discarded: usize,
    pub tokens_estimate: u64,
    pub budget: u64,
    pub last_truncate: bool,
}

impl Window {
    pub fn slack(&self) -> u64 {
        self.budget.saturating_sub(self.tokens_estimate)
    }
}

pub fn estimate_tokens(text: &str) -> u64 {
    (text.chars().count() as u64).div_ceil(4)
}

pub const COST_BY_MESSAGE: u64 = 4;

pub fn build(messages: Vec<Message>, budget: u64, max_messages: u32) -> Window {
    let total = messages.len();
    let limit_quantity = if max_messages == 0 {
        usize::MAX
    } else {
        max_messages as usize
    };
    let mut chosen: Vec<Message> = Vec::new();
    let mut gasto = 0u64;
    let mut last_truncate = false;

    for message in messages.into_iter().rev() {
        if chosen.len() >= limit_quantity {
            break;
        }
        let cost = estimate_tokens(&message.text) + COST_BY_MESSAGE;
        if gasto + cost <= budget {
            gasto += cost;
            chosen.push(message);
            continue;
        }
        if chosen.is_empty() {
            let available = budget.saturating_sub(COST_BY_MESSAGE);
            let mut cut = message;
            cut.text = cut_for_tokens(&cut.text, available);
            gasto = estimate_tokens(&cut.text) + COST_BY_MESSAGE;
            last_truncate = true;
            chosen.push(cut);
        }
        break;
    }

    chosen.reverse();
    let discarded = total.saturating_sub(chosen.len());
    Window {
        messages: chosen,
        discarded,
        tokens_estimate: gasto,
        budget,
        last_truncate,
    }
}

pub fn database(
    store: &Arc<Store>,
    org: OrgId,
    conversation: ConversationId,
    agent: AgentId,
) -> TransitionOutcome<Window> {
    let registration = store.agents().get_for_turn(org, agent)?;
    let limit = registration.max_context_messages.clamp(1, CAP_OF_READ);
    let messages = store.messages().last_set(org, conversation, limit)?;
    Ok(build(
        messages,
        u64::from(registration.max_context_tokens),
        registration.max_context_messages,
    ))
}

fn cut_for_tokens(text: &str, tokens: u64) -> String {
    let maximum = usize::try_from(tokens.saturating_mul(4)).unwrap_or(usize::MAX);
    if text.chars().count() <= maximum {
        return text.to_owned();
    }
    let mut cut: String = text.chars().take(maximum.saturating_sub(1)).collect();
    cut.push('…');
    cut
}
