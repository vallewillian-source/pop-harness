use std::fmt::Write as _;

use serde_json::Value as Json;

use poph_types::{
    ActionActor, DomainError, DomainResult, ExecutionStatus, FieldKind, PromptLocale,
};

use crate::engine::{State, required_actors, step_data};
use crate::ir::{Action, Component, Destination, Field, Ir, Step};
use crate::locales::FlowsText;
use crate::rules::preenchido;

pub const BLOCK_CAP: usize = 6000;

pub fn render_block(ir: &Ir, state: &State) -> String {
    render_block_with_locale(ir, state, PromptLocale::En)
}

pub fn render_block_with_locale(ir: &Ir, state: &State, locale: PromptLocale) -> String {
    let text = FlowsText::of(locale);
    let mut out = String::new();
    line(&mut out, &fill(text.flow_in_progress, &[&ir.flow.name]));
    if state.status != ExecutionStatus::Active {
        line(
            &mut out,
            &fill(text.not_active, &[&state.status.to_string()]),
        );
    }
    line(&mut out, text.data_notice);
    line(&mut out, "");

    match &state.current_node {
        Destination::Step { id } => match step_by_id(ir, id) {
            Some(step) => step_section(&mut out, text, ir, step, state),
            None => line(&mut out, &fill(text.step_missing, &[id])),
        },
        Destination::Decision { id } => line(&mut out, &fill(text.decision_at, &[id])),
        Destination::Component { id } => line(
            &mut out,
            &fill(text.component_at, &[&document_label(ir, id)]),
        ),
        Destination::End { id, result, .. } => match result {
            Some(result_text) => line(&mut out, &fill(text.end_with_result, &[id, result_text])),
            None => line(&mut out, &fill(text.end_without_result, &[id])),
        },
    }

    let mut map = String::new();
    line(&mut map, "");
    map_section(&mut map, text, ir, state.current_node.id());

    apply_cap(&out, &map)
}

pub fn stage_block(ir: &Ir, step_id: &str) -> DomainResult<String> {
    if step_by_id(ir, step_id).is_none() {
        return Err(DomainError::NotFound {
            entity: "step",
            id: step_id.to_owned(),
        });
    }
    let state = State {
        flow_id: ir.flow.id.clone(),
        status: ExecutionStatus::Active,
        current_node: Destination::Step {
            id: step_id.to_owned(),
        },
        data: serde_json::Map::new(),
        actors_who_acted: Vec::new(),
        result: None,
        reason: None,
        keys: std::collections::BTreeMap::new(),
    };
    Ok(render_block(ir, &state))
}

fn step_section(out: &mut String, text: &FlowsText, ir: &Ir, step: &Step, state: &State) {
    line(out, &fill(text.current_step, &[&step.name, &step.id]));
    if let Some(instruction) = &step.instruction {
        line(out, &fill(text.instruction, &[instruction]));
    }

    if !state.actors_who_acted.is_empty() {
        let missing: Vec<String> = required_actors(step)
            .into_iter()
            .filter(|actor| !state.actors_who_acted.contains(actor))
            .map(|actor| actor_text(text, actor).to_owned())
            .collect();
        if !missing.is_empty() {
            line(out, &fill(text.still_to_act, &[&missing.join(", ")]));
        }
    }
    for component in send_documents_of_step(ir, step) {
        line(
            out,
            &fill(text.document_delivery, &[&component_label(component)]),
        );
    }
    line(out, "");

    fields_section(out, text, step, state);
    line(out, "");
    actions_section(out, text, ir, step);
}

fn fields_section(out: &mut String, text: &FlowsText, step: &Step, state: &State) {
    if step.fields.is_empty() {
        line(out, text.fields_none);
        return;
    }
    line(out, text.fields_header);
    let registered = step_data(&state.data, &step.id);
    for field in &step.fields {
        let situation = match registered.get(&field.id) {
            Some(value) if preenchido(Some(value)) => {
                fill(text.field_filled, &[&value_as_text(text, field, value)])
            }
            _ => text.field_not_filled.to_owned(),
        };
        line(
            out,
            &fill(
                text.field_line,
                &[
                    &field.id,
                    &field.label,
                    &kind_as_text(text, field),
                    if field.required {
                        text.required_word
                    } else {
                        text.optional_word
                    },
                    &situation,
                ],
            ),
        );
    }
}

fn actions_section(out: &mut String, text: &FlowsText, ir: &Ir, step: &Step) {
    if step.actions.is_empty() {
        line(out, text.actions_none);
        return;
    }
    line(out, text.actions_header);
    for action in &step.actions {
        line(out, &action_line(text, ir, step, action));
    }
}

fn map_section(out: &mut String, text: &FlowsText, ir: &Ir, current_node: &str) {
    line(out, text.map_header);
    for step in &ir.steps {
        let mark = if step.id == current_node {
            text.map_current_mark
        } else {
            ""
        };
        line(out, &format!("- {} ({}){mark}", step.name, step.id));
    }
}

fn action_line(text: &FlowsText, ir: &Ir, step: &Step, action: &Action) -> String {
    let requires = if action.requires.is_empty() {
        text.requires_none.to_owned()
    } else {
        fill(text.requires_prefix, &[&action.requires.join(", ")])
    };
    fill(
        text.action_line,
        &[
            &action.id,
            &action.label,
            &requires,
            &who_runs(text, step, action),
            &destination_in_words(text, ir, &action.goes_to),
        ],
    )
}

fn who_runs(text: &FlowsText, step: &Step, action: &Action) -> String {
    match action.actor {
        Some(ActionActor::Agent) => text.who_agent.to_owned(),
        Some(ActionActor::Attendant) => text.who_attendant.to_owned(),
        None => {
            if step.action_actors.is_empty() {
                text.who_nobody.to_owned()
            } else {
                step.action_actors
                    .iter()
                    .map(|actor| actor_text(text, *actor))
                    .collect::<Vec<_>>()
                    .join(text.who_joiner)
            }
        }
    }
}

fn destination_in_words(text: &FlowsText, ir: &Ir, destination: &Destination) -> String {
    match destination {
        Destination::Step { id } => match step_by_id(ir, id) {
            Some(step) => fill(text.goes_step_named, &[&step.name, id]),
            None => fill(text.goes_step_id, &[id]),
        },
        Destination::Decision { id } => fill(text.goes_decision, &[id]),
        Destination::Component { id } => match ir.components.iter().find(|c| c.id() == id) {
            Some(component) => fill(
                text.goes_component_send_document,
                &[&component_label(component)],
            ),
            None => fill(text.goes_component, &[&format!("`{id}`")]),
        },
        Destination::End {
            result,
            ends_service,
            ..
        } => {
            let mut sentence = text.ends_flow.to_owned();
            if let Some(result_text) = result {
                let _ = write!(sentence, "{}", fill(text.ends_with_result, &[result_text]));
            }
            if *ends_service {
                sentence.push_str(text.ends_service);
            }
            sentence.push('.');
            sentence
        }
    }
}

fn actor_text(text: &FlowsText, actor: ActionActor) -> &'static str {
    match actor {
        ActionActor::Agent => text.actor_agent,
        ActionActor::Attendant => text.actor_attendant,
    }
}

fn kind_as_text(text: &FlowsText, field: &Field) -> String {
    match field.kind {
        FieldKind::Text => text.kind_text.to_owned(),
        FieldKind::Number => text.kind_number.to_owned(),
        FieldKind::Data => text.kind_date.to_owned(),
        FieldKind::Boolean => text.kind_boolean.to_owned(),
        FieldKind::Attachment => text.kind_attachment.to_owned(),
        FieldKind::Option => fill(text.kind_option, &[&field.options.join(", ")]),
    }
}

fn value_as_text(text: &FlowsText, field: &Field, value: &Json) -> String {
    match value {
        Json::Bool(true) if field.kind == FieldKind::Boolean => text.bool_yes.to_owned(),
        Json::Bool(false) if field.kind == FieldKind::Boolean => text.bool_no.to_owned(),
        other => canonical_json(other),
    }
}

fn fill(template: &str, args: &[&str]) -> String {
    let mut out = String::with_capacity(template.len() + 32);
    let mut rest = template;
    for arg in args {
        match rest.split_once("{}") {
            Some((head, tail)) => {
                out.push_str(head);
                out.push_str(arg);
                rest = tail;
            }
            None => break,
        }
    }
    out.push_str(rest);
    out
}

fn canonical_json(value: &Json) -> String {
    match value {
        Json::Null => "null".to_owned(),
        Json::Bool(boolean) => boolean.to_string(),
        Json::Number(number) => number.to_string(),
        Json::String(text) => Json::String(text.clone()).to_string(),
        Json::Array(items) => {
            let parts: Vec<String> = items.iter().map(canonical_json).collect();
            format!("[{}]", parts.join(", "))
        }
        Json::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let parts: Vec<String> = keys
                .iter()
                .filter_map(|key| {
                    map.get(*key).map(|value| {
                        let json_key = canonical_json(&Json::String((*key).clone()));
                        format!("{json_key}: {}", canonical_json(value))
                    })
                })
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
    }
}

fn apply_cap(essential: &str, map: &str) -> String {
    let total = format!("{essential}{map}");
    if total.chars().count() <= BLOCK_CAP {
        return total;
    }
    let used_essential = essential.chars().count();
    if used_essential < BLOCK_CAP {
        let mut truncated = essential.to_owned();
        let mut used_items = used_essential;
        for chunk in map.split_inclusive('\n') {
            let size = chunk.chars().count();
            if used_items + size + 1 > BLOCK_CAP {
                break;
            }
            truncated.push_str(chunk);
            used_items += size;
        }
        truncated.push('…');
        return truncated;
    }
    let mut short: String = total.chars().take(BLOCK_CAP - 1).collect();
    short.push('…');
    short
}

fn line(out: &mut String, text: &str) {
    out.push_str(text);
    out.push('\n');
}

fn step_by_id<'a>(ir: &'a Ir, id: &str) -> Option<&'a Step> {
    ir.steps.iter().find(|step| step.id == id)
}

pub fn document_label(ir: &Ir, component_id: &str) -> String {
    match ir
        .components
        .iter()
        .find(|component| component.id() == component_id)
    {
        Some(component) => component_label(component),
        None => format!("`{component_id}`"),
    }
}

fn component_label(component: &Component) -> String {
    let name = component.name().trim();
    if name.is_empty() {
        format!("`{}`", component.id())
    } else {
        format!("\"{name}\" ({})", component.id())
    }
}

fn send_documents_of_step<'a>(ir: &'a Ir, step: &Step) -> Vec<&'a Component> {
    let mut found: Vec<&'a Component> = Vec::new();
    let mut visited: Vec<String> = Vec::new();
    for action in &step.actions {
        collect_send_documents(ir, &action.goes_to, &mut visited, &mut found);
    }
    found
}

fn collect_send_documents<'a>(
    ir: &'a Ir,
    destination: &Destination,
    visited: &mut Vec<String>,
    found: &mut Vec<&'a Component>,
) {
    match destination {
        Destination::Step { .. } | Destination::End { .. } => {}
        Destination::Decision { id } => {
            let key = format!("decision:{id}");
            if visited.contains(&key) {
                return;
            }
            visited.push(key);
            if let Some(decision) = ir.decisions.iter().find(|decision| decision.id == *id) {
                collect_send_documents(ir, &decision.then, visited, found);
                collect_send_documents(ir, &decision.otherwise, visited, found);
            }
        }
        Destination::Component { id } => {
            let key = format!("component:{id}");
            if visited.contains(&key) {
                return;
            }
            visited.push(key);
            if let Some(component) = ir.components.iter().find(|component| component.id() == id) {
                if !found.iter().any(|seen| seen.id() == component.id()) {
                    found.push(component);
                }
                let Component::SendDocument { goes_to, .. } = component;
                collect_send_documents(ir, goes_to, visited, found);
            }
        }
    }
}
