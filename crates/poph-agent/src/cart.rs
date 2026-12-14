use std::sync::Arc;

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
        match self.action {
            Action::Add => {
                "Adds a product to the quote cart of this conversation. Give the product id \
                 (the one buscar_produto returned) and the quantity. The price and the total are \
                 calculated by the system: never state a price."
            }
            Action::Remove => {
                "Removes a product from the cart of this conversation. Without a quantity it removes \
                 the whole line; with a quantity it removes only those units."
            }
            Action::Summary => {
                "Shows the items in the cart of this conversation and the total calculated by the \
                 system. Use it before presenting the full quote to the customer. Do not add values up \
                 on your own."
            }
            Action::Clean => {
                "Empties the cart of this conversation. Use it when the customer gives up on the quote \
                 or wants to start over."
            }
        }
    }

    fn parameters(&self) -> Value {
        match self.action {
            Action::Add | Action::Remove => {
                let quantity = if self.action == Action::Add {
                    "How many units (default 1)."
                } else {
                    "How many units to remove (optional; without it, removes the whole line)."
                };
                json!({
                    "type": "object",
                    "properties": {
                        "produto_id": {
                            "type": "string",
                            "description": "Product id, exactly as buscar_produto returned it."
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

    fn run(&self, context: ToolContext, arguments: Value) -> ToolFuture {
        let store = Arc::clone(&self.store);
        let action = self.action;
        Box::pin(async move { run_action(&store, action, &context, &arguments) })
    }
}

fn run_action(
    store: &Store,
    action: Action,
    context: &ToolContext,
    arguments: &Value,
) -> Result<String, String> {
    let carts = store.carts();
    match action {
        Action::Add => {
            refuse_fields(arguments, &["produto_id", "quantidade"])?;
            let product = product_id(arguments)?;
            let quantity = quantity(arguments)?.unwrap_or(1);
            let summary = carts
                .add(
                    context.org,
                    context.conversation,
                    context.agent,
                    product,
                    quantity,
                )
                .map_err(text_error)?;
            let cabeca = match line_product(&summary, product) {
                Some(line) => format!(
                    "Added to the cart: {}. There are now {} units of this product, at {} each.",
                    clean(&line.name),
                    line.quantity,
                    format_brl(line.price_unit_cents)
                ),
                None => "Added to the cart.".to_owned(),
            };
            Ok(format_summary(&cabeca, &summary, context.locale))
        }
        Action::Remove => {
            refuse_fields(arguments, &["produto_id", "quantidade"])?;
            let product = product_id(arguments)?;
            let quantity = quantity(arguments)?;
            let summary = carts
                .remove(context.org, context.conversation, product, quantity)
                .map_err(text_error)?;
            let cabeca = match line_product(&summary, product) {
                Some(line) => format!(
                    "Removed from the cart. There are now {} units of {}.",
                    line.quantity,
                    clean(&line.name)
                ),
                None => "Product removed from the cart entirely.".to_owned(),
            };
            Ok(format_summary(&cabeca, &summary, context.locale))
        }
        Action::Summary => {
            refuse_fields(arguments, &[])?;
            let summary = carts
                .summary(context.org, context.conversation)
                .map_err(text_error)?;
            Ok(format_summary(
                "Cart of this conversation.",
                &summary,
                context.locale,
            ))
        }
        Action::Clean => {
            refuse_fields(arguments, &[])?;
            let (saiu, summary) = carts
                .clean(context.org, context.conversation)
                .map_err(text_error)?;
            let cabeca = format!("Cart emptied: {saiu} item(s) removed.");
            Ok(format_summary(&cabeca, &summary, context.locale))
        }
    }
}

fn refuse_fields(arguments: &Value, accepted: &[&str]) -> Result<(), String> {
    let map = match arguments {
        Value::Null => return Ok(()),
        Value::Object(map) => map,
        _ => return Err("error: the arguments must be an object".to_owned()),
    };
    for key in map.keys() {
        if accepted.contains(&key.as_str()) {
            continue;
        }
        let lowercase = key.to_lowercase();
        if WORDS_OF_PRICE.iter().any(|word| lowercase.contains(word)) {
            return Err(format!(
                "error: `{key}` is not accepted. The price and the total come from the catalog and \
                 are calculated by the system; give only the product id and the quantity."
            ));
        }
        return Err(format!(
            "error: the `{key}` argument does not exist in this tool."
        ));
    }
    Ok(())
}

fn product_id(arguments: &Value) -> Result<ProductId, String> {
    let text = arguments
        .get("produto_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .ok_or_else(|| {
            "error: the `produto_id` argument is required (the id that buscar_produto returned)."
                .to_owned()
        })?;
    text.parse::<ProductId>().map_err(|_| {
        "error: `produto_id` is not a valid product id. Use the exact id that buscar_produto returned."
            .to_owned()
    })
}

fn quantity(arguments: &Value) -> Result<Option<u32>, String> {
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
        .ok_or_else(|| {
            format!("error: `quantidade` must be an integer from 1 to {LIMIT_QUANTITY}.")
        })
}

fn line_product(summary: &CartSummary, product: ProductId) -> Option<&poph_store::CartItem> {
    summary
        .items
        .iter()
        .find(|item| item.product == Some(product))
}

fn text_error(error: StoreError) -> String {
    match error {
        StoreError::Domain(DomainError::NotFound {
            entity: "product available for this agent",
            ..
        }) => "error: this product is not available for this service (inactive or outside the \
               agent categories). Check the id with buscar_produto."
            .to_owned(),
        StoreError::Domain(DomainError::NotFound {
            entity: "cart item",
            ..
        }) => "error: this product is not in the cart of this conversation.".to_owned(),
        StoreError::Domain(DomainError::NotFound { .. }) => {
            "error: the conversation was not found for this cart.".to_owned()
        }
        StoreError::Domain(DomainError::Validation { field, reason }) => {
            format!("error: {field}: {reason}.")
        }
        _ => "error: could not update the cart right now. Try again in a moment.".to_owned(),
    }
}

fn format_summary(cabeca: &str, summary: &CartSummary, locale: PromptLocale) -> String {
    let text = ToolsText::of(locale);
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
        let error = refuse_fields(
            &json!({"produto_id": "x", "price_cents": 1}),
            &["produto_id"],
        )
        .unwrap_err();
        assert!(error.contains("catalog"), "{error}");
        let error = refuse_fields(&json!({"total": 9}), &[]).unwrap_err();
        assert!(error.contains("not accepted"), "{error}");
        assert!(refuse_fields(&json!({"produto_id": "x"}), &["produto_id"]).is_ok());
    }

    #[test]
    fn quantity_accepts_so_integer_interval() {
        assert_eq!(quantity(&json!({})).unwrap(), None);
        assert_eq!(quantity(&json!({"quantidade": 3})).unwrap(), Some(3));
        assert!(quantity(&json!({"quantidade": 0})).is_err());
        assert!(quantity(&json!({"quantidade": 1000})).is_err());
        assert!(quantity(&json!({"quantidade": 2.5})).is_err());
        assert!(quantity(&json!({"quantidade": "2"})).is_err());
    }

    #[test]
    fn clean_marcacao_name() {
        assert_eq!(clean("<b>x</b>"), "‹b›x‹/b›");
    }
}
