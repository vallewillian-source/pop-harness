use poph_types::ActionActor;

use crate::formatter;
use crate::ir::{Action, Decision, Def, Destination, Effect, End, Field, Ir, Rule, Step, Trigger};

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

pub(crate) fn def_source(definition: &Def) -> String {
    definition.source.trim_end().to_owned()
}
