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

pub struct WeightedWindow {
    pub indexes: Vec<usize>,
    pub texts: Vec<String>,
    pub tokens_estimate: u64,
    pub last_truncate: bool,
}

pub fn select_window(
    texts: &[String],
    extras: &[u64],
    budget: u64,
    max_messages: u32,
) -> WeightedWindow {
    let limit_quantity = if max_messages == 0 {
        usize::MAX
    } else {
        max_messages as usize
    };
    let mut chosen_indexes: Vec<usize> = Vec::new();
    let mut chosen_texts: Vec<String> = Vec::new();
    let mut gasto = 0u64;
    let mut last_truncate = false;

    for index in (0..texts.len()).rev() {
        if chosen_indexes.len() >= limit_quantity {
            break;
        }
        let extra = extras
            .get(index)
            .copied()
            .unwrap_or(0)
            .min(budget.saturating_sub(COST_BY_MESSAGE));
        let text = &texts[index];
        let cost = estimate_tokens(text) + COST_BY_MESSAGE + extra;
        if gasto + cost <= budget {
            gasto += cost;
            chosen_indexes.push(index);
            chosen_texts.push(text.clone());
            continue;
        }
        if chosen_indexes.is_empty() {
            let available = budget.saturating_sub(COST_BY_MESSAGE + extra);
            let cut = cut_for_tokens(text, available);
            gasto = estimate_tokens(&cut) + COST_BY_MESSAGE + extra;
            last_truncate = true;
            chosen_indexes.push(index);
            chosen_texts.push(cut);
        }
        break;
    }

    chosen_indexes.reverse();
    chosen_texts.reverse();
    WeightedWindow {
        indexes: chosen_indexes,
        texts: chosen_texts,
        tokens_estimate: gasto,
        last_truncate,
    }
}

pub fn build(messages: Vec<Message>, budget: u64, max_messages: u32) -> Window {
    let total = messages.len();
    let texts: Vec<String> = messages
        .iter()
        .map(|message| message.text.clone())
        .collect();
    let extras = vec![0u64; texts.len()];
    let selected = select_window(&texts, &extras, budget, max_messages);
    let mut chosen: Vec<Message> = selected
        .indexes
        .iter()
        .zip(selected.texts)
        .map(|(&index, text)| {
            let mut message = messages[index].clone();
            message.text = text;
            message
        })
        .collect();
    chosen.shrink_to_fit();
    let discarded = total.saturating_sub(chosen.len());
    Window {
        messages: chosen,
        discarded,
        tokens_estimate: selected.tokens_estimate,
        budget,
        last_truncate: selected.last_truncate,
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

pub fn cut_for_tokens(text: &str, tokens: u64) -> String {
    let maximum = usize::try_from(tokens.saturating_mul(4)).unwrap_or(usize::MAX);
    if text.chars().count() <= maximum {
        return text.to_owned();
    }
    let mut cut: String = text.chars().take(maximum.saturating_sub(1)).collect();
    cut.push('…');
    cut
}
