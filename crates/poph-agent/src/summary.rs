use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use futures::StreamExt;
use poph_core::llm::{LlmEvent, LlmProvider, Message as MessageLlm, Part, Request};
use poph_store::{Message as StoredMessage, NewAuditEntry, Page, Role, Store};
use poph_types::{ConversationId, MessageId, OrgId, PromptLocale};
use serde_json::{Value, json};
use tokio::sync::Semaphore;

use crate::context::{COST_BY_MESSAGE, estimate_tokens, select_window};
use crate::error::{AgentError, TransitionOutcome};
use crate::limits::Limiter;
use crate::locales::RuntimeText;
use crate::message_content::{self, IMAGE_TOKENS_ESTIMATE, RenderOptions};

const FORMAT_VERSION: u64 = 1;

pub const RESERVATION_TOKENS: u64 = 256;

const COST_BLOCK_SUMMARY: u64 = 30;

const CAP_READ: u32 = 200;
const PAGE: u32 = 200;
const LIMIT_CANDIDATE: usize = 200;
const LIMIT_TOKENS_ENTRY: u64 = 3_000;
const CHARS_BY_MESSAGE: usize = 2_000;
const MAX_ROUNDS_BY_EXECUTION: usize = 10;
const CHARS_SUMMARY: usize = 1_600;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Summary {
    pub text: String,
    pub until: Option<MessageId>,
}

impl Summary {
    pub fn decode(raw: Option<&str>) -> Self {
        let Some(raw) = raw.map(str::trim).filter(|text| !text.is_empty()) else {
            return Self::default();
        };
        if raw.starts_with('{')
            && let Ok(json) = serde_json::from_str::<Value>(raw)
            && json.get("versao").and_then(Value::as_u64) == Some(FORMAT_VERSION)
        {
            let text = json
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_owned();
            let until = json
                .get("ate")
                .and_then(Value::as_str)
                .and_then(|id| id.parse::<MessageId>().ok());
            return Self { text, until };
        }
        Self {
            text: raw.to_owned(),
            until: None,
        }
    }

    pub fn encode(&self) -> String {
        json!({
            "versao": FORMAT_VERSION,
            "ate": self.until.as_ref().map(MessageId::to_string),
            "text": self.text,
        })
        .to_string()
    }

    pub fn empty(&self) -> bool {
        self.text.trim().is_empty()
    }
}

pub fn cost_summary(text: &str) -> u64 {
    if text.trim().is_empty() {
        0
    } else {
        estimate_tokens(text) + COST_BLOCK_SUMMARY
    }
}

fn budget_of_window(budget: u64, cost_summary: u64) -> u64 {
    budget
        .saturating_sub(cost_summary)
        .saturating_sub(RESERVATION_TOKENS)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assembly {
    pub messages: Vec<StoredMessage>,
    pub texts: Vec<String>,
    pub summary: Option<String>,
    pub pending: usize,
    pub discarded: usize,
    pub tokens_estimate: u64,
}

pub fn build(
    last: &[StoredMessage],
    summary: &Summary,
    budget: u64,
    max_messages: u32,
) -> Assembly {
    let texts: Vec<String> = last.iter().map(|message| message.text.clone()).collect();
    let extras = vec![0u64; texts.len()];
    build_with_content(last, &texts, &extras, summary, budget, max_messages)
}

pub fn build_with_content(
    last: &[StoredMessage],
    texts: &[String],
    extras: &[u64],
    summary: &Summary,
    budget: u64,
    max_messages: u32,
) -> Assembly {
    let total = last.len();
    let text = texts_summary(summary, budget);
    let cost_summary = cost_summary(&text);
    let window = select_window(
        texts,
        extras,
        budget_of_window(budget, cost_summary),
        max_messages,
    );
    let towards_window = window.indexes.len();
    let cutoff = total.saturating_sub(towards_window);
    let mut gasto = cost_summary + window.tokens_estimate;
    let mut pending_indexes: Vec<usize> = Vec::new();
    let mut pending_texts: Vec<String> = Vec::new();
    if let (Some(until), false) = (summary.until, text.is_empty()) {
        let slots = if max_messages == 0 {
            usize::MAX
        } else {
            (max_messages as usize).saturating_sub(towards_window)
        };
        for index in (0..cutoff).rev() {
            let message = &last[index];
            if message.id.as_uuid() <= until.as_uuid() || pending_indexes.len() >= slots {
                break;
            }
            let current = &texts[index];
            let extra = extras.get(index).copied().unwrap_or(0);
            let cost = estimate_tokens(current) + COST_BY_MESSAGE + extra;
            if gasto + cost > budget {
                break;
            }
            gasto += cost;
            pending_indexes.push(index);
            pending_texts.push(current.clone());
        }
        pending_indexes.reverse();
        pending_texts.reverse();
    }
    let quantity_pending = pending_indexes.len();
    let mut indexes = pending_indexes;
    indexes.extend(window.indexes);
    let mut chosen_texts = pending_texts;
    chosen_texts.extend(window.texts);
    let messages: Vec<StoredMessage> = indexes.iter().map(|&index| last[index].clone()).collect();
    let discarded = total.saturating_sub(messages.len());
    Assembly {
        messages,
        texts: chosen_texts,
        summary: (!text.is_empty()).then_some(text),
        pending: quantity_pending,
        discarded,
        tokens_estimate: gasto,
    }
}

pub fn cutoff_of_window(
    last: &[StoredMessage],
    summary: &Summary,
    budget: u64,
    max_messages: u32,
) -> usize {
    let texts: Vec<String> = last.iter().map(|message| message.text.clone()).collect();
    let extras = vec![0u64; texts.len()];
    cutoff_of_window_with_content(last, &texts, &extras, summary, budget, max_messages)
}

pub fn cutoff_of_window_with_content(
    last: &[StoredMessage],
    texts: &[String],
    extras: &[u64],
    summary: &Summary,
    budget: u64,
    max_messages: u32,
) -> usize {
    let text = texts_summary(summary, budget);
    let cost_summary = cost_summary(&text);
    let window = select_window(
        texts,
        extras,
        budget_of_window(budget, cost_summary),
        max_messages,
    );
    last.len().saturating_sub(window.indexes.len())
}

fn texts_summary(summary: &Summary, budget: u64) -> String {
    if summary.empty() {
        return String::new();
    }
    let cap_tokens = (budget / 2).saturating_sub(COST_BLOCK_SUMMARY);
    let cap_chars = usize::try_from(cap_tokens.saturating_mul(4)).unwrap_or(usize::MAX);
    cut_chars(summary.text.trim(), cap_chars)
}

fn cut_chars(text: &str, maximum: usize) -> String {
    if text.chars().count() <= maximum {
        return text.to_owned();
    }
    if maximum == 0 {
        return String::new();
    }
    let mut cut: String = text.chars().take(maximum - 1).collect();
    cut.push('…');
    cut
}

pub fn window_maximum(max_messages: u32) -> u32 {
    max_messages.clamp(1, CAP_READ)
}

#[derive(Debug, Clone)]
pub struct SummaryOptions {
    pub active: bool,
    pub wait_provider: Duration,
    pub time_maximum: Duration,
    pub tokens_output: u32,
}

impl Default for SummaryOptions {
    fn default() -> Self {
        Self {
            active: true,
            wait_provider: Duration::from_secs(1),
            time_maximum: Duration::from_secs(90),
            tokens_output: 400,
        }
    }
}

pub struct Resumidor {
    store: Arc<Store>,
    provider: Arc<dyn LlmProvider>,
    limiter: Arc<Limiter>,
    options: SummaryOptions,
    by_org: Mutex<HashMap<OrgId, Arc<Semaphore>>>,
    in_course: Mutex<HashSet<ConversationId>>,
}

impl Resumidor {
    pub fn new(
        store: Arc<Store>,
        provider: Arc<dyn LlmProvider>,
        limiter: Arc<Limiter>,
        options: SummaryOptions,
    ) -> Self {
        Self {
            store,
            provider,
            limiter,
            options,
            by_org: Mutex::new(HashMap::new()),
            in_course: Mutex::new(HashSet::new()),
        }
    }

    pub fn options(&self) -> &SummaryOptions {
        &self.options
    }

    pub fn schedule(
        self: &Arc<Self>,
        org: OrgId,
        conversation: ConversationId,
        model: String,
        locale: PromptLocale,
    ) {
        if !self.options.active || !lock(&self.in_course).insert(conversation) {
            return;
        }
        let this = Arc::clone(self);
        tokio::spawn(async move {
            let _guard = Guard {
                resumidor: Arc::clone(&this),
                conversation,
            };
            let semaphore = this.semaphore_of_org(org);
            let Ok(_slot_of_org) = semaphore.acquire_owned().await else {
                return;
            };
            if let Err(error) = this.update(org, conversation, &model, locale).await {
                tracing::warn!(
                    org = %org,
                    conversation = %conversation,
                    error = %error,
                    "rolling summary not generated: the turn continues with the message window"
                );
                let _ = this.store.audit().register(
                    Some(org),
                    NewAuditEntry {
                        actor_kind: "system".to_owned(),
                        actor_id: Some("resumo".to_owned()),
                        action: "resumo_falhou".to_owned(),
                        entity: "conversation".to_owned(),
                        entity_id: Some(conversation.to_string()),
                        detail_json: json!({ "reason": error.to_string() }).to_string(),
                    },
                );
            }
        });
    }

    pub async fn wait_ocioso(&self, limit: Duration) -> bool {
        let end = Instant::now() + limit;
        loop {
            if lock(&self.in_course).is_empty() {
                return true;
            }
            if Instant::now() >= end {
                return false;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    fn semaphore_of_org(&self, org: OrgId) -> Arc<Semaphore> {
        let mut map = lock(&self.by_org);
        Arc::clone(
            map.entry(org)
                .or_insert_with(|| Arc::new(Semaphore::new(1))),
        )
    }

    async fn update(
        &self,
        org: OrgId,
        conversation: ConversationId,
        model: &str,
        locale: PromptLocale,
    ) -> TransitionOutcome<bool> {
        let mut write = false;
        for _ in 0..MAX_ROUNDS_BY_EXECUTION {
            match self.round(org, conversation, model, locale).await? {
                Round::Nothing => break,
                Round::Write { completa } => {
                    write = true;
                    if completa {
                        break;
                    }
                }
            }
        }
        Ok(write)
    }

    async fn round(
        &self,
        org: OrgId,
        conversation: ConversationId,
        model: &str,
        locale: PromptLocale,
    ) -> TransitionOutcome<Round> {
        let registration = self.store.conversations().get(org, conversation)?;
        let agent = self.store.agents().get(org, registration.agent_id)?;
        let current = Summary::decode(registration.summary.as_deref());
        let last = self
            .store
            .messages()
            .last_set(org, conversation, CAP_READ)?;
        if last.is_empty() {
            return Ok(Round::Nothing);
        }

        let budget = u64::from(agent.max_context_tokens);
        let limit = window_maximum(agent.max_context_messages);
        let last_rendered = message_content::render_messages(
            &self.store,
            org,
            &last,
            &RenderOptions::text_with_reply_context(locale),
        );
        let last_texts: Vec<String> = last_rendered.iter().map(|item| item.text.clone()).collect();
        let last_extras: Vec<u64> = last_rendered
            .iter()
            .map(|item| item.image_count as u64 * IMAGE_TOKENS_ESTIMATE)
            .collect();
        let cutoff = cutoff_of_window_with_content(
            &last,
            &last_texts,
            &last_extras,
            &current,
            budget,
            limit,
        );
        if cutoff == 0 {
            return Ok(Round::Nothing);
        }
        let target = last[cutoff - 1].id;
        let candidate = self.collectr(org, conversation, current.until, target)?;
        if candidate.is_empty() {
            return Ok(Round::Nothing);
        }

        let candidate_total = candidate.len();
        let candidate_rendered = message_content::render_messages(
            &self.store,
            org,
            &candidate,
            &RenderOptions::text_with_reply_context(locale),
        );
        let mut incluidas: Vec<(StoredMessage, String)> = Vec::new();
        let mut tokens = 0u64;
        for (message, rendered) in candidate.into_iter().zip(candidate_rendered) {
            let text = cut_chars(&rendered.text, CHARS_BY_MESSAGE);
            let cost = estimate_tokens(&text) + COST_BY_MESSAGE;
            if !incluidas.is_empty() && tokens + cost > LIMIT_TOKENS_ENTRY {
                break;
            }
            tokens += cost;
            incluidas.push((message, text));
        }
        let Some(until) = incluidas.last().map(|(message, _)| message.id) else {
            return Ok(Round::Nothing);
        };
        let completa = incluidas.len() == candidate_total && until == target;

        let runtime = RuntimeText::of(locale);
        let mut transcript = String::new();
        for (message, text) in &incluidas {
            let who = match message.role {
                Role::User => runtime.customer_label,
                Role::Assistant => runtime.agent_label,
                Role::Tool | Role::System => continue,
            };
            transcript.push_str(who);
            transcript.push_str(": ");
            transcript.push_str(text);
            transcript.push('\n');
        }
        let previous = if current.empty() {
            runtime.none_label.to_owned()
        } else {
            current.text.clone()
        };
        let body = format!(
            "{}\n{previous}\n\n{}\n{transcript}\n{}",
            runtime.previous_summary_heading, runtime.new_messages_heading, runtime.update_line
        );

        let slot = match self
            .limiter
            .acquire_provider(&agent.provider, self.options.wait_provider)
            .await
        {
            Ok(slot) => slot,
            Err(_) => return Ok(Round::Nothing),
        };
        let generated = self.generate(org, model, body, locale).await;
        drop(slot);
        let text = cut_chars(generated?.trim(), CHARS_SUMMARY);
        if text.trim().is_empty() {
            return Err(AgentError::Internal(
                "the model returned an empty summary".to_owned(),
            ));
        }

        let new = Summary {
            text,
            until: Some(until),
        };
        self.store
            .conversations()
            .define_summary(org, conversation, &new.encode())?;
        Ok(Round::Write { completa })
    }

    fn collectr(
        &self,
        org: OrgId,
        conversation: ConversationId,
        until: Option<MessageId>,
        target: MessageId,
    ) -> TransitionOutcome<Vec<StoredMessage>> {
        let mut candidate = Vec::new();
        let mut cursor = until;
        'pages: loop {
            let page = self.store.messages().list(
                org,
                conversation,
                Page {
                    after: cursor.map(|id| id.as_uuid()),
                    limit: PAGE,
                },
            )?;
            let Some(last) = page.last().map(|message| message.id) else {
                break;
            };
            for message in page {
                if message.id.as_uuid() > target.as_uuid() {
                    break 'pages;
                }
                let id = message.id;
                candidate.push(message);
                if id == target || candidate.len() >= LIMIT_CANDIDATE {
                    break 'pages;
                }
            }
            cursor = Some(last);
        }
        Ok(candidate)
    }

    async fn generate(
        &self,
        org: OrgId,
        model: &str,
        body: String,
        locale: PromptLocale,
    ) -> TransitionOutcome<String> {
        let mut request = Request::new(
            org,
            vec![
                MessageLlm::System(RuntimeText::of(locale).summary_instruction.to_owned()),
                MessageLlm::User(vec![Part::Text(body)]),
            ],
        );
        request.model = Some(model.to_owned());
        request.temperature = Some(0.2);
        request.max_tokens = Some(self.options.tokens_output);

        let provider = Arc::clone(&self.provider);
        let call = async move {
            let mut flow = provider
                .stream(request)
                .await
                .map_err(|error| AgentError::Internal(format!("summary: {error}")))?;
            let mut text = String::new();
            while let Some(event) = flow.next().await {
                let event =
                    event.map_err(|error| AgentError::Internal(format!("summary: {error}")))?;
                if let LlmEvent::Text(piece) = event {
                    text.push_str(&piece);
                }
            }
            Ok::<String, AgentError>(text)
        };
        match tokio::time::timeout(self.options.time_maximum, call).await {
            Ok(result) => result,
            Err(_) => Err(AgentError::Internal(format!(
                "summary: maximum time of {} s",
                self.options.time_maximum.as_secs()
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Round {
    Nothing,
    Write { completa: bool },
}

struct Guard {
    resumidor: Arc<Resumidor>,
    conversation: ConversationId,
}

impl Drop for Guard {
    fn drop(&mut self) {
        lock(&self.resumidor.in_course).remove(&self.conversation);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poison) => poison.into_inner(),
    }
}

#[cfg(test)]
mod tests {
    use poph_types::OrgId;

    use super::*;
    use crate::context::build as build_simple;

    fn message(text: &str, role: Role) -> StoredMessage {
        let (direction, role) = match role {
            Role::User => (poph_store::Direction::Inbound, Role::User),
            other => (poph_store::Direction::Outbound, other),
        };
        StoredMessage {
            id: MessageId::generate(),
            org_id: OrgId::generate(),
            conversation_id: ConversationId::generate(),
            direction,
            role,
            origin: poph_store::Origin::Agent,
            author_name: None,
            text: text.to_owned(),
            attachments_json: "[]".to_owned(),
            external_id: None,
            turn_id: None,
            created_at: 0,
        }
    }

    fn conversation(n: usize, chars: usize) -> Vec<StoredMessage> {
        let mut ids: Vec<MessageId> = (0..n).map(|_| MessageId::generate()).collect();
        ids.sort_by_key(|id| id.as_uuid());
        ids.into_iter()
            .enumerate()
            .map(|(i, id)| {
                let mut m = message(&format!("[#{i:02}] {}", "x".repeat(chars)), Role::User);
                m.id = id;
                m
            })
            .collect()
    }

    #[test]
    fn encode_decode_with_point_of_cutoff() {
        let id = MessageId::generate();
        let original = Summary {
            text: "Customer asked for a quote.".to_owned(),
            until: Some(id),
        };
        let read = Summary::decode(Some(&original.encode()));
        assert_eq!(read, original);
    }

    #[test]
    fn text_puro_becomes_summary_without_point_of_cutoff() {
        let read = Summary::decode(Some("  old summary  "));
        assert_eq!(read.text, "old summary");
        assert_eq!(read.until, None);
        assert_eq!(Summary::decode(None), Summary::default());
        assert_eq!(Summary::decode(Some("   ")), Summary::default());
    }

    #[test]
    fn without_summary_follows_a_window_common_menos_a_reservation() {
        let msgs = conversation(60, 190);
        let assembly = build(&msgs, &Summary::default(), 1000, 30);
        let budget_window = 1000 - RESERVATION_TOKENS;
        let expected = build_simple(msgs.clone(), budget_window, 30);
        assert_eq!(assembly.messages, expected.messages);
        assert_eq!(assembly.pending, 0);
        assert!(assembly.summary.is_none());
        assert!(assembly.tokens_estimate <= 1000);
    }

    #[test]
    fn messages_not_resumidas_enter_enquanto_couberem() {
        let msgs = conversation(60, 190);
        let summary = Summary {
            text: "Customer asked for a quote.".to_owned(),
            until: Some(msgs[40].id),
        };
        let assembly = build(&msgs, &summary, 1000, 30);
        assert!(
            assembly.pending >= 1,
            "the message right after the summary should enter"
        );
        let beginning = msgs.len() - assembly.messages.len();
        assert_eq!(assembly.messages[0].id, msgs[beginning].id);
        assert!(
            beginning > 40,
            "the block does not go back before the summary"
        );
        assert_eq!(
            assembly.messages.last().map(|m| m.id),
            msgs.last().map(|m| m.id)
        );
        assert!(assembly.tokens_estimate <= 1000);
    }

    #[test]
    fn summary_not_passes_budget_same_gigante() {
        let msgs = conversation(10, 40);
        let summary = Summary {
            text: "palavra ".repeat(2_000),
            until: None,
        };
        let assembly = build(&msgs, &summary, 1000, 30);
        assert!(assembly.tokens_estimate <= 1000);
        assert!(assembly.summary.is_some());
    }

    #[test]
    fn cutoff_coincide_with_o_beginning_of_window() {
        let msgs = conversation(60, 190);
        let cutoff = cutoff_of_window(&msgs, &Summary::default(), 1000, 30);
        let assembly = build(&msgs, &Summary::default(), 1000, 30);
        assert_eq!(cutoff, msgs.len() - assembly.messages.len());
        assert!(cutoff > 0);
    }

    #[test]
    fn window_maximum_limita_between_1_200() {
        assert_eq!(window_maximum(0), 1);
        assert_eq!(window_maximum(30), 30);
        assert_eq!(window_maximum(999), 200);
    }
}
