use serde::{Deserialize, Serialize};

use crate::ir::{
    Action, Component, Decision, Destination, DocumentValue, Effect, End, Field, Ir, Rule, Step,
};
use poph_types::{ActionActor, FieldKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Impact {
    #[serde(rename = "none")]
    None,
    #[serde(rename = "new_services")]
    NewServices,
    #[serde(rename = "new_data_requested")]
    NewDataRequested,
    #[serde(rename = "route_changed")]
    RouteChanged,
    #[serde(rename = "effect_triggered")]
    EffectTriggered,
}

impl Impact {
    pub fn code(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::NewServices => "new_services",
            Self::NewDataRequested => "new_data_requested",
            Self::RouteChanged => "route_changed",
            Self::EffectTriggered => "effect_triggered",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeType {
    #[serde(rename = "new_stage")]
    NewStage,
    #[serde(rename = "removed_stage")]
    RemovedStage,
    #[serde(rename = "instruction_changed")]
    InstructionChanged,
    #[serde(rename = "stage_actors_changed")]
    StageActorsChanged,
    #[serde(rename = "new_field")]
    NewField,
    #[serde(rename = "removed_field")]
    RemovedField,
    #[serde(rename = "field_now_required")]
    FieldNowRequired,
    #[serde(rename = "field_no_longer_required")]
    FieldNoLongerRequired,
    #[serde(rename = "field_type_changed")]
    FieldTypeChanged,
    #[serde(rename = "field_options_changed")]
    FieldOptionsChanged,
    #[serde(rename = "action_now_requires")]
    ActionNowRequires,
    #[serde(rename = "action_no_longer_requires")]
    ActionNoLongerRequires,
    #[serde(rename = "new_action")]
    NewAction,
    #[serde(rename = "removed_action")]
    RemovedAction,
    #[serde(rename = "destination_changed")]
    DestinationChanged,
    #[serde(rename = "action_actor_changed")]
    ActionActorChanged,
    #[serde(rename = "rule_changed")]
    RuleChanged,
    #[serde(rename = "new_decision")]
    NewDecision,
    #[serde(rename = "removed_decision")]
    RemovedDecision,
    #[serde(rename = "new_end")]
    NewEnd,
    #[serde(rename = "removed_end")]
    RemovedEnd,
    #[serde(rename = "end_changed")]
    EndChanged,
    #[serde(rename = "new_effect")]
    NewEffect,
    #[serde(rename = "removed_effect")]
    RemovedEffect,
    #[serde(rename = "trigger_changed")]
    TriggerChanged,
    #[serde(rename = "start_changed")]
    StartChanged,
    #[serde(rename = "text_changed")]
    TextChanged,
    #[serde(rename = "new_component")]
    NewComponent,
    #[serde(rename = "removed_component")]
    RemovedComponent,
    #[serde(rename = "document_changed")]
    DocumentChanged,
    #[serde(rename = "values_changed")]
    ValuesChanged,
}

impl ChangeType {
    pub fn code(self) -> &'static str {
        match self {
            Self::NewStage => "new_stage",
            Self::RemovedStage => "removed_stage",
            Self::InstructionChanged => "instruction_changed",
            Self::StageActorsChanged => "stage_actors_changed",
            Self::NewField => "new_field",
            Self::RemovedField => "removed_field",
            Self::FieldNowRequired => "field_now_required",
            Self::FieldNoLongerRequired => "field_no_longer_required",
            Self::FieldTypeChanged => "field_type_changed",
            Self::FieldOptionsChanged => "field_options_changed",
            Self::ActionNowRequires => "action_now_requires",
            Self::ActionNoLongerRequires => "action_no_longer_requires",
            Self::NewAction => "new_action",
            Self::RemovedAction => "removed_action",
            Self::DestinationChanged => "destination_changed",
            Self::ActionActorChanged => "action_actor_changed",
            Self::RuleChanged => "rule_changed",
            Self::NewDecision => "new_decision",
            Self::RemovedDecision => "removed_decision",
            Self::NewEnd => "new_end",
            Self::RemovedEnd => "removed_end",
            Self::EndChanged => "end_changed",
            Self::NewEffect => "new_effect",
            Self::RemovedEffect => "removed_effect",
            Self::TriggerChanged => "trigger_changed",
            Self::StartChanged => "start_changed",
            Self::TextChanged => "text_changed",
            Self::NewComponent => "new_component",
            Self::RemovedComponent => "removed_component",
            Self::DocumentChanged => "document_changed",
            Self::ValuesChanged => "values_changed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub kind: ChangeType,
    pub impact: Impact,
    pub target: String,
    pub text: String,
}

impl Change {
    fn new(kind: ChangeType, impact: Impact, target: &str, text: String) -> Self {
        Self {
            kind,
            impact,
            target: target.to_owned(),
            text,
        }
    }
}

pub fn diff(old_ir: &Ir, new_ir: &Ir) -> Vec<Change> {
    let mut output = Vec::new();
    header(old_ir, new_ir, &mut output);
    steps(old_ir, new_ir, &mut output);
    decisions(old_ir, new_ir, &mut output);
    components(old_ir, new_ir, &mut output);
    ends(old_ir, new_ir, &mut output);
    defs(old_ir, new_ir, &mut output);
    output
}

fn header(a: &Ir, b: &Ir, out: &mut Vec<Change>) {
    if a.flow.name != b.flow.name {
        out.push(Change::new(
            ChangeType::TextChanged,
            Impact::None,
            "flow",
            format!(
                "the flow name changed from \"{}\" to \"{}\".",
                a.flow.name, b.flow.name
            ),
        ));
    }
    if a.flow.description != b.flow.description {
        out.push(Change::new(
            ChangeType::TextChanged,
            Impact::None,
            "flow",
            format!(
                "the flow description changed from {} to {}.",
                text_or_empty(a.flow.description.as_deref()),
                text_or_empty(b.flow.description.as_deref())
            ),
        ));
    }
    if a.trigger != b.trigger {
        out.push(Change::new(
            ChangeType::TriggerChanged,
            Impact::NewServices,
            "trigger",
            "the criteria for starting this flow changed: in new conversations, Jev now uses the new criteria."
                .to_owned(),
        ));
    }
    if a.start != b.start {
        out.push(Change::new(
            ChangeType::StartChanged,
            Impact::NewServices,
            "flow",
            format!(
                "new conversations now start at step `{}` instead of step `{}`.",
                b.start, a.start
            ),
        ));
    }
}

fn steps(a: &Ir, b: &Ir, out: &mut Vec<Change>) {
    for new in &b.steps {
        match a.steps.iter().find(|old| old.id == new.id) {
            Some(old) => compare_stage(a, b, old, new, out),
            None => new_stage(b, new, out),
        }
    }
    for old in &a.steps {
        if !b.steps.iter().any(|new| new.id == old.id) {
            removed_stage(a, old, out);
        }
    }
}

fn new_stage(b: &Ir, step: &Step, out: &mut Vec<Change>) {
    let target = stage_target(&step.id);
    let reaches = reachable(b, &step.id);
    let (impact, text) = if reaches {
        (
            Impact::RouteChanged,
            format!(
                "step `{}`{} is new and is already the destination of some action or decision: new conversations go through it.",
                step.id,
                parenthesize(&step.name)
            ),
        )
    } else {
        (
            Impact::None,
            format!(
                "step `{}`{} is new, but no action or decision leads to it: nothing changes in the conversation.",
                step.id,
                parenthesize(&step.name)
            ),
        )
    };
    out.push(Change::new(ChangeType::NewStage, impact, &target, text));
    if reaches {
        stage_effects(out, step, true);
    }
}

fn removed_stage(a: &Ir, step: &Step, out: &mut Vec<Change>) {
    let target = stage_target(&step.id);
    let reached = reachable(a, &step.id);
    let (impact, text) = if reached {
        (
            Impact::RouteChanged,
            format!(
                "step `{}`{} was removed: new conversations no longer go through it.",
                step.id,
                parenthesize(&step.name)
            ),
        )
    } else {
        (
            Impact::None,
            format!(
                "step `{}`{} was removed, but no action or decision used it: nothing changes in the conversation.",
                step.id,
                parenthesize(&step.name)
            ),
        )
    };
    out.push(Change::new(ChangeType::RemovedStage, impact, &target, text));
    if reached {
        stage_effects(out, step, false);
    }
}

fn compare_stage(a: &Ir, b: &Ir, ea: &Step, eb: &Step, out: &mut Vec<Change>) {
    let et = eb.id.as_str();
    let target = stage_target(et);

    if ea.name != eb.name {
        out.push(Change::new(
            ChangeType::TextChanged,
            Impact::None,
            &target,
            format!(
                "the name of step `{et}` changed from \"{}\" to \"{}\".",
                ea.name, eb.name
            ),
        ));
    }
    if ea.instruction != eb.instruction {
        out.push(Change::new(
            ChangeType::InstructionChanged,
            Impact::NewServices,
            &target,
            format!(
                "the instruction of step `{et}` changed from {} to {}: it applies to new conversations.",
                text_or_empty(ea.instruction.as_deref()),
                text_or_empty(eb.instruction.as_deref())
            ),
        ));
    }
    if ea.action_actors != eb.action_actors {
        out.push(Change::new(
            ChangeType::StageActorsChanged,
            Impact::RouteChanged,
            &target,
            format!(
                "the actions of step `{et}` are now performed by {}.",
                actors_text(&eb.action_actors)
            ),
        ));
    }

    for cb in &eb.fields {
        match ea.fields.iter().find(|ca| ca.id == cb.id) {
            Some(ca) => compare_field(et, ca, cb, out),
            None => new_field(et, cb, out),
        }
    }
    for ca in &ea.fields {
        if !eb.fields.iter().any(|cb| cb.id == ca.id) {
            removed_field(et, ca, out);
        }
    }

    for ab in &eb.actions {
        match ea.actions.iter().find(|aa| aa.id == ab.id) {
            Some(aa) => compare_action(a, b, eb, aa, ab, out),
            None => new_action(b, eb, ab, out),
        }
    }
    for aa in &ea.actions {
        if !eb.actions.iter().any(|ab| ab.id == aa.id) {
            removed_action(a, ea, aa, out);
        }
    }

    for effect in leftovers(&eb.on_enter, &ea.on_enter) {
        effect_changed(out, Location::Entry(et), effect, true);
    }
    for effect in leftovers(&ea.on_enter, &eb.on_enter) {
        effect_changed(out, Location::Entry(et), effect, false);
    }
}

fn compare_field(et: &str, ca: &Field, cb: &Field, out: &mut Vec<Change>) {
    let cid = cb.id.as_str();
    let target = format!("step:{et}/field:{cid}");

    if ca.label != cb.label {
        out.push(Change::new(
            ChangeType::TextChanged,
            Impact::None,
            &target,
            format!(
                "the label of field `{cid}` in step `{et}` changed from \"{}\" to \"{}\": the agent now uses the new name when asking.",
                ca.label, cb.label
            ),
        ));
    }
    if ca.kind != cb.kind {
        out.push(Change::new(
            ChangeType::FieldTypeChanged,
            Impact::NewDataRequested,
            &target,
            format!(
                "field `{cid}` of step `{et}` changed from {} to {}: the agent will now ask for the data in the new way.",
                field_type_text(ca.kind),
                field_type_text(cb.kind)
            ),
        ));
    }
    if ca.options != cb.options {
        out.push(Change::new(
            ChangeType::FieldOptionsChanged,
            Impact::NewDataRequested,
            &target,
            format!(
                "the options of field `{cid}` in step `{et}` changed from {} to {}.",
                options_text(&ca.options),
                options_text(&cb.options)
            ),
        ));
    }
    if !ca.required && cb.required {
        out.push(Change::new(
            ChangeType::FieldNowRequired,
            Impact::NewDataRequested,
            &target,
            format!(
                "field `{cid}` of step `{et}` is now required: the agent will ask for it before completing the step."
            ),
        ));
    }
    if ca.required && !cb.required {
        out.push(Change::new(
            ChangeType::FieldNoLongerRequired,
            Impact::NewServices,
            &target,
            format!(
                "field `{cid}` of step `{et}` is no longer required: in new conversations, the step can be completed without it."
            ),
        ));
    }
    if ca.help != cb.help {
        out.push(Change::new(
            ChangeType::TextChanged,
            Impact::None,
            &target,
            format!(
                "the help of field `{cid}` in step `{et}` changed: it is only for whoever edits the flow, the conversation stays the same."
            ),
        ));
    }
}

fn new_field(et: &str, field: &Field, out: &mut Vec<Change>) {
    let cid = field.id.as_str();
    let required = if field.required {
        " It is required."
    } else {
        ""
    };
    out.push(Change::new(
        ChangeType::NewField,
        Impact::NewDataRequested,
        &format!("step:{et}/field:{cid}"),
        format!(
            "step `{et}` now collects field `{cid}`{}: the agent will ask for this data in new conversations.{required}",
            parenthesize(&field.label)
        ),
    ));
}

fn removed_field(et: &str, field: &Field, out: &mut Vec<Change>) {
    let cid = field.id.as_str();
    out.push(Change::new(
        ChangeType::RemovedField,
        Impact::NewServices,
        &format!("step:{et}/field:{cid}"),
        format!(
            "step `{et}` no longer collects field `{cid}`{}: in new conversations, the agent will not ask for this data.",
            parenthesize(&field.label)
        ),
    ));
}

fn compare_action(a: &Ir, b: &Ir, et_b: &Step, aa: &Action, ab: &Action, out: &mut Vec<Change>) {
    let et = et_b.id.as_str();
    let ac = ab.id.as_str();
    let target = format!("step:{et}/action:{ac}");

    if aa.label != ab.label {
        out.push(Change::new(
            ChangeType::TextChanged,
            Impact::None,
            &target,
            format!(
                "the label of action `{ac}` in step `{et}` changed from \"{}\" to \"{}\".",
                aa.label, ab.label
            ),
        ));
    }
    for field in &ab.requires {
        if !aa.requires.contains(field) {
            out.push(Change::new(
                ChangeType::ActionNowRequires,
                Impact::NewDataRequested,
                &target,
                format!(
                    "action `{ac}` of step `{et}` now requires field `{field}`{}: the agent will ask for this data before moving on.",
                    parenthesize(field_label(et_b, field))
                ),
            ));
        }
    }
    for field in &aa.requires {
        if !ab.requires.contains(field) {
            out.push(Change::new(
                ChangeType::ActionNoLongerRequires,
                Impact::NewServices,
                &target,
                format!(
                    "action `{ac}` of step `{et}` no longer requires field `{field}`: in new conversations, the agent can move on without it."
                ),
            ));
        }
    }
    if aa.actor != ab.actor {
        let text = match ab.actor {
            Some(actor) => format!(
                "action `{ac}` of step `{et}` is now performed only by the {}.",
                actor.as_text()
            ),
            None => format!(
                "action `{ac}` of step `{et}` can now be performed by any actor of the step."
            ),
        };
        out.push(Change::new(
            ChangeType::ActionActorChanged,
            Impact::RouteChanged,
            &target,
            text,
        ));
    }
    if destination_key(&aa.goes_to) != destination_key(&ab.goes_to) {
        out.push(Change::new(
            ChangeType::DestinationChanged,
            Impact::RouteChanged,
            &target,
            format!(
                "action `{ac}` of step `{et}` now leads to {}, and before it led to {}.",
                destination_phrase(b, &ab.goes_to),
                destination_phrase(a, &aa.goes_to)
            ),
        ));
    }
    for effect in leftovers(&ab.effects, &aa.effects) {
        effect_changed(out, Location::Action(et, ac), effect, true);
    }
    for effect in leftovers(&aa.effects, &ab.effects) {
        effect_changed(out, Location::Action(et, ac), effect, false);
    }
}

fn new_action(b: &Ir, step: &Step, action: &Action, out: &mut Vec<Change>) {
    let et = step.id.as_str();
    let ac = action.id.as_str();
    let reaches = reachable(b, et);
    let (impact, text) = if reaches {
        (
            Impact::RouteChanged,
            format!(
                "step `{et}` gained action `{ac}`{}, which leads to {}.",
                parenthesize(&action.label),
                destination_phrase(b, &action.goes_to)
            ),
        )
    } else {
        (
            Impact::None,
            format!(
                "step `{et}` gained action `{ac}`{}, but the step is not reached by any action or decision: nothing changes in the conversation.",
                parenthesize(&action.label)
            ),
        )
    };
    out.push(Change::new(
        ChangeType::NewAction,
        impact,
        &format!("step:{et}/action:{ac}"),
        text,
    ));
    if reaches {
        for effect in &action.effects {
            effect_changed(out, Location::Action(et, ac), effect, true);
        }
    }
}

fn removed_action(a: &Ir, step: &Step, action: &Action, out: &mut Vec<Change>) {
    let et = step.id.as_str();
    let ac = action.id.as_str();
    let reached = reachable(a, et);
    let (impact, text) = if reached {
        (
            Impact::RouteChanged,
            format!(
                "step `{et}` lost action `{ac}`{}: the agent can no longer use it.",
                parenthesize(&action.label)
            ),
        )
    } else {
        (
            Impact::None,
            format!(
                "step `{et}` lost action `{ac}`{}, but the step was not reached by any action or decision: nothing changes in the conversation.",
                parenthesize(&action.label)
            ),
        )
    };
    out.push(Change::new(
        ChangeType::RemovedAction,
        impact,
        &format!("step:{et}/action:{ac}"),
        text,
    ));
    if reached {
        for effect in &action.effects {
            effect_changed(out, Location::Action(et, ac), effect, false);
        }
    }
}

fn decisions(a: &Ir, b: &Ir, out: &mut Vec<Change>) {
    for new in &b.decisions {
        match a.decisions.iter().find(|old| old.id == new.id) {
            Some(old) => compare_decision(a, b, old, new, out),
            None => new_decision(b, new, out),
        }
    }
    for old in &a.decisions {
        if !b.decisions.iter().any(|new| new.id == old.id) {
            removed_decision(a, old, out);
        }
    }
}

fn compare_decision(a: &Ir, b: &Ir, old: &Decision, db: &Decision, out: &mut Vec<Change>) {
    let id = db.id.as_str();
    let target = format!("decision:{id}");
    if old.condition != db.condition {
        out.push(Change::new(
            ChangeType::RuleChanged,
            Impact::RouteChanged,
            &target,
            format!(
                "the condition of decision `{id}` changed: it is now true when {}.",
                rule_text(&db.condition)
            ),
        ));
    }
    if destination_key(&old.then) != destination_key(&db.then) {
        out.push(Change::new(
            ChangeType::DestinationChanged,
            Impact::RouteChanged,
            &format!("{target}/branch:then"),
            format!(
                "the true branch of decision `{id}` now leads to {}, and before it led to {}.",
                destination_phrase(b, &db.then),
                destination_phrase(a, &old.then)
            ),
        ));
    }
    if destination_key(&old.otherwise) != destination_key(&db.otherwise) {
        out.push(Change::new(
            ChangeType::DestinationChanged,
            Impact::RouteChanged,
            &format!("{target}/branch:otherwise"),
            format!(
                "the false branch of decision `{id}` now leads to {}, and before it led to {}.",
                destination_phrase(b, &db.otherwise),
                destination_phrase(a, &old.otherwise)
            ),
        ));
    }
}

fn new_decision(b: &Ir, decision: &Decision, out: &mut Vec<Change>) {
    let id = decision.id.as_str();
    let (impact, text) = if reachable(b, id) {
        (
            Impact::RouteChanged,
            format!(
                "decision `{id}` is new and is already the destination of some action or decision: new conversations go through it."
            ),
        )
    } else {
        (
            Impact::None,
            format!(
                "decision `{id}` is new, but no action or decision leads to it: nothing changes in the conversation."
            ),
        )
    };
    out.push(Change::new(
        ChangeType::NewDecision,
        impact,
        &format!("decision:{id}"),
        text,
    ));
}

fn removed_decision(a: &Ir, decision: &Decision, out: &mut Vec<Change>) {
    let id = decision.id.as_str();
    let (impact, text) = if reachable(a, id) {
        (
            Impact::RouteChanged,
            format!("decision `{id}` was removed: new conversations no longer go through it."),
        )
    } else {
        (
            Impact::None,
            format!(
                "decision `{id}` was removed, but no action or decision used it: nothing changes in the conversation."
            ),
        )
    };
    out.push(Change::new(
        ChangeType::RemovedDecision,
        impact,
        &format!("decision:{id}"),
        text,
    ));
}

fn components(a: &Ir, b: &Ir, out: &mut Vec<Change>) {
    for new in &b.components {
        match a.components.iter().find(|old| old.id() == new.id()) {
            Some(old) => compare_component(a, b, old, new, out),
            None => new_component(b, new, out),
        }
    }
    for old in &a.components {
        if !b.components.iter().any(|new| new.id() == old.id()) {
            removed_component(a, old, out);
        }
    }
}

fn new_component(b: &Ir, component: &Component, out: &mut Vec<Change>) {
    let id = component.id();
    let (impact, text) = if reachable(b, id) {
        (
            Impact::RouteChanged,
            format!(
                "component `{id}`{} is new and is already the destination of some action, decision or component: new conversations go through it.",
                parenthesize(component.name())
            ),
        )
    } else {
        (
            Impact::None,
            format!(
                "component `{id}`{} is new, but no action, decision or component leads to it: nothing changes in the conversation.",
                parenthesize(component.name())
            ),
        )
    };
    out.push(Change::new(
        ChangeType::NewComponent,
        impact,
        &component_target(id),
        text,
    ));
}

fn removed_component(a: &Ir, component: &Component, out: &mut Vec<Change>) {
    let id = component.id();
    let (impact, text) = if reachable(a, id) {
        (
            Impact::RouteChanged,
            format!(
                "component `{id}`{} was removed: new conversations no longer go through it.",
                parenthesize(component.name())
            ),
        )
    } else {
        (
            Impact::None,
            format!(
                "component `{id}`{} was removed, but no action, decision or component used it: nothing changes in the conversation.",
                parenthesize(component.name())
            ),
        )
    };
    out.push(Change::new(
        ChangeType::RemovedComponent,
        impact,
        &component_target(id),
        text,
    ));
}

fn compare_component(a: &Ir, b: &Ir, ea: &Component, eb: &Component, out: &mut Vec<Change>) {
    let id = eb.id();
    let target = component_target(id);
    if ea.name() != eb.name() {
        out.push(Change::new(
            ChangeType::TextChanged,
            Impact::None,
            &target,
            format!(
                "the name of component `{id}` changed from \"{}\" to \"{}\".",
                ea.name(),
                eb.name()
            ),
        ));
    }
    let (
        Component::SendDocument {
            document: document_a,
            message: message_a,
            values: values_a,
            goes_to: goes_to_a,
            ..
        },
        Component::SendDocument {
            document: document_b,
            message: message_b,
            values: values_b,
            goes_to: goes_to_b,
            ..
        },
    ) = (ea, eb);
    if document_a != document_b {
        out.push(Change::new(
            ChangeType::DocumentChanged,
            Impact::EffectTriggered,
            &format!("{target}/document"),
            format!(
                "component `{id}` now sends document \"{document_b}\", and before it sent \"{document_a}\": the customer receives another file."
            ),
        ));
    }
    if message_a != message_b {
        out.push(Change::new(
            ChangeType::TextChanged,
            Impact::EffectTriggered,
            &format!("{target}/message"),
            format!(
                "the message of component `{id}` changed from {} to {}: the customer receives the new text together with the document.",
                text_or_empty(message_a.as_deref()),
                text_or_empty(message_b.as_deref())
            ),
        ));
    }
    if values_a != values_b {
        out.push(Change::new(
            ChangeType::ValuesChanged,
            Impact::EffectTriggered,
            &format!("{target}/values"),
            format!(
                "the values mapped by component `{id}` changed ({}): the document may be filled differently.",
                values_phrase(values_b)
            ),
        ));
    }
    if destination_key(goes_to_a) != destination_key(goes_to_b) {
        out.push(Change::new(
            ChangeType::DestinationChanged,
            Impact::RouteChanged,
            &target,
            format!(
                "component `{id}` now leads to {}, and before it led to {}.",
                destination_phrase(b, goes_to_b),
                destination_phrase(a, goes_to_a)
            ),
        ));
    }
}

fn values_phrase(values: &[DocumentValue]) -> String {
    if values.is_empty() {
        return "no field".to_owned();
    }
    values
        .iter()
        .map(|value| {
            let source = match &value.source {
                crate::ir::DocumentSource::Collected { path } => {
                    format!("collects {path}")
                }
                crate::ir::DocumentSource::CollectedEquals { path, value } => {
                    format!("collects {path} when it equals \"{value}\"")
                }
                crate::ir::DocumentSource::Fixed { value } => {
                    format!("fixed \"{value}\"")
                }
                crate::ir::DocumentSource::FixedMark { value } => {
                    format!("fixed mark {value}")
                }
                crate::ir::DocumentSource::Blank => "blank".to_owned(),
            };
            format!("`{}` {source}", value.field)
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn ends(a: &Ir, b: &Ir, out: &mut Vec<Change>) {
    for new in &b.ends {
        match a.ends.iter().find(|old| old.id == new.id) {
            Some(old) => compare_end(old, new, out),
            None => new_end(b, new, out),
        }
    }
    for old in &a.ends {
        if !b.ends.iter().any(|new| new.id == old.id) {
            removed_end(a, old, out);
        }
    }
}

fn compare_end(old: &End, new: &End, out: &mut Vec<Change>) {
    let id = new.id.as_str();
    let target = format!("end:{id}");
    if old.ends_service != new.ends_service {
        let text = if new.ends_service {
            format!(
                "end `{id}` now also closes the service: the conversation and the Case are closed when it is reached."
            )
        } else {
            format!("end `{id}` no longer closes the service: the conversation stays open.")
        };
        out.push(Change::new(
            ChangeType::EndChanged,
            Impact::RouteChanged,
            &target,
            text,
        ));
    }
    if old.result != new.result {
        out.push(Change::new(
            ChangeType::EndChanged,
            Impact::None,
            &target,
            format!(
                "the result of end `{id}` changed from {} to {}.",
                text_or_empty(old.result.as_deref()),
                text_or_empty(new.result.as_deref())
            ),
        ));
    }
}

fn new_end(b: &Ir, end: &End, out: &mut Vec<Change>) {
    let id = end.id.as_str();
    let (impact, text) = if reachable(b, id) {
        (
            Impact::RouteChanged,
            format!(
                "end `{id}` is new and is already the destination of some action or decision: new conversations can end there."
            ),
        )
    } else {
        (
            Impact::None,
            format!(
                "end `{id}` is new, but no action or decision leads to it: nothing changes in the conversation."
            ),
        )
    };
    out.push(Change::new(
        ChangeType::NewEnd,
        impact,
        &format!("end:{id}"),
        text,
    ));
}

fn removed_end(a: &Ir, end: &End, out: &mut Vec<Change>) {
    let id = end.id.as_str();
    let (impact, text) = if reachable(a, id) {
        (
            Impact::RouteChanged,
            format!("end `{id}` was removed: new conversations no longer end there."),
        )
    } else {
        (
            Impact::None,
            format!(
                "end `{id}` was removed, but no action or decision used it: nothing changes in the conversation."
            ),
        )
    };
    out.push(Change::new(
        ChangeType::RemovedEnd,
        impact,
        &format!("end:{id}"),
        text,
    ));
}

fn defs(a: &Ir, b: &Ir, out: &mut Vec<Change>) {
    for new in &b.defs {
        let target = format!("def:{}", new.name);
        match a.defs.iter().find(|old| old.name == new.name) {
            None => {
                let used = used_by_decision(b, &new.name);
                let (impact, text) = if used {
                    (
                        Impact::RouteChanged,
                        format!(
                            "special rule `{}` is new and is already used by a decision: the condition of those decisions now uses it.",
                            new.name
                        ),
                    )
                } else {
                    (
                        Impact::None,
                        format!(
                            "special rule `{}` is new, but no decision uses it: nothing changes in the conversation.",
                            new.name
                        ),
                    )
                };
                out.push(Change::new(ChangeType::RuleChanged, impact, &target, text));
            }
            Some(old) if old.source != new.source => {
                let used = used_by_decision(b, &new.name);
                let (impact, text) = if used {
                    (
                        Impact::RouteChanged,
                        format!(
                            "the text of special rule `{}` changed: the decisions that use it now decide with the new version.",
                            new.name
                        ),
                    )
                } else {
                    (
                        Impact::None,
                        format!(
                            "the text of special rule `{}` changed, but no decision uses it: nothing changes in the conversation.",
                            new.name
                        ),
                    )
                };
                out.push(Change::new(ChangeType::RuleChanged, impact, &target, text));
            }
            Some(_) => {}
        }
    }
    for old in &a.defs {
        if !b.defs.iter().any(|new| new.name == old.name) {
            let used = used_by_decision(a, &old.name);
            let (impact, text) = if used {
                (
                    Impact::RouteChanged,
                    format!(
                        "special rule `{}` was removed: the decisions that used it lose that condition.",
                        old.name
                    ),
                )
            } else {
                (
                    Impact::None,
                    format!(
                        "special rule `{}` was removed; no decision used it.",
                        old.name
                    ),
                )
            };
            out.push(Change::new(
                ChangeType::RuleChanged,
                impact,
                &format!("def:{}", old.name),
                text,
            ));
        }
    }
}

#[derive(Clone, Copy)]
enum Location<'a> {
    Entry(&'a str),
    Action(&'a str, &'a str),
}

fn stage_effects(out: &mut Vec<Change>, step: &Step, new: bool) {
    for effect in &step.on_enter {
        effect_changed(out, Location::Entry(&step.id), effect, new);
    }
    for action in &step.actions {
        for effect in &action.effects {
            effect_changed(out, Location::Action(&step.id, &action.id), effect, new);
        }
    }
}

fn effect_changed(out: &mut Vec<Change>, location: Location, effect: &Effect, new: bool) {
    let (kind, verb) = if new {
        (ChangeType::NewEffect, "will now")
    } else {
        (ChangeType::RemovedEffect, "will no longer")
    };
    let description = describe_effect(effect);
    let (target, text) = match location {
        Location::Entry(et) => (
            stage_target(et),
            format!("on entering step `{et}`, the flow {verb} {description}."),
        ),
        Location::Action(et, ac) => (
            format!("step:{et}/action:{ac}"),
            format!("action `{ac}` of step `{et}` {verb} {description}."),
        ),
    };
    out.push(Change::new(kind, Impact::EffectTriggered, &target, text));
}

fn describe_effect(effect: &Effect) -> String {
    match effect {
        Effect::MessageToCustomer { text } => format!("send to the customer: \"{text}\""),
        Effect::NotifyWhatsApp { to, message } => {
            format!("send to the team, at number {to}: \"{message}\"")
        }
        Effect::Forward { department } => {
            format!("forward the service to department `{department}`")
        }
        Effect::SyncCalendar {
            operation,
            start,
            end,
            ..
        } => match operation.as_str() {
            "remove" => "remove the calendar event".to_owned(),
            other => format!(
                "sync the calendar ({other}) from `{}` to `{}`",
                start.as_deref().unwrap_or(""),
                end.as_deref().unwrap_or("the flow duration")
            ),
        },
        Effect::SendDocument {
            component,
            document,
            ..
        } => format!("send document `{document}` from component `{component}`"),
    }
}

fn leftovers<'a, T: PartialEq>(source: &'a [T], other: &[T]) -> Vec<&'a T> {
    let mut free: Vec<&T> = other.iter().collect();
    let mut sobra = Vec::new();
    for item in source {
        match free.iter().position(|free| *free == item) {
            Some(position) => {
                free.swap_remove(position);
            }
            None => sobra.push(item),
        }
    }
    sobra
}

fn reachable(ir: &Ir, id: &str) -> bool {
    ir.start == id
        || ir
            .steps
            .iter()
            .flat_map(|step| step.actions.iter())
            .any(|action| action.goes_to.id() == id)
        || ir
            .decisions
            .iter()
            .any(|decision| decision.then.id() == id || decision.otherwise.id() == id)
        || ir
            .components
            .iter()
            .any(|component| component.goes_to().id() == id)
}

fn used_by_decision(ir: &Ir, name: &str) -> bool {
    ir.decisions
        .iter()
        .any(|decision| rule_calls(&decision.condition, name))
}

fn rule_calls(rule: &Rule, name: &str) -> bool {
    match rule {
        Rule::Function { name: call } => call == name,
        Rule::AllOf { args } | Rule::AnyOf { args } | Rule::Not { args } => {
            args.iter().any(|child| rule_calls(child, name))
        }
        Rule::Equal { .. }
        | Rule::Different { .. }
        | Rule::Greater { .. }
        | Rule::Less { .. }
        | Rule::Contains { .. }
        | Rule::Empty { .. } => false,
    }
}

fn destination_key(destination: &Destination) -> (&'static str, &str) {
    match destination {
        Destination::Step { id } => ("step", id),
        Destination::Decision { id } => ("decision", id),
        Destination::Component { id } => ("component", id),
        Destination::End { id, .. } => ("end", id),
    }
}

fn destination_phrase(ir: &Ir, destination: &Destination) -> String {
    match destination {
        Destination::Step { id } => match ir.steps.iter().find(|step| step.id == *id) {
            Some(step) => format!("step `{id}`{}", parenthesize(&step.name)),
            None => format!("step `{id}`"),
        },
        Destination::Decision { id } => format!("decision `{id}`"),
        Destination::Component { id } => {
            match ir.components.iter().find(|component| component.id() == id) {
                Some(component) => format!("component `{id}`{}", parenthesize(component.name())),
                None => format!("component `{id}`"),
            }
        }
        Destination::End {
            id, ends_service, ..
        } => {
            if *ends_service {
                format!("end `{id}`, which closes the service")
            } else {
                format!("end `{id}`")
            }
        }
    }
}

fn rule_text(rule: &Rule) -> String {
    match rule {
        Rule::Equal { field, value } => format!("`{field}` is equal to \"{value}\""),
        Rule::Different { field, value } => format!("`{field}` is different from \"{value}\""),
        Rule::Greater { field, value } => format!("`{field}` is greater than {value}"),
        Rule::Less { field, value } => format!("`{field}` is less than {value}"),
        Rule::Contains { field, value } => format!("`{field}` contains \"{value}\""),
        Rule::Empty { field } => format!("`{field}` is empty"),
        Rule::AllOf { args } => format!("({})", join(args, " and ")),
        Rule::AnyOf { args } => format!("({})", join(args, " or ")),
        Rule::Not { args } => format!("not ({})", join(args, " and ")),
        Rule::Function { name } => format!("special rule `{name}` is true"),
    }
}

fn join(rules: &[Rule], separador: &str) -> String {
    rules
        .iter()
        .map(rule_text)
        .collect::<Vec<_>>()
        .join(separador)
}

fn stage_target(id: &str) -> String {
    format!("step:{id}")
}

fn component_target(id: &str) -> String {
    format!("component:{id}")
}

fn field_label<'a>(step: &'a Step, field: &str) -> &'a str {
    step.fields
        .iter()
        .find(|candidate| candidate.id == field)
        .map_or("", |candidate| candidate.label.as_str())
}

fn parenthesize(text: &str) -> String {
    if text.trim().is_empty() {
        String::new()
    } else {
        format!(" ({text})")
    }
}

fn text_or_empty(text: Option<&str>) -> String {
    match text {
        Some(value) => format!("\"{value}\""),
        None => "(empty)".to_owned(),
    }
}

fn actors_text(actors: &[ActionActor]) -> String {
    if actors.is_empty() {
        return "nobody (the step defines no actor)".to_owned();
    }
    actors
        .iter()
        .map(|actor| match actor {
            ActionActor::Agent => "agent",
            ActionActor::Attendant => "attendant",
        })
        .collect::<Vec<_>>()
        .join(" or ")
}

fn options_text(options: &[String]) -> String {
    if options.is_empty() {
        "(none)".to_owned()
    } else {
        format!("({})", options.join(", "))
    }
}

fn field_type_text(kind: FieldKind) -> &'static str {
    match kind {
        FieldKind::Text => "text",
        FieldKind::Number => "number",
        FieldKind::Data => "date",
        FieldKind::Boolean => "yes or no",
        FieldKind::Attachment => "attachment",
        FieldKind::Option => "option",
    }
}
