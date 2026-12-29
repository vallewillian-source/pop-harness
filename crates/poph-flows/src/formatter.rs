use std::collections::BTreeMap;
use std::fmt;

use poph_types::ActionActor;
use starlark::syntax::ast::{Argument, AstLiteral, AstNoPayload, AstStmt, CallArgsP, Expr, Stmt};

use crate::compiler::{Limits, compile};
use crate::diagnostics::Diagnostic;
use crate::ir::{
    Action, Component, Decision, Destination, DocumentSource, DocumentValue, Effect, Field, Ir,
    Rule, Step, Trigger,
};
use crate::language::parse_ast;

pub const WIDTH: usize = 112;

const INDENT: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatFailure {
    pub diagnostics: Vec<Diagnostic>,
}

impl FormatFailure {
    pub fn code(&self) -> &'static str {
        "invalid_flow"
    }

    pub fn errors(&self) -> impl Iterator<Item = &Diagnostic> {
        self.diagnostics.iter().filter(|d| d.is_error())
    }
}

impl fmt::Display for FormatFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut errors = self.errors();
        match errors.next() {
            Some(first) => {
                f.write_str("- ")?;
                if let (Some(line), Some(column)) = (first.line, first.column) {
                    write!(f, "{line}:{column} ")?;
                }
                f.write_str(&first.message)
            }
            None => f.write_str("the script does not compile"),
        }
    }
}

impl std::error::Error for FormatFailure {}

pub fn format(source: &str) -> Result<String, FormatFailure> {
    format_with(source, &Limits::default())
}

pub fn format_with(source: &str, limits: &Limits) -> Result<String, FormatFailure> {
    let compiled = compile(source, limits);
    let Some(ir) = compiled.ir else {
        return Err(FormatFailure {
            diagnostics: compiled.diagnostics,
        });
    };
    Ok(assemble(&ir, &comments(source)))
}

pub fn print(ir: &Ir) -> String {
    assemble(ir, &BTreeMap::new())
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Flow,
    Function(String),
    Stage(String),
    Decision(String),
    Component(String),
}

fn assemble(ir: &Ir, comments: &BTreeMap<Key, Vec<String>>) -> String {
    let mut parts: Vec<String> =
        Vec::with_capacity(ir.steps.len() + ir.decisions.len() + ir.components.len() + 2);
    parts.push(block(Key::Flow, body(&flow_value(ir)), comments));
    for definition in &ir.defs {
        parts.push(block(
            Key::Function(definition.name.clone()),
            definition.source.clone(),
            comments,
        ));
    }
    for step in &ir.steps {
        parts.push(block(
            Key::Stage(step.id.clone()),
            body(&stage_value(step)),
            comments,
        ));
    }
    for decision in &ir.decisions {
        parts.push(block(
            Key::Decision(decision.id.clone()),
            body(&decision_value(decision)),
            comments,
        ));
    }
    for component in &ir.components {
        parts.push(block(
            Key::Component(component.id().to_owned()),
            body(&component_value(component)),
            comments,
        ));
    }
    let mut output = parts.join("\n\n");
    output.push('\n');
    output
}

fn block(key: Key, text: String, comments: &BTreeMap<Key, Vec<String>>) -> String {
    match comments.get(&key) {
        Some(lines) if !lines.is_empty() => format!("{}\n{text}", lines.join("\n")),
        _ => text,
    }
}

fn comments(source: &str) -> BTreeMap<Key, Vec<String>> {
    let mut map = BTreeMap::new();
    let Ok(module) = parse_ast(source, "flow.star") else {
        return map;
    };
    let Stmt::Statements(items) = &module.statement().node else {
        return map;
    };
    for item in items {
        let Some(key) = declaration_key(item) else {
            continue;
        };
        let start_byte = item.span.begin().get() as usize;
        let lines = comment_above(source, start_byte);
        if !lines.is_empty() {
            map.insert(key, lines);
        }
    }
    map
}

fn declaration_key(item: &AstStmt) -> Option<Key> {
    match &item.node {
        Stmt::Def(definition) => Some(Key::Function(definition.name.node.ident.clone())),
        Stmt::Expression(expr) => {
            let Expr::Call(target, args) = &expr.node else {
                return None;
            };
            let Expr::Identifier(name) = &target.node else {
                return None;
            };
            match name.node.ident.as_str() {
                "flow" => Some(Key::Flow),
                "step" => id_argument(args).map(Key::Stage),
                "decision" => id_argument(args).map(Key::Decision),
                "send_document" => id_argument(args).map(Key::Component),
                _ => None,
            }
        }
        _ => None,
    }
}

fn id_argument(args: &CallArgsP<AstNoPayload>) -> Option<String> {
    for argument in &args.args {
        if let Argument::Named(name, expr) = &argument.node
            && name.node == "id"
            && let Expr::Literal(AstLiteral::String(text)) = &expr.node
        {
            return Some(text.node.clone());
        }
    }
    None
}

fn comment_above(source: &str, start_byte: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut line_start = match source
        .get(..start_byte)
        .and_then(|before| before.rfind('\n'))
    {
        Some(newline) => newline + 1,
        None => 0,
    };
    while line_start > 0 {
        let previous_end = line_start - 1;
        let previous_start = match source
            .get(..previous_end)
            .and_then(|before| before.rfind('\n'))
        {
            Some(newline) => newline + 1,
            None => 0,
        };
        let Some(line) = source.get(previous_start..previous_end) else {
            break;
        };
        let trimmed = line.trim();
        if !trimmed.starts_with('#') {
            break;
        }
        lines.push(trimmed.to_owned());
        line_start = previous_start;
    }
    lines.reverse();
    lines
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Value {
    Literal(String),
    List(List),
    Call(Call),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct List {
    items: Vec<Value>,
    open: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Call {
    name: &'static str,
    args: Vec<CallArg>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CallArg {
    name: Option<&'static str>,
    value: Value,
}

fn call(name: &'static str, args: Vec<CallArg>) -> Value {
    Value::Call(Call { name, args })
}

fn positional(value: Value) -> CallArg {
    CallArg { name: None, value }
}

fn named(name: &'static str, value: Value) -> CallArg {
    CallArg {
        name: Some(name),
        value,
    }
}

fn literal(text: &str) -> Value {
    Value::Literal(quoted_text(text))
}

fn boolean(value: bool) -> Value {
    Value::Literal(if value { "True" } else { "False" }.to_owned())
}

fn list(items: Vec<Value>) -> Value {
    Value::List(List { items, open: false })
}

fn open_list(items: Vec<Value>) -> Value {
    Value::List(List { items, open: true })
}

fn text_list(items: &[String]) -> Value {
    list(items.iter().map(|item| literal(item)).collect())
}

fn quoted_text(text: &str) -> String {
    let mut output = String::with_capacity(text.len() + 2);
    output.push('"');
    for character in text.chars() {
        match character {
            '\\' => output.push_str("\\\\"),
            '"' => output.push_str("\\\""),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            other if other.is_control() => {
                output.push_str(&format!("\\u{:04x}", other as u32));
            }
            other => output.push(other),
        }
    }
    output.push('"');
    output
}

fn flow_value(ir: &Ir) -> Value {
    let mut args = vec![
        named("id", literal(&ir.flow.id)),
        named("name", literal(&ir.flow.name)),
    ];
    if let Some(description) = &ir.flow.description {
        args.push(named("description", literal(description)));
    }
    args.push(named("start", literal(&ir.start)));
    args.push(named("trigger", trigger_value(&ir.trigger)));
    call("flow", args)
}

fn trigger_value(trigger: &Trigger) -> Value {
    let mut args = vec![named("when", literal(&trigger.when))];
    if let Some(not_when) = &trigger.not_when {
        args.push(named("not_when", literal(not_when)));
    }
    if !trigger.examples.is_empty() {
        args.push(named("examples", text_list(&trigger.examples)));
    }
    call("trigger", args)
}

fn stage_value(step: &Step) -> Value {
    let mut args = vec![
        named("id", literal(&step.id)),
        named("name", literal(&step.name)),
    ];
    if let Some(instruction) = &step.instruction {
        args.push(named("instruction", literal(instruction)));
    }
    if step.action_actors != [ActionActor::Agent] {
        args.push(named(
            "actors",
            list(
                step.action_actors
                    .iter()
                    .map(|actor| literal(actor.as_text()))
                    .collect(),
            ),
        ));
    }
    if !step.fields.is_empty() {
        args.push(named(
            "fields",
            open_list(step.fields.iter().map(field_value).collect()),
        ));
    }
    if !step.on_enter.is_empty() {
        args.push(named(
            "on_enter",
            open_list(step.on_enter.iter().map(effect_value).collect()),
        ));
    }
    if !step.actions.is_empty() {
        args.push(named(
            "actions",
            open_list(step.actions.iter().map(action_value).collect()),
        ));
    }
    call("step", args)
}

fn field_value(field: &Field) -> Value {
    let mut args = vec![
        positional(literal(&field.id)),
        positional(literal(&field.label)),
        named("kind", literal(field.kind.as_text())),
    ];
    if !field.options.is_empty() {
        args.push(named("options", text_list(&field.options)));
    }
    if field.required {
        args.push(named("required", boolean(true)));
    }
    if let Some(help) = &field.help {
        args.push(named("help", literal(help)));
    }
    call("field", args)
}

fn action_value(action: &Action) -> Value {
    let mut args = vec![
        positional(literal(&action.id)),
        positional(literal(&action.label)),
    ];
    if !action.requires.is_empty() {
        args.push(named("requires", text_list(&action.requires)));
    }
    args.push(named("goes_to", destination_value(&action.goes_to)));
    if let Some(actor) = action.actor {
        args.push(named("actor", literal(actor.as_text())));
    }
    if !action.effects.is_empty() {
        args.push(named(
            "effects",
            list(action.effects.iter().map(effect_value).collect()),
        ));
    }
    call("action", args)
}

fn destination_value(destination: &Destination) -> Value {
    match destination {
        Destination::Step { id } | Destination::Decision { id } | Destination::Component { id } => {
            literal(id)
        }
        Destination::End {
            id,
            result,
            ends_service,
        } => end_value(id, result.as_deref(), *ends_service),
    }
}

fn end_value(id: &str, result: Option<&str>, ends_service: bool) -> Value {
    let mut args = vec![positional(literal(id))];
    if let Some(result) = result {
        args.push(named("result", literal(result)));
    }
    if ends_service {
        args.push(named("ends_service", boolean(ends_service)));
    }
    call("end", args)
}

fn component_value(component: &Component) -> Value {
    match component {
        Component::SendDocument {
            id,
            name,
            document,
            message,
            values,
            goes_to,
        } => {
            let mut args = vec![
                named("id", literal(id)),
                named("name", literal(name)),
                named("document", literal(document)),
            ];
            if let Some(message) = message {
                args.push(named("message", literal(message)));
            }
            if !values.is_empty() {
                args.push(named(
                    "values",
                    open_list(values.iter().map(document_value_value).collect()),
                ));
            }
            args.push(named("goes_to", destination_value(goes_to)));
            call("send_document", args)
        }
    }
}

fn document_value_value(value: &DocumentValue) -> Value {
    let mut args = vec![positional(literal(&value.field))];
    match &value.source {
        DocumentSource::Collected { path } => args.push(named("source", literal(path))),
        DocumentSource::CollectedEquals { path, value } => {
            args.push(named("source", literal(path)));
            args.push(named("equals", literal(value)));
        }
        DocumentSource::Fixed { value } => args.push(named("fixed", literal(value))),
        DocumentSource::FixedMark { value } => args.push(named("fixed", boolean(*value))),
        DocumentSource::Blank => args.push(named("blank", boolean(true))),
    }
    call("document_value", args)
}

fn decision_value(decision: &Decision) -> Value {
    call(
        "decision",
        vec![
            named("id", literal(&decision.id)),
            named("condition", rule_value(&decision.condition)),
            named("then", destination_value(&decision.then)),
            named("otherwise", destination_value(&decision.otherwise)),
        ],
    )
}

fn rule_value(rule: &Rule) -> Value {
    match rule {
        Rule::Equal { field, value } => two_texts("equal", field, value),
        Rule::Different { field, value } => two_texts("different", field, value),
        Rule::Greater { field, value } => two_texts("greater", field, value),
        Rule::Less { field, value } => two_texts("less", field, value),
        Rule::Contains { field, value } => two_texts("contains", field, value),
        Rule::Empty { field } => call("empty", vec![positional(literal(field))]),
        Rule::AllOf { args } => combiner("all_of", args),
        Rule::AnyOf { args } => combiner("any_of", args),
        Rule::Not { args } => combiner("not_", args),
        Rule::Function { name } => call("function", vec![positional(literal(name))]),
    }
}

fn two_texts(name: &'static str, field: &str, value: &str) -> Value {
    call(
        name,
        vec![positional(literal(field)), positional(literal(value))],
    )
}

fn combiner(name: &'static str, rules: &[Rule]) -> Value {
    call(
        name,
        rules
            .iter()
            .map(|rule| positional(rule_value(rule)))
            .collect(),
    )
}

fn effect_value(effect: &Effect) -> Value {
    match effect {
        Effect::MessageToCustomer { text } => {
            call("message_to_customer", vec![positional(literal(text))])
        }
        Effect::NotifyWhatsApp { to, message } => call(
            "notify_whatsapp",
            vec![named("to", literal(to)), named("message", literal(message))],
        ),
        Effect::Forward { department } => call("forward", vec![positional(literal(department))]),
        Effect::SyncCalendar {
            operation,
            start,
            end,
            title,
            location,
            executor,
        } => {
            let mut args = vec![positional(literal(operation))];
            for (name, value) in [
                ("start", start),
                ("end", end),
                ("title", title),
                ("location", location),
                ("executor", executor),
            ] {
                if let Some(value) = value {
                    args.push(named(name, literal(value)));
                }
            }
            call("sync_calendar", args)
        }
        Effect::SendDocument {
            component,
            document,
            message,
            ..
        } => {
            let mut args = vec![
                named("id", literal(component)),
                named("document", literal(document)),
            ];
            if let Some(message) = message {
                args.push(named("message", literal(message)));
            }
            call("send_document", args)
        }
    }
}

fn body(value: &Value) -> String {
    let mut output = String::new();
    write_open(value, 0, &mut output);
    output
}

fn write_open(value: &Value, indent: usize, output: &mut String) {
    let Value::Call(call) = value else {
        write_value(value, indent, indent, output);
        return;
    };
    if call.args.is_empty() {
        output.push_str(call.name);
        output.push_str("()");
        return;
    }
    output.push_str(call.name);
    output.push_str("(\n");
    let inner_indent = indent + INDENT;
    for argument in &call.args {
        output.push_str(&" ".repeat(inner_indent));
        write_argument(argument, inner_indent, output);
        output.push_str(",\n");
    }
    output.push_str(&" ".repeat(indent));
    output.push(')');
}

fn write_argument(argument: &CallArg, indent: usize, output: &mut String) {
    let line = argument_in_one_line(argument);
    if fits(&line, indent) && !always_open(&argument.value) {
        output.push_str(&line);
        return;
    }
    let prefix = match argument.name {
        Some(name) => {
            output.push_str(name);
            output.push_str(" = ");
            name.chars().count() + 3
        }
        None => 0,
    };
    write_value(&argument.value, indent, indent + prefix, output);
}

fn write_value(value: &Value, indent: usize, column: usize, output: &mut String) {
    let line = value_in_one_line(value);
    if fits(&line, column) && !always_open(value) {
        output.push_str(&line);
        return;
    }
    match value {
        Value::Literal(_) => output.push_str(&line),
        Value::List(list) => {
            if list.items.is_empty() {
                output.push_str("[]");
                return;
            }
            output.push_str("[\n");
            let inner_indent = indent + INDENT;
            for item in &list.items {
                output.push_str(&" ".repeat(inner_indent));
                write_value(item, inner_indent, inner_indent + 1, output);
                output.push_str(",\n");
            }
            output.push_str(&" ".repeat(indent));
            output.push(']');
        }
        Value::Call(_) => write_open(value, indent, output),
    }
}

fn value_in_one_line(value: &Value) -> String {
    match value {
        Value::Literal(text) => text.clone(),
        Value::List(list) => {
            let inside: Vec<String> = list.items.iter().map(value_in_one_line).collect();
            format!("[{}]", inside.join(", "))
        }
        Value::Call(call) => {
            let inside: Vec<String> = call.args.iter().map(argument_in_one_line).collect();
            format!("{}({})", call.name, inside.join(", "))
        }
    }
}

fn argument_in_one_line(argument: &CallArg) -> String {
    match argument.name {
        Some(name) => format!("{name} = {}", value_in_one_line(&argument.value)),
        None => value_in_one_line(&argument.value),
    }
}

fn always_open(value: &Value) -> bool {
    match value {
        Value::List(list) => list.open,
        Value::Call(call) => matches!(call.name, "all_of" | "any_of" | "not_"),
        Value::Literal(_) => false,
    }
}

fn fits(text: &str, column: usize) -> bool {
    column + text.chars().count() <= WIDTH
}

pub(crate) fn emit_flow(ir: &Ir) -> String {
    body(&flow_value(ir))
}

pub(crate) fn emit_trigger(trigger: &Trigger) -> String {
    body(&trigger_value(trigger))
}

pub(crate) fn emit_step(step: &Step) -> String {
    body(&stage_value(step))
}

pub(crate) fn emit_field(field: &Field) -> String {
    body(&field_value(field))
}

pub(crate) fn emit_action(action: &Action) -> String {
    body(&action_value(action))
}

pub(crate) fn emit_decision(decision: &Decision) -> String {
    body(&decision_value(decision))
}

pub(crate) fn emit_effect(effect: &Effect) -> String {
    body(&effect_value(effect))
}

pub(crate) fn emit_rule(rule: &Rule) -> String {
    body(&rule_value(rule))
}

pub(crate) fn emit_destination(destination: &Destination) -> String {
    body(&destination_value(destination))
}

pub(crate) fn emit_end(end: &crate::ir::End) -> String {
    body(&end_value(&end.id, end.result.as_deref(), end.ends_service))
}

pub(crate) fn emit_text(text: &str) -> String {
    quoted_text(text)
}

pub(crate) fn emit_text_list(items: &[String]) -> String {
    value_in_one_line(&text_list(items))
}

pub(crate) fn emit_actor_list(actors: &[ActionActor]) -> String {
    value_in_one_line(&list(
        actors
            .iter()
            .map(|actor| literal(actor.as_text()))
            .collect(),
    ))
}

pub(crate) fn emit_field_kind(kind: poph_types::FieldKind) -> String {
    quoted_text(kind.as_text())
}

pub(crate) fn emit_bool(value: bool) -> String {
    value_in_one_line(&boolean(value))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::End;
    use poph_types::FieldKind;

    #[test]
    fn quoted_text_escapes_what_the_dialect_understands() {
        assert_eq!(quoted_text("simple"), "\"simple\"");
        assert_eq!(quoted_text("with \"quotes\""), "\"with \\\"quotes\\\"\"");
        assert_eq!(
            quoted_text("backslash \\ inverted"),
            "\"backslash \\\\ inverted\""
        );
        assert_eq!(quoted_text("line\nnew\ttab"), "\"line\\nnew\\ttab\"");
        assert_eq!(quoted_text("accent 字"), "\"accent 字\"");
        assert_eq!(quoted_text("\u{1}"), "\"\\u0001\"");
    }

    #[test]
    fn width_counts_characters_not_bytes() {
        assert!(fits(&"字".repeat(WIDTH), 0));
        assert!(!fits(&"字".repeat(WIDTH + 1), 0));
        assert!(fits("abc", WIDTH - 3));
        assert!(!fits("abcd", WIDTH - 3));
    }

    #[test]
    fn comment_above_takes_only_the_attached_block() {
        let source = "# first\n# second\nflow(\n    id = \"x\",\n)\n";
        assert_eq!(
            comment_above(source, source.find("flow").unwrap()),
            vec!["# first".to_owned(), "# second".to_owned()]
        );
        let with_gap = "# loose\n\n# attached\nflow(\n)\n";
        assert_eq!(
            comment_above(with_gap, with_gap.find("flow").unwrap()),
            vec!["# attached".to_owned()]
        );
        assert!(comment_above("flow()\n", 0).is_empty());
    }

    #[test]
    fn declaration_key_reads_the_argument_id() {
        let source = "flow(id = \"x\")\nstep(id = \"passo\", name = \"P\")\ndecision(id = \"d\", condition = empty(\"a\"), then = \"passo\", otherwise = \"passo\")\ndef rule(data):\n    return True\n";
        let module = parse_ast(source, "flow.star").expect("parseia");
        let Stmt::Statements(items) = &module.statement().node else {
            panic!("the top is a list of declarations");
        };
        let keys: Vec<Key> = items.iter().filter_map(declaration_key).collect();
        assert_eq!(
            keys,
            vec![
                Key::Flow,
                Key::Stage("passo".to_owned()),
                Key::Decision("d".to_owned()),
                Key::Function("rule".to_owned()),
            ]
        );
    }

    #[test]
    fn field_booleans_and_numbers_come_out_in_script_form() {
        let field = Field {
            id: "idade".to_owned(),
            label: "Idade".to_owned(),
            kind: FieldKind::Number,
            required: false,
            options: Vec::new(),
            help: None,
        };
        assert_eq!(
            value_in_one_line(&field_value(&field)),
            "field(\"idade\", \"Idade\", kind = \"number\")"
        );
    }

    #[test]
    fn printed_def_is_the_source_the_ir_kept() {
        let ir = Ir {
            schema_version: crate::ir::SCHEMA_VERSION,
            flow: crate::ir::Flow {
                id: "with_def".to_owned(),
                name: "With def".to_owned(),
                description: None,
            },
            trigger: Trigger {
                when: "when".to_owned(),
                not_when: None,
                examples: Vec::new(),
            },
            start: "single".to_owned(),
            steps: vec![Step {
                id: "single".to_owned(),
                name: "Only".to_owned(),
                instruction: None,
                action_actors: vec![ActionActor::Agent],
                fields: Vec::new(),
                actions: vec![Action {
                    id: "proceed".to_owned(),
                    label: "Proceed".to_owned(),
                    requires: Vec::new(),
                    actor: None,
                    goes_to: Destination::End {
                        id: "end".to_owned(),
                        result: None,
                        ends_service: false,
                    },
                    effects: Vec::new(),
                }],
                on_enter: Vec::new(),
            }],
            decisions: Vec::new(),
            components: Vec::new(),
            ends: vec![End {
                id: "end".to_owned(),
                result: None,
                ends_service: false,
            }],
            defs: vec![crate::ir::Def {
                name: "rule".to_owned(),
                source: "def rule(data):\n    return True".to_owned(),
            }],
        };
        let text = print(&ir);
        assert!(
            text.contains("def rule(data):\n    return True"),
            "the def has to come out literal:\n{text}"
        );
        let def_position = text.find("def rule").expect("def printed");
        let stage_position = text.find("step(").expect("step printed");
        assert!(def_position < stage_position, "def after the step:\n{text}");
    }

    #[test]
    fn the_ir_end_list_prints_the_same() {
        let end = End {
            id: "gave_up".to_owned(),
            result: Some("Customer gave up".to_owned()),
            ends_service: true,
        };
        assert_eq!(
            value_in_one_line(&end_value(&end.id, end.result.as_deref(), end.ends_service)),
            "end(\"gave_up\", result = \"Customer gave up\", ends_service = True)"
        );
    }
}
