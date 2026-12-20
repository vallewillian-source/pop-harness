pub mod spec;

pub(crate) mod access;
pub(crate) mod agent_testing;
pub(crate) mod agents;
pub(crate) mod analytics;
pub(crate) mod cases;
pub(crate) mod catalog;
pub(crate) mod channels;
pub(crate) mod events;
pub mod excluded;
pub(crate) mod flows;
pub(crate) mod inbox;
pub(crate) mod internal;
pub(crate) mod knowledge;
pub(crate) mod org;
pub(crate) mod platform;
pub(crate) mod team;

use std::borrow::Borrow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use rmcp::model::JsonObject;
use serde_json::Value;
use thiserror::Error;

use crate::schema::{self, SchemaError, SchemaLimits};
use spec::ToolSpec;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CatalogueSettings {
    pub schema: SchemaLimits,
}

#[derive(Clone, Debug)]
pub struct ResolvedTool {
    pub spec: ToolSpec,
    pub input_schema: Arc<JsonObject>,
    pub output_schema: Option<Arc<JsonObject>>,
}

#[derive(Debug, Error)]
pub enum CatalogueError {
    #[error("duplicate tool name `{0}`")]
    DuplicateToolName(String),
    #[error("invalid tool name `{0}`")]
    InvalidToolName(String),
    #[error("operation {method} {path} is mapped by both `{first}` and `{second}`")]
    DuplicateOperation {
        method: String,
        path: String,
        first: String,
        second: String,
    },
    #[error("tool `{tool}` maps to an excluded operation {method} {path}: {reason}")]
    ExcludedOperation {
        tool: String,
        method: String,
        path: String,
        reason: String,
    },
    #[error("schema for tool `{tool}`: {source}")]
    ToolSchema {
        tool: String,
        #[source]
        source: SchemaError,
    },
}

#[derive(Clone, Debug)]
pub struct Catalogue {
    tools: Vec<ResolvedTool>,
    index: BTreeMap<String, usize>,
}

fn valid_tool_name(name: &str) -> bool {
    if name.is_empty() || name.len() > 64 {
        return false;
    }
    let mut characters = name.chars();
    let Some(first) = characters.next() else {
        return false;
    };
    first.is_ascii_lowercase()
        && characters.all(|character| {
            character.is_ascii_lowercase() || character.is_ascii_digit() || character == '_'
        })
}

fn collected_specs() -> Vec<ToolSpec> {
    let mut specs = Vec::new();
    specs.extend(org::tools());
    specs.extend(platform::tools());
    specs.extend(inbox::tools());
    specs.extend(internal::tools());
    specs.extend(agents::tools());
    specs.extend(agent_testing::tools());
    specs.extend(knowledge::tools());
    specs.extend(catalog::tools());
    specs.extend(team::tools());
    specs.extend(channels::tools());
    specs.extend(flows::tools());
    specs.extend(cases::tools());
    specs.extend(analytics::tools());
    specs.extend(events::tools());
    specs.extend(access::tools());
    specs
}

impl Catalogue {
    pub fn build(
        openapi: &Value,
        settings: impl Borrow<CatalogueSettings>,
    ) -> Result<Self, CatalogueError> {
        Self::from_specs(collected_specs(), openapi, settings)
    }

    pub fn from_specs(
        specs: Vec<ToolSpec>,
        openapi: &Value,
        settings: impl Borrow<CatalogueSettings>,
    ) -> Result<Self, CatalogueError> {
        let settings = settings.borrow();
        let mut specs = specs;
        specs.sort_by(|left, right| {
            left.toolset
                .cmp(&right.toolset)
                .then_with(|| left.name.cmp(&right.name))
        });
        let mut tools = Vec::with_capacity(specs.len());
        let mut index = BTreeMap::new();
        let mut operations: BTreeMap<(String, String), String> = BTreeMap::new();
        let mut names = BTreeSet::new();
        for spec in specs {
            if !valid_tool_name(&spec.name) {
                return Err(CatalogueError::InvalidToolName(spec.name));
            }
            if !names.insert(spec.name.clone()) {
                return Err(CatalogueError::DuplicateToolName(spec.name));
            }
            let method = spec.method.as_str().to_ascii_uppercase();
            if let Some(reason) = excluded::is_excluded(&method, &spec.path_template)
                && !excluded::is_folded(&method, &spec.path_template)
            {
                return Err(CatalogueError::ExcludedOperation {
                    tool: spec.name,
                    method,
                    path: spec.path_template,
                    reason: reason.to_string(),
                });
            }
            let operation_key = (method.clone(), spec.path_template.clone());
            if let Some(first) = operations.get(&operation_key) {
                return Err(CatalogueError::DuplicateOperation {
                    method,
                    path: spec.path_template,
                    first: first.clone(),
                    second: spec.name,
                });
            }
            operations.insert(operation_key, spec.name.clone());
            for folded in &spec.folded_operations {
                let folded_method = folded.method.as_str().to_ascii_uppercase();
                if let Some(reason) = excluded::is_excluded(&folded_method, &folded.path_template)
                    && !excluded::is_folded(&folded_method, &folded.path_template)
                {
                    return Err(CatalogueError::ExcludedOperation {
                        tool: spec.name.clone(),
                        method: folded_method,
                        path: folded.path_template.clone(),
                        reason: reason.to_string(),
                    });
                }
                let folded_key = (folded_method, folded.path_template.clone());
                if let Some(first) = operations.get(&folded_key) {
                    return Err(CatalogueError::DuplicateOperation {
                        method: folded_key.0,
                        path: folded_key.1,
                        first: first.clone(),
                        second: spec.name.clone(),
                    });
                }
                operations.insert(folded_key, spec.name.clone());
            }
            let mut input_schema = schema::derive_input_schema(
                openapi,
                &spec.method,
                &spec.path_template,
                spec.supports_response_format(),
                &settings.schema,
            )
            .map_err(|source| CatalogueError::ToolSchema {
                tool: spec.name.clone(),
                source,
            })?;
            if let Some(argument) = spec.args.if_match.as_deref() {
                schema::add_required_integer_argument(
                    &mut input_schema,
                    argument,
                    "Version read before; sent as `If-Match`.",
                );
            }
            let output_schema = schema::derive_output_schema(
                openapi,
                &spec.method,
                &spec.path_template,
                &settings.schema,
            )
            .map_err(|source| CatalogueError::ToolSchema {
                tool: spec.name.clone(),
                source,
            })?;
            let position = tools.len();
            index.insert(spec.name.clone(), position);
            tools.push(ResolvedTool {
                spec,
                input_schema: Arc::new(input_schema),
                output_schema: output_schema.map(Arc::new),
            });
        }
        Ok(Self { tools, index })
    }

    pub fn tools(&self) -> &[ResolvedTool] {
        &self.tools
    }

    pub fn get(&self, name: &str) -> Option<&ResolvedTool> {
        self.index
            .get(name)
            .and_then(|position| self.tools.get(*position))
    }

    pub fn specs(&self) -> impl Iterator<Item = &ToolSpec> {
        self.tools.iter().map(|tool| &tool.spec)
    }

    pub fn len(&self) -> usize {
        self.tools.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tools.is_empty()
    }

    pub fn exclusions() -> &'static [excluded::Exclusion; 46] {
        &excluded::EXCLUSIONS
    }

    pub fn apply_min_levels(
        &mut self,
        resolve: impl Fn(&ToolSpec) -> Option<crate::policy::Level>,
    ) {
        for tool in &mut self.tools {
            tool.spec.min_level = resolve(&tool.spec);
        }
    }
}
