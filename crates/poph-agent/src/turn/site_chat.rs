use poph_store::{SiteReply, SiteTurnKey};
use poph_types::config::SiteChatConfig;
use poph_types::{VoiceReply, VoiceRequest};

use super::*;

pub struct SiteRun {
    pub key: SiteTurnKey,
    pub agent: AgentId,
    pub message: MessageId,
    pub voice: Option<VoiceRequest>,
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
        let trigger = recent
            .iter()
            .find(|message| message.id == job.message)
            .ok_or(SiteTurnError::Failed)?;
        let passages = if hot.tool_enabled("consultar_base") {
            match self.start_search(org, job.agent, std::slice::from_ref(trigger), &hot) {
                Some(search) => search.await.unwrap_or_default(),
                None => Vec::new(),
            }
        } else {
            Vec::new()
        };
        let summary = summary::Summary::decode(conversation.summary.as_deref());
        let context = summary::build(
            &recent,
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
        }
        .build();
        let block = voice_block(block, job.voice.as_ref());
        let turns = tool_history::conversation_turns(&self.store, org, id);
        let available =
            u64::from(hot.agent.max_context_tokens).saturating_sub(context.tokens_estimate);
        let mut rebuilt = tool_history::plan(&turns, &context.messages, available);
        let mut history: Vec<Message> = Vec::new();
        for message in &context.messages {
            if let Some(exchange) = rebuilt.before(message) {
                history.extend(exchange);
            }
            if let Some(item) = prompt::of_message_stored(message) {
                history.push(item);
            }
        }
        let messages = Prompt::new(hot.markdown.clone())
            .with_volatile(block)
            .messages(history);
        self.turn_provider(&hot)
            .map_err(|_| SiteTurnError::ModelUnavailable)?;
        let calls = RecordCalls::new();
        let mut muted = MutedObserver {
            inner: observer,
            mute: job.voice.is_some(),
        };
        let observer: &mut dyn TurnObserver = &mut muted;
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
                &trigger.text,
                &[],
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
        let raw = reply.text.trim().to_owned();
        if raw.is_empty() {
            return Err(SiteTurnError::Failed);
        }
        let (text, voice) = match job.voice.as_ref() {
            None => (raw, None),
            Some(request) => match VoiceReply::from_model_output(&request.language, &raw) {
                Some(voice) => (voice.text.clone(), Some(voice)),
                None => {
                    tracing::warn!(target: "pop_harness::voice", "voice_fallback");
                    let fallback = VoiceReply::fallback(&request.language, raw);
                    (fallback.text.clone(), Some(fallback))
                }
            },
        };
        Ok(SiteReply {
            text,
            input_tokens: u32::try_from(reply.usage.input).unwrap_or(u32::MAX),
            output_tokens: u32::try_from(reply.usage.output).unwrap_or(u32::MAX),
            voice,
        })
    }
}

fn voice_block(mut block: String, voice: Option<&VoiceRequest>) -> String {
    if let Some(voice) = voice {
        block.push('\n');
        block.push_str(&voice_instruction(&voice.language));
    }
    block
}

fn voice_instruction(language: &str) -> String {
    format!(
        "voice mode: answer with a single JSON object and nothing else. Use this shape: \
{{\"speech\":\"the exact text to speak\",\"delivery\":{{\"rate\":1.0,\"pauses\":[{{\"after\":\"a sentence from speech\",\"ms\":200}}]}}}}. \
`speech` is the reply the visitor reads and hears, spoken in {language}. \
`rate` stays between 0.8 and 1.2. Use at most three pauses, and each `after` must be a substring of `speech`."
    )
}

struct MutedObserver<'a> {
    inner: &'a mut dyn TurnObserver,
    mute: bool,
}

impl TurnObserver for MutedObserver<'_> {
    fn event(&mut self, event: TurnEvent) {
        if self.mute && matches!(event, TurnEvent::Text(_)) {
            return;
        }
        self.inner.event(event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voice_block_is_unchanged_when_voice_is_off() {
        let block = "<turn_context>\nchannel: site\n</turn_context>".to_owned();
        assert_eq!(voice_block(block.clone(), None), block);
    }

    #[test]
    fn voice_block_appends_the_envelope_after_the_volatile_block() {
        let voice = VoiceRequest {
            language: "pt-BR".to_owned(),
        };
        let block = voice_block(
            "<turn_context>\nchannel: site\n</turn_context>".to_owned(),
            Some(&voice),
        );
        assert!(block.starts_with("<turn_context>\nchannel: site\n</turn_context>\n"));
        assert!(block.contains("voice mode"));
        assert!(block.contains("pt-BR"));
    }
}
