use poph_types::ActionActor;

use crate::formatter;
use crate::ir::{
    Action, Component, Decision, Def, Destination, DocumentSource, DocumentValue, Effect, End,
    Field, Ir, Rule, Step, Trigger,
};

pub(crate) fn document(ir: &Ir) -> String {
    formatter::print(ir)
}

pub(crate) fn flow(flow: &Ir) -> String {
    formatter::emit_flow(flow)
}

pub(crate) fn trigger(trigger: &Trigger) -> String {
    formatter::emit_trigger(trigger)
}

pub(crate) fn step(step: &Step) -> String {
    formatter::emit_step(step)
}

pub(crate) fn field(field: &Field) -> String {
    formatter::emit_field(field)
}

pub(crate) fn action(action: &Action) -> String {
    formatter::emit_action(action)
}

pub(crate) fn decision(decision: &Decision) -> String {
    formatter::emit_decision(decision)
}

pub(crate) fn effect(effect: &Effect) -> String {
    formatter::emit_effect(effect)
}

pub(crate) fn rule(rule: &Rule) -> String {
    formatter::emit_rule(rule)
}

pub(crate) fn destination(destination: &Destination) -> String {
    formatter::emit_destination(destination)
}

pub(crate) fn end(end: &End) -> String {
    formatter::emit_end(end)
}

pub(crate) fn text(text: &str) -> String {
    formatter::emit_text(text)
}

pub(crate) fn text_list(items: &[String]) -> String {
    formatter::emit_text_list(items)
}

pub(crate) fn actors(actors: &[ActionActor]) -> String {
    formatter::emit_actor_list(actors)
}

pub(crate) fn field_kind(kind: poph_types::FieldKind) -> String {
    formatter::emit_field_kind(kind)
}

pub(crate) fn boolean(value: bool) -> String {
    formatter::emit_bool(value)
}

pub(crate) fn component(component: &Component) -> String {
    match component {
        Component::SendDocument {
            id,
            name,
            document,
            message,
            values,
            goes_to,
        } => {
            let mut text = String::from("send_document(\n");
            text.push_str(&format!("    id = {},\n", text_literal(id)));
            text.push_str(&format!("    name = {},\n", text_literal(name)));
            text.push_str(&format!("    document = {},\n", text_literal(document)));
            if let Some(message) = message {
                text.push_str(&format!("    message = {},\n", text_literal(message)));
            }
            if !values.is_empty() {
                text.push_str("    values = [\n");
                for value in values {
                    text.push_str("        ");
                    text.push_str(&document_value(value));
                    text.push_str(",\n");
                }
                text.push_str("    ],\n");
            }
            text.push_str(&format!("    goes_to = {},\n", destination(goes_to)));
            text.push(')');
            text
        }
    }
}

pub(crate) fn document_value(value: &DocumentValue) -> String {
    let mut text = format!("document_value({}", text_literal(&value.field));
    match &value.source {
        DocumentSource::Collected { path } => {
            text.push_str(&format!(", source = {}", text_literal(path)));
        }
        DocumentSource::CollectedEquals { path, value } => {
            text.push_str(&format!(", source = {}", text_literal(path)));
            text.push_str(&format!(", equals = {}", text_literal(value)));
        }
        DocumentSource::Fixed { value } => {
            text.push_str(&format!(", fixed = {}", text_literal(value)));
        }
        DocumentSource::FixedMark { value } => {
            text.push_str(&format!(", fixed = {}", boolean(*value)));
        }
        DocumentSource::Blank => {
            text.push_str(&format!(", blank = {}", boolean(true)));
        }
    }
    text.push(')');
    text
}

fn text_literal(text: &str) -> String {
    formatter::emit_text(text)
}

pub(crate) fn def_source(definition: &Def) -> String {
    definition.source.trim_end().to_owned()
}
