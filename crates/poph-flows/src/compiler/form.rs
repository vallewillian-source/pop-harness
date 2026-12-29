use std::collections::{BTreeMap, BTreeSet};

use poph_types::{ActionActor, FieldKind};
use starlark::codemap::Span;
use starlark::syntax::AstModule;
use starlark::syntax::ast::{
    Argument, AstAssignTarget, AstExpr, AstIdent, AstLiteral, AstNoPayload, AstStmt, CallArgsP,
    Clause, DefP, Expr, Parameter, Stmt,
};

use crate::authoring::{Anchor, AnchorKind};
use crate::diagnostics::{Code, Diagnostic};
use crate::ir::{
    Action, Component, Decision, Def, Destination, DocumentSource, DocumentValue, Effect, End,
    Field, Flow, Ir, Rule, SCHEMA_VERSION, Step, Trigger,
};
use crate::language::is_allowed_name;

type ArgsAst<'a> = &'a CallArgsP<AstNoPayload>;

pub const MAX_NODES: usize = 60;
const MAX_TRIGGER_TEXT: usize = 400;
const MAX_INSTRUCTION_TEXT: usize = 1000;
const ID_MIN: usize = 2;
const ID_MAX: usize = 64;

const ARGS_FLOW: &[&str] = &["id", "name", "description", "start", "trigger"];
const ARGS_TRIGGER: &[&str] = &["when", "not_when", "examples"];
const ARGS_STEP: &[&str] = &[
    "id",
    "name",
    "instruction",
    "actors",
    "fields",
    "actions",
    "on_enter",
];
const ARGS_FIELD: &[&str] = &["id", "label", "kind", "required", "options", "help"];
const ARGS_ACTION: &[&str] = &["id", "label", "goes_to", "requires", "actor", "effects"];
const ARGS_END: &[&str] = &["id", "result", "ends_service"];
const ARGS_DECISION: &[&str] = &["id", "condition", "then", "otherwise"];
const ARGS_SEND_DOCUMENT: &[&str] = &["id", "name", "document", "message", "values", "goes_to"];
const ARGS_DOCUMENT_VALUE: &[&str] = &["source", "equals", "fixed", "blank"];
const ARGS_NOTIFY: &[&str] = &["to", "message"];
const ARGS_CALENDAR: &[&str] = &["start", "end", "title", "location", "executor"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Pos {
    line: u32,
    column: u32,
}

struct Item<'a> {
    name: Option<String>,
    expr: &'a AstExpr,
}

#[derive(Clone)]
enum RawDestination {
    Target { id: String, pos: Pos },
    End { end: End, pos: Pos, span: Span },
    Invalid,
}

#[derive(Clone)]
enum RawRule {
    Leaf {
        rule: Rule,
        pos: Pos,
    },
    Function {
        name: String,
        pos: Pos,
    },
    Group {
        rule: Rule,
        children: Vec<RawRule>,
        pos: Pos,
    },
    Invalid,
}

#[derive(Clone)]
struct RawAction {
    action: Action,
    destination: RawDestination,
}

#[derive(Clone)]
struct CollectedStep {
    step: Step,
    actions: Vec<RawAction>,
    pos: Pos,
    fields_pos: BTreeMap<String, Pos>,
}

#[derive(Clone)]
struct CollectedDecision {
    id: String,
    rule: RawRule,
    then: RawDestination,
    otherwise: RawDestination,
    pos: Pos,
}

#[derive(Clone)]
struct CollectedComponent {
    id: String,
    name: String,
    document: String,
    message: Option<String>,
    values: Vec<DocumentValue>,
    values_pos: BTreeMap<String, Pos>,
    destination: RawDestination,
    pos: Pos,
}

struct CollectedEffect {
    effect: Effect,
    texts: Vec<(String, Pos)>,
    step: String,
    on_enter: bool,
}

#[derive(Default, Clone)]
struct FieldUses {
    required: BTreeSet<String>,
    read: BTreeSet<String>,
}

struct Form<'a> {
    source: &'a str,
    module: &'a AstModule,
    diags: Vec<Diagnostic>,
    flow: Option<Flow>,
    flow_pos: Pos,
    trigger: Option<Trigger>,
    start: Option<(String, Pos)>,
    steps: Vec<CollectedStep>,
    idx_steps: BTreeMap<String, usize>,
    decisions: Vec<CollectedDecision>,
    idx_decisions: BTreeMap<String, usize>,
    components: Vec<CollectedComponent>,
    idx_components: BTreeMap<String, usize>,
    ends: Vec<End>,
    ends_pos: BTreeMap<String, Pos>,
    defs: Vec<Def>,
    pos_defs: BTreeMap<String, Pos>,
    effects: Vec<CollectedEffect>,
    uses: BTreeMap<String, FieldUses>,
    anchors: Vec<Anchor>,
}

pub(crate) fn compile(
    source: &str,
    module: &AstModule,
) -> (Option<Ir>, Vec<Diagnostic>, Vec<Anchor>) {
    let um = Pos { line: 1, column: 1 };
    let mut form = Form {
        source,
        module,
        diags: Vec::new(),
        flow: None,
        flow_pos: um,
        trigger: None,
        start: None,
        steps: Vec::new(),
        idx_steps: BTreeMap::new(),
        decisions: Vec::new(),
        idx_decisions: BTreeMap::new(),
        components: Vec::new(),
        idx_components: BTreeMap::new(),
        ends: Vec::new(),
        ends_pos: BTreeMap::new(),
        defs: Vec::new(),
        pos_defs: BTreeMap::new(),
        effects: Vec::new(),
        uses: BTreeMap::new(),
        anchors: Vec::new(),
    };
    form.collect_top();
    let ir = form.close();
    (ir, form.diags, form.anchors)
}

impl<'a> Form<'a> {
    fn pos(&self, span: Span) -> Pos {
        let resolvido = self.module.file_span(span).resolve_span();
        Pos {
            line: resolvido.begin.line as u32 + 1,
            column: resolvido.begin.column as u32 + 1,
        }
    }

    fn anchor(&mut self, path: String, kind: AnchorKind, id: String, span: Span) {
        let resolved = self.module.file_span(span).resolve_span();
        self.anchors.push(Anchor {
            path,
            kind,
            id,
            start: span.begin().get(),
            end: span.end().get(),
            line: resolved.begin.line as u32 + 1,
            column: resolved.begin.column as u32 + 1,
            end_line: resolved.end.line as u32 + 1,
            end_column: resolved.end.column as u32 + 1,
        });
    }

    fn error(&mut self, code: Code, message: impl Into<String>, pos: Pos) {
        self.diags
            .push(Diagnostic::error(code, message, pos.line, pos.column));
    }

    fn warning(&mut self, code: Code, message: impl Into<String>, pos: Pos) {
        self.diags
            .push(Diagnostic::warning(code, message, pos.line, pos.column));
    }

    fn has_error(&self) -> bool {
        self.diags.iter().any(Diagnostic::is_error)
    }

    fn collect_top(&mut self) {
        self.collect_list(self.module.statement());
    }

    fn collect_list(&mut self, stmt: &'a AstStmt) {
        let items: Vec<&'a AstStmt> = match &stmt.node {
            Stmt::Statements(items) => items.iter().collect(),
            _ => vec![stmt],
        };
        for item in items {
            self.collect_item(item);
        }
    }

    fn collect_item(&mut self, item: &'a AstStmt) {
        let pos = self.pos(item.span);
        match &item.node {
            Stmt::Def(def) => self.collect_def(def, item, pos),
            Stmt::Expression(expr) => match &expr.node {
                Expr::Call(target, args) => {
                    let name = match &target.node {
                        Expr::Identifier(ident) => ident.node.ident.clone(),
                        _ => {
                            self.error(
                                Code::InvalidTopLevel,
                                "At the top of the file only `flow(...)`, `step(...)`, `decision(...)`, `send_document(...)` and `def` are allowed; this is an attribute call.",
                                pos,
                            );
                            return;
                        }
                    };
                    match name.as_str() {
                        "flow" => self.collect_flow(args, pos, item.span),
                        "step" => self.collect_step(args, pos, item.span),
                        "decision" => self.collect_decision(args, pos, item.span),
                        "send_document" => self.collect_component(args, pos, item.span),
                        other => self.error(
                            Code::InvalidTopLevel,
                            format!(
                                "`{other}(...)` is not a flow declaration: at the top of the file only `flow(...)`, `step(...)`, `decision(...)`, `send_document(...)` and `def` are allowed."
                            ),
                            pos,
                        ),
                    }
                }
                _ => self.error(
                    Code::InvalidTopLevel,
                    "At the top of the file only `flow(...)`, `step(...)`, `decision(...)`, `send_document(...)` and `def` are allowed. Remove this loose expression.",
                    pos,
                ),
            },
            Stmt::Assign(_) => self.error(
                Code::InvalidTopLevel,
                "There is no assignment at the top of the file (`x = ...`): only `flow(...)`, `step(...)`, `decision(...)`, `send_document(...)` and `def`.",
                pos,
            ),
            Stmt::AssignModify(..) => self.error(
                Code::InvalidTopLevel,
                "There is no assignment at the top of the file (`x += ...`): only `flow(...)`, `step(...)`, `decision(...)`, `send_document(...)` and `def`.",
                pos,
            ),
            Stmt::For(_) => self.error(
                Code::Dialect,
                "A loop (`for`) does not exist at the top of a flow: only `flow(...)`, `step(...)`, `decision(...)`, `send_document(...)` and `def`.",
                pos,
            ),
            Stmt::If(..) | Stmt::IfElse(..) => self.error(
                Code::Dialect,
                "A condition (`if`) does not exist at the top of a flow: the conversation fork is `decision(...)`.",
                pos,
            ),
            Stmt::Load(_) => self.error(
                Code::Dialect,
                "`load` is not part of the flow language: a flow does not import another file.",
                pos,
            ),
            Stmt::Return(_) | Stmt::Break | Stmt::Continue | Stmt::Pass | Stmt::Statements(_) => self.error(
                Code::InvalidTopLevel,
                "At the top of the file only `flow(...)`, `step(...)`, `decision(...)`, `send_document(...)` and `def` are allowed.",
                pos,
            ),
        }
    }

    fn items_of(&mut self, args: ArgsAst<'a>, location: &str, pos: Pos) -> Vec<Item<'a>> {
        let mut items = Vec::new();
        for arg in &args.args {
            match &arg.node {
                Argument::Positional(expr) => items.push(Item { name: None, expr }),
                Argument::Named(name, expr) => items.push(Item {
                    name: Some(name.node.clone()),
                    expr,
                }),
                Argument::Args(_) | Argument::KwArgs(_) => self.error(
                    Code::UnknownArgument,
                    format!(
                        "{location} does not accept `*`/`**` in the call: write the arguments one by one."
                    ),
                    pos,
                ),
            }
        }
        items
    }

    fn collect_flow(&mut self, args: ArgsAst<'a>, pos: Pos, span: Span) {
        if self.flow.is_some() {
            self.error(
                Code::MissingFlow,
                "The file declares `flow(...)` more than once. One file is one flow: keep only one.",
                pos,
            );
            return;
        }
        self.flow_pos = pos;
        let items = self.items_of(args, "`flow`", pos);
        let mut reader = Reader::new("`flow`", pos, ARGS_FLOW, items);
        let id = reader.text(self, "id");
        let name = reader.text(self, "name");
        let description = reader.text(self, "description");
        let start = reader.text(self, "start");
        let trigger = reader.item(self, "trigger");
        let pos_id = reader.pos_of("id").unwrap_or(pos);
        let start_pos = reader.pos_of("start");
        reader.close(self);

        if let Some(id) = &id
            && !valid_id(id)
        {
            self.error(
                Code::InvalidId,
                format!(
                    "The id `{id}` is not valid: use lowercase letters, digits and `_`, from {ID_MIN} to {ID_MAX} characters, for example `schedule_visit`."
                ),
                pos_id,
            );
        }
        if let Some(start) = &start {
            self.start = Some((start.clone(), start_pos.unwrap_or(pos)));
        }
        if let Some(expr) = trigger {
            let trigger_pos = self.pos(expr.span);
            self.collect_trigger(expr, trigger_pos);
        }
        let flow_id = id.clone().unwrap_or_default();
        self.anchor("flow".to_owned(), AnchorKind::Flow, flow_id.clone(), span);
        self.flow = Some(Flow {
            id: flow_id,
            name: name.unwrap_or_default(),
            description,
        });
    }

    fn collect_trigger(&mut self, expr: &'a AstExpr, pos: Pos) {
        let Some((name, items)) = self.as_call(expr, "the flow `trigger`") else {
            return;
        };
        if name != "trigger" {
            self.error(
                Code::WrongType,
                format!("The flow `trigger` must be `trigger(when = ..., not_when = ..., examples = [...])`, not `{name}(...)`."),
                pos,
            );
            return;
        }
        let mut reader = Reader::new("`trigger`", pos, ARGS_TRIGGER, items);
        let when_text = reader.text(self, "when");
        let not_when_text = reader.text(self, "not_when");
        let examples_expr = reader.item(self, "examples");
        let when_pos = reader.pos_of("when").unwrap_or(pos);
        let not_when_pos = reader.pos_of("not_when").unwrap_or(pos);
        let examples = match examples_expr {
            Some(expr) => self.list_text(expr, "`examples` of the trigger"),
            None => Vec::new(),
        };
        reader.close(self);

        for (key, text, text_pos) in [
            ("when", when_text.as_deref(), when_pos),
            ("not_when", not_when_text.as_deref(), not_when_pos),
        ] {
            let Some(text) = text else { continue };
            if !variables(text).is_empty() {
                self.error(
                    Code::ForbiddenInterpolation,
                    format!("`trigger.{key}` has `{{...}}`, but that text does not interpolate: Jev reads the text as it is."),
                    text_pos,
                );
            }
            if text.chars().count() > MAX_TRIGGER_TEXT {
                self.warning(
                    Code::LongText,
                    format!(
                        "`trigger.{key}` has {} characters; the recommended maximum is {MAX_TRIGGER_TEXT}.",
                        text.chars().count()
                    ),
                    text_pos,
                );
            }
        }
        if examples.is_empty() {
            self.warning(
                Code::TriggerWithoutExamples,
                "The trigger has no `examples`: with 2 or 3 typical customer lines Jev is more accurate.",
                pos,
            );
        }
        if not_when_text.is_none() {
            self.warning(
                Code::TriggerWithoutNegative,
                "The trigger has no `not_when`: say in which situation the flow must NOT start.",
                pos,
            );
        }
        self.trigger = Some(Trigger {
            when: when_text.unwrap_or_default(),
            not_when: not_when_text,
            examples,
        });
        self.anchor(
            "trigger".to_owned(),
            AnchorKind::Trigger,
            String::new(),
            expr.span,
        );
    }

    fn collect_step(&mut self, args: ArgsAst<'a>, pos: Pos, span: Span) {
        let step_index = self.steps.len();
        let items = self.items_of(args, "`step`", pos);
        let mut reader = Reader::new("`step`", pos, ARGS_STEP, items);
        let id = reader.text(self, "id");
        let name = reader.text(self, "name");
        let instruction = reader.text(self, "instruction");
        let actors_expr = reader.item(self, "actors");
        let fields_expr = reader.item(self, "fields");
        let actions_expr = reader.item(self, "actions");
        let on_enter_expr = reader.item(self, "on_enter");
        let pos_id = reader.pos_of("id").unwrap_or(pos);
        let instruction_pos = reader.pos_of("instruction").unwrap_or(pos);
        reader.close(self);

        let id = id.unwrap_or_default();
        if !id.is_empty() {
            if !valid_id(&id) {
                self.error(
                    Code::InvalidId,
                    format!("The step id `{id}` is not valid: use lowercase letters, digits and `_`, from {ID_MIN} to {ID_MAX} characters."),
                    pos_id,
                );
            }
            if self.id_ocupado(&id) {
                self.error(
                    Code::DuplicateId,
                    format!("The id `{id}` is declared more than once. Every step, decision and component has a unique id in the flow."),
                    pos_id,
                );
            }
        }
        if let Some(text) = &instruction {
            if !variables(text).is_empty() {
                self.error(
                    Code::ForbiddenInterpolation,
                    format!(
                        "The `instruction` of step `{id}` has `{{...}}`, but an instruction does not interpolate: the agent reads the text as it is. Use a variable only in `message_to_customer`, `notify_whatsapp` and `sync_calendar`."
                    ),
                    instruction_pos,
                );
            }
            if text.chars().count() > MAX_INSTRUCTION_TEXT {
                self.warning(
                    Code::LongText,
                    format!(
                        "The `instruction` of step `{id}` has {} characters; the recommended maximum is {MAX_INSTRUCTION_TEXT}, because it enters the prompt on every turn.",
                        text.chars().count()
                    ),
                    instruction_pos,
                );
            }
        }

        let mut acting_actors: Vec<ActionActor> = Vec::new();
        if let Some(expr) = actors_expr {
            let actors_pos = self.pos(expr.span);
            for actor in self.list_text(expr, &format!("`actors` of step `{id}`")) {
                match ActionActor::from_text(&actor) {
                    Ok(actor) => acting_actors.push(actor),
                    Err(_) => self.error(
                        Code::InvalidRuleOrActor,
                        format!("Step `{id}` has actor `{actor}`; use `agent` or `attendant` (the customer is not an actor)."),
                        actors_pos,
                    ),
                }
            }
        }
        if acting_actors.is_empty() {
            acting_actors.push(ActionActor::Agent);
        }
        let mut unique: Vec<ActionActor> = Vec::new();
        for actor in acting_actors {
            if !unique.contains(&actor) {
                unique.push(actor);
            }
        }
        let acting_actors = unique;

        self.uses.insert(id.clone(), FieldUses::default());

        let (fields, fields_pos) = match fields_expr {
            Some(expr) => self.collect_fields(expr, &id, step_index),
            None => (Vec::new(), BTreeMap::new()),
        };
        let actions = match actions_expr {
            Some(expr) => self.collect_actions(expr, &id, &fields, &acting_actors, step_index),
            None => Vec::new(),
        };
        let mut on_enter = Vec::new();
        if let Some(expr) = on_enter_expr {
            let location = format!("`on_enter` of step `{id}`");
            for effect in self.collect_effects(expr, &location) {
                on_enter.push(effect.effect.clone());
                self.effects.push(CollectedEffect {
                    effect: effect.effect,
                    texts: effect.texts,
                    step: id.clone(),
                    on_enter: true,
                });
            }
        }

        if !actions.is_empty() && actions.iter().all(|a| a.action.actor.is_some()) {
            for actor in &acting_actors {
                if actions.iter().any(|a| a.action.actor == Some(*actor)) {
                    continue;
                }
                let actors_pos = actors_expr.map(|expr| self.pos(expr.span)).unwrap_or(pos);
                self.warning(
                    Code::ActorWithoutAction,
                    format!(
                        "Step `{id}` allows `{}`, but no action belongs to it: in practice it has nothing to do here.",
                        actor.as_text()
                    ),
                    actors_pos,
                );
            }
        }

        let index = self.steps.len();
        self.anchor(
            format!("steps[{step_index}]"),
            AnchorKind::Step,
            id.clone(),
            span,
        );
        self.idx_steps.insert(id.clone(), index);
        self.steps.push(CollectedStep {
            step: Step {
                id,
                name: name.unwrap_or_default(),
                instruction,
                action_actors: acting_actors,
                fields,
                actions: Vec::new(),
                on_enter,
            },
            actions,
            pos,
            fields_pos,
        });
    }

    fn id_ocupado(&self, id: &str) -> bool {
        self.idx_steps.contains_key(id)
            || self.idx_decisions.contains_key(id)
            || self.idx_components.contains_key(id)
    }

    fn collect_fields(
        &mut self,
        expr: &'a AstExpr,
        step: &str,
        step_index: usize,
    ) -> (Vec<Field>, BTreeMap<String, Pos>) {
        let mut fields = Vec::new();
        let mut positions = BTreeMap::new();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        let location_list = format!("`fields` of step `{step}`");
        for item in self.list_items(expr, &location_list) {
            let pos = self.pos(item.span);
            let Some((name, items)) =
                self.as_call(item, &format!("an item of `fields` of step `{step}`"))
            else {
                continue;
            };
            if name != "field" {
                self.error(
                    Code::WrongType,
                    format!(
                        "`fields` of step `{step}` accepts only `field(...)`, not `{name}(...)`."
                    ),
                    pos,
                );
                continue;
            }
            let mut reader = Reader::new("`field`", pos, ARGS_FIELD, items);
            let id = reader.positional_text(self, 0);
            let label = reader.positional_text(self, 1);
            let kind_expr = reader.item(self, "kind");
            let required_expr = reader.item(self, "required");
            let options_expr = reader.item(self, "options");
            let help = reader.text(self, "help");
            let pos_id = reader.pos_of("__pos0").unwrap_or(pos);
            let label_pos = reader.pos_of("__pos1").unwrap_or(pos);
            let kind_pos = reader.pos_of("kind").unwrap_or(pos);
            let _required_pos = reader.pos_of("required").unwrap_or(pos);
            let options_pos = reader.pos_of("options").unwrap_or(pos);
            reader.close(self);

            let id = id.unwrap_or_default();
            if !id.is_empty() && !valid_id(&id) {
                self.error(
                    Code::InvalidId,
                    format!("The field id `{id}` in step `{step}` is not valid: use lowercase letters, digits and `_`, from {ID_MIN} to {ID_MAX} characters."),
                    pos_id,
                );
            }
            let mut repeated = false;
            if !id.is_empty() && !seen.insert(id.clone()) {
                self.error(
                    Code::DuplicateId,
                    format!("Field `{id}` is declared twice in step `{step}`."),
                    pos_id,
                );
                repeated = true;
            }
            if label.is_none() {
                self.error(
                    Code::MissingArgument,
                    format!(
                        "Field `{step}.{id}` did not receive the label (second argument): `field(\"{id}\", \"Label\")`."
                    ),
                    label_pos,
                );
            }
            let kind = match kind_expr {
                Some(expr) => {
                    let raw = self
                        .text(expr, &format!("`kind` of field `{step}.{id}`"))
                        .unwrap_or_default();
                    match FieldKind::from_text(&raw) {
                        Ok(kind) => kind,
                        Err(_) => {
                            self.error(
                                Code::UnknownType,
                                format!(
                                    "Field `{step}.{id}` has kind `{raw}`; use `text`, `number`, `data`, `boolean`, `option` or `attachment`."
                                ),
                                kind_pos,
                            );
                            FieldKind::Text
                        }
                    }
                }
                None => FieldKind::Text,
            };
            let is_required = match required_expr {
                Some(expr) => self
                    .boolean(expr, &format!("`required` of field `{step}.{id}`"))
                    .unwrap_or(false),
                None => false,
            };
            let mut options = Vec::new();
            if let Some(expr) = options_expr {
                options = self.list_text(expr, &format!("`options` of field `{step}.{id}`"));
                let mut seen_options = BTreeSet::new();
                for option in &options {
                    if !seen_options.insert(option.clone()) {
                        self.error(
                            Code::InvalidOptions,
                            format!("Field `{step}.{id}` repeats option `{option}`."),
                            options_pos,
                        );
                    }
                }
            }
            if kind == FieldKind::Option && options.len() < 2 {
                self.error(
                    Code::InvalidOptions,
                    format!("Field `{step}.{id}` is `option` and needs at least two `options`."),
                    if options_expr.is_some() {
                        options_pos
                    } else {
                        pos_id
                    },
                );
            }
            if kind != FieldKind::Option && !options.is_empty() {
                self.error(
                    Code::InvalidOptions,
                    format!(
                        "Field `{step}.{id}` has `options`, but the kind is `{}`: `options` only applies with `kind = \"option\"`.",
                        kind.as_text()
                    ),
                    options_pos,
                );
            }
            if repeated {
                continue;
            }
            positions.insert(id.clone(), pos_id);
            self.anchor(
                format!("steps[{step_index}].fields[{}]", fields.len()),
                AnchorKind::Field,
                id.clone(),
                item.span,
            );
            fields.push(Field {
                id,
                label: label.unwrap_or_default(),
                kind,
                required: is_required,
                options,
                help,
            });
        }
        (fields, positions)
    }

    fn collect_actions(
        &mut self,
        expr: &'a AstExpr,
        step: &str,
        fields: &[Field],
        actors: &[ActionActor],
        step_index: usize,
    ) -> Vec<RawAction> {
        let mut actions = Vec::new();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        let field_ids: BTreeSet<&str> = fields.iter().map(|c| c.id.as_str()).collect();
        let location_list = format!("`actions` of step `{step}`");
        for item in self.list_items(expr, &location_list) {
            let pos = self.pos(item.span);
            let Some((name, items)) =
                self.as_call(item, &format!("an item of `actions` of step `{step}`"))
            else {
                continue;
            };
            if name != "action" {
                self.error(
                    Code::WrongType,
                    format!(
                        "`actions` of step `{step}` accepts only `action(...)`, not `{name}(...)`."
                    ),
                    pos,
                );
                continue;
            }
            let mut reader = Reader::new("`action`", pos, ARGS_ACTION, items);
            let id = reader.positional_text(self, 0);
            let label = reader.positional_text(self, 1);
            let goes_to = reader.item(self, "goes_to");
            let requires_expr = reader.item(self, "requires");
            let actor_expr = reader.item(self, "actor");
            let effects_expr = reader.item(self, "effects");
            let goes_to_pos = reader.pos_of("goes_to").unwrap_or(pos);
            let requires_pos = reader.pos_of("requires").unwrap_or(pos);
            let actor_pos = reader.pos_of("actor").unwrap_or(pos);
            reader.close(self);

            let id = id.unwrap_or_default();
            if !id.is_empty() && !valid_id(&id) {
                self.error(
                    Code::InvalidId,
                    format!("The action id `{id}` in step `{step}` is not valid: use lowercase letters, digits and `_`, from {ID_MIN} to {ID_MAX} characters."),
                    pos,
                );
            }
            if label.is_none() {
                self.error(
                    Code::MissingArgument,
                    format!(
                        "Action `{step}.{id}` did not receive the label (second argument): `action(\"{id}\", \"Label\", goes_to = ...)`."
                    ),
                    pos,
                );
            }
            let mut requires = Vec::new();
            if let Some(expr) = requires_expr {
                let requires_location = format!("`requires` of action `{step}.{id}`");
                for field in self.list_text(expr, &requires_location) {
                    if !field_ids.contains(field.as_str()) {
                        self.error(
                            Code::UnknownRequirement,
                            format!("Action `{step}.{id}` requires field `{field}`, which does not exist in step `{step}`."),
                            requires_pos,
                        );
                        continue;
                    }
                    if let Some(usage) = self.uses.get_mut(step) {
                        usage.required.insert(field.clone());
                    }
                    requires.push(field);
                }
            }
            let actor = match actor_expr {
                Some(expr) => {
                    let raw = self
                        .text(expr, &format!("`actor` of action `{step}.{id}`"))
                        .unwrap_or_default();
                    match ActionActor::from_text(&raw) {
                        Ok(actor) => {
                            if !actors.contains(&actor) {
                                self.error(
                                    Code::InvalidRuleOrActor,
                                    format!(
                                        "Action `{step}.{id}` belongs to actor `{raw}`, which is not in `actors` of step `{step}`. Add `{raw}` to `actors` or remove the action `actor`."
                                    ),
                                    actor_pos,
                                );
                            }
                            Some(actor)
                        }
                        Err(_) => {
                            self.error(
                                Code::InvalidRuleOrActor,
                                format!("Action `{step}.{id}` has `actor = \"{raw}\"`; use `agent` or `attendant` (or leave it empty)."),
                                actor_pos,
                            );
                            None
                        }
                    }
                }
                None => None,
            };
            let destination = match goes_to {
                Some(expr) => self.destination(expr, &format!("action `{step}.{id}`")),
                None => {
                    self.error(
                        Code::MissingArgument,
                        format!("Action `{step}.{id}` did not receive `goes_to`: say which step, decision or `end(...)` it leads to."),
                        goes_to_pos,
                    );
                    RawDestination::Invalid
                }
            };
            let mut effects = Vec::new();
            if let Some(expr) = effects_expr {
                let effects_location = format!("`effects` of action `{step}.{id}`");
                for effect in self.collect_effects(expr, &effects_location) {
                    effects.push(effect.effect.clone());
                    self.effects.push(CollectedEffect {
                        effect: effect.effect,
                        texts: effect.texts,
                        step: step.to_owned(),
                        on_enter: false,
                    });
                }
            }
            let mut follows = true;
            if !id.is_empty() && !seen.insert(id.clone()) {
                self.error(
                    Code::DuplicateId,
                    format!("The action `{id}` is declared twice in step `{step}`."),
                    pos,
                );
                follows = false;
            }
            if !follows {
                continue;
            }
            let action_index = actions.len();
            self.anchor(
                format!("steps[{step_index}].actions[{action_index}]"),
                AnchorKind::Action,
                id.clone(),
                item.span,
            );
            if let Some(expr) = goes_to {
                self.anchor(
                    format!("steps[{step_index}].actions[{action_index}].goes_to"),
                    AnchorKind::Destination,
                    destination_id(&destination),
                    expr.span,
                );
            }
            actions.push(RawAction {
                action: Action {
                    id,
                    label: label.unwrap_or_default(),
                    requires,
                    actor,
                    goes_to: Destination::Step { id: String::new() },
                    effects,
                },
                destination,
            });
        }
        actions
    }

    fn collect_effects(&mut self, expr: &'a AstExpr, location: &str) -> Vec<ReadEffect> {
        let mut output = Vec::new();
        for item in self.list_items(expr, location) {
            let pos = self.pos(item.span);
            let Some((name, items)) = self.as_call(item, location) else {
                continue;
            };
            let mut texts: Vec<(String, Pos)> = Vec::new();
            let effect = match name.as_str() {
                "message_to_customer" => {
                    let mut reader = Reader::new("`message_to_customer`", pos, &[], items);
                    let text = reader.positional_text(self, 0);
                    let text_pos = reader.pos_of("__pos0").unwrap_or(pos);
                    reader.close(self);
                    let Some(text) = text else {
                        self.error(
                            Code::MissingArgument,
                            format!("{location} has `message_to_customer()` without the text: `message_to_customer(\"Text sent to the customer\")`."),
                            pos,
                        );
                        continue;
                    };
                    self.check_variable_format(&text, location, text_pos);
                    texts.push((text.clone(), text_pos));
                    Effect::MessageToCustomer { text }
                }
                "notify_whatsapp" => {
                    let mut reader = Reader::new("`notify_whatsapp`", pos, ARGS_NOTIFY, items);
                    let to = reader.text(self, "to");
                    let message = reader.text(self, "message");
                    let to_pos = reader.pos_of("to").unwrap_or(pos);
                    let message_pos = reader.pos_of("message").unwrap_or(pos);
                    reader.close(self);
                    let to = match to {
                        Some(to) => {
                            if to.len() < 10 || !to.chars().all(|c| c.is_ascii_digit()) {
                                self.error(
                                    Code::InvalidNumber,
                                    format!("The number `{to}` does not work: use digits with the country code, for example `5521999990000`."),
                                    to_pos,
                                );
                            }
                            to
                        }
                        None => {
                            self.error(
                                Code::MissingArgument,
                                format!("{location} has `notify_whatsapp` without `to`: give the number that receives the notification."),
                                pos,
                            );
                            String::new()
                        }
                    };
                    let message = match message {
                        Some(message) => {
                            self.check_variable_format(&message, location, message_pos);
                            if variables(&message).is_empty() {
                                self.warning(
                                    Code::NotificationWithoutVariable,
                                    format!("{location} notifies the team without any variable: it always receives the same text, without knowing which conversation it is about."),
                                    message_pos,
                                );
                            }
                            texts.push((message.clone(), message_pos));
                            message
                        }
                        None => {
                            self.error(
                                Code::MissingArgument,
                                format!("{location} has `notify_whatsapp` without `message`: write the notification text."),
                                pos,
                            );
                            String::new()
                        }
                    };
                    Effect::NotifyWhatsApp { to, message }
                }
                "forward" => {
                    let mut reader = Reader::new("`forward`", pos, &[], items);
                    let department = reader.positional_text(self, 0);
                    reader.close(self);
                    match department {
                        Some(department) => Effect::Forward { department },
                        None => {
                            self.error(
                                Code::MissingArgument,
                                format!("{location} has `forward()` without the department: `forward(\"Logistics\")`."),
                                pos,
                            );
                            continue;
                        }
                    }
                }
                "sync_calendar" => {
                    let Some((effect, collected)) = self.collect_calendar(location, pos, items)
                    else {
                        continue;
                    };
                    texts = collected;
                    effect
                }
                other => {
                    self.error(
                        Code::InvalidTopLevel,
                        format!("{location} uses the effect `{other}(...)`; use `message_to_customer`, `notify_whatsapp`, `forward` or `sync_calendar`."),
                        pos,
                    );
                    continue;
                }
            };
            output.push(ReadEffect { effect, texts });
        }
        output
    }

    fn collect_calendar(
        &mut self,
        location: &str,
        pos: Pos,
        items: Vec<Item<'a>>,
    ) -> Option<(Effect, Vec<(String, Pos)>)> {
        let remove = matches!(
            items.iter().find(|item| item.name.is_none()).map(|item| &item.expr.node),
            Some(Expr::Literal(AstLiteral::String(text))) if text.node == "remove"
        );
        let known: &'static [&'static str] = if remove { &[] } else { ARGS_CALENDAR };
        let mut reader = Reader::new("`sync_calendar`", pos, known, items);
        let operation = reader.positional_text(self, 0);
        let operation_pos = reader.pos_of("__pos0").unwrap_or(pos);
        if remove {
            reader.refuse_leftovers(
                self,
                "`sync_calendar(\"remove\")` does not accept other arguments: removing the event uses only the operation.",
            );
            return Some((
                Effect::SyncCalendar {
                    operation: operation.unwrap_or_else(|| "remove".to_owned()),
                    start: None,
                    end: None,
                    title: None,
                    location: None,
                    executor: None,
                },
                Vec::new(),
            ));
        }
        let start = reader.text(self, "start");
        let start_pos = reader.pos_of("start").unwrap_or(pos);
        let end = reader.text(self, "end");
        let end_pos = reader.pos_of("end").unwrap_or(pos);
        let title = reader.text(self, "title");
        let title_pos = reader.pos_of("title").unwrap_or(pos);
        let location_value = reader.text(self, "location");
        let location_pos = reader.pos_of("location").unwrap_or(pos);
        let executor = reader.text(self, "executor");
        let executor_pos = reader.pos_of("executor").unwrap_or(pos);
        reader.close(self);

        let mut texts: Vec<(String, Pos)> = Vec::new();
        for (value, value_pos) in [
            (&start, start_pos),
            (&end, end_pos),
            (&title, title_pos),
            (&location_value, location_pos),
            (&executor, executor_pos),
        ] {
            let Some(value) = value else { continue };
            self.check_variable_format(value, location, value_pos);
            if !value.trim().is_empty() {
                texts.push((value.clone(), value_pos));
            }
        }

        let operation = match operation {
            Some(operation) if matches!(operation.as_str(), "create" | "update" | "remove") => {
                operation
            }
            Some(operation) => {
                self.error(
                    Code::InvalidEffect,
                    format!(
                        "`sync_calendar` does not have operation `{operation}`: use `create`, `update` or `remove`."
                    ),
                    operation_pos,
                );
                return None;
            }
            None => {
                self.error(
                    Code::MissingArgument,
                    format!(
                        "{location} has `sync_calendar` without the operation: use `sync_calendar(\"create\", start = \"...\")`, `\"update\"` or `\"remove\"`."
                    ),
                    pos,
                );
                return None;
            }
        };

        self.check_calendar_window(
            &operation,
            start.as_deref(),
            start_pos,
            end.as_deref(),
            end_pos,
            location,
        );

        Some((
            Effect::SyncCalendar {
                operation,
                start: non_empty(start),
                end: non_empty(end),
                title: non_empty(title),
                location: non_empty(location_value),
                executor: non_empty(executor),
            },
            texts,
        ))
    }

    fn check_calendar_window(
        &mut self,
        operation: &str,
        start: Option<&str>,
        start_pos: Pos,
        end: Option<&str>,
        end_pos: Pos,
        location: &str,
    ) {
        use crate::engine::CalendarIssue;
        match crate::engine::calendar_window_issue(operation, start, end) {
            None => {}
            Some(CalendarIssue::MissingStart) => self.error(
                Code::MissingArgument,
                format!(
                    "{location} has `sync_calendar(\"{operation}\")` without `start`: the event needs the beginning in ISO 8601 with an offset, for example `2027-01-10T18:00:00-03:00` or `{{agendamento.data}}`."
                ),
                start_pos,
            ),
            Some(CalendarIssue::MalformedStart) => self.error(
                Code::InvalidEffect,
                format!(
                    "The `start` of `sync_calendar` is `{}`, which is not ISO 8601 with an offset: use `YYYY-MM-DDTHH:MM:SS-03:00` (or a variable that resolves to that format).",
                    start.unwrap_or_default().trim()
                ),
                start_pos,
            ),
            Some(CalendarIssue::MalformedEnd) => self.error(
                Code::InvalidEffect,
                format!(
                    "The `end` of `sync_calendar` is `{}`, which is not ISO 8601 with an offset: use `YYYY-MM-DDTHH:MM:SS-03:00` (or leave it empty so the service uses the flow duration).",
                    end.unwrap_or_default().trim()
                ),
                end_pos,
            ),
            Some(CalendarIssue::EndNotAfterStart) => self.error(
                Code::InvalidEffect,
                format!(
                    "The `end` of `sync_calendar` (`{}`) is not after the `start` (`{}`): fix the event window.",
                    end.unwrap_or_default().trim(),
                    start.unwrap_or_default().trim()
                ),
                end_pos,
            ),
        }
    }

    fn collect_decision(&mut self, args: ArgsAst<'a>, pos: Pos, span: Span) {
        let items = self.items_of(args, "`decision`", pos);
        let mut reader = Reader::new("`decision`", pos, ARGS_DECISION, items);
        let id = reader.text(self, "id");
        let condition_expr = reader.item(self, "condition");
        let then_expr = reader.item(self, "then");
        let otherwise_expr = reader.item(self, "otherwise");
        let pos_id = reader.pos_of("id").unwrap_or(pos);
        let pos_condition = reader.pos_of("condition").unwrap_or(pos);
        let then_pos = reader.pos_of("then").unwrap_or(pos);
        let otherwise_pos = reader.pos_of("otherwise").unwrap_or(pos);
        reader.close(self);

        let id = id.unwrap_or_default();
        if !id.is_empty() {
            if !valid_id(&id) {
                self.error(
                    Code::InvalidId,
                    format!("The decision id `{id}` is not valid: use lowercase letters, digits and `_`, from {ID_MIN} to {ID_MAX} characters."),
                    pos_id,
                );
            }
            if self.id_ocupado(&id) {
                self.error(
                    Code::DuplicateId,
                    format!("The id `{id}` is declared more than once. Every step, decision and component has a unique id in the flow."),
                    pos_id,
                );
            }
        }
        let rule = match condition_expr {
            Some(expr) => self.rule(expr, &format!("decision `{id}`")),
            None => {
                self.error(
                    Code::MissingArgument,
                    format!("Decision `{id}` did not receive `condition`: write the rule, for example `condition = equal(\"collect.period\", \"morning\")`."),
                    pos_condition,
                );
                RawRule::Invalid
            }
        };
        let then = match then_expr {
            Some(expr) => self.destination(expr, &format!("the `then` branch of decision `{id}`")),
            None => {
                self.error(
                    Code::MissingArgument,
                    format!("Decision `{id}` did not receive `then`: say where it goes when the rule is true."),
                    then_pos,
                );
                RawDestination::Invalid
            }
        };
        let otherwise = match otherwise_expr {
            Some(expr) => {
                self.destination(expr, &format!("the `otherwise` branch of decision `{id}`"))
            }
            None => {
                self.error(
                    Code::MissingArgument,
                    format!("Decision `{id}` did not receive `otherwise`: every decision has both branches (`otherwise` is required)."),
                    otherwise_pos,
                );
                RawDestination::Invalid
            }
        };

        let index = self.decisions.len();
        self.anchor(
            format!("decisions[{index}]"),
            AnchorKind::Decision,
            id.clone(),
            span,
        );
        self.idx_decisions.insert(id.clone(), index);
        self.decisions.push(CollectedDecision {
            id,
            rule,
            then,
            otherwise,
            pos,
        });
    }

    fn collect_component(&mut self, args: ArgsAst<'a>, pos: Pos, span: Span) {
        let index = self.components.len();
        let diagnostic_start = self.diags.len();
        let items = self.items_of(args, "`send_document`", pos);
        let mut reader = Reader::new("`send_document`", pos, ARGS_SEND_DOCUMENT, items);
        let id = reader.text(self, "id");
        let name = reader.text(self, "name");
        let document_expr = reader.item(self, "document");
        let document_pos = reader.pos_of("document").unwrap_or(pos);
        let message = reader.text(self, "message");
        let message_pos = reader.pos_of("message").unwrap_or(pos);
        let values_expr = reader.item(self, "values");
        let goes_to = reader.item(self, "goes_to");
        let pos_id = reader.pos_of("id").unwrap_or(pos);
        let goes_to_pos = reader.pos_of("goes_to").unwrap_or(pos);
        reader.close(self);

        let id = id.unwrap_or_default();
        if !id.is_empty() {
            if !valid_id(&id) {
                self.error(
                    Code::InvalidId,
                    format!("The component id `{id}` is not valid: use lowercase letters, digits and `_`, from {ID_MIN} to {ID_MAX} characters."),
                    pos_id,
                );
            }
            if self.id_ocupado(&id) {
                self.error(
                    Code::DuplicateId,
                    format!("The id `{id}` is declared more than once. Every step, decision and component has a unique id in the flow."),
                    pos_id,
                );
            }
        } else {
            self.error(
                Code::MissingArgument,
                "`send_document` did not receive `id`: give the id of the component.",
                pos,
            );
        }

        let document = match document_expr {
            Some(expr) => {
                let location = format!("the `document` argument of component `{id}`");
                match self.text(expr, &location) {
                    Some(value) if !value.trim().is_empty() => value,
                    Some(_) => {
                        self.error(
                            Code::DocumentDeclaration,
                            format!(
                                "Component `{id}` has an empty `document`: choose the id of the document to send."
                            ),
                            document_pos,
                        );
                        String::new()
                    }
                    None => String::new(),
                }
            }
            None => {
                self.error(
                    Code::DocumentDeclaration,
                    format!(
                        "Component `{id}` did not receive `document`: choose the id of the document to send (`document = \"<file id>\"`)."
                    ),
                    pos,
                );
                String::new()
            }
        };

        if let Some(text) = &message
            && !variables(text).is_empty()
        {
            self.error(
                Code::ForbiddenInterpolation,
                format!(
                    "The `message` of component `{id}` has `{{...}}`, but a document message does not interpolate: the customer reads the text as it is."
                ),
                message_pos,
            );
        }

        let mut values: Vec<DocumentValue> = Vec::new();
        let mut values_pos: BTreeMap<String, Pos> = BTreeMap::new();
        let mut seen_fields: BTreeSet<String> = BTreeSet::new();
        if let Some(expr) = values_expr {
            let location = format!("`values` of component `{id}`");
            for item in self.list_items(expr, &location) {
                let Some((value, value_pos)) = self.collect_document_value(item, &id) else {
                    continue;
                };
                if !seen_fields.insert(value.field.clone()) {
                    self.error(
                        Code::DocumentDeclaration,
                        format!(
                            "Component `{id}` maps field `{}` more than once: each document field has a single entry in `values`.",
                            value.field
                        ),
                        value_pos,
                    );
                    continue;
                }
                values_pos.insert(value.field.clone(), value_pos);
                values.push(value);
            }
        }

        let destination = match goes_to {
            Some(expr) => self.destination(expr, &format!("component `{id}`")),
            None => {
                self.error(
                    Code::MissingArgument,
                    format!("Component `{id}` did not receive `goes_to`: say which step, decision, component or `end(...)` it leads to."),
                    goes_to_pos,
                );
                RawDestination::Invalid
            }
        };

        self.anchor(
            format!("components[{id}]"),
            AnchorKind::Component,
            id.clone(),
            span,
        );
        if let Some(expr) = goes_to {
            self.anchor(
                format!("components[{id}].goes_to"),
                AnchorKind::Destination,
                destination_id(&destination),
                expr.span,
            );
        }
        self.convert_shape_errors(diagnostic_start);
        self.idx_components.insert(id.clone(), index);
        self.components.push(CollectedComponent {
            id,
            name: name.unwrap_or_default(),
            document,
            message,
            values,
            values_pos,
            destination,
            pos,
        });
    }

    fn convert_shape_errors(&mut self, start: usize) {
        for diagnostic in &mut self.diags[start..] {
            if matches!(
                diagnostic.code,
                Code::WrongType | Code::MissingArgument | Code::UnknownArgument
            ) {
                diagnostic.code = Code::DocumentDeclaration;
            }
        }
    }

    fn collect_document_value(
        &mut self,
        expr: &'a AstExpr,
        component: &str,
    ) -> Option<(DocumentValue, Pos)> {
        let pos = self.pos(expr.span);
        let (name, items) = self.as_call(
            expr,
            &format!("an item of `values` of component `{component}`"),
        )?;
        if name != "document_value" {
            self.error(
                Code::DocumentDeclaration,
                format!(
                    "`values` of component `{component}` accepts only `document_value(...)`, not `{name}(...)`."
                ),
                pos,
            );
            return None;
        }
        let mut reader = Reader::new("`document_value`", pos, ARGS_DOCUMENT_VALUE, items);
        let field = reader.positional_text(self, 0);
        let field_pos = reader.pos_of("__pos0").unwrap_or(pos);
        let source_expr = reader.item(self, "source");
        let equals_expr = reader.item(self, "equals");
        let fixed_expr = reader.item(self, "fixed");
        let blank_expr = reader.item(self, "blank");
        let blank_pos = reader.pos_of("blank").unwrap_or(pos);
        reader.close(self);

        let Some(field) = field else {
            self.error(
                Code::DocumentDeclaration,
                format!(
                    "`document_value` of component `{component}` did not receive the field key (first argument): `document_value(\"name\", source = \"step.field\")`."
                ),
                pos,
            );
            return None;
        };
        if field.trim().is_empty() {
            self.error(
                Code::DocumentDeclaration,
                format!("`document_value` of component `{component}` has an empty field key."),
                field_pos,
            );
            return None;
        }

        let mut type_error = false;
        let source = match source_expr {
            Some(expr) => match self.text(
                expr,
                &format!("the `source` of document_value `{}.{field}`", component),
            ) {
                Some(value) => Some(value),
                None => {
                    type_error = true;
                    None
                }
            },
            None => None,
        };
        let equals = match equals_expr {
            Some(expr) => match self.text(
                expr,
                &format!("the `equals` of document_value `{}.{field}`", component),
            ) {
                Some(value) => Some(value),
                None => {
                    type_error = true;
                    None
                }
            },
            None => None,
        };
        let fixed = match fixed_expr {
            Some(expr) => {
                let parsed = match &expr.node {
                    Expr::Literal(AstLiteral::String(text)) => Some(DocumentSource::Fixed {
                        value: text.node.clone(),
                    }),
                    Expr::Identifier(ident) => match ident.node.ident.as_str() {
                        "True" => Some(DocumentSource::FixedMark { value: true }),
                        "False" => Some(DocumentSource::FixedMark { value: false }),
                        _ => None,
                    },
                    _ => None,
                };
                match parsed {
                    Some(value) => Some(value),
                    None => {
                        let fixed_pos = self.pos(expr.span);
                        self.error(
                            Code::WrongType,
                            format!(
                                "the `fixed` of document_value `{}.{field}` must be text in quotes or `True`/`False`, not {}.",
                                component,
                                descreve(expr)
                            ),
                            fixed_pos,
                        );
                        type_error = true;
                        None
                    }
                }
            }
            None => None,
        };
        let blank = match blank_expr {
            Some(expr) => match self.boolean(
                expr,
                &format!("the `blank` of document_value `{}.{field}`", component),
            ) {
                Some(true) => Some(true),
                Some(false) => {
                    self.error(
                        Code::DocumentDeclaration,
                        format!(
                            "the `blank` of document_value `{}.{field}` must be `True`: to fill the field use `source = ...` or `fixed = ...`.",
                            component
                        ),
                        blank_pos,
                    );
                    return None;
                }
                None => {
                    type_error = true;
                    None
                }
            },
            None => None,
        };
        if type_error {
            return None;
        }

        let choices = usize::from(source.is_some())
            + usize::from(fixed.is_some())
            + usize::from(blank.is_some());
        if choices == 0 {
            self.error(
                Code::DocumentDeclaration,
                format!(
                    "document_value `{}.{field}` did not choose how to fill the field: use `source = \"step.field\"`, `fixed = ...` or `blank = True`.",
                    component
                ),
                pos,
            );
            return None;
        }
        if choices > 1 {
            self.error(
                Code::DocumentDeclaration,
                format!(
                    "document_value `{}.{field}` has more than one source: use only one of `source`, `fixed` or `blank`.",
                    component
                ),
                pos,
            );
            return None;
        }
        if equals.is_some() && source.is_none() {
            self.error(
                Code::DocumentDeclaration,
                format!(
                    "document_value `{}.{field}` has `equals` without `source`: `equals` only applies together with `source`.",
                    component
                ),
                pos,
            );
            return None;
        }
        let source = if let Some(path) = source {
            match equals {
                Some(value) => DocumentSource::CollectedEquals { path, value },
                None => DocumentSource::Collected { path },
            }
        } else if let Some(fixed) = fixed {
            fixed
        } else {
            DocumentSource::Blank
        };
        Some((DocumentValue { field, source }, pos))
    }

    fn rule(&mut self, expr: &'a AstExpr, location: &str) -> RawRule {
        let pos = self.pos(expr.span);
        let Some((name, items)) = self.as_call(expr, &format!("the rule of {location}")) else {
            return RawRule::Invalid;
        };
        match name.as_str() {
            "equal" | "different" | "greater" | "less" | "contains" => {
                let mut reader = Reader::new(&format!("`{name}`"), pos, &[], items);
                let field = reader.positional_text(self, 0);
                let value = reader.positional_text(self, 1);
                let field_pos = reader.pos_of("__pos0").unwrap_or(pos);
                let value_pos = reader.pos_of("__pos1").unwrap_or(pos);
                reader.close(self);
                let without_field = field.is_none();
                let (Some(field), Some(value)) = (field, value) else {
                    let error_pos = if without_field { pos } else { value_pos };
                    self.error(
                        Code::MalformedCombinator,
                        format!("{location} uses `{name}` without the field and the value: `{name}(\"step.field\", \"value\")`."),
                        error_pos,
                    );
                    return RawRule::Invalid;
                };
                let rule = match name.as_str() {
                    "equal" => Rule::Equal { field, value },
                    "different" => Rule::Different { field, value },
                    "greater" => Rule::Greater { field, value },
                    "less" => Rule::Less { field, value },
                    _ => Rule::Contains { field, value },
                };
                RawRule::Leaf {
                    rule,
                    pos: field_pos,
                }
            }
            "empty" => {
                let mut reader = Reader::new("`empty`", pos, &[], items);
                let field = reader.positional_text(self, 0);
                let field_pos = reader.pos_of("__pos0").unwrap_or(pos);
                reader.close(self);
                let Some(field) = field else {
                    self.error(
                        Code::MalformedCombinator,
                        format!(
                            "{location} uses `empty` without the field: `empty(\"step.field\")`."
                        ),
                        pos,
                    );
                    return RawRule::Invalid;
                };
                RawRule::Leaf {
                    rule: Rule::Empty { field },
                    pos: field_pos,
                }
            }
            "function" => {
                let mut reader = Reader::new("`function`", pos, &[], items);
                let def_name = reader.positional_text(self, 0);
                reader.close(self);
                let Some(def_name) = def_name else {
                    self.error(
                        Code::InvalidRuleOrActor,
                        format!("{location} uses `function()` without the name: `function(\"my_rule\")`."),
                        pos,
                    );
                    return RawRule::Invalid;
                };
                RawRule::Function {
                    name: def_name,
                    pos,
                }
            }
            "all_of" | "any_of" | "not_" => {
                let mut posicionais = Vec::new();
                for item in &items {
                    if item.name.is_some() {
                        let p = self.pos(item.expr.span);
                        self.error(
                            Code::MalformedCombinator,
                            format!("{location} uses `{name}` with a named argument; `{name}` receives the combinators in sequence."),
                            p,
                        );
                        continue;
                    }
                    posicionais.push(item.expr);
                }
                let valid = if name == "not_" {
                    posicionais.len() == 1
                } else {
                    posicionais.len() >= 2
                };
                if !valid {
                    let expected = if name == "not_" {
                        "exactly 1 argument".to_owned()
                    } else {
                        "2 or more arguments".to_owned()
                    };
                    self.error(
                        Code::MalformedCombinator,
                        format!(
                            "{location} uses `{name}` with {} argument(s); `{name}` receives {expected}.",
                            posicionais.len()
                        ),
                        pos,
                    );
                    return RawRule::Invalid;
                }
                let mut children = Vec::new();
                for child in posicionais {
                    children.push(self.rule(child, location));
                }
                let rule = match name.as_str() {
                    "all_of" => Rule::AllOf { args: Vec::new() },
                    "any_of" => Rule::AnyOf { args: Vec::new() },
                    _ => Rule::Not { args: Vec::new() },
                };
                RawRule::Group {
                    rule,
                    children,
                    pos,
                }
            }
            other => {
                self.error(
                    Code::InvalidRuleOrActor,
                    format!(
                        "{location} has `condition = {other}(...)`, which is not a combinator or `function(\"name\")`. Use `equal`, `different`, `greater`, `less`, `contains`, `empty`, `all_of`, `any_of`, `not_` or `function`."
                    ),
                    pos,
                );
                RawRule::Invalid
            }
        }
    }

    fn destination(&mut self, expr: &'a AstExpr, location: &str) -> RawDestination {
        let pos = self.pos(expr.span);
        match &expr.node {
            Expr::Literal(AstLiteral::String(text)) => RawDestination::Target {
                id: text.node.clone(),
                pos,
            },
            Expr::Call(target, args) => {
                let name = match &target.node {
                    Expr::Identifier(ident) => ident.node.ident.clone(),
                    _ => String::new(),
                };
                if name != "end" {
                    self.error(
                        Code::WrongType,
                        format!("{location} must point to the id of a step, a decision, a component or `end(\"id\")`, not to `{name}(...)`."),
                        pos,
                    );
                    return RawDestination::Invalid;
                }
                let items = self.items_of(args, "`end`", pos);
                let mut reader = Reader::new("`end`", pos, ARGS_END, items);
                let id = reader.positional_text(self, 0);
                let result = reader.text(self, "result");
                let end_expr = reader.item(self, "ends_service");
                let pos_id = reader.pos_of("__pos0").unwrap_or(pos);
                reader.close(self);
                let Some(id) = id else {
                    self.error(
                        Code::MissingArgument,
                        format!(
                            "{location} uses `end()` without an id: `end(\"done\", result = \"...\")`."
                        ),
                        pos,
                    );
                    return RawDestination::Invalid;
                };
                if !valid_id(&id) {
                    self.error(
                        Code::InvalidId,
                        format!("The end id `{id}` is not valid: use lowercase letters, digits and `_`, from {ID_MIN} to {ID_MAX} characters."),
                        pos_id,
                    );
                }
                let ends_service = match end_expr {
                    Some(expr) => self
                        .boolean(expr, &format!("`ends_service` of the end `{id}`"))
                        .unwrap_or(false),
                    None => false,
                };
                RawDestination::End {
                    end: End {
                        id,
                        result,
                        ends_service,
                    },
                    pos,
                    span: expr.span,
                }
            }
            _ => {
                self.error(
                    Code::WrongType,
                    format!("{location} must point to the id of a step, a decision, a component or `end(\"id\")`, not to {}.", descreve(expr)),
                    pos,
                );
                RawDestination::Invalid
            }
        }
    }

    fn collect_def(&mut self, def: &'a DefP<AstNoPayload>, item: &'a AstStmt, pos: Pos) {
        let name = def.name.node.ident.clone();
        if is_allowed_name(&name) {
            self.error(
                Code::InvalidDef,
                format!("`{name}` is a reserved name in the flow language; choose another name for the rule function."),
                pos,
            );
            return;
        }
        if self.pos_defs.contains_key(&name) {
            self.error(
                Code::InvalidDef,
                format!(
                    "There is more than one `def {name}`: each rule function has a unique name."
                ),
                pos,
            );
            return;
        }
        let params: Vec<String> = def
            .params
            .iter()
            .filter_map(|parametro| parametro.ident().map(|i| i.node.ident.clone()))
            .collect();
        let only_data = def.params.len() == 1
            && def
                .params
                .first()
                .map(|parametro| matches!(parametro.node, Parameter::Normal(..)))
                .unwrap_or(false)
            && params == vec!["data".to_owned()];
        if !only_data {
            let written = params.join(", ");
            self.error(
                Code::InvalidDef,
                format!("`def {name}({written})` must receive a single argument called `data`: `def {name}(data):`."),
                pos,
            );
        }
        let start = item.span.begin().get() as usize;
        let end = (def.body.span.end().get() as usize).max(item.span.end().get() as usize);
        let source = self
            .source
            .get(start..end)
            .map(|excerpt| excerpt.trim_end().to_owned())
            .unwrap_or_default();
        self.pos_defs.insert(name.clone(), pos);
        self.anchor(
            format!("defs[{}]", self.defs.len()),
            AnchorKind::Def,
            name.clone(),
            Span::new(item.span.begin(), def.body.span.end().max(item.span.end())),
        );
        self.defs.push(Def { name, source });
    }

    fn as_call(&mut self, expr: &'a AstExpr, location: &str) -> Option<(String, Vec<Item<'a>>)> {
        match &expr.node {
            Expr::Call(target, args) => {
                let name = match &target.node {
                    Expr::Identifier(ident) => ident.node.ident.clone(),
                    _ => {
                        let pos = self.pos(expr.span);
                        self.error(
                            Code::InvalidTopLevel,
                            format!("{location} must be a call to a language declaration, not an attribute call."),
                            pos,
                        );
                        return None;
                    }
                };
                let pos = self.pos(expr.span);
                let items = self.items_of(args, &format!("`{name}`"), pos);
                Some((name, items))
            }
            _ => {
                let pos = self.pos(expr.span);
                self.error(
                    Code::WrongType,
                    format!(
                        "{location} must be a declaration call, not {}.",
                        descreve(expr)
                    ),
                    pos,
                );
                None
            }
        }
    }

    fn list_items(&mut self, expr: &'a AstExpr, location: &str) -> Vec<&'a AstExpr> {
        match &expr.node {
            Expr::List(items) => items.iter().collect(),
            Expr::Tuple(items) => items.iter().collect(),
            _ => {
                let pos = self.pos(expr.span);
                self.error(
                    Code::WrongType,
                    format!("{location} must be a list `[...]`, not {}.", descreve(expr)),
                    pos,
                );
                Vec::new()
            }
        }
    }

    fn list_text(&mut self, expr: &'a AstExpr, location: &str) -> Vec<String> {
        let mut output = Vec::new();
        for item in self.list_items(expr, location) {
            if let Some(text) = self.text(item, location) {
                output.push(text);
            }
        }
        output
    }

    fn text(&mut self, expr: &'a AstExpr, location: &str) -> Option<String> {
        if let Expr::Literal(AstLiteral::String(text)) = &expr.node {
            return Some(text.node.clone());
        }
        let pos = self.pos(expr.span);
        let message = if expr_calculada(expr) {
            format!(
                "{location} must be a literal value (text in quotes): calculate the value before writing the flow."
            )
        } else {
            format!("{location} must be text in quotes, not {}.", descreve(expr))
        };
        self.error(Code::WrongType, message, pos);
        None
    }

    fn boolean(&mut self, expr: &'a AstExpr, location: &str) -> Option<bool> {
        if let Expr::Identifier(ident) = &expr.node {
            match ident.node.ident.as_str() {
                "True" => return Some(true),
                "False" => return Some(false),
                _ => {}
            }
        }
        let pos = self.pos(expr.span);
        self.error(
            Code::WrongType,
            format!(
                "{location} must be `True` or `False`, not {}.",
                descreve(expr)
            ),
            pos,
        );
        None
    }

    fn close(&mut self) -> Option<Ir> {
        self.check_names();

        let Some(flow) = self.flow.clone() else {
            self.error(
                Code::MissingFlow,
                "The file does not declare `flow(...)`. One file is one flow: start with `flow(id = ..., name = ..., start = ..., trigger = trigger(...))`.",
                self.flow_pos,
            );
            return None;
        };

        let mut start = String::new();
        match self.start.clone() {
            Some((id, pos)) => {
                if self.idx_steps.contains_key(&id) {
                    start = id;
                } else if self.idx_components.contains_key(&id) {
                    self.error(
                        Code::ComponentRoute,
                        format!("`start = \"{id}\"` points to component `{id}`: a component cannot be the start of the flow. Start at a step."),
                        pos,
                    );
                } else {
                    self.error(
                        Code::UnknownDestination,
                        format!("`start = \"{id}\"` is not a declared step. Use the id of a `step(...)` in the file."),
                        pos,
                    );
                }
            }
            None => self.error(
                Code::MissingArgument,
                "`flow` did not receive `start`: give the id of the step where the conversation starts.",
                self.flow_pos,
            ),
        }

        let mut graph: BTreeMap<String, Vec<String>> = BTreeMap::new();

        let collected_steps = self.steps.clone();
        let mut steps: Vec<Step> = Vec::with_capacity(collected_steps.len());
        for collected in collected_steps {
            let id = collected.step.id.clone();
            let mut step = collected.step;
            let mut actions = Vec::with_capacity(collected.actions.len());
            for raw_action in collected.actions {
                let location = format!("action `{id}.{}`", raw_action.action.id);
                let destination = self.resolve(raw_action.destination, &location);
                if let Some(target) = destination.is_open() {
                    graph.entry(id.clone()).or_default().push(target.to_owned());
                }
                let mut action = raw_action.action;
                action.goes_to = destination;
                actions.push(action);
            }
            step.actions = actions;
            steps.push(step);
        }

        let collected_decisions = self.decisions.clone();
        let mut decisions: Vec<Decision> = Vec::with_capacity(collected_decisions.len());
        for collected in &collected_decisions {
            let id = collected.id.clone();
            let then = self.resolve(
                clone_raw(&collected.then),
                &format!("the `then` branch of decision `{id}`"),
            );
            let otherwise = self.resolve(
                clone_raw(&collected.otherwise),
                &format!("the `otherwise` branch of decision `{id}`"),
            );
            for destination in [&then, &otherwise] {
                if let Some(target) = destination.is_open() {
                    graph.entry(id.clone()).or_default().push(target.to_owned());
                }
            }
            let condition = self.close_rule(&collected.rule, &format!("decision `{id}`"));
            decisions.push(Decision {
                id,
                condition,
                then,
                otherwise,
            });
        }

        let collected_components = self.components.clone();
        let mut components: Vec<Component> = Vec::with_capacity(collected_components.len());
        for collected in collected_components {
            let id = collected.id.clone();
            let goes_to = self.resolve(collected.destination, &format!("component `{id}`"));
            if let Some(target) = goes_to.is_open() {
                graph.entry(id.clone()).or_default().push(target.to_owned());
            }
            components.push(Component::SendDocument {
                id,
                name: collected.name,
                document: collected.document,
                message: collected.message,
                values: collected.values,
                goes_to,
            });
        }

        self.check_cycle(&graph);
        self.check_component_route(&graph);
        self.check_reach(&graph, &start, &steps, &collected_decisions, &components);
        self.check_component_sources(&steps, &decisions, &components, &start);
        self.check_field_uses(&steps);
        self.check_def_uses(&decisions);
        self.check_effects(&steps);
        self.check_node_cap();

        if self.has_error() {
            return None;
        }

        Some(Ir {
            schema_version: SCHEMA_VERSION,
            flow,
            trigger: self.trigger.clone().unwrap_or(Trigger {
                when: String::new(),
                not_when: None,
                examples: Vec::new(),
            }),
            start,
            steps,
            decisions,
            components,
            ends: self.ends.clone(),
            defs: self.defs.clone(),
        })
    }

    fn resolve(&mut self, raw_dest: RawDestination, location: &str) -> Destination {
        match raw_dest {
            RawDestination::Target { id, pos } => {
                if self.idx_steps.contains_key(&id) {
                    Destination::Step { id }
                } else if self.idx_decisions.contains_key(&id) {
                    Destination::Decision { id }
                } else if self.idx_components.contains_key(&id) {
                    Destination::Component { id }
                } else {
                    self.error(
                        Code::UnknownDestination,
                        format!("{location} points to `{id}`, which is not a declared step, decision or component. Use the id of a `step(...)`, a `decision(...)` or a `send_document(...)`."),
                        pos,
                    );
                    Destination::Step { id }
                }
            }
            RawDestination::End { end, pos, span } => {
                match self.ends_pos.get(&end.id).copied() {
                    Some(previous_pos) => {
                        let previous = self.ends.iter().find(|f| f.id == end.id).cloned();
                        if previous.as_ref() != Some(&end) {
                            self.error(
                                Code::DivergentEnd,
                                format!(
                                    "End `{}` appears with different arguments here and on line {}: use the same `end(...)` in both places.",
                                    end.id, previous_pos.line
                                ),
                                pos,
                            );
                        }
                    }
                    None => {
                        self.ends_pos.insert(end.id.clone(), pos);
                        self.anchor(
                            format!("ends[{}]", self.ends.len()),
                            AnchorKind::End,
                            end.id.clone(),
                            span,
                        );
                        self.ends.push(end.clone());
                    }
                }
                Destination::End {
                    id: end.id,
                    result: end.result,
                    ends_service: end.ends_service,
                }
            }
            RawDestination::Invalid => Destination::Step { id: String::new() },
        }
    }

    fn close_rule(&mut self, raw_action: &RawRule, place: &str) -> Rule {
        match raw_action {
            RawRule::Leaf { rule, pos } => {
                if let Some(field) = field_of_rule(rule) {
                    self.check_rule_field(&field, rule, place, *pos);
                }
                rule.clone()
            }
            RawRule::Function { name, pos } => {
                if !self.pos_defs.contains_key(name) {
                    self.error(
                        Code::InvalidRuleOrActor,
                        format!("{place} uses `function(\"{name}\")`, but there is no `def {name}(data)` in the file."),
                        *pos,
                    );
                }
                Rule::Function { name: name.clone() }
            }
            RawRule::Group {
                rule,
                children,
                pos,
            } => {
                self.check_contradiction(rule, children, place, *pos);
                let mut args = Vec::new();
                for child in children {
                    args.push(self.close_rule(child, place));
                }
                match rule {
                    Rule::AllOf { .. } => Rule::AllOf { args },
                    Rule::AnyOf { .. } => Rule::AnyOf { args },
                    _ => Rule::Not { args },
                }
            }
            RawRule::Invalid => Rule::Empty {
                field: String::new(),
            },
        }
    }

    fn check_rule_field(&mut self, field: &str, rule: &Rule, location: &str, pos: Pos) {
        let Some((step, name)) = field.split_once('.') else {
            self.error(
                Code::MalformedCombinator,
                format!(
                    "{location} compares `{field}`; use `step.field`, for example `collect.address`."
                ),
                pos,
            );
            return;
        };
        if !valid_id(step) || !valid_id(name) {
            self.error(
                Code::MalformedCombinator,
                format!("{location} compares `{field}`; use `step.field`, with lowercase ids (for example `collect.address`)."),
                pos,
            );
            return;
        }
        let Some(index) = self.idx_steps.get(step).copied() else {
            self.error(
                Code::UnknownField,
                format!("{location} compares `{field}`, but step `{step}` does not exist."),
                pos,
            );
            return;
        };
        let field_info = self.steps[index]
            .step
            .fields
            .iter()
            .find(|c| c.id == name)
            .cloned();
        let Some(field_info) = field_info else {
            self.error(
                Code::UnknownField,
                format!(
                    "{location} compares `{field}`, but step `{step}` does not have field `{name}`."
                ),
                pos,
            );
            return;
        };
        if let Some(usage) = self.uses.get_mut(step) {
            usage.read.insert(name.to_owned());
        }
        match rule {
            Rule::Equal { value, .. } | Rule::Different { value, .. } => {
                if !field_info.options.is_empty() && !field_info.options.iter().any(|o| o == value)
                {
                    self.warning(
                        Code::OutsideOptions,
                        format!(
                            "{location} compares `{field}` with `{value}`, which is not one of the options ({}): the test never matches.",
                            field_info.options.join(", ")
                        ),
                        pos,
                    );
                }
            }
            Rule::Greater { .. } | Rule::Less { .. } if field_info.kind != FieldKind::Number => {
                self.warning(
                    Code::TextComparison,
                    format!(
                        "{location} uses `greater`/`less` with `{field}`, but the field is `{}`: change the kind to `number` or use `equal`.",
                        field_info.kind.as_text()
                    ),
                    pos,
                );
            }
            _ => {}
        }
    }

    fn check_contradiction(&mut self, rule: &Rule, children: &[RawRule], location: &str, pos: Pos) {
        let leaves: Vec<&Rule> = children
            .iter()
            .filter_map(|child| match child {
                RawRule::Leaf { rule, .. } => Some(rule),
                _ => None,
            })
            .collect();
        let eh_e = matches!(rule, Rule::AllOf { .. });
        let eh_ou = matches!(rule, Rule::AnyOf { .. });
        let mut warnings: Vec<String> = Vec::new();
        for (i, a) in leaves.iter().enumerate() {
            for b in leaves.iter().skip(i + 1) {
                let (field_a, value_a, kind_a) = leaf_key(a);
                let (field_b, value_b, kind_b) = leaf_key(b);
                if eh_e
                    && field_a.is_some()
                    && field_a == field_b
                    && value_a == value_b
                    && matches!(
                        (kind_a, kind_b),
                        ("equal", "different") | ("different", "equal")
                    )
                {
                    warnings.push(format!(
                        "{location} cannot be true with `{field}` equal and different from `{value}` at the same time.",
                        field = field_a.unwrap_or(""),
                        value = value_a.unwrap_or("")
                    ));
                }
                if eh_ou && a == b {
                    warnings.push(format!(
                        "{location} repeats the same test twice in the same disjunction (`any_of`)."
                    ));
                }
            }
        }
        for message in warnings {
            self.warning(Code::ContradictoryCondition, message, pos);
        }
    }

    fn check_cycle(&mut self, graph: &BTreeMap<String, Vec<String>>) {
        let mut state: BTreeMap<String, u8> = BTreeMap::new();
        let mut path: Vec<String> = Vec::new();
        let mut cycle: Option<Vec<String>> = None;
        let roots: Vec<String> = self.idx_decisions.keys().cloned().collect();
        for root in &roots {
            if cycle.is_some() {
                break;
            }
            self.visit_cycle(root, graph, &mut state, &mut path, &mut cycle);
        }
        let Some(cycle) = cycle else { return };
        let pos = roots
            .iter()
            .position(|r| Some(r) == cycle.first())
            .and_then(|_| {
                self.idx_decisions
                    .get(&cycle[0])
                    .and_then(|i| self.decisions.get(*i))
                    .map(|d| d.pos)
            })
            .unwrap_or(self.flow_pos);
        self.error(
            Code::DecisionCycle,
            format!(
                "The decisions form a cycle ({}): a flow cannot go back to a decision already evaluated.",
                cycle.join(" → ")
            ),
            pos,
        );
    }

    fn visit_cycle(
        &self,
        no: &str,
        graph: &BTreeMap<String, Vec<String>>,
        state: &mut BTreeMap<String, u8>,
        path: &mut Vec<String>,
        cycle: &mut Option<Vec<String>>,
    ) {
        if cycle.is_some() || !self.idx_decisions.contains_key(no) {
            return;
        }
        match state.get(no).copied().unwrap_or(0) {
            1 => {
                let mut found: Vec<String> = path
                    .iter()
                    .skip_while(|current| current.as_str() != no)
                    .cloned()
                    .collect();
                found.push(no.to_owned());
                *cycle = Some(found);
                return;
            }
            2 => return,
            _ => {}
        }
        state.insert(no.to_owned(), 1);
        path.push(no.to_owned());
        if let Some(destinations) = graph.get(no) {
            for destination in destinations {
                self.visit_cycle(destination, graph, state, path, cycle);
            }
        }
        path.pop();
        state.insert(no.to_owned(), 2);
    }

    fn check_reach(
        &mut self,
        graph: &BTreeMap<String, Vec<String>>,
        start: &str,
        steps: &[Step],
        decisions: &[CollectedDecision],
        components: &[Component],
    ) {
        let mut reached: BTreeSet<String> = BTreeSet::new();
        if !start.is_empty() {
            let mut pilha = vec![start.to_owned()];
            while let Some(no) = pilha.pop() {
                if no.is_empty() || !reached.insert(no.clone()) {
                    continue;
                }
                if let Some(destinations) = graph.get(&no) {
                    for destination in destinations {
                        pilha.push(destination.clone());
                    }
                }
            }
        }
        let mut positions: BTreeMap<String, Pos> = BTreeMap::new();
        for step in &self.steps {
            positions.insert(step.step.id.clone(), step.pos);
        }
        let mut warnings: Vec<(Code, String, Pos)> = Vec::new();
        for step in steps {
            let pos = positions.get(&step.id).copied().unwrap_or(self.flow_pos);
            if step.actions.is_empty() {
                warnings.push((
                    Code::StageWithoutAction,
                    format!(
                        "Step `{}` has no `action(...)`: the conversation does not leave it. Add an action with `goes_to`.",
                        step.id
                    ),
                    pos,
                ));
            }
            if !start.is_empty() && !reached.contains(&step.id) {
                warnings.push((
                    Code::Unreachable,
                    format!(
                        "Step `{}` is not reachable from `start = \"{start}\"`. Check the `goes_to`.",
                        step.id
                    ),
                    pos,
                ));
            }
        }
        for decision in decisions {
            if !start.is_empty() && !reached.contains(&decision.id) {
                warnings.push((
                    Code::Unreachable,
                    format!(
                        "Decision `{}` is not reachable from `start = \"{start}\"`.",
                        decision.id
                    ),
                    decision.pos,
                ));
            }
        }
        for component in components {
            if !start.is_empty() && !reached.contains(component.id()) {
                let pos = self
                    .components
                    .iter()
                    .find(|candidate| candidate.id == component.id())
                    .map(|candidate| candidate.pos)
                    .unwrap_or(self.flow_pos);
                warnings.push((
                    Code::Unreachable,
                    format!(
                        "Component `{}` is not reachable from `start = \"{start}\"`.",
                        component.id()
                    ),
                    pos,
                ));
            }
        }
        for (code, message, pos) in warnings {
            self.warning(code, message, pos);
        }
    }

    fn check_component_route(&mut self, graph: &BTreeMap<String, Vec<String>>) {
        let mut state: BTreeMap<String, u8> = BTreeMap::new();
        let mut path: Vec<String> = Vec::new();
        let mut cycle: Option<Vec<String>> = None;
        let roots: Vec<String> = self
            .components
            .iter()
            .map(|component| component.id.clone())
            .collect();
        for root in &roots {
            if cycle.is_some() {
                break;
            }
            self.visit_component_route(root, graph, &mut state, &mut path, &mut cycle);
        }
        let Some(cycle) = cycle else { return };
        let first = cycle.first().cloned().unwrap_or_default();
        let pos = self
            .components
            .iter()
            .find(|component| component.id == first)
            .map(|component| component.pos)
            .unwrap_or(self.flow_pos);
        self.error(
            Code::ComponentRoute,
            format!(
                "The components form a cycle without passing through a step ({}): a flow cannot loop back to a component without going through a step.",
                cycle.join(" → ")
            ),
            pos,
        );
    }

    fn visit_component_route(
        &self,
        no: &str,
        graph: &BTreeMap<String, Vec<String>>,
        state: &mut BTreeMap<String, u8>,
        path: &mut Vec<String>,
        cycle: &mut Option<Vec<String>>,
    ) {
        if cycle.is_some()
            || (!self.idx_decisions.contains_key(no) && !self.idx_components.contains_key(no))
        {
            return;
        }
        match state.get(no).copied().unwrap_or(0) {
            1 => {
                let mut found: Vec<String> = path
                    .iter()
                    .skip_while(|current| current.as_str() != no)
                    .cloned()
                    .collect();
                found.push(no.to_owned());
                if found
                    .iter()
                    .any(|node| self.idx_components.contains_key(node))
                {
                    *cycle = Some(found);
                }
                return;
            }
            2 => return,
            _ => {}
        }
        state.insert(no.to_owned(), 1);
        path.push(no.to_owned());
        if let Some(destinations) = graph.get(no) {
            for destination in destinations {
                self.visit_component_route(destination, graph, state, path, cycle);
            }
        }
        path.pop();
        state.insert(no.to_owned(), 2);
    }

    fn check_component_sources(
        &mut self,
        steps: &[Step],
        decisions: &[Decision],
        components: &[Component],
        start: &str,
    ) {
        if components.is_empty() {
            return;
        }
        struct Edge {
            from: String,
            to: String,
            requires: Vec<String>,
            available: Vec<String>,
        }
        let mut edges: Vec<Edge> = Vec::new();
        for step in steps {
            let available: Vec<String> = step
                .fields
                .iter()
                .map(|field| format!("{}.{}", step.id, field.id))
                .collect();
            for action in &step.actions {
                if let Some(target) = action.goes_to.is_open() {
                    edges.push(Edge {
                        from: step.id.clone(),
                        to: target.to_owned(),
                        requires: action
                            .requires
                            .iter()
                            .map(|field| format!("{}.{field}", step.id))
                            .collect(),
                        available: available.clone(),
                    });
                }
            }
        }
        for decision in decisions {
            for destination in [&decision.then, &decision.otherwise] {
                if let Some(target) = destination.is_open() {
                    edges.push(Edge {
                        from: decision.id.clone(),
                        to: target.to_owned(),
                        requires: Vec::new(),
                        available: Vec::new(),
                    });
                }
            }
        }
        for component in components {
            if let Some(target) = component.goes_to().is_open() {
                edges.push(Edge {
                    from: component.id().to_owned(),
                    to: target.to_owned(),
                    requires: Vec::new(),
                    available: Vec::new(),
                });
            }
        }
        let mut reachable: BTreeSet<String> = BTreeSet::new();
        if !start.is_empty() {
            let mut queue = vec![start.to_owned()];
            while let Some(node) = queue.pop() {
                if !reachable.insert(node.clone()) {
                    continue;
                }
                for edge in &edges {
                    if edge.from == node {
                        queue.push(edge.to.clone());
                    }
                }
            }
        }
        let mut possible: BTreeMap<String, BTreeSet<String>> = reachable
            .iter()
            .map(|node| (node.clone(), BTreeSet::new()))
            .collect();
        loop {
            let mut changed = false;
            for edge in &edges {
                if !reachable.contains(&edge.from) || !reachable.contains(&edge.to) {
                    continue;
                }
                let source = possible.get(&edge.from).cloned().unwrap_or_default();
                let mut next = source;
                next.extend(edge.available.iter().cloned());
                let target = possible.entry(edge.to.clone()).or_default();
                let before = target.len();
                target.extend(next);
                if target.len() != before {
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        let universe: BTreeSet<String> = steps
            .iter()
            .flat_map(|step| {
                step.fields
                    .iter()
                    .map(move |field| format!("{}.{}", step.id, field.id))
            })
            .collect();
        let mut guaranteed: BTreeMap<String, BTreeSet<String>> = reachable
            .iter()
            .map(|node| {
                (
                    node.clone(),
                    if node == start {
                        BTreeSet::new()
                    } else {
                        universe.clone()
                    },
                )
            })
            .collect();
        loop {
            let mut changed = false;
            for node in &reachable {
                if node == start {
                    continue;
                }
                let mut intersection: Option<BTreeSet<String>> = None;
                for edge in edges
                    .iter()
                    .filter(|edge| &edge.to == node && reachable.contains(&edge.from))
                {
                    let mut from = guaranteed.get(&edge.from).cloned().unwrap_or_default();
                    from.extend(edge.requires.iter().cloned());
                    intersection = Some(match intersection {
                        Some(accumulated) => accumulated.intersection(&from).cloned().collect(),
                        None => from,
                    });
                }
                let Some(next) = intersection else { continue };
                if guaranteed.get(node) != Some(&next) {
                    guaranteed.insert(node.clone(), next);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        enum Finding {
            Error(Code, String, Pos),
            Warning(Code, String, Pos),
        }
        let mut findings: Vec<Finding> = Vec::new();
        for component in components {
            let Component::SendDocument { id, values, .. } = component;
            let collected = self.components.iter().find(|candidate| candidate.id == *id);
            let component_pos = collected
                .map(|candidate| candidate.pos)
                .unwrap_or(self.flow_pos);
            let values_pos = collected
                .map(|candidate| candidate.values_pos.clone())
                .unwrap_or_default();
            let reachable_component = reachable.contains(id);
            for value in values {
                let (path, equals) = match &value.source {
                    DocumentSource::Collected { path } => (path.as_str(), false),
                    DocumentSource::CollectedEquals { path, .. } => (path.as_str(), true),
                    DocumentSource::Fixed { .. }
                    | DocumentSource::FixedMark { .. }
                    | DocumentSource::Blank => continue,
                };
                let value_pos = values_pos
                    .get(&value.field)
                    .copied()
                    .unwrap_or(component_pos);
                let Some((step_id, field_id)) = path.split_once('.') else {
                    findings.push(Finding::Error(
                        Code::UnknownSource,
                        format!(
                            "component `{id}` uses `{path}` as origin for field `{}`; use `step.field`, for example `collect.name`.",
                            value.field
                        ),
                        value_pos,
                    ));
                    continue;
                };
                if !valid_id(step_id) || !valid_id(field_id) {
                    findings.push(Finding::Error(
                        Code::UnknownSource,
                        format!(
                            "component `{id}` uses `{path}` as origin for field `{}`; use `step.field` with lowercase ids.",
                            value.field
                        ),
                        value_pos,
                    ));
                    continue;
                }
                let Some(step_index) = self.idx_steps.get(step_id).copied() else {
                    findings.push(Finding::Error(
                        Code::UnknownSource,
                        format!(
                            "component `{id}` uses `{path}` as origin for field `{}`, but step `{step_id}` does not exist.",
                            value.field
                        ),
                        value_pos,
                    ));
                    continue;
                };
                let field_kind = self.steps[step_index]
                    .step
                    .fields
                    .iter()
                    .find(|field| field.id == field_id)
                    .map(|field| field.kind);
                let Some(field_kind) = field_kind else {
                    findings.push(Finding::Error(
                        Code::UnknownSource,
                        format!(
                            "component `{id}` uses `{path}` as origin for field `{}`, but step `{step_id}` does not have field `{field_id}`.",
                            value.field
                        ),
                        value_pos,
                    ));
                    continue;
                };
                if let Some(usage) = self.uses.get_mut(step_id) {
                    usage.read.insert(field_id.to_owned());
                }
                if field_kind == FieldKind::Attachment {
                    findings.push(Finding::Error(
                        Code::IncompatibleSource,
                        format!(
                            "component `{id}` uses `{path}` as origin for field `{}`, but an attachment cannot fill a document field.",
                            value.field
                        ),
                        value_pos,
                    ));
                    continue;
                }
                if equals && field_kind != FieldKind::Option {
                    findings.push(Finding::Error(
                        Code::IncompatibleSource,
                        format!(
                            "component `{id}` uses `equals` with `{path}` for field `{}`, but `{path}` is `{}`: `equals` only applies to an option field.",
                            value.field,
                            field_kind.as_text()
                        ),
                        value_pos,
                    ));
                    continue;
                }
                if !reachable_component || start.is_empty() {
                    continue;
                }
                let key = format!("{step_id}.{field_id}");
                let is_possible = possible.get(id).is_some_and(|fields| fields.contains(&key));
                if !is_possible {
                    findings.push(Finding::Error(
                        Code::UnknownSource,
                        format!(
                            "component `{id}` uses `{path}` as origin for field `{}`, but no path visits step `{step_id}` before it: the field is not available before this point.",
                            value.field
                        ),
                        value_pos,
                    ));
                    continue;
                }
                let is_guaranteed = guaranteed
                    .get(id)
                    .is_some_and(|fields| fields.contains(&key));
                if !is_guaranteed {
                    findings.push(Finding::Warning(
                        Code::OptionalSource,
                        format!(
                            "component `{id}` uses `{path}` as origin for field `{}`, but some paths reach it without requiring `{path}` in an action: the field may come out blank.",
                            value.field
                        ),
                        value_pos,
                    ));
                }
            }
        }
        for finding in findings {
            match finding {
                Finding::Error(code, message, pos) => self.error(code, message, pos),
                Finding::Warning(code, message, pos) => self.warning(code, message, pos),
            }
        }
    }

    fn check_field_uses(&mut self, steps: &[Step]) {
        let mut warnings: Vec<(String, Pos)> = Vec::new();
        for step in steps {
            let uses = self.uses.get(&step.id).cloned().unwrap_or_default();
            let step_pos = self
                .idx_steps
                .get(&step.id)
                .and_then(|i| self.steps.get(*i))
                .map(|e| e.pos)
                .unwrap_or(self.flow_pos);
            let positions: BTreeMap<String, Pos> = self
                .idx_steps
                .get(&step.id)
                .and_then(|i| self.steps.get(*i))
                .map(|e| e.fields_pos.clone())
                .unwrap_or_default();
            for field in &step.fields {
                if uses.required.contains(&field.id) || uses.read.contains(&field.id) {
                    continue;
                }
                let pos = positions.get(&field.id).copied().unwrap_or(step_pos);
                warnings.push((
                    format!(
                        "Field `{}.{}` is not required by any action, read by any rule or mapped in a component: nobody uses the value.",
                        step.id, field.id
                    ),
                    pos,
                ));
            }
        }
        for (message, pos) in warnings {
            self.warning(Code::UnusedField, message, pos);
        }
    }

    fn check_def_uses(&mut self, decisions: &[Decision]) {
        let mut used_functions: BTreeSet<String> = BTreeSet::new();
        for decision in decisions {
            collect_functions(&decision.condition, &mut used_functions);
        }
        let defs: Vec<(String, Pos)> = self
            .defs
            .iter()
            .map(|def| {
                let pos = self
                    .pos_defs
                    .get(&def.name)
                    .copied()
                    .unwrap_or(self.flow_pos);
                (def.name.clone(), pos)
            })
            .collect();
        for (name, pos) in defs {
            if used_functions.contains(&name) {
                continue;
            }
            self.warning(
                Code::UnusedDef,
                format!(
                    "Function `{name}` is defined and no decision uses `function(\"{name}\")`. Call it or delete it."
                ),
                pos,
            );
        }
    }

    fn check_effects(&mut self, steps: &[Step]) {
        let mut fields: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for step in steps {
            fields.insert(
                step.id.as_str(),
                step.fields.iter().map(|c| c.id.as_str()).collect(),
            );
        }
        let mut pending: Vec<(String, String, Pos, String, bool)> = Vec::new();
        for collectdo in &self.effects {
            let what = match &collectdo.effect {
                Effect::MessageToCustomer { .. } => "message to the customer",
                Effect::NotifyWhatsApp { .. } => "notification to the team",
                Effect::SyncCalendar { .. } => "calendar sync",
                Effect::Forward { .. } | Effect::SendDocument { .. } => continue,
            };
            for (text, text_pos) in &collectdo.texts {
                pending.push((
                    text.clone(),
                    what.to_owned(),
                    *text_pos,
                    collectdo.step.clone(),
                    collectdo.on_enter,
                ));
            }
        }
        let mut warnings: Vec<(Code, String, Pos)> = Vec::new();
        for (text, what, pos, effect_step, on_enter) in pending {
            for variable in variables(&text) {
                let Some((step_name, field_name)) = variable.split_once('.') else {
                    continue;
                };
                if variable == "case.id" || variable == "client.peer" {
                    continue;
                }
                let exists = fields
                    .get(step_name)
                    .map(|fields| fields.contains(field_name))
                    .unwrap_or(false);
                if !exists {
                    warnings.push((
                        Code::VariableWithoutField,
                        format!(
                            "The {what} uses `{{{variable}}}`, but step `{step_name}` does not have field `{field_name}`: it comes out empty in the conversation."
                        ),
                        pos,
                    ));
                    continue;
                }
                if on_enter && step_name == effect_step {
                    warnings.push((
                        Code::VariableFromOwnStep,
                        format!(
                            "`on_enter` of step `{effect_step}` uses `{{{variable}}}`, which is only filled inside the step itself: the message comes out with empty text."
                        ),
                        pos,
                    ));
                }
            }
        }
        for (code, message, pos) in warnings {
            self.warning(code, message, pos);
        }
    }

    fn check_node_cap(&mut self) {
        let nodes = self.steps.len()
            + self.idx_decisions.len()
            + self.idx_components.len()
            + self.ends.len();
        if nodes > MAX_NODES {
            let pos = self.flow_pos;
            self.error(
                Code::NodeLimit,
                format!("The flow has {nodes} nodes and the limit is {MAX_NODES}. Merge similar steps or split the flow."),
                pos,
            );
        }
    }

    fn check_names(&mut self) {
        let locations = BTreeSet::new();
        self.check_names_stmt(self.module.statement(), &locations);
    }

    fn check_names_stmt(&mut self, stmt: &'a AstStmt, locations: &BTreeSet<String>) {
        match &stmt.node {
            Stmt::Statements(items) => {
                for item in items {
                    self.check_names_stmt(item, locations);
                }
            }
            Stmt::Def(def) => {
                let mut scope = locations.clone();
                for parameter in &def.params {
                    if let Some(ident) = parameter.ident() {
                        scope.insert(ident.node.ident.clone());
                    }
                }
                collect_assigns_stmt(&def.body, &mut scope);
                self.check_names_stmt(&def.body, &scope);
            }
            Stmt::Expression(expr) => self.check_names_expr(expr, locations),
            Stmt::Assign(assign) => self.check_names_expr(&assign.rhs, locations),
            Stmt::AssignModify(_, _, expr) => self.check_names_expr(expr, locations),
            Stmt::Return(Some(expr)) => self.check_names_expr(expr, locations),
            Stmt::Return(None) | Stmt::Break | Stmt::Continue | Stmt::Pass | Stmt::Load(_) => {}
            Stmt::If(cond, body) => {
                self.check_names_expr(cond, locations);
                self.check_names_stmt(body, locations);
            }
            Stmt::IfElse(cond, ramos) => {
                self.check_names_expr(cond, locations);
                self.check_names_stmt(&ramos.0, locations);
                self.check_names_stmt(&ramos.1, locations);
            }
            Stmt::For(to) => {
                self.check_names_expr(&to.over, locations);
                self.check_names_stmt(&to.body, locations);
            }
        }
    }

    fn check_names_expr(&mut self, expr: &'a AstExpr, locations: &BTreeSet<String>) {
        match &expr.node {
            Expr::Identifier(ident) => self.check_name(ident, locations),
            Expr::Tuple(items) | Expr::List(items) => {
                for item in items {
                    self.check_names_expr(item, locations);
                }
            }
            Expr::Dict(pairs) => {
                for (key, value) in pairs {
                    self.check_names_expr(key, locations);
                    self.check_names_expr(value, locations);
                }
            }
            Expr::Dot(target, _) => self.check_names_expr(target, locations),
            Expr::Call(target, args) => {
                self.check_names_expr(target, locations);
                for arg in &args.args {
                    self.check_names_expr(arg.expr(), locations);
                }
            }
            Expr::Index(pair) => {
                self.check_names_expr(&pair.0, locations);
                self.check_names_expr(&pair.1, locations);
            }
            Expr::Index2(pair) => {
                self.check_names_expr(&pair.0, locations);
                self.check_names_expr(&pair.1, locations);
                self.check_names_expr(&pair.2, locations);
            }
            Expr::Slice(target, a, b, c) => {
                self.check_names_expr(target, locations);
                for part in [a, b, c].into_iter().flatten() {
                    self.check_names_expr(part, locations);
                }
            }
            Expr::Lambda(lambda) => self.check_names_expr(&lambda.body, locations),
            Expr::Not(expr) | Expr::Minus(expr) | Expr::Plus(expr) | Expr::BitNot(expr) => {
                self.check_names_expr(expr, locations);
            }
            Expr::Op(a, _, b) => {
                self.check_names_expr(a, locations);
                self.check_names_expr(b, locations);
            }
            Expr::If(trio) => {
                self.check_names_expr(&trio.0, locations);
                self.check_names_expr(&trio.1, locations);
                self.check_names_expr(&trio.2, locations);
            }
            Expr::ListComprehension(body, to, clausulas) => {
                let mut scope = locations.clone();
                collect_assigns_target(&to.var, &mut scope);
                self.check_names_expr(&to.over, &scope);
                for clausula in clausulas {
                    match clausula {
                        Clause::For(to) => {
                            collect_assigns_target(&to.var, &mut scope);
                            self.check_names_expr(&to.over, &scope);
                        }
                        Clause::If(cond) => self.check_names_expr(cond, &scope),
                    }
                }
                self.check_names_expr(body, &scope);
            }
            Expr::DictComprehension(pair, to, clausulas) => {
                let mut scope = locations.clone();
                collect_assigns_target(&to.var, &mut scope);
                self.check_names_expr(&to.over, &scope);
                for clausula in clausulas {
                    match clausula {
                        Clause::For(to) => {
                            collect_assigns_target(&to.var, &mut scope);
                            self.check_names_expr(&to.over, &scope);
                        }
                        Clause::If(cond) => self.check_names_expr(cond, &scope),
                    }
                }
                self.check_names_expr(&pair.0, &scope);
                self.check_names_expr(&pair.1, &scope);
            }
            Expr::FString(f) => {
                for part in &f.expressions {
                    self.check_names_expr(part, locations);
                }
            }
            Expr::Literal(_) => {}
        }
    }

    fn check_name(&mut self, ident: &'a AstIdent, locations: &BTreeSet<String>) {
        let name = ident.node.ident.as_str();
        if is_allowed_name(name) || locations.contains(name) {
            return;
        }
        let pos = self.pos(ident.span);
        self.error(
            Code::UnknownName,
            format!(
                "`{name}` does not exist in the flow language: the script has no clock, network, file or randomness. Use the flow steps, fields and combinators."
            ),
            pos,
        );
    }

    fn check_variable_format(&mut self, text: &str, location: &str, pos: Pos) {
        for variable in variables(text) {
            let valid_var = variable == "case.id"
                || variable == "client.peer"
                || variable
                    .split_once('.')
                    .map(|(step, field)| {
                        step != "case" && step != "client" && valid_id(step) && valid_id(field)
                    })
                    .unwrap_or(false);
            if valid_var {
                continue;
            }
            self.error(
                Code::InvalidVariable,
                format!(
                    "{location} uses `{{{variable}}}`, which does not exist. The variables are `{{step.field}}`, `{{case.id}}` and `{{client.peer}}`."
                ),
                pos,
            );
        }
    }
}

struct ReadEffect {
    effect: Effect,
    texts: Vec<(String, Pos)>,
}

fn non_empty(value: Option<String>) -> Option<String> {
    value.filter(|text| !text.trim().is_empty())
}

fn valid_id(id: &str) -> bool {
    let mut chars = id.chars();
    match chars.next() {
        Some(first) if first.is_ascii_lowercase() => {}
        _ => return false,
    }
    id.len() >= ID_MIN
        && id.len() <= ID_MAX
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

pub(crate) fn variables(text: &str) -> Vec<String> {
    let mut output = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        let after = &rest[start + 1..];
        match after.find('}') {
            Some(end) => {
                output.push(after[..end].to_owned());
                rest = &after[end + 1..];
            }
            None => break,
        }
    }
    output
}

fn descreve(expr: &AstExpr) -> String {
    match &expr.node {
        Expr::Literal(AstLiteral::String(_)) => "a text value".to_owned(),
        Expr::Literal(AstLiteral::Int(_)) => "an integer".to_owned(),
        Expr::Literal(AstLiteral::Float(_)) => "a number".to_owned(),
        Expr::Literal(_) => "a literal value".to_owned(),
        Expr::List(_) => "a list".to_owned(),
        Expr::Tuple(_) => "a tuple".to_owned(),
        Expr::Dict(_) => "a dictionary".to_owned(),
        Expr::Identifier(ident) => match ident.node.ident.as_str() {
            "True" | "False" => "a boolean".to_owned(),
            "None" => "`None`".to_owned(),
            other => format!("the name `{other}`"),
        },
        Expr::Call(target, _) => match &target.node {
            Expr::Identifier(ident) => format!("the call `{}(...)`", ident.node.ident),
            _ => "a call".to_owned(),
        },
        Expr::FString(_) => "an f-string".to_owned(),
        _ => "a calculated value".to_owned(),
    }
}

fn expr_calculada(expr: &AstExpr) -> bool {
    matches!(
        expr.node,
        Expr::Op(..) | Expr::FString(_) | Expr::Index(..) | Expr::Lambda(_)
    )
}

fn field_of_rule(rule: &Rule) -> Option<String> {
    match rule {
        Rule::Equal { field, .. }
        | Rule::Different { field, .. }
        | Rule::Greater { field, .. }
        | Rule::Less { field, .. }
        | Rule::Contains { field, .. }
        | Rule::Empty { field } => Some(field.clone()),
        _ => None,
    }
}

fn clone_raw(raw: &RawDestination) -> RawDestination {
    match raw {
        RawDestination::Target { id, pos } => RawDestination::Target {
            id: id.clone(),
            pos: *pos,
        },
        RawDestination::End { end, pos, span } => RawDestination::End {
            end: end.clone(),
            pos: *pos,
            span: *span,
        },
        RawDestination::Invalid => RawDestination::Invalid,
    }
}

fn destination_id(raw: &RawDestination) -> String {
    match raw {
        RawDestination::Target { id, .. } => id.clone(),
        RawDestination::End { end, .. } => end.id.clone(),
        RawDestination::Invalid => String::new(),
    }
}

fn leaf_key(rule: &Rule) -> (Option<&str>, Option<&str>, &'static str) {
    match rule {
        Rule::Equal { field, value } => (Some(field), Some(value), "equal"),
        Rule::Different { field, value } => (Some(field), Some(value), "different"),
        Rule::Greater { field, value } => (Some(field), Some(value), "greater"),
        Rule::Less { field, value } => (Some(field), Some(value), "less"),
        Rule::Contains { field, value } => (Some(field), Some(value), "contains"),
        Rule::Empty { field } => (Some(field), None, "empty"),
        _ => (None, None, ""),
    }
}

fn collect_functions(rule: &Rule, output: &mut BTreeSet<String>) {
    match rule {
        Rule::Function { name } => {
            output.insert(name.clone());
        }
        Rule::AllOf { args } | Rule::AnyOf { args } | Rule::Not { args } => {
            for child in args {
                collect_functions(child, output);
            }
        }
        _ => {}
    }
}

fn collect_assigns_stmt(stmt: &AstStmt, scope: &mut BTreeSet<String>) {
    match &stmt.node {
        Stmt::Statements(items) => {
            for item in items {
                collect_assigns_stmt(item, scope);
            }
        }
        Stmt::Assign(assign) => collect_assigns_target(&assign.lhs, scope),
        Stmt::AssignModify(target, _, _) => collect_assigns_target(target, scope),
        Stmt::If(_, body) => collect_assigns_stmt(body, scope),
        Stmt::IfElse(_, ramos) => {
            collect_assigns_stmt(&ramos.0, scope);
            collect_assigns_stmt(&ramos.1, scope);
        }
        Stmt::For(to) => {
            collect_assigns_target(&to.var, scope);
            collect_assigns_stmt(&to.body, scope);
        }
        Stmt::Def(def) => {
            scope.insert(def.name.node.ident.clone());
        }
        _ => {}
    }
}

fn collect_assigns_target(target: &AstAssignTarget, scope: &mut BTreeSet<String>) {
    use starlark::syntax::ast::AssignTarget;
    match &target.node {
        AssignTarget::Identifier(ident) => {
            scope.insert(ident.node.ident.clone());
        }
        AssignTarget::Tuple(items) => {
            for item in items {
                collect_assigns_target(item, scope);
            }
        }
        AssignTarget::Index(_) | AssignTarget::Dot(..) => {}
    }
}

struct Reader<'a> {
    place: String,
    known: &'static [&'static str],
    items: Vec<Item<'a>>,
    used_names: Vec<bool>,
    positions: BTreeMap<String, Pos>,
}

impl<'a> Reader<'a> {
    fn new(
        location: &str,
        _pos: Pos,
        known: &'static [&'static str],
        items: Vec<Item<'a>>,
    ) -> Self {
        let used_names = vec![false; items.len()];
        Self {
            place: location.to_owned(),
            known,
            items,
            used_names,
            positions: BTreeMap::new(),
        }
    }

    fn item(&mut self, form: &mut Form<'a>, name: &str) -> Option<&'a AstExpr> {
        for (i, item) in self.items.iter().enumerate() {
            if item.name.as_deref() == Some(name) && !self.used_names[i] {
                self.used_names[i] = true;
                let pos = form.pos(item.expr.span);
                self.positions.insert(name.to_owned(), pos);
                return Some(item.expr);
            }
        }
        None
    }

    fn positional(&mut self, index: usize) -> Option<&'a AstExpr> {
        let mut visto = 0usize;
        for (i, item) in self.items.iter().enumerate() {
            if item.name.is_some() {
                continue;
            }
            if visto == index {
                if self.used_names[i] {
                    return None;
                }
                self.used_names[i] = true;
                return Some(item.expr);
            }
            visto += 1;
        }
        None
    }

    fn pos_of(&self, key: &str) -> Option<Pos> {
        self.positions.get(key).copied()
    }

    fn text(&mut self, form: &mut Form<'a>, name: &str) -> Option<String> {
        let expr = self.item(form, name)?;
        let location = format!("the `{name}` argument of {}", self.place);
        form.text(expr, &location)
    }

    fn positional_text(&mut self, form: &mut Form<'a>, index: usize) -> Option<String> {
        let expr = self.positional(index)?;
        let pos = form.pos(expr.span);
        self.positions.insert(format!("__pos{index}"), pos);
        let place = format!("the positional argument {} of {}", index + 1, self.place);
        form.text(expr, &place)
    }

    fn refuse_leftovers(&mut self, form: &mut Form<'a>, message: &str) {
        for (i, item) in self.items.iter().enumerate() {
            if self.used_names.get(i).copied().unwrap_or(false) {
                continue;
            }
            let pos = form.pos(item.expr.span);
            form.error(Code::UnknownArgument, message.to_owned(), pos);
        }
        self.used_names = vec![true; self.items.len()];
    }

    fn close(&mut self, form: &mut Form<'a>) {
        let mut sobras: Vec<(Option<String>, Pos)> = Vec::new();
        for (i, item) in self.items.iter().enumerate() {
            if self.used_names.get(i).copied().unwrap_or(false) {
                continue;
            }
            let pos = form.pos(item.expr.span);
            sobras.push((item.name.clone(), pos));
        }
        let known = if self.known.is_empty() {
            String::new()
        } else {
            format!(" The arguments are: {}.", self.known.join(", "))
        };
        let location = self.place.clone();
        for (name, pos) in sobras {
            let message = match name {
                Some(name) => format!(
                    "{location} does not have argument `{name}`.{known} Check the spelling: a misspelled argument is refused instead of ignored."
                ),
                None => {
                    format!("{location} does not accept this extra positional argument.{known}")
                }
            };
            form.error(Code::UnknownArgument, message, pos);
        }
    }
}
