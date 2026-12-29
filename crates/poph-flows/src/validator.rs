use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use poph_types::FieldKind;

use crate::diagnostics::{Code, Diagnostic};
use crate::ir::{Component, Destination, DocumentSource, Effect, Ir, Rule, Step};

pub const MAX_NODES: usize = crate::compiler::form::MAX_NODES;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Department {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resolution {
    pub name: String,
    #[serde(rename = "department_id")]
    pub department_id: Option<String>,
}

pub fn validate(ir: &Ir) -> Vec<Diagnostic> {
    let mut validator = Validator::new(ir);
    validator.check_steps();
    validator.check_decisions();
    validator.check_components();
    validator.check_component_route();
    validator.check_ends();
    validator.check_start();
    validator.check_cycle();
    validator.check_reachability();
    validator.check_limit();
    validator.check_field_usage();
    validator.check_def_usage();
    validator.diagnostics
}

pub fn resolve_departments(
    ir: &Ir,
    departments: &[Department],
) -> (Vec<Resolution>, Vec<Diagnostic>) {
    let mut citations: Vec<(String, String)> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut citar = |name: &str, path: String| {
        let key = same_key(name);
        if seen.insert(key) {
            citations.push((name.trim().to_owned(), path));
        }
    };

    for (i, step) in ir.steps.iter().enumerate() {
        let base = stage_path(i, step);
        for (j, effect) in step.on_enter.iter().enumerate() {
            if let Effect::Forward { department } = effect {
                citar(department, sub(&base, &format!("on_enter[{j}]")));
            }
        }
        for (j, action) in step.actions.iter().enumerate() {
            let path_action = sub(&base, &format!("actions[{j}]"));
            for (k, effect) in action.effects.iter().enumerate() {
                if let Effect::Forward { department } = effect {
                    citar(department, sub(&path_action, &format!("effects[{k}]")));
                }
            }
        }
    }

    let mut resolutions = Vec::with_capacity(citations.len());
    let mut diagnostics = Vec::new();
    for (name, path) in citations {
        let findings: Vec<&Department> = departments
            .iter()
            .filter(|department| same_key(&department.name) == same_key(&name))
            .collect();
        let resolution = match findings.as_slice() {
            [single] => Resolution {
                name,
                department_id: Some(single.id.clone()),
            },
            [] => {
                diagnostics.push(Diagnostic::warning_at(
                    Code::UnknownDepartment,
                    format!(
                        "The forwarding sends the service to department `{name}`, which does not exist in this organisation: the effect will fail in the conversation. Check the department name."
                    ),
                    path,
                ));
                Resolution {
                    name,
                    department_id: None,
                }
            }
            several => {
                diagnostics.push(Diagnostic::warning_at(
                    Code::UnknownDepartment,
                    format!(
                        "The forwarding sends the service to `{name}`, but there are {} departments with that name in the organisation: rename one of them so the forwarding has a destination. The effect will fail in the conversation.",
                        several.len()
                    ),
                    path,
                ));
                Resolution {
                    name,
                    department_id: None,
                }
            }
        };
        resolutions.push(resolution);
    }

    (resolutions, diagnostics)
}

fn stage_path(index: usize, step: &Step) -> String {
    format!("steps[{index}] (id \"{}\")", step.id)
}

fn decision_path(index: usize, decision: &crate::ir::Decision) -> String {
    format!("decisions[{index}] (id \"{}\")", decision.id)
}

fn component_path(index: usize, component: &Component) -> String {
    format!("components[{index}] (id \"{}\")", component.id())
}

fn sub(base: &str, piece: &str) -> String {
    if base.is_empty() {
        piece.to_owned()
    } else {
        format!("{base} > {piece}")
    }
}

fn same_key(name: &str) -> String {
    name.trim().to_lowercase()
}

struct Validator<'a> {
    ir: &'a Ir,
    steps: BTreeMap<&'a str, usize>,
    decisions: BTreeMap<&'a str, usize>,
    components: BTreeMap<&'a str, usize>,
    ends: BTreeMap<&'a str, usize>,
    defs: BTreeMap<&'a str, usize>,
    read: BTreeMap<&'a str, BTreeSet<&'a str>>,
    required: BTreeMap<&'a str, BTreeSet<&'a str>>,
    used: BTreeSet<&'a str>,
    diagnostics: Vec<Diagnostic>,
}

impl<'a> Validator<'a> {
    fn new(ir: &'a Ir) -> Self {
        let mut validator = Self {
            ir,
            steps: BTreeMap::new(),
            decisions: BTreeMap::new(),
            components: BTreeMap::new(),
            ends: BTreeMap::new(),
            defs: BTreeMap::new(),
            read: BTreeMap::new(),
            required: BTreeMap::new(),
            used: BTreeSet::new(),
            diagnostics: Vec::new(),
        };
        for (i, step) in ir.steps.iter().enumerate() {
            validator.steps.entry(step.id.as_str()).or_insert(i);
        }
        for (i, decision) in ir.decisions.iter().enumerate() {
            validator.decisions.entry(decision.id.as_str()).or_insert(i);
        }
        for (i, component) in ir.components.iter().enumerate() {
            validator.components.entry(component.id()).or_insert(i);
        }
        for (i, end) in ir.ends.iter().enumerate() {
            validator.ends.entry(end.id.as_str()).or_insert(i);
        }
        for (i, def) in ir.defs.iter().enumerate() {
            validator.defs.entry(def.name.as_str()).or_insert(i);
        }
        validator
    }

    fn error_at(&mut self, code: Code, message: impl Into<String>, path: impl Into<String>) {
        self.diagnostics
            .push(Diagnostic::error_at(code, message, path));
    }

    fn warning_at(&mut self, code: Code, message: impl Into<String>, path: impl Into<String>) {
        self.diagnostics
            .push(Diagnostic::warning_at(code, message, path));
    }

    fn check_steps(&mut self) {
        let ir = self.ir;
        for (i, step) in ir.steps.iter().enumerate() {
            let base = stage_path(i, step);
            if self.steps.get(step.id.as_str()) != Some(&i) {
                self.error_at(
                    Code::DuplicateId,
                    format!(
                        "The id `{}` is declared twice. Every step, decision, field and action has a unique id in its scope.",
                        step.id
                    ),
                    base.clone(),
                );
            } else if self.decisions.contains_key(step.id.as_str()) {
                self.error_at(
                    Code::DuplicateId,
                    format!(
                        "The id `{}` is both a step and a decision: a destination would not know where to go. Use different ids.",
                        step.id
                    ),
                    base.clone(),
                );
            } else if self.components.contains_key(step.id.as_str()) {
                self.error_at(
                    Code::DuplicateId,
                    format!(
                        "The id `{}` is both a step and a component: a destination would not know where to go. Use different ids.",
                        step.id
                    ),
                    base.clone(),
                );
            }

            self.check_fields(step, &base);
            self.check_actions(step, &base);
            self.check_variables(step, &base);

            if step.actions.is_empty() {
                self.warning_at(
                    Code::StageWithoutAction,
                    format!(
                        "Step `{}` has no `action(...)`: the conversation does not leave it. Add an action with `goes_to`.",
                        step.id
                    ),
                    base.clone(),
                );
            }

            if !step.actions.is_empty() && step.actions.iter().all(|action| action.actor.is_some())
            {
                for actor in &step.action_actors {
                    if step
                        .actions
                        .iter()
                        .any(|action| action.actor == Some(*actor))
                    {
                        continue;
                    }
                    self.warning_at(
                        Code::ActorWithoutAction,
                        format!(
                            "Step `{}` allows `{}`, but no action belongs to it: in practice it has nothing to do here.",
                            step.id,
                            actor.as_text()
                        ),
                        sub(&base, "actors_action"),
                    );
                }
            }
        }
    }

    fn check_fields(&mut self, step: &'a Step, base: &str) {
        let mut ids: BTreeSet<&str> = BTreeSet::new();
        for (j, field) in step.fields.iter().enumerate() {
            let path = sub(base, &format!("fields[{j}]"));
            if !ids.insert(field.id.as_str()) {
                self.error_at(
                    Code::DuplicateId,
                    format!(
                        "The field `{}` is declared twice in step `{}`.",
                        field.id, step.id
                    ),
                    path.clone(),
                );
            }
            match field.kind {
                FieldKind::Option => {
                    if field.options.len() < 2 {
                        self.error_at(
                            Code::InvalidOptions,
                            format!(
                                "Field `{}.{}` has kind `option` and needs at least two options; it has {}.",
                                step.id,
                                field.id,
                                field.options.len()
                            ),
                            path,
                        );
                    } else if duplicates(&field.options) {
                        self.error_at(
                            Code::InvalidOptions,
                            format!(
                                "Field `{}.{}` repeats an option: the options must be different from each other.",
                                step.id, field.id
                            ),
                            path,
                        );
                    }
                }
                _ if !field.options.is_empty() => {
                    self.error_at(
                        Code::InvalidOptions,
                        format!(
                            "Field `{}.{}` has kind `{}` and does not accept `options`: that only applies to kind `option`.",
                            step.id,
                            field.id,
                            field.kind.as_text()
                        ),
                        path,
                    );
                }
                _ => {}
            }
        }
    }

    fn check_actions(&mut self, step: &'a Step, base: &str) {
        let mut ids: BTreeSet<&str> = BTreeSet::new();
        for (j, action) in step.actions.iter().enumerate() {
            let path = sub(base, &format!("actions[{j}]"));
            if !ids.insert(action.id.as_str()) {
                self.error_at(
                    Code::DuplicateId,
                    format!(
                        "The action `{}` is declared twice in step `{}`.",
                        action.id, step.id
                    ),
                    path.clone(),
                );
            }
            let context = format!("Action `{}.{}`", step.id, action.id);

            for required in &action.requires {
                if step.fields.iter().any(|field| field.id == *required) {
                    self.required
                        .entry(step.id.as_str())
                        .or_default()
                        .insert(required.as_str());
                } else {
                    self.error_at(
                        Code::UnknownRequirement,
                        format!(
                            "{context} requires `{required}`, which is not a field of step `{}`.",
                            step.id
                        ),
                        sub(&path, "requires"),
                    );
                }
            }

            if let Some(actor) = action.actor
                && !step.action_actors.contains(&actor)
            {
                let allowed: Vec<&str> = step.action_actors.iter().map(|a| a.as_text()).collect();
                self.error_at(
                    Code::InvalidRuleOrActor,
                    format!(
                        "{context} belongs to actor `{}`, which is not in `actors` of step `{}` (there are: {}).",
                        actor.as_text(),
                        step.id,
                        if allowed.is_empty() {
                            "none".to_owned()
                        } else {
                            allowed.join(", ")
                        }
                    ),
                    sub(&path, "actor"),
                );
            }

            self.check_destination(&action.goes_to, &sub(&path, "goes_to"), &context);
        }
    }

    fn check_variables(&mut self, step: &'a Step, base: &str) {
        for (j, effect) in step.on_enter.iter().enumerate() {
            let path = sub(base, &format!("on_enter[{j}]"));
            self.check_effect_shape(effect, &path);
            self.check_effect_variables(effect, &path, Some(step));
        }
        for (j, action) in step.actions.iter().enumerate() {
            let path_action = sub(base, &format!("actions[{j}]"));
            for (k, effect) in action.effects.iter().enumerate() {
                let path = sub(&path_action, &format!("effects[{k}]"));
                self.check_effect_shape(effect, &path);
                self.check_effect_variables(effect, &path, None);
            }
        }
    }

    fn check_effect_shape(&mut self, effect: &Effect, path: &str) {
        let Effect::SyncCalendar {
            operation,
            start,
            end,
            title,
            location,
            executor,
        } = effect
        else {
            return;
        };
        let operation = operation.trim();
        if !matches!(operation, "create" | "update" | "remove") {
            self.error_at(
                Code::InvalidEffect,
                format!(
                    "`sync_calendar` does not have operation `{operation}`: use `create`, `update` or `remove`."
                ),
                sub(path, "operation"),
            );
            return;
        }
        if operation == "remove" {
            let extras: Vec<&str> = [
                ("start", start),
                ("end", end),
                ("title", title),
                ("location", location),
                ("executor", executor),
            ]
            .into_iter()
            .filter_map(|(field, value)| {
                value
                    .as_deref()
                    .map(str::trim)
                    .filter(|text| !text.is_empty())
                    .map(|_| field)
            })
            .collect();
            if !extras.is_empty() {
                self.error_at(
                    Code::InvalidEffect,
                    format!(
                        "`sync_calendar(\"remove\")` does not accept other arguments (got {}): removing the event uses only the operation.",
                        extras.join(", ")
                    ),
                    path,
                );
            }
            return;
        }
        use crate::engine::CalendarIssue;
        match crate::engine::calendar_window_issue(operation, start.as_deref(), end.as_deref()) {
            None => {}
            Some(CalendarIssue::MissingStart) => self.error_at(
                Code::InvalidEffect,
                format!(
                    "`sync_calendar(\"{operation}\")` needs `start`, which is required in create and update."
                ),
                sub(path, "start"),
            ),
            Some(CalendarIssue::MalformedStart) => self.error_at(
                Code::InvalidEffect,
                format!(
                    "The `start` of `sync_calendar` is `{}`, which is not ISO 8601 with an offset: use `YYYY-MM-DDTHH:MM:SS-03:00` (or a variable that resolves to that format).",
                    start.as_deref().unwrap_or_default().trim()
                ),
                sub(path, "start"),
            ),
            Some(CalendarIssue::MalformedEnd) => self.error_at(
                Code::InvalidEffect,
                format!(
                    "The `end` of `sync_calendar` is `{}`, which is not ISO 8601 with an offset: use `YYYY-MM-DDTHH:MM:SS-03:00` or leave it empty.",
                    end.as_deref().unwrap_or_default().trim()
                ),
                sub(path, "end"),
            ),
            Some(CalendarIssue::EndNotAfterStart) => self.error_at(
                Code::InvalidEffect,
                format!(
                    "The `end` of `sync_calendar` (`{}`) is not after the `start` (`{}`): fix the event window.",
                    end.as_deref().unwrap_or_default().trim(),
                    start.as_deref().unwrap_or_default().trim()
                ),
                sub(path, "end"),
            ),
        }
    }

    fn check_effect_variables(
        &mut self,
        effect: &Effect,
        path: &str,
        to_enter_of_stage: Option<&'a Step>,
    ) {
        for (field, text, what) in effect_texts(effect) {
            self.check_text_variables(field, text, what, path, to_enter_of_stage);
        }
    }

    fn check_text_variables(
        &mut self,
        field: &str,
        text: &str,
        what: &str,
        path: &str,
        to_enter_of_stage: Option<&'a Step>,
    ) {
        let path = sub(path, field);
        let ir = self.ir;
        for variable in crate::compiler::form::variables(text) {
            let Some((prefix, name)) = variable.split_once('.') else {
                self.error_at(
                    Code::InvalidVariable,
                    format!(
                        "The {what} uses `{{{variable}}}`, which does not exist. The variables are `{{step.field}}`, `{{case.id}}` and `{{client.peer}}`."
                    ),
                    path.clone(),
                );
                continue;
            };
            if variable == "case.id" || variable == "client.peer" {
                continue;
            }
            if prefix == "case" || prefix == "client" {
                self.error_at(
                    Code::InvalidVariable,
                    format!(
                        "The {what} uses `{{{variable}}}`, which does not exist. The variables are `{{step.field}}`, `{{case.id}}` and `{{client.peer}}`."
                    ),
                    path.clone(),
                );
                continue;
            }
            let Some(index) = self.steps.get(prefix).copied() else {
                self.warning_at(
                    Code::VariableWithoutField,
                    format!(
                        "The {what} uses `{{{variable}}}`, but step `{prefix}` does not exist: it comes out empty in the conversation."
                    ),
                    path.clone(),
                );
                continue;
            };
            if !ir.steps[index].fields.iter().any(|c| c.id == name) {
                self.warning_at(
                    Code::VariableWithoutField,
                    format!(
                        "The {what} uses `{{{variable}}}`, but step `{prefix}` does not have field `{name}`: it comes out empty in the conversation."
                    ),
                    path.clone(),
                );
                continue;
            }
            if let Some(current) = to_enter_of_stage
                && current.id == prefix
            {
                self.warning_at(
                    Code::VariableFromOwnStep,
                    format!(
                        "`on_enter` of step `{}` uses `{{{variable}}}`, which is only filled inside the step itself: the message comes out with empty text.",
                        current.id
                    ),
                    path.clone(),
                );
            }
        }
    }

    fn check_decisions(&mut self) {
        let ir = self.ir;
        for (i, decision) in ir.decisions.iter().enumerate() {
            let base = decision_path(i, decision);
            if self.decisions.get(decision.id.as_str()) != Some(&i) {
                self.error_at(
                    Code::DuplicateId,
                    format!(
                        "The id `{}` is declared twice among the flow decisions.",
                        decision.id
                    ),
                    base.clone(),
                );
            } else if self.steps.contains_key(decision.id.as_str()) {
                self.error_at(
                    Code::DuplicateId,
                    format!(
                        "The id `{}` is both a decision and a step: a destination would not know where to go. Use different ids.",
                        decision.id
                    ),
                    base.clone(),
                );
            } else if self.components.contains_key(decision.id.as_str()) {
                self.error_at(
                    Code::DuplicateId,
                    format!(
                        "The id `{}` is both a decision and a component: a destination would not know where to go. Use different ids.",
                        decision.id
                    ),
                    base.clone(),
                );
            }
            let context = format!("Decision `{}`", decision.id);
            self.check_destination(&decision.then, &sub(&base, "then"), &context);
            self.check_destination(&decision.otherwise, &sub(&base, "otherwise"), &context);
            self.check_rule(&decision.condition, &sub(&base, "condition"), &context);
        }
    }

    fn check_components(&mut self) {
        let ir = self.ir;
        if ir.components.is_empty() {
            return;
        }
        let availability = crate::availability::availability(ir);
        for (i, component) in ir.components.iter().enumerate() {
            let Component::SendDocument {
                id,
                document,
                values,
                goes_to,
                ..
            } = component;
            let base = component_path(i, component);
            if self.components.get(id.as_str()) != Some(&i) {
                self.error_at(
                    Code::DuplicateId,
                    format!(
                        "The id `{id}` is declared twice among the flow components. Every step, decision and component has a unique id in the flow."
                    ),
                    base.clone(),
                );
            } else if self.steps.contains_key(id.as_str()) {
                self.error_at(
                    Code::DuplicateId,
                    format!(
                        "The id `{id}` is both a component and a step: a destination would not know where to go. Use different ids."
                    ),
                    base.clone(),
                );
            } else if self.decisions.contains_key(id.as_str()) {
                self.error_at(
                    Code::DuplicateId,
                    format!(
                        "The id `{id}` is both a component and a decision: a destination would not know where to go. Use different ids."
                    ),
                    base.clone(),
                );
            }

            if document.trim().is_empty() {
                self.error_at(
                    Code::DocumentDeclaration,
                    format!(
                        "Component `{id}` has no document chosen: choose the id of the document to send."
                    ),
                    sub(&base, "document"),
                );
            }

            let context = format!("Component `{id}`");
            self.check_destination(goes_to, &sub(&base, "goes_to"), &context);

            let component_availability = availability.get(id.as_str());
            let mut seen_fields: BTreeSet<&str> = BTreeSet::new();
            for (j, value) in values.iter().enumerate() {
                let path = sub(&base, &format!("values[{j}]"));
                if value.field.trim().is_empty() {
                    self.error_at(
                        Code::DocumentDeclaration,
                        format!("Component `{id}` has a value with an empty field key."),
                        path,
                    );
                    continue;
                }
                if !seen_fields.insert(value.field.as_str()) {
                    self.error_at(
                        Code::DocumentDeclaration,
                        format!(
                            "Component `{id}` maps field `{}` more than once: each document field has a single entry in `values`.",
                            value.field
                        ),
                        path,
                    );
                    continue;
                }
                let (source_path, equals) = match &value.source {
                    DocumentSource::Collected { path } => (path.as_str(), false),
                    DocumentSource::CollectedEquals { path, .. } => (path.as_str(), true),
                    DocumentSource::Fixed { .. }
                    | DocumentSource::FixedMark { .. }
                    | DocumentSource::Blank => continue,
                };
                self.check_component_source(
                    id,
                    &value.field,
                    source_path,
                    equals,
                    &path,
                    component_availability,
                );
            }
        }
    }

    fn check_component_source(
        &mut self,
        component_id: &str,
        field: &str,
        source_path: &str,
        equals: bool,
        path: &str,
        component_availability: Option<&crate::availability::Availability>,
    ) {
        let ir = self.ir;
        let Some((step_id, field_id)) = source_path.split_once('.') else {
            self.error_at(
                Code::UnknownSource,
                format!(
                    "Component `{component_id}` uses `{source_path}` as origin for field `{field}`; use `step.field`, for example `collect.name`."
                ),
                path,
            );
            return;
        };
        if step_id.is_empty() || field_id.is_empty() || field_id.contains('.') {
            self.error_at(
                Code::UnknownSource,
                format!(
                    "Component `{component_id}` uses `{source_path}` as origin for field `{field}`; use `step.field`, for example `collect.name`."
                ),
                path,
            );
            return;
        }
        let Some(index) = self.steps.get(step_id).copied() else {
            self.error_at(
                Code::UnknownSource,
                format!(
                    "Component `{component_id}` uses `{source_path}` as origin for field `{field}`, but step `{step_id}` does not exist."
                ),
                path,
            );
            return;
        };
        let Some(field_info) = ir.steps[index]
            .fields
            .iter()
            .find(|existing| existing.id == field_id)
        else {
            self.error_at(
                Code::UnknownSource,
                format!(
                    "Component `{component_id}` uses `{source_path}` as origin for field `{field}`, but step `{step_id}` does not have field `{field_id}`."
                ),
                path,
            );
            return;
        };
        let field_kind = field_info.kind;
        self.read
            .entry(ir.steps[index].id.as_str())
            .or_default()
            .insert(field_info.id.as_str());
        if field_kind == FieldKind::Attachment {
            self.error_at(
                Code::IncompatibleSource,
                format!(
                    "Component `{component_id}` uses `{source_path}` as origin for field `{field}`, but an attachment cannot fill a document field."
                ),
                path,
            );
            return;
        }
        if equals && field_kind != FieldKind::Option {
            self.error_at(
                Code::IncompatibleSource,
                format!(
                    "Component `{component_id}` uses `equals` with `{source_path}` for field `{field}`, but `{source_path}` is `{}`: `equals` only applies to an option field.",
                    field_kind.as_text()
                ),
                path,
            );
            return;
        }
        let Some(availability) = component_availability else {
            return;
        };
        if !availability.reachable {
            return;
        }
        let key = format!("{step_id}.{field_id}");
        if !availability.is_possible(&key) {
            self.error_at(
                Code::UnknownSource,
                format!(
                    "Component `{component_id}` uses `{source_path}` as origin for field `{field}`, but no path visits step `{step_id}` before it: the field is not available before this point."
                ),
                path,
            );
            return;
        }
        if !availability.is_guaranteed(&key) {
            self.warning_at(
                Code::OptionalSource,
                format!(
                    "Component `{component_id}` uses `{source_path}` as origin for field `{field}`, but some paths reach it without requiring `{source_path}` in an action: the field may come out blank."
                ),
                path,
            );
        }
    }

    fn check_component_route(&mut self) {
        let ir = self.ir;
        if ir.components.is_empty() {
            return;
        }
        let mut graph: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for decision in &ir.decisions {
            let mut edges: Vec<&str> = Vec::new();
            for destination in [&decision.then, &decision.otherwise] {
                if let Destination::Decision { id } | Destination::Component { id } = destination {
                    edges.push(id.as_str());
                }
            }
            graph.insert(decision.id.as_str(), edges);
        }
        for component in &ir.components {
            let mut edges: Vec<&str> = Vec::new();
            if let Destination::Decision { id } | Destination::Component { id } =
                component.goes_to()
            {
                edges.push(id.as_str());
            }
            graph.insert(component.id(), edges);
        }

        let mut found: Option<Vec<String>> = None;
        for component in &ir.components {
            if found.is_some() {
                break;
            }
            let mut state: BTreeMap<String, u8> = BTreeMap::new();
            let mut path: Vec<String> = Vec::new();
            self.visit_component_route(component.id(), &graph, &mut state, &mut path, &mut found);
        }
        let Some(cycle) = found else { return };
        let first_component = cycle
            .iter()
            .find(|node| self.components.contains_key(node.as_str()))
            .cloned()
            .unwrap_or_default();
        let index = self
            .components
            .get(first_component.as_str())
            .copied()
            .unwrap_or(0);
        let path = ir
            .components
            .get(index)
            .map(|component| component_path(index, component))
            .unwrap_or_else(|| "components".to_owned());
        self.error_at(
            Code::ComponentRoute,
            format!(
                "The components form a cycle without passing through a step ({}): a flow cannot loop back to a component without going through a step.",
                cycle.join(" → ")
            ),
            path,
        );
    }

    fn visit_component_route(
        &self,
        node: &str,
        graph: &BTreeMap<&str, Vec<&str>>,
        state: &mut BTreeMap<String, u8>,
        path: &mut Vec<String>,
        found: &mut Option<Vec<String>>,
    ) {
        if found.is_some() || !graph.contains_key(node) {
            return;
        }
        match state.get(node).copied().unwrap_or(0) {
            1 => {
                let mut cycle: Vec<String> = path
                    .iter()
                    .skip_while(|current| current.as_str() != node)
                    .cloned()
                    .collect();
                cycle.push(node.to_owned());
                if cycle
                    .iter()
                    .any(|current| self.components.contains_key(current.as_str()))
                {
                    *found = Some(cycle);
                }
                return;
            }
            2 => return,
            _ => {}
        }
        state.insert(node.to_owned(), 1);
        path.push(node.to_owned());
        if let Some(destinations) = graph.get(node) {
            for destination in destinations {
                self.visit_component_route(destination, graph, state, path, found);
            }
        }
        path.pop();
        state.insert(node.to_owned(), 2);
    }

    fn check_rule(&mut self, rule: &'a Rule, path: &str, context: &str) {
        match rule {
            Rule::Equal { field, value } => {
                self.check_leaf(field, Some(value), "equal", path, context)
            }
            Rule::Different { field, value } => {
                self.check_leaf(field, Some(value), "different", path, context)
            }
            Rule::Greater { field, value } => {
                self.check_leaf(field, Some(value), "greater", path, context)
            }
            Rule::Less { field, value } => {
                self.check_leaf(field, Some(value), "less", path, context)
            }
            Rule::Contains { field, value } => {
                self.check_leaf(field, Some(value), "contains", path, context)
            }
            Rule::Empty { field } => self.check_leaf(field, None, "empty", path, context),
            Rule::Function { name } => {
                self.used.insert(name.as_str());
                if !self.defs.contains_key(name.as_str()) {
                    self.error_at(
                        Code::InvalidRuleOrActor,
                        format!("{context} uses `function(\"{name}\")`, but there is no `def {name}(data)` in this flow."),
                        path,
                    );
                }
            }
            Rule::AllOf { args } | Rule::AnyOf { args } | Rule::Not { args } => {
                self.check_group(rule, args, path, context);
            }
        }
    }

    fn check_group(&mut self, rule: &'a Rule, args: &'a [Rule], path: &str, context: &str) {
        if matches!(rule, Rule::Not { .. }) && args.len() != 1 {
            self.error_at(
                Code::MalformedCombinator,
                format!(
                    "`not_` receives exactly one condition; {context} uses {}.",
                    args.len()
                ),
                path,
            );
        }
        if matches!(rule, Rule::AllOf { .. } | Rule::AnyOf { .. }) && args.len() < 2 {
            self.error_at(
                Code::MalformedCombinator,
                format!(
                    "`{}` needs at least two conditions; {context} uses {}.",
                    if matches!(rule, Rule::AllOf { .. }) {
                        "all_of"
                    } else {
                        "any_of"
                    },
                    args.len()
                ),
                path,
            );
        }

        let leaves: Vec<(&str, Option<&str>, &str)> = args.iter().filter_map(leaf_key).collect();
        if matches!(rule, Rule::AllOf { .. }) {
            for (i, a) in leaves.iter().enumerate() {
                for b in leaves.iter().skip(i + 1) {
                    let opostas =
                        matches!((a.2, b.2), ("equal", "different") | ("different", "equal"));
                    if a.0 == b.0 && a.1 == b.1 && opostas {
                        self.warning_at(
                            Code::ContradictoryCondition,
                            format!(
                                "{context} cannot be true with `{}` equal and different from `{}` at the same time.",
                                a.0,
                                a.1.unwrap_or("")
                            ),
                            path,
                        );
                        break;
                    }
                }
            }
        }
        if matches!(rule, Rule::AnyOf { .. }) {
            for (i, a) in args.iter().enumerate() {
                if args.iter().skip(i + 1).any(|b| b == a) {
                    self.warning_at(
                        Code::ContradictoryCondition,
                        format!(
                            "{context} repeats the same test twice in the same disjunction (`any_of`)."
                        ),
                        path,
                    );
                    break;
                }
            }
        }

        for (k, child) in args.iter().enumerate() {
            self.check_rule(child, &sub(path, &format!("args[{k}]")), context);
        }
    }

    fn check_leaf(
        &mut self,
        field: &str,
        value: Option<&str>,
        kind: &str,
        path: &str,
        context: &str,
    ) {
        let Some((stage_id, field_id)) = field.split_once('.') else {
            self.error_at(
                Code::MalformedCombinator,
                format!(
                    "{context} compares `{field}`; use `step.field`, for example `collect.address`."
                ),
                path,
            );
            return;
        };
        if stage_id.is_empty() || field_id.is_empty() || field_id.contains('.') {
            self.error_at(
                Code::MalformedCombinator,
                format!(
                    "{context} compares `{field}`; use `step.field`, with lowercase ids (for example `collect.address`)."
                ),
                path,
            );
            return;
        }
        let ir = self.ir;
        let Some(index) = self.steps.get(stage_id).copied() else {
            self.error_at(
                Code::UnknownField,
                format!("{context} compares `{field}`, but step `{stage_id}` does not exist."),
                path,
            );
            return;
        };
        let Some(field_info) = ir.steps[index].fields.iter().find(|c| c.id == field_id) else {
            self.error_at(
                Code::UnknownField,
                format!(
                    "{context} compares `{field}`, but step `{stage_id}` does not have field `{field_id}`."
                ),
                path,
            );
            return;
        };
        let (field_kind, options) = (field_info.kind, field_info.options.clone());
        self.read
            .entry(ir.steps[index].id.as_str())
            .or_default()
            .insert(field_info.id.as_str());

        match kind {
            "equal" | "different" => {
                if let Some(value) = value
                    && !options.is_empty()
                    && !options.iter().any(|o| o == value)
                {
                    self.warning_at(
                        Code::OutsideOptions,
                        format!(
                            "{context} compares `{field}` with `{value}`, which is not one of the options ({}): the test never matches.",
                            options.join(", ")
                        ),
                        path,
                    );
                }
            }
            "greater" | "less" if field_kind != FieldKind::Number => {
                self.warning_at(
                    Code::TextComparison,
                    format!(
                        "{context} uses `{kind}` with `{field}`, but the field is `{}`: change the kind to `number` or use `equal`.",
                        field_kind.as_text()
                    ),
                    path,
                );
            }
            _ => {}
        }
    }

    fn check_destination(&mut self, destination: &Destination, path: &str, context: &str) {
        match destination {
            Destination::Step { id } => {
                if !self.steps.contains_key(id.as_str()) {
                    self.error_at(
                        Code::UnknownDestination,
                        format!(
                            "{context} goes to step `{id}`, which does not exist. Use the id of a step or a decision."
                        ),
                        path,
                    );
                }
            }
            Destination::Decision { id } => {
                if !self.decisions.contains_key(id.as_str()) {
                    self.error_at(
                        Code::UnknownDestination,
                        format!(
                            "{context} goes to decision `{id}`, which does not exist. Use the id of a step or a decision."
                        ),
                        path,
                    );
                }
            }
            Destination::Component { id } => {
                if !self.components.contains_key(id.as_str()) {
                    self.error_at(
                        Code::UnknownDestination,
                        format!(
                            "{context} goes to component `{id}`, which does not exist. Use the id of a step, a decision or a component."
                        ),
                        path,
                    );
                }
            }
            Destination::End {
                id,
                result,
                ends_service,
            } => match self.ends.get(id.as_str()).copied() {
                None => self.error_at(
                    Code::UnknownDestination,
                    format!(
                        "{context} ends at end `{id}`, which is not declared in `ends` of this flow."
                    ),
                    path,
                ),
                Some(index) => {
                    let end = &self.ir.ends[index];
                    if end.result != *result
                        || end.ends_service != *ends_service
                    {
                        self.error_at(
                            Code::DivergentEnd,
                            format!(
                                "End `{id}` says one thing here and another in `ends[{index}]` ({}): use the same `end(...)` declaration in both places.",
                                if end.result != *result {
                                    "the result is different"
                                } else {
                                    "the `ends_service` is different"
                                }
                            ),
                            path.to_owned(),
                        );
                    }
                }
            },
        }
    }

    fn check_ends(&mut self) {
        let ir = self.ir;
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        for (i, end) in ir.ends.iter().enumerate() {
            if !seen.insert(end.id.as_str()) {
                self.error_at(
                    Code::DuplicateId,
                    format!(
                        "End `{}` is declared twice in `ends`; use the same declaration in both places.",
                        end.id
                    ),
                    format!("ends[{i}] (id \"{}\")", end.id),
                );
            }
        }
    }

    fn check_start(&mut self) {
        if self.ir.start.is_empty() {
            self.error_at(
                Code::UnknownDestination,
                "The flow does not declare the start step. Give the id of the step where the conversation starts.",
                "start",
            );
        } else if self.components.contains_key(self.ir.start.as_str()) {
            let id = self.ir.start.clone();
            self.error_at(
                Code::ComponentRoute,
                format!(
                    "`start = \"{id}\"` points to component `{id}`: a component cannot be the start of the flow. Start at a step."
                ),
                "start",
            );
        } else if !self.steps.contains_key(self.ir.start.as_str()) {
            self.error_at(
                Code::UnknownDestination,
                format!(
                    "The flow starts at `{}`, which is not a step of this flow. Use the id of a step.",
                    self.ir.start
                ),
                "start",
            );
        }
    }

    fn check_cycle(&mut self) {
        let ir = self.ir;
        let mut graph: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for decision in &ir.decisions {
            let mut arestas: Vec<&str> = Vec::new();
            for destination in [&decision.then, &decision.otherwise] {
                if let Destination::Decision { id } = destination {
                    arestas.push(id.as_str());
                }
            }
            graph.insert(decision.id.as_str(), arestas);
        }
        let Some(cycle) = find_cycle(&graph) else {
            return;
        };
        let first = cycle.first().map(String::as_str).unwrap_or("");
        let index = self.decisions.get(first).copied().unwrap_or(0);
        let path = ir
            .decisions
            .get(index)
            .map(|decision| decision_path(index, decision))
            .unwrap_or_else(|| "decisions".to_owned());
        self.error_at(
            Code::DecisionCycle,
            format!(
                "The decisions form a cycle ({}): a flow cannot go back to a decision already evaluated.",
                cycle.join(" → ")
            ),
            path,
        );
    }

    fn check_reachability(&mut self) {
        let ir = self.ir;
        let start = ir.start.as_str();
        if start.is_empty() || !self.steps.contains_key(start) {
            return;
        }
        let mut graph: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for step in &ir.steps {
            let arestas = graph.entry(step.id.as_str()).or_default();
            for action in &step.actions {
                if let Some(id) = action.goes_to.is_open() {
                    arestas.push(id);
                }
            }
        }
        for decision in &ir.decisions {
            let arestas = graph.entry(decision.id.as_str()).or_default();
            for destination in [&decision.then, &decision.otherwise] {
                if let Some(id) = destination.is_open() {
                    arestas.push(id);
                }
            }
        }
        for component in &ir.components {
            let arestas = graph.entry(component.id()).or_default();
            if let Some(id) = component.goes_to().is_open() {
                arestas.push(id);
            }
        }

        let mut reached: BTreeSet<&str> = BTreeSet::new();
        let mut pilha = vec![start];
        while let Some(no) = pilha.pop() {
            if !reached.insert(no) {
                continue;
            }
            if let Some(destinations) = graph.get(no) {
                for destination in destinations {
                    pilha.push(destination);
                }
            }
        }

        for (i, step) in ir.steps.iter().enumerate() {
            if !reached.contains(step.id.as_str()) {
                self.warning_at(
                    Code::Unreachable,
                    format!(
                        "Step `{}` is not reachable from `start = \"{start}\"`. Check the `goes_to`.",
                        step.id
                    ),
                    stage_path(i, step),
                );
            }
        }
        for (i, decision) in ir.decisions.iter().enumerate() {
            if !reached.contains(decision.id.as_str()) {
                self.warning_at(
                    Code::Unreachable,
                    format!(
                        "Decision `{}` is not reachable from `start = \"{start}\"`. Check the `goes_to` and the `then`/`otherwise` branches.",
                        decision.id
                    ),
                    decision_path(i, decision),
                );
            }
        }
        for (i, component) in ir.components.iter().enumerate() {
            if !reached.contains(component.id()) {
                self.warning_at(
                    Code::Unreachable,
                    format!(
                        "Component `{}` is not reachable from `start = \"{start}\"`. Check the `goes_to`.",
                        component.id()
                    ),
                    component_path(i, component),
                );
            }
        }
    }

    fn check_limit(&mut self) {
        let nodes = self.ir.steps.len()
            + self.ir.decisions.len()
            + self.ir.components.len()
            + self.ir.ends.len();
        if nodes > MAX_NODES {
            self.error_at(
                Code::NodeLimit,
                format!(
                    "The flow has {nodes} nodes and the limit is {MAX_NODES}. Merge similar steps or split the flow."
                ),
                format!("flow (id \"{}\")", self.ir.flow.id),
            );
        }
    }

    fn check_field_usage(&mut self) {
        let ir = self.ir;
        for (i, step) in ir.steps.iter().enumerate() {
            let base = stage_path(i, step);
            for (j, field) in step.fields.iter().enumerate() {
                let required = self
                    .required
                    .get(step.id.as_str())
                    .is_some_and(|required| required.contains(field.id.as_str()));
                let read = self
                    .read
                    .get(step.id.as_str())
                    .is_some_and(|read| read.contains(field.id.as_str()));
                if required || read {
                    continue;
                }
                self.warning_at(
                    Code::UnusedField,
                    format!(
                        "Field `{}.{}` is not required by any action or read by any rule: nobody uses the value.",
                        step.id, field.id
                    ),
                    sub(&base, &format!("fields[{j}]")),
                );
            }
        }
    }

    fn check_def_usage(&mut self) {
        let ir = self.ir;
        let defs: Vec<(&str, usize)> = ir
            .defs
            .iter()
            .enumerate()
            .map(|(i, def)| (def.name.as_str(), i))
            .collect();
        for (name, index) in defs {
            if self.used.contains(name) {
                continue;
            }
            self.warning_at(
                Code::UnusedDef,
                format!(
                    "Function `{name}` is defined and no decision uses `function(\"{name}\")`. Call it or delete it."
                ),
                format!("defs[{index}] (name \"{name}\")"),
            );
        }
    }
}

fn effect_texts(effect: &Effect) -> Vec<(&'static str, &str, &'static str)> {
    match effect {
        Effect::MessageToCustomer { text } => {
            vec![("text", text.as_str(), "message to the customer")]
        }
        Effect::NotifyWhatsApp { message, .. } => {
            vec![("message", message.as_str(), "notification to the team")]
        }
        Effect::SyncCalendar {
            start,
            end,
            title,
            location,
            executor,
            ..
        } => [
            ("start", start),
            ("end", end),
            ("title", title),
            ("location", location),
            ("executor", executor),
        ]
        .into_iter()
        .filter_map(|(field, value)| {
            let value = value
                .as_deref()
                .map(str::trim)
                .filter(|text| !text.is_empty())?;
            Some((field, value, "calendar sync"))
        })
        .collect(),
        Effect::Forward { .. } => Vec::new(),
        Effect::SendDocument { .. } => Vec::new(),
    }
}

fn leaf_key(rule: &Rule) -> Option<(&str, Option<&str>, &'static str)> {
    match rule {
        Rule::Equal { field, value } => Some((field, Some(value), "equal")),
        Rule::Different { field, value } => Some((field, Some(value), "different")),
        Rule::Greater { field, value } => Some((field, Some(value), "greater")),
        Rule::Less { field, value } => Some((field, Some(value), "less")),
        Rule::Contains { field, value } => Some((field, Some(value), "contains")),
        Rule::Empty { field } => Some((field, None, "empty")),
        Rule::AllOf { .. } | Rule::AnyOf { .. } | Rule::Not { .. } | Rule::Function { .. } => None,
    }
}

fn duplicates(values: &[String]) -> bool {
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    values.iter().any(|value| !seen.insert(value.as_str()))
}

fn find_cycle(graph: &BTreeMap<&str, Vec<&str>>) -> Option<Vec<String>> {
    fn visit(
        no: &str,
        graph: &BTreeMap<&str, Vec<&str>>,
        state: &mut BTreeMap<String, u8>,
        path: &mut Vec<String>,
        found: &mut Option<Vec<String>>,
    ) {
        if found.is_some() || !graph.contains_key(no) {
            return;
        }
        match state.get(no).copied().unwrap_or(0) {
            1 => {
                let mut cycle: Vec<String> = path
                    .iter()
                    .skip_while(|current| current.as_str() != no)
                    .cloned()
                    .collect();
                cycle.push(no.to_owned());
                *found = Some(cycle);
                return;
            }
            2 => return,
            _ => {}
        }
        state.insert(no.to_owned(), 1);
        path.push(no.to_owned());
        if let Some(destinations) = graph.get(no) {
            for destination in destinations {
                visit(destination, graph, state, path, found);
            }
        }
        path.pop();
        state.insert(no.to_owned(), 2);
    }

    let mut state: BTreeMap<String, u8> = BTreeMap::new();
    let mut path: Vec<String> = Vec::new();
    let mut found: Option<Vec<String>> = None;
    for root in graph.keys() {
        if found.is_some() {
            break;
        }
        visit(root, graph, &mut state, &mut path, &mut found);
    }
    found
}
