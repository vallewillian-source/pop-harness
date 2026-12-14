use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use poph_core::llm::Tool;
use poph_rag::{Index, IndexReport, ProductHit, ProductRag, SearchConfig};
use poph_store::{Page, Product, Store};
use poph_types::{AgentId, OrgId, ProductCategoryId, ProductId, PromptLocale};
use serde::Serialize;

use crate::cart::format_brl;
use crate::config_hot::ConfigHot;
use crate::error::{AgentError, TransitionOutcome};
use crate::locales::{ContextText, ToolsText};
use crate::turn::{DefaultRegistry, InternalTool, ProductUsed, ToolContext, ToolFuture};

pub const NAME_TOOL: &str = "buscar_produto";

const FACTOR_CANDIDATES: usize = 4;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FoundProduct {
    pub product: ProductId,
    pub name: String,
    pub category: String,
    pub price_text: String,
    pub price_cents: i64,
    pub unit: String,
    pub includes: String,
    pub exclui: String,
    pub conditions: String,
    pub similarity: f32,
    pub relevance: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProductParameters {
    pub top_k: usize,
    pub cutoff: f32,
}

impl Default for ProductParameters {
    fn default() -> Self {
        Self {
            top_k: 3,
            cutoff: 0.0,
        }
    }
}

pub type FutureProducts<'a> =
    Pin<Box<dyn Future<Output = Result<Vec<FoundProduct>, AgentError>> + Send + 'a>>;

pub trait ProductSearcher: Send + Sync {
    fn search(
        &self,
        org: OrgId,
        agent: AgentId,
        term: String,
        category: Option<String>,
        parameters: ProductParameters,
    ) -> FutureProducts<'_>;

    fn store(&self) -> Option<Arc<Store>> {
        None
    }
}

pub struct ProductCatalog {
    store: Arc<Store>,
    index: Arc<Index>,
}

impl ProductCatalog {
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
        let items = self.store.products().for_index(org, agent)?;
        let for_index: Vec<ProductRag> = items
            .into_iter()
            .map(|item| ProductRag {
                id: item.id,
                name: item.name,
                text: item.text,
                version: item.version,
            })
            .collect();
        Ok(self.index.index_products(org, agent, &for_index).await?)
    }

    pub async fn synchronise_org(
        &self,
        org: OrgId,
    ) -> TransitionOutcome<Vec<(AgentId, IndexReport)>> {
        let mut reports = Vec::new();
        let mut page = Page::with_limit(200);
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

    fn category_visible(
        &self,
        org: OrgId,
        agent: AgentId,
        category: ProductCategoryId,
    ) -> TransitionOutcome<bool> {
        Ok(
            match self.store.products().categories_visible(org, agent)? {
                None => true,
                Some(linked) => linked.contains(&category),
            },
        )
    }

    fn resolver_category(
        &self,
        org: OrgId,
        text: &str,
    ) -> TransitionOutcome<Option<ProductCategoryId>> {
        let clean = text.trim();
        if clean.is_empty() {
            return Ok(None);
        }
        if let Ok(id) = clean.parse::<ProductCategoryId>() {
            return Ok(self
                .store
                .categories()
                .get(org, id)
                .ok()
                .map(|category| category.id));
        }
        let mut page = Page::with_limit(200);
        loop {
            let batch = self.store.categories().list(org, page)?;
            if batch.is_empty() {
                return Ok(None);
            }
            for category in &batch {
                if category.name.eq_ignore_ascii_case(clean) {
                    return Ok(Some(category.id));
                }
            }
            page.after = batch.last().map(|category| category.id.as_uuid());
        }
    }
}

impl ProductSearcher for ProductCatalog {
    fn store(&self) -> Option<Arc<Store>> {
        Some(Arc::clone(&self.store))
    }

    fn search(
        &self,
        org: OrgId,
        agent: AgentId,
        term: String,
        category: Option<String>,
        parameters: ProductParameters,
    ) -> FutureProducts<'_> {
        Box::pin(async move {
            let top_k = parameters.top_k.max(1);
            let filter = match category.as_deref() {
                Some(text) if !text.trim().is_empty() => {
                    let Some(id) = self.resolver_category(org, text)? else {
                        return Ok(Vec::new());
                    };
                    if !self.category_visible(org, agent, id)? {
                        return Err(AgentError::Domain(poph_types::DomainError::Validation {
                            field: "categoria",
                            reason: "is not linked to this agent".to_owned(),
                        }));
                    }
                    Some(id)
                }
                _ => None,
            };

            let findings = self
                .index
                .search_products(
                    org,
                    agent,
                    &term,
                    &SearchConfig {
                        top_k: top_k * FACTOR_CANDIDATES,
                        cutoff: parameters.cutoff,
                        depth: (top_k * FACTOR_CANDIDATES * 6).max(20),
                    },
                )
                .await?;

            let ids: Vec<ProductId> = findings.iter().map(|finding| finding.product).collect();
            let current = self.store.products().active_by_ids(org, &ids)?;
            let mut output = Vec::with_capacity(top_k);
            for finding in &findings {
                if output.len() == top_k {
                    break;
                }
                let Some(product) = current.iter().find(|product| product.id == finding.product)
                else {
                    continue;
                };
                if filter.is_some_and(|id| product.category_id != id) {
                    continue;
                }
                let category = self
                    .store
                    .products()
                    .category_name(org, product.category_id)?;
                output.push(found(product, category, finding));
            }
            Ok(output)
        })
    }
}

fn found(product: &Product, category: String, finding: &ProductHit) -> FoundProduct {
    FoundProduct {
        product: product.id,
        name: product.name.clone(),
        category,
        price_text: price_text(product),
        price_cents: product.price_cents,
        unit: product.unit.clone(),
        includes: product.includes.clone(),
        exclui: product.exclui.clone(),
        conditions: product.conditions.clone(),
        similarity: finding.similarity,
        relevance: finding.relevance,
    }
}

pub fn price_text(product: &Product) -> String {
    if !product.price_text.trim().is_empty() {
        return product.price_text.trim().to_owned();
    }
    format_brl(product.price_cents)
}

pub struct SearchProduct {
    config: Arc<ConfigHot>,
    catalog: Arc<dyn ProductSearcher>,
}

impl SearchProduct {
    pub fn new(config: Arc<ConfigHot>, catalog: Arc<dyn ProductSearcher>) -> Arc<Self> {
        Arc::new(Self { config, catalog })
    }

    pub fn registration(
        config: Arc<ConfigHot>,
        catalog: Arc<dyn ProductSearcher>,
    ) -> DefaultRegistry {
        DefaultRegistry::new().with(Self::new(config, catalog) as Arc<dyn InternalTool>)
    }
}

fn parameters_for(locale: PromptLocale) -> serde_json::Value {
    let text = ToolsText::of(locale);
    serde_json::json!({
        "type": "object",
        "properties": {
            "termo": {
                "type": "string",
                "description": text.search_product_parameter_term
            },
            "categoria": {
                "type": "string",
                "description": text.search_product_parameter_category
            },
            "limite": {
                "type": "integer",
                "minimum": 1,
                "maximum": 10,
                "description": text.search_product_parameter_limit
            }
        },
        "required": ["termo"],
        "additionalProperties": false
    })
}

impl InternalTool for SearchProduct {
    fn name(&self) -> &'static str {
        NAME_TOOL
    }

    fn description(&self) -> &'static str {
        ToolsText::of(PromptLocale::En).search_product_description
    }

    fn parameters(&self) -> serde_json::Value {
        parameters_for(PromptLocale::En)
    }

    fn definition(&self, locale: PromptLocale) -> Tool {
        Tool {
            name: NAME_TOOL.to_owned(),
            description: ToolsText::of(locale).search_product_description.to_owned(),
            parameters: parameters_for(locale),
        }
    }

    fn run(&self, context: ToolContext, arguments: serde_json::Value) -> ToolFuture {
        let config = Arc::clone(&self.config);
        let catalog = Arc::clone(&self.catalog);
        Box::pin(async move {
            let text = ToolsText::of(context.locale);
            let term = arguments
                .get("termo")
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .ok_or_else(|| text.product_required.to_owned())?
                .to_owned();
            let category = arguments
                .get("categoria")
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .map(str::to_owned);
            let limit = arguments
                .get("limite")
                .and_then(serde_json::Value::as_u64)
                .and_then(|value| usize::try_from(value).ok());
            let hot = config
                .load_verify(context.org, context.agent)
                .map_err(|error| fill(text.config_load_error, &[&error.to_string()]))?;
            let parameters = ProductParameters {
                top_k: limit
                    .unwrap_or(usize::try_from(hot.top_k).unwrap_or(3))
                    .clamp(1, 10),
                cutoff: hot.cutoff as f32,
            };
            let products = catalog
                .search(context.org, context.agent, term, category, parameters)
                .await
                .map_err(|error| fill(text.product_search_error, &[&error.to_string()]))?;
            for product in &products {
                context.usage.register_product(ProductUsed {
                    product: product.product,
                    name: product.name.clone(),
                    price_cents: product.price_cents,
                    price_text: product.price_text.clone(),
                    unit: product.unit.clone(),
                    conditions: product.conditions.clone(),
                });
            }
            Ok(format_products(&products, context.locale))
        })
    }
}

pub fn format_products(products: &[FoundProduct], locale: PromptLocale) -> String {
    let text = ContextText::of(locale);
    if products.is_empty() {
        return ToolsText::of(locale).product_not_found.to_owned();
    }
    let mut output = String::from(text.products_intro);
    for (index, product) in products.iter().enumerate() {
        output.push_str(&fill(
            text.product_line,
            &[
                &(index + 1).to_string(),
                &product.product.to_string(),
                &product.name,
                &product.category,
                &product.price_text,
                &product.price_cents.to_string(),
            ],
        ));
        if !product.unit.trim().is_empty() {
            output.push_str(&fill(text.product_unit_line, &[product.unit.trim()]));
        }
        if !product.conditions.trim().is_empty() {
            output.push_str(&fill(
                text.product_conditions_line,
                &[product.conditions.trim()],
            ));
        }
        if !product.includes.trim().is_empty() {
            output.push_str(&fill(
                text.product_includes_line,
                &[product.includes.trim()],
            ));
        }
        if !product.exclui.trim().is_empty() {
            output.push_str(&fill(text.product_excludes_line, &[product.exclui.trim()]));
        }
    }
    output.push_str("</found_products>");
    output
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

pub fn record_with(
    base: DefaultRegistry,
    config: Arc<ConfigHot>,
    catalog: Arc<dyn ProductSearcher>,
) -> DefaultRegistry {
    let store = catalog.store();
    let registration = base.with(SearchProduct::new_as_tool(config, catalog));
    match store {
        Some(store) => {
            crate::library::register(crate::cart::register(registration, store.clone()), store)
        }
        None => registration,
    }
}

impl SearchProduct {
    pub fn new_as_tool(
        config: Arc<ConfigHot>,
        catalog: Arc<dyn ProductSearcher>,
    ) -> Arc<dyn InternalTool> {
        Self::new(config, catalog) as Arc<dyn InternalTool>
    }
}

#[cfg(test)]
mod tests_price {
    use poph_store::Status;
    use poph_types::{OrgId, ProductCategoryId, ProductId};

    use super::*;

    fn product(price_text: &str, price_cents: i64) -> Product {
        Product {
            id: ProductId::generate(),
            org_id: OrgId::generate(),
            category_id: ProductCategoryId::generate(),
            name: "Produto de teste".to_owned(),
            slug: "produto-de-teste".to_owned(),
            aliases: Vec::new(),
            description: String::new(),
            price_text: price_text.to_owned(),
            price_cents,
            unit: String::new(),
            includes: String::new(),
            exclui: String::new(),
            conditions: String::new(),
            tags: Vec::new(),
            status: Status::Active,
            version: 1,
            created_at: 0,
            updated_at: 0,
        }
    }

    #[test]
    fn cents_viram_actual_with_separador_of_milhar() {
        assert_eq!(price_text(&product("", 890_000)), "R$ 8.900,00");
        assert_eq!(price_text(&product("", 245_000)), "R$ 2.450,00");
        assert_eq!(price_text(&product("", 18_000)), "R$ 180,00");
        assert_eq!(price_text(&product("", 0)), "R$ 0,00");
        assert_eq!(price_text(&product("", 99)), "R$ 0,99");
        assert_eq!(price_text(&product("", 100_000_000)), "R$ 1.000.000,00");
    }

    #[test]
    fn text_typed_by_operador_stays_intocado() {
        assert_eq!(price_text(&product("R$ 279,90", 890_000)), "R$ 279,90");
        assert_eq!(
            price_text(&product("  a partir de R$ 90 ", 9_000)),
            "a partir de R$ 90"
        );
    }

    #[test]
    fn text_so_with_spaces_counts_as_empty() {
        assert_eq!(price_text(&product("   ", 245_000)), "R$ 2.450,00");
    }
}
