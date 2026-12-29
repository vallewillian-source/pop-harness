use std::collections::BTreeMap;

use serde::Serialize;
use starlark::codemap::{Pos, Span};
use starlark::syntax::AstModule;
use starlark::syntax::ast::{Argument, AstExpr, AstLiteral, AstNoPayload, CallArgsP, Expr, Stmt};

use crate::language::parse_ast;

const FLOW_ARGS: &[&str] = &["id", "name", "description", "start", "trigger"];
const TRIGGER_ARGS: &[&str] = &["when", "not_when", "examples"];
const STEP_ARGS: &[&str] = &[
    "id",
    "name",
    "instruction",
    "actors",
    "fields",
    "actions",
    "on_enter",
];
const FIELD_ARGS: &[&str] = &["id", "label", "kind", "required", "options", "help"];
const ACTION_ARGS: &[&str] = &["id", "label", "goes_to", "requires", "actor", "effects"];
const DECISION_ARGS: &[&str] = &["id", "condition", "then", "otherwise"];
const END_ARGS: &[&str] = &["id", "result", "ends_service"];
const COMPONENT_ARGS: &[&str] = &["id", "name", "document", "message", "values", "goes_to"];
const DOCUMENT_VALUE_ARGS: &[&str] = &["field", "source", "equals", "fixed", "blank"];
const SYNC_CALENDAR_ARGS: &[&str] = &["operation", "start", "end", "title", "location", "executor"];
const EFFECT_ARGS: &[&str] = &[
    "text",
    "to",
    "message",
    "department",
    "operation",
    "start",
    "end",
    "title",
    "location",
    "executor",
];
const RULE_TWO_ARGS: &[&str] = &["field", "value"];
const RULE_FIELD_ARG: &[&str] = &["field"];
const RULE_NAME_ARG: &[&str] = &["name"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SpanKind {
    Flow,
    Trigger,
    Step,
    Field,
    Action,
    Effect,
    Rule,
    Decision,
    Component,
    DocumentValue,
    Destination,
    End,
    Def,
    Text,
    Number,
    Bool,
    List,
    Value,
}

impl SpanKind {
    pub fn as_text(self) -> &'static str {
        match self {
            Self::Flow => "flow",
            Self::Trigger => "trigger",
            Self::Step => "step",
            Self::Field => "field",
            Self::Action => "action",
            Self::Effect => "effect",
            Self::Rule => "rule",
            Self::Decision => "decision",
            Self::Component => "component",
            Self::DocumentValue => "document_value",
            Self::Destination => "destination",
            Self::End => "end",
            Self::Def => "def",
            Self::Text => "text",
            Self::Number => "number",
            Self::Bool => "bool",
            Self::List => "list",
            Self::Value => "value",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SourceSpan {
    pub path: String,
    pub kind: SpanKind,
    pub start: u32,
    pub end: u32,
    pub line: u32,
    pub column: u32,
    pub end_line: u32,
    pub end_column: u32,
}

#[derive(Debug, Clone)]
pub(crate) struct SourceNode {
    pub path: String,
    pub kind: SpanKind,
    pub start: u32,
    pub end: u32,
}

#[derive(Debug, Clone)]
pub(crate) struct ListFrame {
    pub start: u32,
    pub end: u32,
    pub items: Vec<ListItem>,
}

#[derive(Debug, Clone)]
pub(crate) struct ListItem {
    pub start: u32,
    pub end: u32,
}

#[derive(Debug, Clone)]
pub(crate) struct CallFrame {
    pub start: u32,
    pub open: u32,
    pub close: u32,
    pub args: Vec<CallArgument>,
}

#[derive(Debug, Clone)]
pub(crate) struct CallArgument {
    pub name: String,
    pub start: u32,
    pub end: u32,
}

#[derive(Debug, Clone)]
pub(crate) struct StringRef {
    pub start: u32,
    pub end: u32,
    pub value: String,
}

#[derive(Debug, Clone)]
pub(crate) struct EndRef {
    pub call_start: u32,
    pub call_end: u32,
    pub id: String,
    pub id_start: u32,
    pub id_end: u32,
}

#[derive(Debug, Clone)]
pub(crate) struct RequireRef {
    pub step: usize,
    pub start: u32,
    pub end: u32,
    pub value: String,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct SpanIndex {
    pub nodes: BTreeMap<String, SourceNode>,
    pub lists: BTreeMap<String, ListFrame>,
    pub calls: BTreeMap<String, CallFrame>,
    pub destinations: Vec<StringRef>,
    pub ends: Vec<EndRef>,
    pub rule_fields: Vec<StringRef>,
    pub function_names: Vec<StringRef>,
    pub requires: Vec<RequireRef>,
    pub interpolations: Vec<StringRef>,
    pub strings: Vec<StringRef>,
    pub ends_order: Vec<String>,
    pub step_paths: Vec<String>,
    pub decision_paths: Vec<String>,
    pub component_paths: Vec<String>,
    pub document_sources: Vec<StringRef>,
    pub def_paths: Vec<String>,
}

impl SpanIndex {
    pub(crate) fn node(&self, path: &str) -> Option<&SourceNode> {
        self.nodes.get(path)
    }

    pub(crate) fn list(&self, path: &str) -> Option<&ListFrame> {
        self.lists.get(path)
    }

    pub(crate) fn call(&self, path: &str) -> Option<&CallFrame> {
        self.calls.get(path)
    }

    pub(crate) fn end_refs<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a EndRef> + 'a {
        self.ends.iter().filter(move |reference| reference.id == id)
    }

    pub(crate) fn innermost(&self, offset: u32) -> Option<&SourceNode> {
        self.nodes
            .values()
            .filter(|node| node.start <= offset && offset < node.end)
            .min_by_key(|node| (node.end - node.start, std::cmp::Reverse(node.start)))
    }

    pub(crate) fn spans(&self, source: &str) -> Vec<SourceSpan> {
        let starts = line_starts(source);
        let mut spans: Vec<SourceSpan> = self
            .nodes
            .values()
            .map(|node| {
                let (line, column) = position(&starts, source, node.start);
                let (end_line, end_column) = position(&starts, source, node.end);
                SourceSpan {
                    path: node.path.clone(),
                    kind: node.kind,
                    start: node.start,
                    end: node.end,
                    line,
                    column,
                    end_line,
                    end_column,
                }
            })
            .collect();
        spans.sort_by(|left, right| {
            (left.start, left.end, left.path.as_str()).cmp(&(
                right.start,
                right.end,
                right.path.as_str(),
            ))
        });
        spans
    }
}

pub(crate) fn index(source: &str) -> Option<SpanIndex> {
    let module = parse_ast(source, "flow.star").ok()?;
    let mut walker = Walker {
        module: &module,
        source,
        index: SpanIndex::default(),
    };
    walker.walk();
    Some(walker.index)
}

struct Walker<'a> {
    module: &'a AstModule,
    source: &'a str,
    index: SpanIndex,
}

impl<'a> Walker<'a> {
    fn walk(&mut self) {
        let statement = self.module.statement();
        let items: Vec<&starlark::syntax::ast::AstStmt> = match &statement.node {
            Stmt::Statements(items) => items.iter().collect(),
            _ => vec![statement],
        };
        let mut step = 0usize;
        let mut decision = 0usize;
        let mut component = 0usize;
        let mut def = 0usize;
        let mut step_ends: Vec<EndRef> = Vec::new();
        let mut decision_ends: Vec<EndRef> = Vec::new();
        let mut component_ends: Vec<EndRef> = Vec::new();
        for item in items {
            match &item.node {
                Stmt::Def(definition) => {
                    let path = format!("defs[{def}]");
                    self.node(&path, SpanKind::Def, item.span);
                    self.node(
                        &format!("{path}.name"),
                        SpanKind::Text,
                        definition.name.span,
                    );
                    self.index.strings.push(StringRef {
                        start: definition.name.span.begin().get(),
                        end: definition.name.span.end().get(),
                        value: definition.name.node.ident.clone(),
                    });
                    self.index.def_paths.push(path);
                    def += 1;
                }
                Stmt::Expression(expression) => {
                    let Expr::Call(target, args) = &expression.node else {
                        continue;
                    };
                    let Expr::Identifier(name) = &target.node else {
                        continue;
                    };
                    match name.node.ident.as_str() {
                        "flow" => self.flow(args, expression.span),
                        "step" => {
                            let path = format!("steps[{step}]");
                            self.step(args, expression.span, &path, &mut step_ends);
                            self.index.step_paths.push(path);
                            step += 1;
                        }
                        "decision" => {
                            let path = format!("decisions[{decision}]");
                            self.decision(args, expression.span, &path, &mut decision_ends);
                            self.index.decision_paths.push(path);
                            decision += 1;
                        }
                        "send_document" => {
                            let path = match call_id(args) {
                                Some(id) => format!("components[{id}]"),
                                None => format!("components[{component}]"),
                            };
                            self.component(args, expression.span, &path, &mut component_ends);
                            self.index.component_paths.push(path);
                            component += 1;
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        let mut ordered: Vec<EndRef> = step_ends;
        ordered.extend(decision_ends);
        ordered.extend(component_ends);
        let mut seen: Vec<String> = Vec::new();
        for reference in ordered {
            if !seen.contains(&reference.id) {
                seen.push(reference.id.clone());
                let end_index = self.index.ends_order.len();
                self.node(
                    &format!("ends[{end_index}]"),
                    SpanKind::End,
                    span_of(reference.call_start, reference.call_end),
                );
                self.index.ends_order.push(reference.id.clone());
            }
            self.index.ends.push(reference);
        }
    }

    fn flow(&mut self, args: &'a CallArgsP<AstNoPayload>, span: Span) {
        let items = arguments(args, FLOW_ARGS);
        self.call("flow", span, &items);
        self.node("flow", SpanKind::Flow, span);
        for (name, expr, _) in &items {
            let path = format!("flow.{name}");
            match name.as_str() {
                "trigger" => self.trigger(expr, "trigger"),
                _ => {
                    self.value(&path, expr);
                    self.string_at(expr);
                }
            }
        }
    }

    fn trigger(&mut self, expr: &'a AstExpr, path: &str) {
        let Expr::Call(target, args) = &expr.node else {
            self.value(path, expr);
            return;
        };
        let Expr::Identifier(name) = &target.node else {
            self.value(path, expr);
            return;
        };
        if name.node.ident != "trigger" {
            self.value(path, expr);
            return;
        }
        let items = arguments(args, TRIGGER_ARGS);
        self.call(path, expr.span, &items);
        self.node(path, SpanKind::Trigger, expr.span);
        for (name, value, _) in &items {
            let child = format!("{path}.{name}");
            match name.as_str() {
                "examples" => self.text_list(value, &child),
                _ => {
                    self.value(&child, value);
                    self.string_at(value);
                }
            }
        }
    }

    fn step(
        &mut self,
        args: &'a CallArgsP<AstNoPayload>,
        span: Span,
        path: &str,
        ends: &mut Vec<EndRef>,
    ) {
        let items = arguments(args, STEP_ARGS);
        self.call(path, span, &items);
        self.node(path, SpanKind::Step, span);
        for (name, expr, _) in &items {
            let child = format!("{path}.{name}");
            match name.as_str() {
                "actors" => self.text_list(expr, &child),
                "fields" => self.fields(expr, &child),
                "actions" => self.actions(expr, &child, ends),
                "on_enter" => self.effects(expr, &child),
                _ => {
                    self.value(&child, expr);
                    self.string_at(expr);
                }
            }
        }
    }

    fn fields(&mut self, expr: &'a AstExpr, path: &str) {
        let Some(items) = self.list_items(path, expr) else {
            self.value(path, expr);
            return;
        };
        for (index, item) in items.iter().enumerate() {
            let field_path = format!("{path}[{index}]");
            let Expr::Call(target, args) = &item.node else {
                continue;
            };
            let Expr::Identifier(name) = &target.node else {
                continue;
            };
            if name.node.ident != "field" {
                continue;
            }
            let args = arguments(args, FIELD_ARGS);
            self.call(&field_path, item.span, &args);
            self.node(&field_path, SpanKind::Field, item.span);
            for (name, value, _) in &args {
                let child = format!("{field_path}.{name}");
                match name.as_str() {
                    "options" => self.text_list(value, &child),
                    _ => {
                        self.value(&child, value);
                        self.string_at(value);
                    }
                }
            }
        }
    }

    fn actions(&mut self, expr: &'a AstExpr, path: &str, ends: &mut Vec<EndRef>) {
        let Some(items) = self.list_items(path, expr) else {
            self.value(path, expr);
            return;
        };
        for (index, item) in items.iter().enumerate() {
            let action_path = format!("{path}[{index}]");
            let Expr::Call(target, args) = &item.node else {
                continue;
            };
            let Expr::Identifier(name) = &target.node else {
                continue;
            };
            if name.node.ident != "action" {
                continue;
            }
            let args = arguments(args, ACTION_ARGS);
            self.call(&action_path, item.span, &args);
            self.node(&action_path, SpanKind::Action, item.span);
            for (name, value, _) in &args {
                let child = format!("{action_path}.{name}");
                match name.as_str() {
                    "requires" => self.requires(value, &child),
                    "goes_to" => self.destination(value, &child, ends),
                    "effects" => self.effects(value, &child),
                    _ => {
                        self.value(&child, value);
                        self.string_at(value);
                    }
                }
            }
        }
    }

    fn effects(&mut self, expr: &'a AstExpr, path: &str) {
        let Some(items) = self.list_items(path, expr) else {
            self.value(path, expr);
            return;
        };
        for (index, item) in items.iter().enumerate() {
            self.effect(item, &format!("{path}[{index}]"));
        }
    }

    fn effect(&mut self, expr: &'a AstExpr, path: &str) {
        let Expr::Call(target, args) = &expr.node else {
            self.value(path, expr);
            return;
        };
        let Expr::Identifier(name) = &target.node else {
            self.value(path, expr);
            return;
        };
        let canonical: &[&str] = match name.node.ident.as_str() {
            "message_to_customer" => &["text"],
            "notify_whatsapp" => &["to", "message"],
            "forward" => &["department"],
            "sync_calendar" => SYNC_CALENDAR_ARGS,
            _ => EFFECT_ARGS,
        };
        let items = arguments(args, canonical);
        self.call(path, expr.span, &items);
        self.node(path, SpanKind::Effect, expr.span);
        for (name, value, _) in &items {
            let child = format!("{path}.{name}");
            self.value(&child, value);
            let text = self.string_at(value);
            let interpolated = matches!(name.as_str(), "text" | "message")
                || matches!(
                    name.as_str(),
                    "start" | "end" | "title" | "location" | "executor"
                );
            if interpolated && let Some(text) = text {
                self.index.interpolations.push(StringRef {
                    start: value.span.begin().get(),
                    end: value.span.end().get(),
                    value: text,
                });
            }
        }
    }

    fn decision(
        &mut self,
        args: &'a CallArgsP<AstNoPayload>,
        span: Span,
        path: &str,
        ends: &mut Vec<EndRef>,
    ) {
        let items = arguments(args, DECISION_ARGS);
        self.call(path, span, &items);
        self.node(path, SpanKind::Decision, span);
        for (name, expr, _) in &items {
            let child = format!("{path}.{name}");
            match name.as_str() {
                "condition" => self.rule(expr, &child),
                "then" | "otherwise" => self.destination(expr, &child, ends),
                _ => {
                    self.value(&child, expr);
                    self.string_at(expr);
                }
            }
        }
    }

    fn component(
        &mut self,
        args: &'a CallArgsP<AstNoPayload>,
        span: Span,
        path: &str,
        ends: &mut Vec<EndRef>,
    ) {
        let items = arguments(args, COMPONENT_ARGS);
        self.call(path, span, &items);
        self.node(path, SpanKind::Component, span);
        for (name, expr, _) in &items {
            let child = format!("{path}.{name}");
            match name.as_str() {
                "values" => self.document_values(expr, &child),
                "goes_to" => self.destination(expr, &child, ends),
                _ => {
                    self.value(&child, expr);
                    self.string_at(expr);
                }
            }
        }
    }

    fn document_values(&mut self, expr: &'a AstExpr, path: &str) {
        let Some(items) = self.list_items(path, expr) else {
            self.value(path, expr);
            return;
        };
        for (index, item) in items.iter().enumerate() {
            let value_path = format!("{path}[{index}]");
            let Expr::Call(target, args) = &item.node else {
                continue;
            };
            let Expr::Identifier(name) = &target.node else {
                continue;
            };
            if name.node.ident != "document_value" {
                continue;
            }
            let items = arguments(args, DOCUMENT_VALUE_ARGS);
            self.call(&value_path, item.span, &items);
            self.node(&value_path, SpanKind::DocumentValue, item.span);
            for (name, value, _) in &items {
                let child = format!("{value_path}.{name}");
                self.value(&child, value);
                match name.as_str() {
                    "source" => {
                        if let Some(text) = self.string_at(value) {
                            self.index.document_sources.push(StringRef {
                                start: value.span.begin().get(),
                                end: value.span.end().get(),
                                value: text,
                            });
                        }
                        self.value(&format!("{value_path}.source.path"), value);
                    }
                    "equals" | "fixed" => {
                        self.string_at(value);
                        self.value(&format!("{value_path}.source.value"), value);
                    }
                    _ => {
                        self.string_at(value);
                    }
                }
            }
        }
    }

    fn rule(&mut self, expr: &'a AstExpr, path: &str) {
        let Expr::Call(target, args) = &expr.node else {
            self.value(path, expr);
            return;
        };
        let Expr::Identifier(name) = &target.node else {
            self.value(path, expr);
            return;
        };
        let canonical: &[&str] = match name.node.ident.as_str() {
            "equal" | "different" | "greater" | "less" | "contains" => RULE_TWO_ARGS,
            "empty" => RULE_FIELD_ARG,
            "function" => RULE_NAME_ARG,
            _ => &[],
        };
        let items = arguments(args, canonical);
        self.node(path, SpanKind::Rule, expr.span);
        if matches!(name.node.ident.as_str(), "all_of" | "any_of" | "not_") {
            for (index, (_, value, _)) in items.iter().enumerate() {
                self.rule(value, &format!("{path}.args[{index}]"));
            }
            return;
        }
        for (name, value, _) in &items {
            let child = format!("{path}.{name}");
            self.value(&child, value);
            match name.as_str() {
                "field" => {
                    if let Some(text) = self.string_at(value) {
                        self.index.rule_fields.push(StringRef {
                            start: value.span.begin().get(),
                            end: value.span.end().get(),
                            value: text,
                        });
                    }
                }
                "name" => {
                    if let Some(text) = self.string_at(value) {
                        self.index.function_names.push(StringRef {
                            start: value.span.begin().get(),
                            end: value.span.end().get(),
                            value: text,
                        });
                    }
                }
                _ => {
                    self.string_at(value);
                }
            }
        }
    }

    fn destination(&mut self, expr: &'a AstExpr, path: &str, ends: &mut Vec<EndRef>) {
        if let Some(text) = string_value(expr) {
            self.node(path, SpanKind::Destination, expr.span);
            self.index.destinations.push(StringRef {
                start: expr.span.begin().get(),
                end: expr.span.end().get(),
                value: text.clone(),
            });
            self.index.strings.push(StringRef {
                start: expr.span.begin().get(),
                end: expr.span.end().get(),
                value: text,
            });
            return;
        }
        let Expr::Call(target, args) = &expr.node else {
            self.value(path, expr);
            return;
        };
        let Expr::Identifier(name) = &target.node else {
            self.value(path, expr);
            return;
        };
        if name.node.ident != "end" {
            self.value(path, expr);
            return;
        }
        let items = arguments(args, END_ARGS);
        self.call(path, expr.span, &items);
        self.node(path, SpanKind::End, expr.span);
        let mut reference = EndRef {
            call_start: expr.span.begin().get(),
            call_end: expr.span.end().get(),
            id: String::new(),
            id_start: 0,
            id_end: 0,
        };
        for (name, value, _) in &items {
            let child = format!("{path}.{name}");
            self.value(&child, value);
            match name.as_str() {
                "id" => {
                    if let Some(text) = self.string_at(value) {
                        reference.id = text;
                        reference.id_start = value.span.begin().get();
                        reference.id_end = value.span.end().get();
                    }
                }
                _ => {
                    self.string_at(value);
                }
            }
        }
        ends.push(reference);
    }

    fn requires(&mut self, expr: &'a AstExpr, path: &str) {
        let Some(items) = self.list_items(path, expr) else {
            self.value(path, expr);
            return;
        };
        for (index, item) in items.iter().enumerate() {
            let child = format!("{path}[{index}]");
            self.value(&child, item);
            if let Some(text) = self.string_at(item) {
                let step = path
                    .strip_prefix("steps[")
                    .and_then(|rest| rest.split(']').next())
                    .and_then(|index| index.parse::<usize>().ok())
                    .unwrap_or(0);
                self.index.requires.push(RequireRef {
                    step,
                    start: item.span.begin().get(),
                    end: item.span.end().get(),
                    value: text,
                });
            }
        }
    }

    fn text_list(&mut self, expr: &'a AstExpr, path: &str) {
        let Some(items) = self.list_items(path, expr) else {
            self.value(path, expr);
            return;
        };
        for (index, item) in items.iter().enumerate() {
            let child = format!("{path}[{index}]");
            self.value(&child, item);
            self.string_at(item);
        }
    }

    fn list_items(&mut self, path: &str, expr: &'a AstExpr) -> Option<Vec<&'a AstExpr>> {
        let Expr::List(items) = &expr.node else {
            return None;
        };
        let mut frame = ListFrame {
            start: expr.span.begin().get(),
            end: expr.span.end().get(),
            items: Vec::with_capacity(items.len()),
        };
        for item in items {
            frame.items.push(ListItem {
                start: item.span.begin().get(),
                end: item.span.end().get(),
            });
        }
        self.node(path, SpanKind::List, expr.span);
        self.index.lists.insert(path.to_owned(), frame);
        Some(items.iter().collect())
    }

    fn value(&mut self, path: &str, expr: &'a AstExpr) {
        let kind = match &expr.node {
            Expr::Literal(AstLiteral::String(_)) => SpanKind::Text,
            Expr::Literal(AstLiteral::Int(_)) | Expr::Literal(AstLiteral::Float(_)) => {
                SpanKind::Number
            }
            Expr::Identifier(_) => SpanKind::Bool,
            Expr::List(_) => SpanKind::List,
            _ => SpanKind::Value,
        };
        self.node(path, kind, expr.span);
    }

    fn string_at(&mut self, expr: &'a AstExpr) -> Option<String> {
        let text = string_value(expr)?;
        self.index.strings.push(StringRef {
            start: expr.span.begin().get(),
            end: expr.span.end().get(),
            value: text.clone(),
        });
        Some(text)
    }

    fn node(&mut self, path: &str, kind: SpanKind, span: Span) {
        self.index.nodes.insert(
            path.to_owned(),
            SourceNode {
                path: path.to_owned(),
                kind,
                start: span.begin().get(),
                end: span.end().get(),
            },
        );
    }

    fn call(&mut self, path: &str, span: Span, items: &[(String, &'a AstExpr, Span)]) {
        let begin = span.begin().get() as usize;
        let end = span.end().get() as usize;
        let open = self
            .source
            .get(begin..end)
            .and_then(|text| text.find('('))
            .map(|offset| (begin + offset + 1) as u32)
            .unwrap_or(span.begin().get());
        let close = self
            .source
            .get(begin..end)
            .and_then(|text| text.rfind(')'))
            .map(|offset| (begin + offset) as u32)
            .unwrap_or(span.end().get());
        let mut frame = CallFrame {
            start: span.begin().get(),
            open,
            close,
            args: Vec::with_capacity(items.len()),
        };
        for (name, _, argument_span) in items {
            frame.args.push(CallArgument {
                name: name.clone(),
                start: argument_span.begin().get(),
                end: argument_span.end().get(),
            });
        }
        self.index.calls.insert(path.to_owned(), frame);
    }
}

fn call_id(args: &CallArgsP<AstNoPayload>) -> Option<String> {
    for argument in &args.args {
        if let Argument::Named(name, expr) = &argument.node
            && name.node == "id"
        {
            return string_value(expr);
        }
    }
    None
}

fn arguments<'a>(
    args: &'a CallArgsP<AstNoPayload>,
    canonical: &[&str],
) -> Vec<(String, &'a AstExpr, Span)> {
    let mut output: Vec<(String, &'a AstExpr, Span)> = Vec::new();
    let mut positional = 0usize;
    for argument in &args.args {
        match &argument.node {
            Argument::Positional(expr) => {
                let name = canonical
                    .get(positional)
                    .copied()
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("arg{positional}"));
                positional += 1;
                output.push((name, expr, argument.span));
            }
            Argument::Named(name, expr) => {
                output.push((name.node.clone(), expr, argument.span));
            }
            Argument::Args(_) | Argument::KwArgs(_) => {}
        }
    }
    output
}

fn string_value(expr: &AstExpr) -> Option<String> {
    match &expr.node {
        Expr::Literal(AstLiteral::String(text)) => Some(text.node.clone()),
        _ => None,
    }
}

fn span_of(start: u32, end: u32) -> Span {
    Span::new(Pos::new(start), Pos::new(end))
}

pub(crate) fn line_starts(source: &str) -> Vec<usize> {
    let mut starts = vec![0];
    for (index, byte) in source.bytes().enumerate() {
        if byte == b'\n' {
            starts.push(index + 1);
        }
    }
    starts
}

pub(crate) fn position(starts: &[usize], source: &str, offset: u32) -> (u32, u32) {
    let offset = offset as usize;
    let index = starts.partition_point(|start| *start <= offset);
    let line_index = index.saturating_sub(1);
    let line_start = starts.get(line_index).copied().unwrap_or(0);
    let text = source.get(line_start..offset).unwrap_or("");
    (line_index as u32 + 1, text.chars().count() as u32 + 1)
}

pub(crate) fn offset_of(starts: &[usize], source: &str, line: u32, column: u32) -> Option<usize> {
    let index = (line as usize).checked_sub(1)?;
    let start = *starts.get(index)?;
    let end = starts.get(index + 1).copied().unwrap_or(source.len());
    let text = source.get(start..end)?;
    if column <= 1 {
        return Some(start);
    }
    let mut offset = start;
    let mut current = 1u32;
    for character in text.chars() {
        if current == column {
            return Some(offset);
        }
        offset += character.len_utf8();
        current += 1;
    }
    (current == column).then_some(offset)
}

pub(crate) fn line_indent(source: &str, offset: usize) -> String {
    let line_start = source
        .get(..offset)
        .and_then(|before| before.rfind('\n'))
        .map(|newline| newline + 1)
        .unwrap_or(0);
    source
        .get(line_start..offset)
        .filter(|prefix| {
            prefix
                .chars()
                .all(|character| character == ' ' || character == '\t')
        })
        .unwrap_or("")
        .to_owned()
}

pub(crate) fn attached_start(source: &str, offset: usize) -> usize {
    let mut start = source
        .get(..offset)
        .and_then(|before| before.rfind('\n'))
        .map(|newline| newline + 1)
        .unwrap_or(0);
    while start > 0 {
        let previous_end = start - 1;
        let previous_start = source
            .get(..previous_end)
            .and_then(|before| before.rfind('\n'))
            .map(|newline| newline + 1)
            .unwrap_or(0);
        let line = source.get(previous_start..previous_end).unwrap_or("");
        if !line.trim_start().starts_with('#') {
            break;
        }
        start = previous_start;
    }
    start
}

#[derive(Debug, Clone)]
pub(crate) struct Patch {
    pub start: u32,
    pub end: u32,
    pub text: String,
}

impl Patch {
    pub fn replace(start: u32, end: u32, text: impl Into<String>) -> Self {
        Self {
            start,
            end,
            text: text.into(),
        }
    }

    pub fn insert(at: u32, text: impl Into<String>) -> Self {
        Self {
            start: at,
            end: at,
            text: text.into(),
        }
    }
}

pub(crate) fn apply_patches(source: &str, patches: &[Patch]) -> Result<String, String> {
    let mut ordered = patches.to_vec();
    ordered.sort_by_key(|patch| (patch.start, patch.end));
    let mut covered_until: Option<u32> = None;
    for patch in &ordered {
        if patch.start > patch.end {
            return Err("a source patch ends before it starts".to_owned());
        }
        if patch.end as usize > source.len() {
            return Err("a source patch points past the end of the source".to_owned());
        }
        if !source.is_char_boundary(patch.start as usize)
            || !source.is_char_boundary(patch.end as usize)
        {
            return Err("a source patch splits a character".to_owned());
        }
        if let Some(end) = covered_until
            && patch.start < end
        {
            return Err("two edits touch the same source span".to_owned());
        }
        if patch.start < patch.end {
            covered_until = Some(patch.end);
        }
    }
    let mut output = String::with_capacity(source.len());
    let mut cursor = 0usize;
    let mut index = 0usize;
    while index < ordered.len() {
        let patch = &ordered[index];
        if patch.start < cursor as u32 {
            return Err("two edits touch the same source span".to_owned());
        }
        if patch.start as usize > cursor {
            output.push_str(&source[cursor..patch.start as usize]);
            cursor = patch.start as usize;
        }
        if patch.start == patch.end {
            let mut text = patch.text.clone();
            let mut next = index + 1;
            while next < ordered.len()
                && ordered[next].start == patch.start
                && ordered[next].start == ordered[next].end
            {
                text.push_str(&ordered[next].text);
                next += 1;
            }
            output.push_str(&text);
            index = next;
            continue;
        }
        output.push_str(&patch.text);
        cursor = patch.end as usize;
        index += 1;
    }
    if cursor < source.len() {
        output.push_str(&source[cursor..]);
    }
    Ok(output)
}

pub(crate) fn reindent(text: &str, prefix: &str) -> String {
    let mut output = String::with_capacity(text.len());
    for (index, line) in text.split('\n').enumerate() {
        if index > 0 {
            output.push('\n');
            if !line.is_empty() {
                output.push_str(prefix);
            }
        }
        output.push_str(line);
    }
    output
}
