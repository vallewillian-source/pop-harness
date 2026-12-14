use std::sync::Arc;

use poph_core::llm::Tool;
use poph_store::{CartSummary, LIMIT_QUANTITY, Store, StoreError};
use poph_types::{DomainError, ProductId, PromptLocale};
use serde_json::{Value, json};

use crate::locales::ToolsText;
use crate::turn::{DefaultRegistry, InternalTool, ToolContext, ToolFuture};

pub const NAME_ADD: &str = "cart_add_item";
pub const NAME_REMOVE: &str = "cart_remove_item";
pub const NAME_SUMMARY: &str = "cart_summary";
pub const NAME_CLEAN: &str = "cart_clear";

const WORDS_OF_PRICE: [&str; 4] = ["price", "total", "value", "cost"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    Add,
    Remove,
    Summary,
    Clean,
}

pub struct ToolCart {
    store: Arc<Store>,
    action: Action,
}

impl ToolCart {
    fn create(store: Arc<Store>, action: Action) -> Arc<dyn InternalTool> {
        Arc::new(Self { store, action })
    }
}

pub fn register(base: DefaultRegistry, store: Arc<Store>) -> DefaultRegistry {
    [Action::Add, Action::Remove, Action::Summary, Action::Clean]
        .into_iter()
        .fold(base, |registration, action| {
            registration.with(ToolCart::create(Arc::clone(&store), action))
        })
}

fn parameters_for(action: Action, locale: PromptLocale) -> Value {
    match action {
        Action::Add | Action::Remove => {
            let text = ToolsText::of(locale);
            let quantity = if action == Action::Add {
                text.cart_parameter_quantity_add
            } else {
                text.cart_parameter_quantity_remove
            };
            json!({
                "type": "object",
                "properties": {
                    "produto_id": {
                        "type": "string",
                        "description": text.cart_parameter_product_id
                    },
                    "quantidade": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": LIMIT_QUANTITY,
                        "description": quantity
                    }
                },
                "required": ["produto_id"],
                "additionalProperties": false
            })
        }
        Action::Summary | Action::Clean => json!({
            "type": "object",
            "properties": {},
            "additionalProperties": false
        }),
    }
}

impl InternalTool for ToolCart {
    fn name(&self) -> &'static str {
        match self.action {
            Action::Add => NAME_ADD,
            Action::Remove => NAME_REMOVE,
            Action::Summary => NAME_SUMMARY,
            Action::Clean => NAME_CLEAN,
        }
    }

    fn description(&self) -> &'static str {
        let text = ToolsText::of(PromptLocale::En);
        match self.action {
            Action::Add => text.cart_add_description,
            Action::Remove => text.cart_remove_description,
            Action::Summary => text.cart_summary_description,
            Action::Clean => text.cart_clear_description,
        }
    }

    fn parameters(&self) -> Value {
        parameters_for(self.action, PromptLocale::En)
    }

    fn definition(&self, locale: PromptLocale) -> Tool {
        let text = ToolsText::of(locale);
        let description = match self.action {
            Action::Add => text.cart_add_description,
            Action::Remove => text.cart_remove_description,
            Action::Summary => text.cart_summary_description,
            Action::Clean => text.cart_clear_description,
        };
        Tool {
            name: self.name().to_owned(),
            description: description.to_owned(),
            parameters: parameters_for(self.action, locale),
        }
    }

    fn run(&self, context: ToolContext, arguments: Value) -> ToolFuture {
        let store = Arc::clone(&self.store);
        let action = self.action;
        let locale = context.locale;
        Box::pin(
            async move { run_action(&store, action, &context, &arguments, ToolsText::of(locale)) },
        )
    }
}

fn run_action(
    store: &Store,
    action: Action,
    context: &ToolContext,
    arguments: &Value,
    text: &ToolsText,
) -> Result<String, String> {
    let carts = store.carts();
    match action {
        Action::Add => {
            refuse_fields(arguments, &["produto_id", "quantidade"], text)?;
            let product = product_id(arguments, text)?;
            let quantity = quantity(arguments, text)?.unwrap_or(1);
            let summary = carts
                .add(
                    context.org,
                    context.conversation,
                    context.agent,
                    product,
                    quantity,
                )
                .map_err(|error| text_error(error, text))?;
            let cabeca = match line_product(&summary, product) {
                Some(line) => fill(
                    text.cart_added_named,
                    &[
                        &clean(&line.name),
                        &line.quantity.to_string(),
                        &format_brl(line.price_unit_cents),
                    ],
                ),
                None => text.cart_added.to_owned(),
            };
            Ok(format_summary(&cabeca, &summary, text))
        }
        Action::Remove => {
            refuse_fields(arguments, &["produto_id", "quantidade"], text)?;
            let product = product_id(arguments, text)?;
            let quantity = quantity(arguments, text)?;
            let summary = carts
                .remove(context.org, context.conversation, product, quantity)
                .map_err(|error| text_error(error, text))?;
            let cabeca = match line_product(&summary, product) {
                Some(line) => fill(
                    text.cart_removed_named,
                    &[&line.quantity.to_string(), &clean(&line.name)],
                ),
                None => text.cart_removed.to_owned(),
            };
            Ok(format_summary(&cabeca, &summary, text))
        }
        Action::Summary => {
            refuse_fields(arguments, &[], text)?;
            let summary = carts
                .summary(context.org, context.conversation)
                .map_err(|error| text_error(error, text))?;
            Ok(format_summary(text.cart_summary_header, &summary, text))
        }
        Action::Clean => {
            refuse_fields(arguments, &[], text)?;
            let (saiu, summary) = carts
                .clean(context.org, context.conversation)
                .map_err(|error| text_error(error, text))?;
            let cabeca = fill(text.cart_cleaned, &[&saiu.to_string()]);
            Ok(format_summary(&cabeca, &summary, text))
        }
    }
}

fn refuse_fields(arguments: &Value, accepted: &[&str], text: &ToolsText) -> Result<(), String> {
    let map = match arguments {
        Value::Null => return Ok(()),
        Value::Object(map) => map,
        _ => return Err(text.arguments_object.to_owned()),
    };
    for key in map.keys() {
        if accepted.contains(&key.as_str()) {
            continue;
        }
        let lowercase = key.to_lowercase();
        if WORDS_OF_PRICE.iter().any(|word| lowercase.contains(word)) {
            return Err(fill(text.cart_price_refusal, &[key]));
        }
        return Err(fill(text.cart_unknown_key, &[key]));
    }
    Ok(())
}

fn product_id(arguments: &Value, text: &ToolsText) -> Result<ProductId, String> {
    let value = arguments
        .get("produto_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| text.cart_product_required.to_owned())?;
    value
        .parse::<ProductId>()
        .map_err(|_| text.cart_product_invalid.to_owned())
}

fn quantity(arguments: &Value, text: &ToolsText) -> Result<Option<u32>, String> {
    let Some(value) = arguments.get("quantidade") else {
        return Ok(None);
    };
    if value.is_null() {
        return Ok(None);
    }
    value
        .as_i64()
        .filter(|number| (1..=i64::from(LIMIT_QUANTITY)).contains(number))
        .map(|number| Some(number as u32))
        .ok_or_else(|| text.cart_quantity_invalid.to_owned())
}

fn line_product(summary: &CartSummary, product: ProductId) -> Option<&poph_store::CartItem> {
    summary
        .items
        .iter()
        .find(|item| item.product == Some(product))
}

fn text_error(error: StoreError, text: &ToolsText) -> String {
    match error {
        StoreError::Domain(DomainError::NotFound {
            entity: "product available for this agent",
            ..
        }) => text.cart_unavailable_product.to_owned(),
        StoreError::Domain(DomainError::NotFound {
            entity: "cart item",
            ..
        }) => text.cart_product_not_in_cart.to_owned(),
        StoreError::Domain(DomainError::NotFound { .. }) => {
            text.cart_conversation_not_found.to_owned()
        }
        StoreError::Domain(DomainError::Validation { field, reason }) => {
            if reason.starts_with("enter from 1 to ") {
                return fill(text.cart_limit_add, &[field, &LIMIT_QUANTITY.to_string()]);
            }
            if reason.starts_with("the cart would exceed ") {
                return fill(text.cart_limit_total, &[field, &LIMIT_QUANTITY.to_string()]);
            }
            format!("error: {field}: {reason}.")
        }
        _ => text.cart_update_failure.to_owned(),
    }
}

fn format_summary(cabeca: &str, summary: &CartSummary, text: &ToolsText) -> String {
    if summary.items.is_empty() {
        return format!("{cabeca}\n{}", fill(text.cart_empty, &[&format_brl(0)]));
    }
    let mut output = format!("{cabeca}\n{}", text.cart_header);
    for item in &summary.items {
        let id = item
            .product
            .map(|id| id.to_string())
            .unwrap_or_else(|| text.cart_no_id.to_owned());
        output.push_str(&fill(
            text.cart_line,
            &[
                &clean(&item.name),
                &id,
                &item.quantity.to_string(),
                &format_brl(item.price_unit_cents),
                &format_brl(item.subtotal_cents),
            ],
        ));
    }
    output.push_str(&fill(text.cart_total, &[&format_brl(summary.total_cents)]));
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

fn clean(text: &str) -> String {
    text.replace('<', "‹").replace('>', "›")
}

pub fn format_brl(cents: i64) -> String {
    let signal = if cents < 0 { "-" } else { "" };
    let absoluto = cents.unsigned_abs();
    let actual = (absoluto / 100).to_string();
    let mut integer = String::new();
    for (index, digito) in actual.chars().rev().enumerate() {
        if index > 0 && index % 3 == 0 {
            integer.push('.');
        }
        integer.push(digito);
    }
    let integer: String = integer.chars().rev().collect();
    format!("{signal}R$ {integer},{:02}", absoluto % 100)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_cents_real() {
        assert_eq!(format_brl(0), "R$ 0,00");
        assert_eq!(format_brl(5), "R$ 0,05");
        assert_eq!(format_brl(32_000), "R$ 320,00");
        assert_eq!(format_brl(123_456), "R$ 1.234,56");
        assert_eq!(format_brl(123_456_789), "R$ 1.234.567,89");
        assert_eq!(format_brl(-1_050), "-R$ 10,50");
    }

    #[test]
    fn refusal_price_with_explanation() {
        let text = ToolsText::of(PromptLocale::En);
        let error = refuse_fields(
            &json!({"produto_id": "x", "price_cents": 1}),
            &["produto_id"],
            text,
        )
        .unwrap_err();
        assert!(error.contains("catalog"), "{error}");
        let error = refuse_fields(&json!({"total": 9}), &[], text).unwrap_err();
        assert!(error.contains("not accepted"), "{error}");
        assert!(refuse_fields(&json!({"produto_id": "x"}), &["produto_id"], text).is_ok());
    }

    #[test]
    fn quantity_accepts_so_integer_interval() {
        let text = ToolsText::of(PromptLocale::En);
        assert_eq!(quantity(&json!({}), text).unwrap(), None);
        assert_eq!(quantity(&json!({"quantidade": 3}), text).unwrap(), Some(3));
        assert!(quantity(&json!({"quantidade": 0}), text).is_err());
        assert!(quantity(&json!({"quantidade": 1000}), text).is_err());
        assert!(quantity(&json!({"quantidade": 2.5}), text).is_err());
        assert!(quantity(&json!({"quantidade": "2"}), text).is_err());
    }

    #[test]
    fn clean_marcacao_name() {
        assert_eq!(clean("<b>x</b>"), "‹b›x‹/b›");
    }
}
