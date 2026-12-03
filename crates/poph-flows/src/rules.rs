use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use serde_json::{Map, Value as Json};
use starlark::environment::{FrozenModule, Module};
use starlark::values::Value as StarValue;
use starlark::values::dict::AllocDict;
use starlark::values::list::AllocList;

use poph_types::DomainError;
use poph_types::config::FlowsConfig;

use crate::compiler::Limites;
use crate::ir::Rule;
use crate::language::{StarlarkLimits, load_module};

pub type RuleError = DomainError;

pub type Data = Map<String, Json>;

pub const MAX_TICKS_REGRA: u64 = 10_000;
pub const MAX_HEAP_BYTES: usize = 1024 * 1024;
pub const MAX_CALL_DEPTH: usize = 128;
pub const RULE_DEADLINE: Duration = Duration::from_millis(200);
pub const DEADLINE_TOLERANCE: Duration = Duration::from_millis(25);
pub const MAX_NESTING: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleLimits {
    pub max_ticks: u64,
    pub max_heap_bytes: usize,
    pub max_callstack: usize,
    pub deadline: Duration,
}

impl Default for RuleLimits {
    fn default() -> Self {
        Self {
            max_ticks: MAX_TICKS_REGRA,
            max_heap_bytes: MAX_HEAP_BYTES,
            max_callstack: MAX_CALL_DEPTH,
            deadline: RULE_DEADLINE,
        }
    }
}

impl RuleLimits {
    pub fn from_config(flows: &FlowsConfig) -> Self {
        Self {
            max_ticks: flows.max_rule_ticks,
            max_heap_bytes: usize::try_from(flows.max_rule_heap).unwrap_or(usize::MAX),
            ..Self::default()
        }
    }
}

#[derive(Clone)]
pub struct RuleEvaluator {
    module: Option<Arc<FrozenModule>>,
    limites: RuleLimits,
}

impl std::fmt::Debug for RuleEvaluator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RuleEvaluator")
            .field("module", &self.module.is_some())
            .field("limits", &self.limites)
            .finish()
    }
}

impl RuleEvaluator {
    pub fn without_functions() -> Self {
        Self {
            module: None,
            limites: RuleLimits::default(),
        }
    }

    pub fn new(source: &str) -> Result<Self, RuleError> {
        Self::new_with(source, &Limites::default(), RuleLimits::default())
    }

    pub fn new_with(source: &str, load: &Limites, limites: RuleLimits) -> Result<Self, RuleError> {
        let starlark = StarlarkLimits {
            max_ticks: load.max_ticks,
            max_heap_bytes: load.max_heap_bytes,
            max_callstack: load.max_callstack,
            deadline: load.load_deadline,
        };
        let module = load_with_deadline(source, starlark)?;
        Ok(Self {
            module: Some(Arc::new(module)),
            limites,
        })
    }

    pub fn limites(&self) -> &RuleLimits {
        &self.limites
    }

    pub fn evaluate(&self, rule: &Rule, data: &Data) -> Result<bool, RuleError> {
        self.evaluate_node(rule, data, 0)
    }

    fn evaluate_node(&self, rule: &Rule, data: &Data, depth: usize) -> Result<bool, RuleError> {
        if depth > MAX_NESTING {
            return Err(invalid(format!(
                "the rule has more than {MAX_NESTING} nesting levels"
            )));
        }
        match rule {
            Rule::Equal { field, value } => Ok(equal(field_value(data, field)?, value)),
            Rule::Different { field, value } => Ok(!equal(field_value(data, field)?, value)),
            Rule::Greater { field, value } => compare(
                field_value(data, field)?,
                value,
                field,
                std::cmp::Ordering::Greater,
            ),
            Rule::Less { field, value } => compare(
                field_value(data, field)?,
                value,
                field,
                std::cmp::Ordering::Less,
            ),
            Rule::Contains { field, value } => Ok(contains(field_value(data, field)?, value)),
            Rule::Empty { field } => Ok(empty(field_value(data, field)?)),
            Rule::AllOf { args } => {
                for arg in args {
                    if !self.evaluate_node(arg, data, depth + 1)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            Rule::AnyOf { args } => {
                for arg in args {
                    if self.evaluate_node(arg, data, depth + 1)? {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
            Rule::Not { args } => match args.as_slice() {
                [single] => Ok(!self.evaluate_node(single, data, depth + 1)?),
                _ => Err(invalid(format!(
                    "`not_` receives exactly 1 condition; the rule has {}",
                    args.len()
                ))),
            },
            Rule::Function { name } => self.evaluate_function(name, data),
        }
    }

    fn evaluate_function(&self, name: &str, data: &Data) -> Result<bool, RuleError> {
        let module = self.module.clone().ok_or_else(|| {
            invalid(format!(
                "the rule calls `function(\"{name}\")`, but this evaluator did not load the script: use `RuleEvaluator::new`"
            ))
        })?;
        let limites = self.limites.clone();
        let deadline = limites.deadline;
        let cancelled = Arc::new(AtomicBool::new(false));
        let (output_tx, output_rx) = mpsc::channel::<FunctionOutput>();

        let thread_name = name.to_owned();
        let module_name = thread_name.clone();
        let data = data.clone();
        let flag = Arc::clone(&cancelled);
        let thread_limits = limites.clone();
        let created = std::thread::Builder::new()
            .name(format!("rule-{name}"))
            .spawn(move || {
                let saida =
                    run_function(&module, &module_name, &data, &thread_limits, flag, deadline);
                let _ = output_tx.send(saida);
            });
        if created.is_err() {
            return Err(limit(format!(
                "could not start the thread for function `{name}`"
            )));
        }

        match output_rx.recv_timeout(deadline + DEADLINE_TOLERANCE) {
            Ok(FunctionOutput::Boolean(value)) => Ok(value),
            Ok(FunctionOutput::NotBoolean) => Err(invalid(format!(
                "function `{name}` returned something that is not `True`/`False`; a rule must decide yes or no"
            ))),
            Ok(FunctionOutput::Failure(motivo)) => {
                Err(invalid(format!("function `{name}` failed: {motivo}")))
            }
            Ok(FunctionOutput::Limit(motivo)) => Err(limit(motivo)),
            Err(mpsc::RecvTimeoutError::Timeout) => Err(limit(format!(
                "function `{name}` passed the {} ms deadline",
                deadline.as_millis()
            ))),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(invalid(format!(
                "function `{name}` finished without returning an answer"
            ))),
        }
    }
}

fn load_with_deadline(source: &str, limites: StarlarkLimits) -> Result<FrozenModule, RuleError> {
    let deadline = limites.deadline;
    let (sent, recepcao) = mpsc::channel();
    let source = source.to_owned();
    std::thread::Builder::new()
        .name("flow-load".to_owned())
        .spawn(move || {
            let _ = sent.send(load_module(&source, "flow", &limites));
        })
        .map_err(|error| limit(format!("could not start the load thread: {error}")))?;

    match recepcao.recv_timeout(deadline + DEADLINE_TOLERANCE) {
        Ok(Ok(module)) => Ok(module),
        Ok(Err(error)) => Err(classify_load(&error)),
        Err(mpsc::RecvTimeoutError::Timeout) => Err(limit(format!(
            "the script did not load within {} ms and the load was abandoned; huge constant calculation written directly in the script (for example `\"x\" * 1000000000` inside a `def`) is done at load time and cannot be interrupted",
            deadline.as_millis()
        ))),
        Err(mpsc::RecvTimeoutError::Disconnected) => Err(invalid(
            "the script load finished without answering".to_owned(),
        )),
    }
}

fn classify_load(error: &starlark::Error) -> RuleError {
    let text = first_line(&error.to_string());
    if is_limit(&text) || matches!(error.kind(), starlark::ErrorKind::StackOverflow(_)) {
        return limit(format!("the flow script passed the load limits: {text}"));
    }
    invalid(format!("the flow script did not load: {text}"))
}

fn is_limit(text: &str) -> bool {
    text.contains("Heap memory limit")
        || text.contains("ticks has been exceeded")
        || text.contains("Evaluation cancelled")
        || text.contains("call stack")
        || text.contains("Starlark call stack")
}

pub fn evaluate(rule: &Rule, data: &Data) -> Result<bool, RuleError> {
    RuleEvaluator::without_functions().evaluate(rule, data)
}

pub fn snapshot_from_json(text: &str) -> Result<Data, RuleError> {
    let raw: Json = serde_json::from_str(text)
        .map_err(|error| invalid(format!("the execution data is not JSON: {error}")))?;
    match raw {
        Json::Object(map) => Ok(map),
        _ => Err(invalid(
            "the execution data must be an object `{\"step\": {\"field\": value}}`".to_owned(),
        )),
    }
}

fn equal(value: Option<&Json>, literal: &str) -> bool {
    let Some(value) = value.filter(|v| !v.is_null()) else {
        return false;
    };
    if let Json::Bool(b) = value {
        return normalize_boolean(literal) == Some(*b);
    }
    match canonical_text(value) {
        Some(text) => text == literal.trim(),
        None => false,
    }
}

fn compare(
    value: Option<&Json>,
    literal: &str,
    field: &str,
    expected: std::cmp::Ordering,
) -> Result<bool, RuleError> {
    let limit = literal.trim().parse::<f64>().map_err(|_| {
        invalid(format!(
            "the rule compares `{field}` with `{literal}`, which is not a number"
        ))
    })?;
    if !limit.is_finite() {
        return Err(invalid(format!(
            "the rule compares `{field}` with `{literal}`, which is not a number"
        )));
    }
    let Some(value) = value.filter(|v| !v.is_null()) else {
        return Ok(false);
    };
    let Some(numero) = number_of(value) else {
        return Ok(false);
    };
    Ok(numero.partial_cmp(&limit) == Some(expected))
}

fn contains(value: Option<&Json>, excerpt: &str) -> bool {
    let Some(value) = value.filter(|v| !v.is_null()) else {
        return false;
    };
    let target = dobra(excerpt.trim());
    if let Json::Array(items) = value {
        return items
            .iter()
            .any(|item| canonical_text(item).is_some_and(|text| dobra(&text).contains(&target)));
    }
    canonical_text(value).is_some_and(|text| dobra(&text).contains(&target))
}

pub fn preenchido(value: Option<&Json>) -> bool {
    !empty(value)
}

fn empty(value: Option<&Json>) -> bool {
    match value {
        None | Some(Json::Null) => true,
        Some(Json::String(text)) => text.trim().is_empty(),
        Some(Json::Array(items)) => items.is_empty(),
        Some(_) => false,
    }
}

pub(crate) fn canonical_text(value: &Json) -> Option<String> {
    match value {
        Json::Null => None,
        Json::String(text) => Some(text.trim().to_owned()),
        Json::Bool(b) => Some(if *b { "sim" } else { "nao" }.to_owned()),
        Json::Number(numero) => Some(canonical_number(numero)),
        Json::Array(_) => None,
        Json::Object(map) => match map.get("name") {
            Some(Json::String(name)) => Some(name.trim().to_owned()),
            _ => Some(Json::Object(map.clone()).to_string()),
        },
    }
}

fn canonical_number(numero: &serde_json::Number) -> String {
    if let Some(integer) = numero.as_i64() {
        return integer.to_string();
    }
    let real = numero.as_f64().unwrap_or_default();
    if real == real.trunc() && real.abs() < 1e15 {
        return format!("{}", real as i64);
    }
    let text = format!("{real}");
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        text
    }
}

fn number_of(value: &Json) -> Option<f64> {
    match value {
        Json::Number(numero) => numero.as_f64(),
        Json::String(text) => text.trim().parse::<f64>().ok(),
        _ => None,
    }
}

fn normalize_boolean(literal: &str) -> Option<bool> {
    match literal.trim().to_lowercase().as_str() {
        "sim" | "true" | "1" => Some(true),
        "nao" | "não" | "false" | "0" => Some(false),
        _ => None,
    }
}

fn dobra(text: &str) -> String {
    text.chars()
        .flat_map(|c| {
            let base = match c {
                'á' | 'à' | 'â' | 'ã' | 'ä' | 'Á' | 'À' | 'Â' | 'Ã' | 'Ä' => 'a',
                'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => 'e',
                'í' | 'ì' | 'î' | 'ï' | 'Í' | 'Ì' | 'Î' | 'Ï' => 'i',
                'ó' | 'ò' | 'ô' | 'õ' | 'ö' | 'Ó' | 'Ò' | 'Ô' | 'Õ' | 'Ö' => 'o',
                'ú' | 'ù' | 'û' | 'ü' | 'Ú' | 'Ù' | 'Û' | 'Ü' => 'u',
                'ç' | 'Ç' => 'c',
                'ñ' | 'Ñ' => 'n',
                other => other,
            };
            base.to_lowercase()
        })
        .collect()
}

fn field_value<'a>(data: &'a Data, field: &str) -> Result<Option<&'a Json>, RuleError> {
    let (step, name) = field.split_once('.').ok_or_else(|| {
        invalid(format!(
            "the rule mentions `{field}`; the field must be written as `step.field`"
        ))
    })?;
    if step.trim().is_empty() || name.trim().is_empty() {
        return Err(invalid(format!(
            "the rule mentions `{field}`; the field must be written as `step.field`"
        )));
    }
    Ok(data
        .get(step)
        .and_then(|of_step| of_step.as_object())
        .and_then(|of_step| of_step.get(name)))
}

enum FunctionOutput {
    Boolean(bool),
    NotBoolean,
    Failure(String),
    Limit(String),
}

fn run_function(
    module: &FrozenModule,
    name: &str,
    data: &Data,
    limites: &RuleLimits,
    cancelled: Arc<AtomicBool>,
    deadline: Duration,
) -> FunctionOutput {
    let function = match module.get(name) {
        Ok(function) => function,
        Err(_) => {
            return FunctionOutput::Failure(format!(
                "there is no `def {name}(data)` in the flow script"
            ));
        }
    };
    let result = Module::with_temp_heap(|module| -> Result<Option<bool>, FunctionOutput> {
        let mut evaluator = starlark::eval::Evaluator::new(&module);
        evaluator
            .set_max_tick_count(limites.max_ticks)
            .map_err(|error| FunctionOutput::Failure(format!("invalid tick limit: {error}")))?;
        evaluator
            .set_max_heap_size(limites.max_heap_bytes)
            .map_err(|error| FunctionOutput::Failure(format!("invalid heap limit: {error}")))?;
        evaluator
            .set_max_callstack_size(limites.max_callstack)
            .map_err(|error| FunctionOutput::Failure(format!("invalid stack limit: {error}")))?;

        let start = Instant::now();
        let flag = Arc::clone(&cancelled);
        evaluator.set_check_cancelled(Box::new(move || {
            if flag.load(Ordering::Relaxed) {
                return true;
            }
            let elapsed = start.elapsed() > deadline;
            if elapsed {
                flag.store(true, Ordering::Relaxed);
            }
            elapsed
        }));

        let value = module.heap().access_owned_frozen_value(&function);
        let raw = Json::Object(data.clone());
        let argument = starlark_value(module.heap(), &raw, 0)?;
        let saida = evaluator
            .eval_function(value, &[argument], &[])
            .map_err(classify)?;
        Ok(saida.unpack_bool())
    });

    match result {
        Ok(Some(value)) => FunctionOutput::Boolean(value),
        Ok(None) => FunctionOutput::NotBoolean,
        Err(saida) => saida,
    }
}

fn classify(error: starlark::Error) -> FunctionOutput {
    let text = first_line(&error.to_string());
    if matches!(error.kind(), starlark::ErrorKind::StackOverflow(_)) {
        return FunctionOutput::Limit(format!(
            "passed the limit of {MAX_CALL_DEPTH} nested calls (recursion?)"
        ));
    }
    if is_limit(&text) {
        return FunctionOutput::Limit(text);
    }
    FunctionOutput::Failure(text)
}

fn starlark_value<'v>(
    heap: starlark::values::Heap<'v>,
    value: &Json,
    depth: usize,
) -> Result<StarValue<'v>, FunctionOutput> {
    if depth > MAX_NESTING {
        return Err(FunctionOutput::Failure(format!(
            "the execution data has more than {MAX_NESTING} nesting levels"
        )));
    }
    Ok(match value {
        Json::Null => StarValue::new_none(),
        Json::Bool(b) => heap.alloc(*b),
        Json::Number(numero) => match numero.as_i64() {
            Some(integer) => heap.alloc(integer),
            None => heap.alloc(numero.as_f64().unwrap_or_default()),
        },
        Json::String(text) => heap.alloc(text.as_str()),
        Json::Array(items) => {
            let mut values = Vec::with_capacity(items.len());
            for item in items {
                values.push(starlark_value(heap, item, depth + 1)?);
            }
            heap.alloc(AllocList(values))
        }
        Json::Object(map) => {
            let mut pairs = Vec::with_capacity(map.len());
            for (key, item) in map {
                pairs.push((
                    heap.alloc(key.as_str()),
                    starlark_value(heap, item, depth + 1)?,
                ));
            }
            heap.alloc(AllocDict(pairs))
        }
    })
}

fn invalid(motivo: String) -> RuleError {
    DomainError::InvalidRule { reason: motivo }
}

fn limit(motivo: String) -> RuleError {
    DomainError::RuleLimit { reason: motivo }
}

fn first_line(text: &str) -> String {
    text.lines().next().unwrap_or(text).trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(json: &str) -> Data {
        snapshot_from_json(json).expect("valid test data")
    }

    #[test]
    fn canonical_text_follows_the_documented_table() {
        assert_eq!(
            canonical_text(&Json::String("  oi  ".into())).as_deref(),
            Some("oi")
        );
        assert_eq!(canonical_text(&Json::Bool(true)).as_deref(), Some("sim"));
        assert_eq!(canonical_text(&Json::Bool(false)).as_deref(), Some("nao"));
        assert_eq!(
            canonical_text(&serde_json::json!(12)).as_deref(),
            Some("12")
        );
        assert_eq!(
            canonical_text(&serde_json::json!(12.5)).as_deref(),
            Some("12.5")
        );
        assert_eq!(
            canonical_text(&serde_json::json!(12.0)).as_deref(),
            Some("12")
        );
        assert_eq!(canonical_text(&Json::Null), None);
        assert_eq!(canonical_text(&serde_json::json!([1, 2])), None);
        assert_eq!(
            canonical_text(&serde_json::json!({"name": "foto.jpg", "kind": "image/jpeg"}))
                .as_deref(),
            Some("foto.jpg")
        );
    }

    #[test]
    fn fold_strips_accents_and_case() {
        assert_eq!(dobra("Não ÁBRe"), "nao abre");
        assert_eq!(dobra("Logística"), "logistica");
    }

    #[test]
    fn canonical_number_keeps_no_trailing_zero() {
        assert_eq!(
            canonical_number(&serde_json::json!(10).as_number().unwrap().clone()),
            "10"
        );
        assert_eq!(
            canonical_number(&serde_json::json!(10.50).as_number().unwrap().clone()),
            "10.5"
        );
    }

    #[test]
    fn field_outside_format_is_invalid_rule() {
        for field in ["periodo", ".periodo", "relato."] {
            let error = evaluate(
                &Rule::Empty {
                    field: field.into(),
                },
                &data("{}"),
            )
            .expect_err("field fora do formato `step.field` tem de ser recusado");
            assert_eq!(error.api_code(), "invalid_rule", "field {field}");
            assert!(error.to_string().contains("step.field"), "{field}: {error}");
        }
    }

    #[test]
    fn snapshot_from_json_rejects_non_object() {
        assert!(snapshot_from_json("[]").is_err());
        assert!(snapshot_from_json("nao é json").is_err());
        assert!(snapshot_from_json("{\"step\": {\"field\": \"x\"}}").is_ok());
    }
}
