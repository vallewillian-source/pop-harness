use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use poph_core::llm::Tool;
use poph_rag::{Index, IndexReport, SearchConfig};
use poph_store::Store;
use poph_types::{AgentId, KnowledgeGroupId, KnowledgeItemId, OrgId, PromptLocale};
use serde::Serialize;

use crate::config_hot::ConfigHot;
use crate::error::{AgentError, TransitionOutcome};
use crate::locales::ToolsText;
use crate::turn::{DefaultRegistry, InternalTool, ToolContext, ToolFuture};

pub const NAME_TOOL: &str = "consultar_base";

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RecoveredPassage {
    pub item: KnowledgeItemId,
    #[serde(rename = "titulo")]
    pub title: String,
    #[serde(rename = "grupo")]
    pub group: String,
    pub text: String,
    #[serde(rename = "similaridade")]
    pub similarity: f32,
    #[serde(rename = "relevancia")]
    pub relevance: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SearchParameters {
    pub top_k: usize,
    pub cutoff: f32,
}

impl Default for SearchParameters {
    fn default() -> Self {
        Self {
            top_k: 3,
            cutoff: 0.0,
        }
    }
}

pub type SearchFuture<'a> =
    Pin<Box<dyn Future<Output = Result<Vec<RecoveredPassage>, AgentError>> + Send + 'a>>;

pub trait KnowledgeSearcher: Send + Sync {
    fn search(
        &self,
        org: OrgId,
        agent: AgentId,
        query: String,
        parameters: SearchParameters,
    ) -> SearchFuture<'_>;
}

pub struct KnowledgeBase {
    store: Arc<Store>,
    index: Arc<Index>,
}

impl KnowledgeBase {
    pub fn new(store: Arc<Store>, index: Arc<Index>) -> Arc<Self> {
        Arc::new(Self { store, index })
    }

    pub fn index(&self) -> &Arc<Index> {
        &self.index
    }

    pub fn store(&self) -> &Arc<Store> {
        &self.store
    }

    pub async fn synchronise_agent(
        &self,
        org: OrgId,
        agent: AgentId,
    ) -> TransitionOutcome<IndexReport> {
        let items = self.store.knowledge().agent_items(org, agent)?;
        let for_index: Vec<poph_rag::ItemRag> = items
            .into_iter()
            .map(|item| poph_rag::ItemRag {
                id: item.id,
                title: item.title,
                text: item.content,
                version: item.version,
            })
            .collect();
        Ok(self.index.index_agent(org, agent, &for_index).await?)
    }

    pub async fn synchronise_group(
        &self,
        org: OrgId,
        group: KnowledgeGroupId,
    ) -> TransitionOutcome<Vec<(AgentId, IndexReport)>> {
        let agents = self.store.knowledge().agents_from_group(org, group)?;
        let mut reports = Vec::with_capacity(agents.len());
        for agent in agents {
            reports.push((agent, self.synchronise_agent(org, agent).await?));
        }
        Ok(reports)
    }

    pub async fn synchronise_org(
        &self,
        org: OrgId,
    ) -> TransitionOutcome<Vec<(AgentId, IndexReport)>> {
        let mut reports = Vec::new();
        let mut page = poph_store::Page::with_limit(200);
        loop {
            let batch = self.store.agents().list(org, page)?;
            if batch.is_empty() {
                return Ok(reports);
            }
            page.after = batch.last().map(|agent| agent.id.as_uuid());
            for agent in batch {
                reports.push((agent.id, self.synchronise_agent(org, agent.id).await?));
            }
        }
    }
}

impl KnowledgeSearcher for KnowledgeBase {
    fn search(
        &self,
        org: OrgId,
        agent: AgentId,
        query: String,
        parameters: SearchParameters,
    ) -> SearchFuture<'_> {
        Box::pin(async move {
            match self.store.agents().get(org, agent) {
                Ok(a) if a.status == poph_store::Status::Active => {}
                Ok(_) => return Ok(Vec::new()),
                Err(e) if e.is_not_found() => return Ok(Vec::new()),
                Err(e) => return Err(e.into()),
            }
            let top_k = parameters.top_k.max(1);
            let findings = self
                .index
                .search_hybrid(
                    org,
                    agent,
                    &query,
                    &SearchConfig {
                        top_k,
                        cutoff: parameters.cutoff,
                        depth: (top_k * 6).max(20),
                    },
                )
                .await?;
            match self.store.agents().get(org, agent) {
                Ok(a) if a.status == poph_store::Status::Active => {}
                Ok(_) => return Ok(Vec::new()),
                Err(e) if e.is_not_found() => return Ok(Vec::new()),
                Err(e) => return Err(e.into()),
            }
            let index = self.index.indexed_items(org, agent)?;
            let elegiveis: std::collections::HashMap<_, _> = self
                .store
                .knowledge()
                .agent_items(org, agent)?
                .into_iter()
                .filter(|item| {
                    let current = poph_rag::chunks::source_hash(
                        self.index.identity(),
                        &item.title,
                        &item.content,
                    );
                    index.get(&item.id) == Some(&current)
                })
                .map(|item| (item.id, item.group))
                .collect();
            let mut output = Vec::with_capacity(findings.len());
            for finding in findings {
                let Some(group) = elegiveis.get(&finding.chunk.item).cloned() else {
                    continue;
                };
                output.push(RecoveredPassage {
                    item: finding.chunk.item,
                    title: finding.chunk.title,
                    group,
                    text: finding.chunk.text,
                    similarity: finding.similarity,
                    relevance: finding.relevance,
                });
            }
            Ok(output)
        })
    }
}

pub struct QueryKnowledge {
    config: Arc<ConfigHot>,
    base: Arc<dyn KnowledgeSearcher>,
}

impl QueryKnowledge {
    pub fn new(config: Arc<ConfigHot>, base: Arc<dyn KnowledgeSearcher>) -> Arc<Self> {
        Arc::new(Self { config, base })
    }

    pub fn registration(
        config: Arc<ConfigHot>,
        base: Arc<dyn KnowledgeSearcher>,
    ) -> DefaultRegistry {
        DefaultRegistry::new().with(Self::new(config, base) as Arc<dyn InternalTool>)
    }
}

fn parameters_for(locale: PromptLocale) -> serde_json::Value {
    let text = ToolsText::of(locale);
    serde_json::json!({
        "type": "object",
        "properties": {
            "consulta": {
                "type": "string",
                "description": text.query_knowledge_parameter_terms
            }
        },
        "required": ["consulta"],
        "additionalProperties": false
    })
}

fn fill(template: &str, args: &[&str]) -> String {
    let mut output = String::with_capacity(template.len() + 32);
    let mut rest = template;
    for arg in args {
        match rest.split_once("{}") {
            Some((head, tail)) => {
                output.push_str(head);
                output.push_str(arg);
                rest = tail;
            }
            None => break,
        }
    }
    output.push_str(rest);
    output
}

impl InternalTool for QueryKnowledge {
    fn name(&self) -> &'static str {
        NAME_TOOL
    }

    fn description(&self) -> &'static str {
        ToolsText::of(PromptLocale::En).query_knowledge_description
    }

    fn parameters(&self) -> serde_json::Value {
        parameters_for(PromptLocale::En)
    }

    fn definition(&self, locale: PromptLocale) -> Tool {
        Tool {
            name: NAME_TOOL.to_owned(),
            description: ToolsText::of(locale).query_knowledge_description.to_owned(),
            parameters: parameters_for(locale),
        }
    }

    fn run(&self, context: ToolContext, arguments: serde_json::Value) -> ToolFuture {
        let config = Arc::clone(&self.config);
        let base = Arc::clone(&self.base);
        Box::pin(async move {
            let text = ToolsText::of(context.locale);
            let query = arguments
                .get("consulta")
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .ok_or_else(|| text.query_required.to_owned())?
                .to_owned();
            let hot = config
                .load_verify(context.org, context.agent)
                .map_err(|error| fill(text.config_load_error, &[&error.to_string()]))?;
            let parameters = SearchParameters {
                top_k: usize::try_from(hot.top_k).unwrap_or(3).max(1),
                cutoff: hot.cutoff as f32,
            };
            let passages = base
                .search(context.org, context.agent, query, parameters)
                .await
                .map_err(|error| fill(text.knowledge_search_error, &[&error.to_string()]))?;
            Ok(format_passages(&passages, context.locale))
        })
    }
}

pub fn format_passages(passages: &[RecoveredPassage], locale: PromptLocale) -> String {
    if passages.is_empty() {
        return ToolsText::of(locale).knowledge_empty.to_owned();
    }
    crate::turn::block_base_with_locale(passages, locale)
}
