use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use moka::sync::Cache;
use poph_store::{Agent, Instructions, Store};
use poph_types::{AgentId, OrgId, PromptLocale, StructuredInstructions};

use crate::composer::effective_instructions_text;
use crate::error::{AgentError, TransitionOutcome};
use crate::metrics::MetricsMemory;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    org: OrgId,
    agent: AgentId,
}

#[derive(Debug, Clone)]
pub struct HotConfigOptions {
    pub validity: Duration,
    pub cap_bytes: u64,
}

impl Default for HotConfigOptions {
    fn default() -> Self {
        Self {
            validity: Duration::from_secs(60),
            cap_bytes: 64 * 1024 * 1024,
        }
    }
}

#[derive(Debug, Clone)]
pub struct HotAgent {
    pub agent: Agent,
    pub instructions: Option<Instructions>,
    pub structured: Option<StructuredInstructions>,
    pub markdown: String,
    pub locale: PromptLocale,
    pub tools: Vec<String>,
    pub top_k: u32,
    pub cutoff: f64,
    pub version_instructions: u64,
    pub bytes: u64,
}

impl HotAgent {
    pub fn version(&self) -> u64 {
        self.agent.version
    }

    pub fn version_composta(&self) -> (u64, u64) {
        (self.agent.version, self.version_instructions)
    }

    pub fn can_open_turn(&self) -> bool {
        self.agent.can_open_turn()
    }

    pub fn tool_enabled(&self, name: &str) -> bool {
        self.tools.iter().any(|enabled| enabled == name)
    }
}

pub struct ConfigHot {
    store: Arc<Store>,
    cache: Cache<Key, Arc<HotAgent>>,
    metrics: MetricsMemory,
}

impl ConfigHot {
    pub fn new(store: Arc<Store>, options: HotConfigOptions, metrics: MetricsMemory) -> Self {
        let cap = options.cap_bytes.max(1024);
        let cache = Cache::builder()
            .max_capacity(cap)
            .weigher(|_key: &Key, value: &Arc<HotAgent>| {
                u32::try_from(value.bytes.min(u64::from(u32::MAX))).unwrap_or(u32::MAX)
            })
            .time_to_live(options.validity)
            .build();
        Self {
            store,
            cache,
            metrics,
        }
    }

    pub fn load(&self, org: OrgId, agent: AgentId) -> TransitionOutcome<Arc<HotAgent>> {
        let key = Key { org, agent };
        if let Some(hot) = self.cache.get(&key) {
            self.metrics.config_hits.increment(1);
            self.update_size();
            return Ok(hot);
        }
        self.reload(key)
    }

    pub fn load_verify(&self, org: OrgId, agent: AgentId) -> TransitionOutcome<Arc<HotAgent>> {
        let key = Key { org, agent };
        let version = self.store.agents().version(org, agent)?;
        let version_instructions = self.store.instructions().version(org, agent)?.unwrap_or(0);
        if let Some(hot) = self.cache.get(&key)
            && hot.version_composta() == (version, version_instructions)
        {
            self.metrics.config_hits.increment(1);
            self.update_size();
            return Ok(hot);
        }
        if self.cache.contains_key(&key) {
            self.metrics.config_invalidated.increment(1);
        }
        self.reload(key)
    }

    pub fn invalidate(&self, org: OrgId, agent: AgentId) {
        self.cache.invalidate(&Key { org, agent });
        self.update_size();
    }

    pub fn forget_org(&self, org: OrgId) {
        let keys: HashSet<Key> = self.cache.iter().map(|(key, _)| *key).collect();
        for key in keys {
            if key.org == org {
                self.cache.invalidate(&key);
            }
        }
        self.update_size();
    }

    pub fn synchronise(&self) {
        self.cache.run_pending_tasks();
        self.update_size();
    }

    pub fn size(&self) -> u64 {
        self.cache.entry_count()
    }

    pub fn bytes(&self) -> u64 {
        self.cache.weighted_size()
    }

    fn reload(&self, key: Key) -> TransitionOutcome<Arc<HotAgent>> {
        self.metrics.config_errors.increment(1);
        let agent = self.store.agents().get_for_turn(key.org, key.agent)?;
        let instructions = match self.store.instructions().get(key.org, key.agent) {
            Ok(instructions) => Some(instructions),
            Err(error) if error.is_not_found() => None,
            Err(error) => return Err(AgentError::Store(error)),
        };
        let hot = Arc::new(build(agent, instructions));
        self.cache.insert(key, Arc::clone(&hot));
        self.update_size();
        Ok(hot)
    }

    fn update_size(&self) {
        let agents = self.cache.entry_count();
        self.metrics
            .agents_load
            .set(i64::try_from(agents).unwrap_or(i64::MAX));
        self.metrics
            .config_bytes
            .set(i64::try_from(self.cache.weighted_size()).unwrap_or(i64::MAX));
    }
}

fn build(agent: Agent, instructions: Option<Instructions>) -> HotAgent {
    let structured = instructions.as_ref().and_then(|instructions| {
        StructuredInstructions::from_tolerant_json(&instructions.structured_json).ok()
    });
    let tools: Vec<String> = structured
        .as_ref()
        .map(|data| {
            data.enabled_tools()
                .into_iter()
                .map(|tool| tool.name.clone())
                .collect()
        })
        .unwrap_or_default();
    let markdown = instructions
        .as_ref()
        .map(effective_instructions_text)
        .unwrap_or_default();
    let locale = instructions
        .as_ref()
        .map(|instructions| PromptLocale::resolve_structured_json(&instructions.structured_json))
        .unwrap_or_default();
    let top_k = agent.rag_top_k;
    let cutoff = agent.rag_cutoff;
    let version_instructions = instructions
        .as_ref()
        .map(|instructions| instructions.version)
        .unwrap_or(0);
    let bytes = estimate_bytes(
        &agent,
        instructions.as_ref(),
        &structured,
        &markdown,
        &tools,
    );
    HotAgent {
        agent,
        instructions,
        structured,
        markdown,
        locale,
        tools,
        top_k,
        cutoff,
        version_instructions,
        bytes,
    }
}

fn estimate_bytes(
    agent: &Agent,
    instructions: Option<&Instructions>,
    structured: &Option<StructuredInstructions>,
    markdown: &str,
    tools: &[String],
) -> u64 {
    const FIXO: u64 = 512;
    let mut bytes = FIXO;
    bytes += agent.name.len() as u64
        + agent.slug.len() as u64
        + agent.description.len() as u64
        + agent.provider.len() as u64
        + agent.model.len() as u64
        + agent.jev_json.len() as u64;
    bytes += markdown.len() as u64;
    if let Some(instructions) = instructions {
        bytes += instructions.structured_json.len() as u64;
    }
    if let Some(structured) = structured {
        bytes += structured.identity.name.len() as u64;
    }
    for tool in tools {
        bytes += tool.len() as u64;
    }
    bytes
}
