use poph_store::{SiteReply, SiteTurnKey};
use poph_types::config::SiteChatConfig;

use super::*;

pub struct SiteRun {
    pub key: SiteTurnKey,
    pub agent: AgentId,
    pub message: MessageId,
}

#[derive(Debug)]
pub enum SiteTurnError {
    Policy,
    AgentUnavailable,
    ModelUnavailable,
    Failed,
    Cancelled,
}

impl SiteTurnError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Policy => "agent_not_public",
            Self::AgentUnavailable => "agent_unavailable",
            Self::ModelUnavailable => "model_unavailable",
            Self::Failed => "turn_failed",
            Self::Cancelled => "turn_cancelled",
        }
    }
}

impl TurnEngine {
    pub async fn run_site(
        &self,
        job: SiteRun,
        policy: &SiteChatConfig,
        cancel: &Cancellation,
        observer: &mut dyn TurnObserver,
    ) -> Result<SiteReply, SiteTurnError> {
        let work = self.generate_site(job, policy, cancel, observer);
        tokio::select! {
            biased;
            () = cancel.wait() => Err(SiteTurnError::Cancelled),
            result = tokio::time::timeout(self.options.turn_timeout, work) => {
                result.unwrap_or(Err(SiteTurnError::Failed))
            }
        }
    }

    async fn generate_site(
        &self,
        job: SiteRun,
        policy: &SiteChatConfig,
        cancel: &Cancellation,
        observer: &mut dyn TurnObserver,
    ) -> Result<SiteReply, SiteTurnError> {
        let org = job.key.org;
        let id = job.key.conversation;
        let started = Instant::now();
        let conversation = self
            .store
            .conversations()
            .get(org, id)
            .map_err(|_| SiteTurnError::Failed)?;
        if conversation.channel != "site"
            || conversation.agent_id != job.agent
            || conversation.status != poph_store::ConversationStatus::Open
        {
            return Err(SiteTurnError::Failed);
        }
        let hot = self
            .config
            .load_verify(org, job.agent)
            .map_err(|_| SiteTurnError::AgentUnavailable)?;
        if !hot.can_open_turn() {
            return Err(SiteTurnError::AgentUnavailable);
        }
        if (hot.instructions.is_some() && hot.structured.is_none())
            || hot.tools.iter().any(|name| !policy.permits_tool(name))
        {
            return Err(SiteTurnError::Policy);
        }

        let _permit = self
            .limiter
            .acquire_turn(org, job.agent, self.options.slot_wait)
            .await
            .map_err(|_| SiteTurnError::Failed)?;
        let mut recent = self
            .read_recent_messages(org, id)
            .map_err(|_| SiteTurnError::Failed)?;
        recent.retain(|message| {
            matches!(message.role, Role::User | Role::Assistant)
                && message.origin == poph_store::Origin::Agent
        });
        let trigger_index = recent
            .iter()
            .position(|message| message.id == job.message)
            .ok_or(SiteTurnError::Failed)?;
        let rendered = message_content::render_messages(
            &self.store,
            org,
            &recent,
            &RenderOptions::text_only(hot.locale),
        );
        let texts: Vec<String> = rendered.iter().map(|item| item.text.clone()).collect();
        let extras: Vec<u64> = rendered
            .iter()
            .map(|item| item.image_count as u64 * message_content::IMAGE_TOKENS_ESTIMATE)
            .collect();
        let trigger_text = texts.get(trigger_index).cloned().unwrap_or_default();
        let passages = if hot.tool_enabled("consultar_base") {
            match self.start_search(org, job.agent, trigger_text.clone(), &hot) {
                Some(search) => search.await.unwrap_or_default(),
                None => Vec::new(),
            }
        } else {
            Vec::new()
        };
        let summary = summary::Summary::decode(conversation.summary.as_deref());
        let context = summary::build_with_content(
            &recent,
            &texts,
            &extras,
            &summary,
            u64::from(hot.agent.max_context_tokens),
            hot.agent
                .max_context_messages
                .clamp(1, self.options.message_read_limit.max(1)),
        );
        let block = prompt::BlockVolatile {
            now_ms: self.store.now(),
            channel: &conversation.channel,
            status: conversation_status(conversation.status),
            conversation: &id.to_string(),
            summary: context.summary.as_deref(),
            passages: &passages,
            catalog_of_products: hot.tool_enabled("buscar_produto"),
            product_chosen: None,
            flows: None,
            locale: hot.locale,
        }
        .build();
        let turns = tool_history::conversation_turns(&self.store, org, id);
        let available =
            u64::from(hot.agent.max_context_tokens).saturating_sub(context.tokens_estimate);
        let mut rebuilt = tool_history::plan(&turns, &context.messages, available);
        let mut history: Vec<Message> = Vec::new();
        for (position, message) in context.messages.iter().enumerate() {
            if let Some(exchange) = rebuilt.before(message) {
                history.extend(exchange);
            }
            let text = context
                .texts
                .get(position)
                .cloned()
                .unwrap_or_else(|| message.text.clone());
            match message.role {
                Role::User => history.push(Message::User(vec![Part::Text(text)])),
                Role::Assistant => history.push(Message::Assistant {
                    text,
                    calls: Vec::new(),
                }),
                Role::Tool | Role::System => {}
            }
        }
        let messages = Prompt::new(hot.markdown.clone())
            .with_volatile(block)
            .messages(history);
        self.turn_provider(&hot)
            .map_err(|_| SiteTurnError::ModelUnavailable)?;
        let calls = RecordCalls::new();
        let (reply, _) = self
            .run_model_loop(
                TurnTarget {
                    org,
                    conversation: id,
                    turn: job.key.turn,
                    adapter_turn: None,
                },
                &hot,
                PreparedTurn {
                    trigger_message_id: job.message,
                    messages,
                    usage: UseTools::new(),
                    calls: Arc::clone(&calls),
                    skip_knowledge_and_products: false,
                    skip_product_search: false,
                    active_flow: false,
                    flow_fallback: false,
                },
                "site",
                &GuardRun::default(),
                cancel,
                observer,
                started,
                &mut GuardTrace::default(),
                None,
                &trigger_text,
                &[],
                false,
            )
            .await
            .map_err(|_| SiteTurnError::Failed)?;
        if let Err(error) = self.store.turns().finalise(
            org,
            job.key.turn,
            TurnFinalization {
                tools_json: Some(record_turn(&reply.tools, &calls)),
                ..TurnFinalization::default()
            },
        ) {
            tracing::debug!(%error, turn_id = %job.key.turn, "the site turn did not record its calls");
        }
        let text = reply.text.trim().to_owned();
        if text.is_empty() {
            return Err(SiteTurnError::Failed);
        }
        Ok(SiteReply {
            text,
            input_tokens: u32::try_from(reply.usage.input).unwrap_or(u32::MAX),
            output_tokens: u32::try_from(reply.usage.output).unwrap_or(u32::MAX),
        })
    }
}
