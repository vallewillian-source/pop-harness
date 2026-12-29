use std::collections::{BTreeMap, BTreeSet};

use poph_types::{ActionActor, FieldKind};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::authoring::serialize;
use crate::authoring::spans::{self, Patch, SpanIndex};
use crate::authoring::{Anchor, Projection, ProjectionStatus, ProjectionStop, SourceSpan, project};
use crate::cache::sha256_of_source;
use crate::compiler::Limits;
use crate::diagnostics::Diagnostic;
use crate::ir::{
    Action, Component, Decision, Def, Destination, DocumentSource, DocumentValue, Effect, End,
    Field, Flow, Ir, Rule, Step, Trigger,
};

pub const LOWERING_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EditOp {
    Set,
    Insert,
    Remove,
    Move,
    Rename,
}

impl EditOp {
    pub fn as_text(self) -> &'static str {
        match self {
            Self::Set => "set",
            Self::Insert => "insert",
            Self::Remove => "remove",
            Self::Move => "move",
            Self::Rename => "rename",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LowerEdit {
    pub op: EditOp,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct LowerRequest {
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub digest: Option<String>,
    #[serde(default)]
    pub document: Option<Value>,
    #[serde(default)]
    pub edits: Vec<LowerEdit>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LowerStatus {
    Valid,
    Invalid,
    Rejected,
    Stopped,
}

impl LowerStatus {
    pub fn as_text(self) -> &'static str {
        match self {
            Self::Valid => "valid",
            Self::Invalid => "invalid",
            Self::Rejected => "rejected",
            Self::Stopped => "stopped",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LowerIssue {
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edit: Option<usize>,
}

impl LowerIssue {
    fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_owned(),
            message: message.into(),
            path: None,
            edit: None,
        }
    }

    fn at(mut self, edit: usize, path: &str) -> Self {
        self.edit = Some(edit);
        self.path = Some(path.to_owned());
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SemanticEquality {
    pub equal: bool,
    pub expected_digest: String,
    pub actual_digest: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Lowered {
    pub version: u32,
    pub status: LowerStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_digest: Option<String>,
    pub digest: String,
    pub source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ir: Option<Ir>,
    pub anchors: Vec<Anchor>,
    pub spans: Vec<SourceSpan>,
    pub diagnostics: Vec<Diagnostic>,
    pub issues: Vec<LowerIssue>,
    pub applied: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub semantic_equality: Option<SemanticEquality>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop: Option<ProjectionStop>,
}

pub fn lower(request: &LowerRequest, limits: &Limits) -> Lowered {
    let kept = request.source.is_some() || request.digest.is_some();
    match (kept, request.document.is_some()) {
        (true, false) => {
            let source = request.source.as_deref().unwrap_or_default();
            let digest = request.digest.as_deref().unwrap_or_default();
            lower_kept(source, digest, &request.edits, limits)
        }
        (false, true) => {
            let document = request.document.as_ref().expect("a document was supplied");
            lower_fresh(document, limits)
        }
        _ => rejected(
            None,
            None,
            LowerIssue::new(
                "invalid_request",
                "send either `source` with `digest` and `edits`, or a fresh typed `document`",
            ),
        ),
    }
}

fn lower_kept(source: &str, digest: &str, edits: &[LowerEdit], limits: &Limits) -> Lowered {
    let base_digest = sha256_of_source(source);
    if digest != base_digest {
        return rejected(
            Some(source.to_owned()),
            Some(base_digest),
            LowerIssue::new(
                "base_digest_mismatch",
                "the digest does not match the base source; reload the draft before editing",
            ),
        );
    }
    let base = project(source, limits);
    if base.status != ProjectionStatus::Valid || base.ir.is_none() {
        let mut result = from_projection(base, LowerStatus::Rejected);
        result.base_digest = Some(base_digest);
        result.issues.push(LowerIssue::new(
            "base_invalid",
            "the base source does not compile; repair it before lowering an edit",
        ));
        return result;
    }
    let base_ir = base.ir.clone().expect("a valid projection has IR");
    let Some(index) = spans::index(source) else {
        let mut result = from_projection(base, LowerStatus::Rejected);
        result.base_digest = Some(base_digest);
        result.issues.push(LowerIssue::new(
            "base_invalid",
            "the base source could not be indexed",
        ));
        return result;
    };
    match apply_edits(source, &index, &base_ir, edits) {
        Err(issues) => {
            let mut result = from_projection(base, LowerStatus::Rejected);
            result.base_digest = Some(base_digest);
            result.issues = issues;
            result
        }
        Ok(prepared) => finish_kept(source, &base_digest, base_ir, prepared, limits),
    }
}

fn lower_fresh(document: &Value, limits: &Limits) -> Lowered {
    let Some(version) = document.get("schema_version") else {
        return rejected(
            None,
            None,
            LowerIssue::new(
                "unsupported_schema",
                "the typed document must carry `schema_version`",
            ),
        );
    };
    let schema = version.as_u64();
    if schema != Some(crate::ir::SCHEMA_VERSION as u64) {
        return rejected(
            None,
            None,
            LowerIssue::new(
                "unsupported_schema",
                format!(
                    "the typed document has schema {} and this build lowers schema {}",
                    version,
                    crate::ir::SCHEMA_VERSION
                ),
            ),
        );
    }
    let mut value = document.clone();
    normalize_document(&mut value);
    let expected: Ir = match serde_json::from_value(value) {
        Ok(expected) => expected,
        Err(error) => {
            return rejected(
                None,
                None,
                LowerIssue::new(
                    "invalid_document",
                    format!("the typed document does not match the IR contract: {error}"),
                ),
            );
        }
    };
    let candidate = serialize::document(&expected);
    finish_fresh(&candidate, expected, limits)
}

struct Prepared {
    candidate: String,
    expected: Ir,
    applied: Vec<String>,
}

fn finish_kept(
    base_source: &str,
    base_digest: &str,
    base_ir: Ir,
    prepared: Prepared,
    limits: &Limits,
) -> Lowered {
    let candidate = project(&prepared.candidate, limits);
    let mut result = from_projection(candidate, LowerStatus::Invalid);
    result.base_digest = Some(base_digest.to_owned());
    result.applied = prepared.applied;
    if result.status == LowerStatus::Stopped {
        return result;
    }
    let Some(actual) = result.ir.clone() else {
        result.status = LowerStatus::Invalid;
        return result;
    };
    let expected_digest = sha256_of_source(&prepared.expected.to_json());
    let actual_digest = sha256_of_source(&actual.to_json());
    if actual != prepared.expected {
        result.status = LowerStatus::Rejected;
        result.source = base_source.to_owned();
        result.digest = sha256_of_source(base_source);
        result.ir = Some(base_ir);
        result.semantic_equality = Some(SemanticEquality {
            equal: false,
            expected_digest,
            actual_digest,
        });
        result.issues.push(LowerIssue::new(
            "semantic_divergence",
            "the lowered source does not compile to the edited document; the base source was kept unchanged",
        ));
        return result;
    }
    result.status = LowerStatus::Valid;
    result.semantic_equality = Some(SemanticEquality {
        equal: true,
        expected_digest,
        actual_digest,
    });
    result
}

fn finish_fresh(candidate: &str, expected: Ir, limits: &Limits) -> Lowered {
    let projection = project(candidate, limits);
    let mut result = from_projection(projection, LowerStatus::Invalid);
    if result.status == LowerStatus::Stopped {
        return result;
    }
    let Some(actual) = result.ir.clone() else {
        result.status = LowerStatus::Invalid;
        return result;
    };
    let expected_digest = sha256_of_source(&expected.to_json());
    let actual_digest = sha256_of_source(&actual.to_json());
    if actual != expected {
        result.status = LowerStatus::Rejected;
        result.source = candidate.to_owned();
        result.digest = sha256_of_source(candidate);
        result.ir = None;
        result.semantic_equality = Some(SemanticEquality {
            equal: false,
            expected_digest,
            actual_digest,
        });
        result.issues.push(LowerIssue::new(
            "semantic_divergence",
            "the serialized document does not compile back to the same typed document",
        ));
        return result;
    }
    result.status = LowerStatus::Valid;
    result.semantic_equality = Some(SemanticEquality {
        equal: true,
        expected_digest,
        actual_digest,
    });
    result
}

fn from_projection(projection: Projection, status: LowerStatus) -> Lowered {
    let status = match projection.status {
        ProjectionStatus::Stopped => LowerStatus::Stopped,
        _ => status,
    };
    Lowered {
        version: LOWERING_VERSION,
        status,
        base_digest: None,
        digest: projection.digest,
        source: projection.source,
        ir: projection.ir,
        anchors: projection.anchors,
        spans: projection.spans,
        diagnostics: projection.diagnostics,
        issues: Vec::new(),
        applied: Vec::new(),
        semantic_equality: None,
        stop: projection.stop,
    }
}

fn rejected(source: Option<String>, base_digest: Option<String>, issue: LowerIssue) -> Lowered {
    let source = source.unwrap_or_default();
    let digest = sha256_of_source(&source);
    Lowered {
        version: LOWERING_VERSION,
        status: LowerStatus::Rejected,
        base_digest,
        digest,
        source,
        ir: None,
        anchors: Vec::new(),
        spans: Vec::new(),
        diagnostics: Vec::new(),
        issues: vec![issue],
        applied: Vec::new(),
        semantic_equality: None,
        stop: None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Seg {
    Name(String),
    Index(usize),
    Key(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FlowProp {
    Id,
    Name,
    Description,
    Start,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TriggerProp {
    When,
    NotWhen,
    Examples,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StepProp {
    Id,
    Name,
    Instruction,
    Actors,
    Fields,
    Actions,
    OnEnter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FieldProp {
    Id,
    Label,
    Kind,
    Required,
    Options,
    Help,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActionProp {
    Id,
    Label,
    Requires,
    Actor,
    GoesTo,
    Effects,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DecisionProp {
    Id,
    Condition,
    Then,
    Otherwise,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EndProp {
    Id,
    Result,
    EndsService,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DefProp {
    Name,
    Source,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ComponentProp {
    Id,
    Name,
    Document,
    Message,
    Values,
    GoesTo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DocumentValueProp {
    Field,
    Source,
    SourcePath,
    SourceValue,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Slot {
    Flow,
    FlowProp(FlowProp),
    Trigger,
    TriggerProp(TriggerProp),
    TriggerExample(usize),
    Steps,
    Step(usize),
    StepProp(usize, StepProp),
    StepActor(usize, usize),
    Field(usize, usize),
    FieldProp(usize, usize, FieldProp),
    FieldOption(usize, usize, usize),
    Action(usize, usize),
    ActionProp(usize, usize, ActionProp),
    ActionRequire(usize, usize, usize),
    EffectInAction(usize, usize, usize),
    EffectInStep(usize, usize),
    Decisions,
    Decision(usize),
    DecisionProp(usize, DecisionProp),
    ConditionArg(usize, Vec<usize>),
    Ends,
    End(usize),
    EndProp(usize, EndProp),
    Defs,
    Def(usize),
    DefProp(usize, DefProp),
    Components,
    Component {
        id: String,
        index: usize,
    },
    ComponentProp {
        id: String,
        index: usize,
        prop: ComponentProp,
    },
    DocumentValue {
        id: String,
        index: usize,
        value: usize,
    },
    DocumentValueProp {
        id: String,
        index: usize,
        value: usize,
        prop: DocumentValueProp,
    },
}

fn tokenize(path: &str) -> Result<Vec<Seg>, String> {
    let bytes = path.as_bytes();
    if bytes.is_empty() {
        return Err("the path is empty".to_owned());
    }
    let mut tokens = Vec::new();
    let mut index = 0usize;
    loop {
        let start = index;
        while index < bytes.len() && (bytes[index].is_ascii_alphanumeric() || bytes[index] == b'_')
        {
            index += 1;
        }
        if index == start {
            return Err(format!("`{path}` has an invalid path segment"));
        }
        let name = path[start..index].to_owned();
        tokens.push(Seg::Name(name));
        while index < bytes.len() && bytes[index] == b'[' {
            index += 1;
            let start = index;
            if index < bytes.len() && bytes[index].is_ascii_digit() {
                while index < bytes.len() && bytes[index].is_ascii_digit() {
                    index += 1;
                }
                if index >= bytes.len() || bytes[index] != b']' {
                    return Err(format!("`{path}` has an invalid list index"));
                }
                let number = path[start..index]
                    .parse::<usize>()
                    .map_err(|_| format!("`{path}` has an invalid list index"))?;
                index += 1;
                tokens.push(Seg::Index(number));
            } else {
                while index < bytes.len()
                    && (bytes[index].is_ascii_alphanumeric() || bytes[index] == b'_')
                {
                    index += 1;
                }
                if index == start || index >= bytes.len() || bytes[index] != b']' {
                    return Err(format!("`{path}` has an invalid list index"));
                }
                tokens.push(Seg::Key(path[start..index].to_owned()));
                index += 1;
            }
        }
        if index == bytes.len() {
            break;
        }
        if bytes[index] != b'.' {
            return Err(format!("`{path}` has an invalid path separator"));
        }
        index += 1;
        if index == bytes.len() {
            return Err(format!("`{path}` ends with a separator"));
        }
    }
    Ok(tokens)
}

fn name(segment: Option<&Seg>) -> Result<&str, String> {
    match segment {
        Some(Seg::Name(value)) => Ok(value),
        _ => Err("the path expects a property name".to_owned()),
    }
}

fn index(segment: Option<&Seg>) -> Result<usize, String> {
    match segment {
        Some(Seg::Index(value)) => Ok(*value),
        _ => Err("the path expects a list index".to_owned()),
    }
}

fn parse_slot(path: &str, ir: &Ir) -> Result<Slot, String> {
    let tokens = tokenize(path)?;
    let head = name(tokens.first())?;
    let slot = match head {
        "flow" => match tokens.len() {
            1 => Slot::Flow,
            2 => Slot::FlowProp(parse_flow_prop(name(tokens.get(1))?)?),
            _ => return Err(format!("`{path}` is not a flow property")),
        },
        "trigger" => match tokens.len() {
            1 => Slot::Trigger,
            2 => Slot::TriggerProp(parse_trigger_prop(name(tokens.get(1))?)?),
            3 if name(tokens.get(1))? == "examples" => Slot::TriggerExample(index(tokens.get(2))?),
            _ => return Err(format!("`{path}` is not a trigger property")),
        },
        "steps" => parse_step_slot(&tokens, path)?,
        "decisions" => parse_decision_slot(&tokens, path)?,
        "components" => parse_component_slot(&tokens, path, ir)?,
        "ends" => match tokens.len() {
            1 => Slot::Ends,
            2 => Slot::End(index(tokens.get(1))?),
            3 => Slot::EndProp(index(tokens.get(1))?, parse_end_prop(name(tokens.get(2))?)?),
            _ => return Err(format!("`{path}` is not an end property")),
        },
        "defs" => match tokens.len() {
            1 => Slot::Defs,
            2 => Slot::Def(index(tokens.get(1))?),
            3 => Slot::DefProp(index(tokens.get(1))?, parse_def_prop(name(tokens.get(2))?)?),
            _ => return Err(format!("`{path}` is not a function property")),
        },
        other => return Err(format!("`{other}` is not an authoring collection")),
    };
    let canonical = slot.path();
    if canonical != path {
        return Err(format!(
            "`{path}` is not the canonical editor path (use `{canonical}`)"
        ));
    }
    Ok(slot)
}

fn parse_step_slot(tokens: &[Seg], path: &str) -> Result<Slot, String> {
    match tokens.len() {
        1 => return Ok(Slot::Steps),
        2 => return Ok(Slot::Step(index(tokens.get(1))?)),
        _ => {}
    }
    let step = index(tokens.get(1))?;
    match name(tokens.get(2))? {
        "id" if tokens.len() == 3 => Ok(Slot::StepProp(step, StepProp::Id)),
        "name" if tokens.len() == 3 => Ok(Slot::StepProp(step, StepProp::Name)),
        "instruction" if tokens.len() == 3 => Ok(Slot::StepProp(step, StepProp::Instruction)),
        "actors" => match tokens.len() {
            3 => Ok(Slot::StepProp(step, StepProp::Actors)),
            4 => Ok(Slot::StepActor(step, index(tokens.get(3))?)),
            _ => Err(format!("`{path}` is not a step actor path")),
        },
        "fields" => match tokens.len() {
            3 => Ok(Slot::StepProp(step, StepProp::Fields)),
            4 => Ok(Slot::Field(step, index(tokens.get(3))?)),
            _ => {
                let field = index(tokens.get(3))?;
                match name(tokens.get(4))? {
                    "id" if tokens.len() == 5 => Ok(Slot::FieldProp(step, field, FieldProp::Id)),
                    "label" if tokens.len() == 5 => {
                        Ok(Slot::FieldProp(step, field, FieldProp::Label))
                    }
                    "kind" if tokens.len() == 5 => {
                        Ok(Slot::FieldProp(step, field, FieldProp::Kind))
                    }
                    "required" if tokens.len() == 5 => {
                        Ok(Slot::FieldProp(step, field, FieldProp::Required))
                    }
                    "help" if tokens.len() == 5 => {
                        Ok(Slot::FieldProp(step, field, FieldProp::Help))
                    }
                    "options" => match tokens.len() {
                        5 => Ok(Slot::FieldProp(step, field, FieldProp::Options)),
                        6 => Ok(Slot::FieldOption(step, field, index(tokens.get(5))?)),
                        _ => Err(format!("`{path}` is not a field option path")),
                    },
                    other => Err(format!("`{other}` is not a field property")),
                }
            }
        },
        "actions" => match tokens.len() {
            3 => Ok(Slot::StepProp(step, StepProp::Actions)),
            4 => Ok(Slot::Action(step, index(tokens.get(3))?)),
            _ => {
                let action = index(tokens.get(3))?;
                match name(tokens.get(4))? {
                    "id" if tokens.len() == 5 => Ok(Slot::ActionProp(step, action, ActionProp::Id)),
                    "label" if tokens.len() == 5 => {
                        Ok(Slot::ActionProp(step, action, ActionProp::Label))
                    }
                    "actor" if tokens.len() == 5 => {
                        Ok(Slot::ActionProp(step, action, ActionProp::Actor))
                    }
                    "goes_to" if tokens.len() == 5 => {
                        Ok(Slot::ActionProp(step, action, ActionProp::GoesTo))
                    }
                    "requires" => match tokens.len() {
                        5 => Ok(Slot::ActionProp(step, action, ActionProp::Requires)),
                        6 => Ok(Slot::ActionRequire(step, action, index(tokens.get(5))?)),
                        _ => Err(format!("`{path}` is not an action requirement path")),
                    },
                    "effects" => match tokens.len() {
                        5 => Ok(Slot::ActionProp(step, action, ActionProp::Effects)),
                        6 => Ok(Slot::EffectInAction(step, action, index(tokens.get(5))?)),
                        _ => Err(format!("`{path}` is not an action effect path")),
                    },
                    other => Err(format!("`{other}` is not an action property")),
                }
            }
        },
        "on_enter" => match tokens.len() {
            3 => Ok(Slot::StepProp(step, StepProp::OnEnter)),
            4 => Ok(Slot::EffectInStep(step, index(tokens.get(3))?)),
            _ => Err(format!("`{path}` is not a step effect path")),
        },
        other => Err(format!("`{other}` is not a step property")),
    }
}

fn parse_decision_slot(tokens: &[Seg], path: &str) -> Result<Slot, String> {
    match tokens.len() {
        1 => return Ok(Slot::Decisions),
        2 => return Ok(Slot::Decision(index(tokens.get(1))?)),
        _ => {}
    }
    let decision = index(tokens.get(1))?;
    let property = name(tokens.get(2))?;
    if property != "condition" {
        if tokens.len() != 3 {
            return Err(format!("`{path}` is not a decision property"));
        }
        let prop = match property {
            "id" => DecisionProp::Id,
            "then" => DecisionProp::Then,
            "otherwise" => DecisionProp::Otherwise,
            other => return Err(format!("`{other}` is not a decision property")),
        };
        return Ok(Slot::DecisionProp(decision, prop));
    }
    if tokens.len() == 3 {
        return Ok(Slot::DecisionProp(decision, DecisionProp::Condition));
    }
    let mut parts = Vec::new();
    let mut cursor = 3usize;
    while cursor < tokens.len() {
        if name(tokens.get(cursor))? != "args" {
            return Err(format!("`{path}` is not a condition argument path"));
        }
        parts.push(index(tokens.get(cursor + 1))?);
        cursor += 2;
    }
    if parts.is_empty() {
        return Err(format!("`{path}` is not a condition argument path"));
    }
    Ok(Slot::ConditionArg(decision, parts))
}

fn component_ref(segment: Option<&Seg>, ir: &Ir) -> Result<(String, usize), String> {
    match segment {
        Some(Seg::Index(number)) => ir
            .components
            .get(*number)
            .map(|component| (component.id().to_owned(), *number))
            .ok_or_else(|| format!("`components[{number}]` does not exist")),
        Some(Seg::Key(id)) => ir
            .components
            .iter()
            .position(|component| component.id() == id.as_str())
            .map(|position| (id.clone(), position))
            .ok_or_else(|| format!("`components[{id}]` does not exist")),
        _ => Err("the path expects a component id".to_owned()),
    }
}

fn parse_component_slot(tokens: &[Seg], path: &str, ir: &Ir) -> Result<Slot, String> {
    if tokens.len() == 1 {
        return Ok(Slot::Components);
    }
    let (id, component_index) = component_ref(tokens.get(1), ir)?;
    if tokens.len() == 2 {
        return Ok(Slot::Component {
            id,
            index: component_index,
        });
    }
    let property = name(tokens.get(2))?;
    if property != "values" {
        if tokens.len() != 3 {
            return Err(format!("`{path}` is not a component property"));
        }
        let prop = match property {
            "id" => ComponentProp::Id,
            "name" => ComponentProp::Name,
            "document" => ComponentProp::Document,
            "message" => ComponentProp::Message,
            "goes_to" => ComponentProp::GoesTo,
            other => return Err(format!("`{other}` is not a component property")),
        };
        return Ok(Slot::ComponentProp {
            id,
            index: component_index,
            prop,
        });
    }
    match tokens.len() {
        3 => Ok(Slot::ComponentProp {
            id,
            index: component_index,
            prop: ComponentProp::Values,
        }),
        4 => Ok(Slot::DocumentValue {
            id,
            index: component_index,
            value: index(tokens.get(3))?,
        }),
        5 => {
            let value = index(tokens.get(3))?;
            let prop = match name(tokens.get(4))? {
                "field" => DocumentValueProp::Field,
                "source" => DocumentValueProp::Source,
                other => return Err(format!("`{other}` is not a document value property")),
            };
            Ok(Slot::DocumentValueProp {
                id,
                index: component_index,
                value,
                prop,
            })
        }
        6 => {
            let value = index(tokens.get(3))?;
            if name(tokens.get(4))? != "source" {
                return Err(format!("`{path}` is not a document value source path"));
            }
            let prop = match name(tokens.get(5))? {
                "path" => DocumentValueProp::SourcePath,
                "value" => DocumentValueProp::SourceValue,
                other => return Err(format!("`{other}` is not a document value source property")),
            };
            Ok(Slot::DocumentValueProp {
                id,
                index: component_index,
                value,
                prop,
            })
        }
        _ => Err(format!("`{path}` is not a document value path")),
    }
}

fn parse_flow_prop(value: &str) -> Result<FlowProp, String> {
    match value {
        "id" => Ok(FlowProp::Id),
        "name" => Ok(FlowProp::Name),
        "description" => Ok(FlowProp::Description),
        "start" => Ok(FlowProp::Start),
        other => Err(format!("`{other}` is not a flow property")),
    }
}

fn parse_trigger_prop(value: &str) -> Result<TriggerProp, String> {
    match value {
        "when" => Ok(TriggerProp::When),
        "not_when" => Ok(TriggerProp::NotWhen),
        "examples" => Ok(TriggerProp::Examples),
        other => Err(format!("`{other}` is not a trigger property")),
    }
}

fn parse_end_prop(value: &str) -> Result<EndProp, String> {
    match value {
        "id" => Ok(EndProp::Id),
        "result" => Ok(EndProp::Result),
        "ends_service" => Ok(EndProp::EndsService),
        other => Err(format!("`{other}` is not an end property")),
    }
}

fn parse_def_prop(value: &str) -> Result<DefProp, String> {
    match value {
        "name" => Ok(DefProp::Name),
        "source" => Ok(DefProp::Source),
        other => Err(format!("`{other}` is not a function property")),
    }
}

impl Slot {
    fn path(&self) -> String {
        match self {
            Self::Flow => "flow".to_owned(),
            Self::FlowProp(prop) => format!("flow.{}", flow_prop_name(*prop)),
            Self::Trigger => "trigger".to_owned(),
            Self::TriggerProp(prop) => format!("trigger.{}", trigger_prop_name(*prop)),
            Self::TriggerExample(index) => format!("trigger.examples[{index}]"),
            Self::Steps => "steps".to_owned(),
            Self::Step(step) => format!("steps[{step}]"),
            Self::StepProp(step, prop) => format!("steps[{step}].{}", step_prop_name(*prop)),
            Self::StepActor(step, index) => format!("steps[{step}].actors[{index}]"),
            Self::Field(step, field) => format!("steps[{step}].fields[{field}]"),
            Self::FieldProp(step, field, prop) => {
                format!("steps[{step}].fields[{field}].{}", field_prop_name(*prop))
            }
            Self::FieldOption(step, field, index) => {
                format!("steps[{step}].fields[{field}].options[{index}]")
            }
            Self::Action(step, action) => format!("steps[{step}].actions[{action}]"),
            Self::ActionProp(step, action, prop) => {
                format!(
                    "steps[{step}].actions[{action}].{}",
                    action_prop_name(*prop)
                )
            }
            Self::ActionRequire(step, action, index) => {
                format!("steps[{step}].actions[{action}].requires[{index}]")
            }
            Self::EffectInAction(step, action, index) => {
                format!("steps[{step}].actions[{action}].effects[{index}]")
            }
            Self::EffectInStep(step, index) => format!("steps[{step}].on_enter[{index}]"),
            Self::Decisions => "decisions".to_owned(),
            Self::Decision(decision) => format!("decisions[{decision}]"),
            Self::DecisionProp(decision, prop) => {
                format!("decisions[{decision}].{}", decision_prop_name(*prop))
            }
            Self::ConditionArg(decision, parts) => {
                let mut path = format!("decisions[{decision}].condition");
                for part in parts {
                    path.push_str(&format!(".args[{part}]"));
                }
                path
            }
            Self::Ends => "ends".to_owned(),
            Self::End(index) => format!("ends[{index}]"),
            Self::EndProp(index, prop) => format!("ends[{index}].{}", end_prop_name(*prop)),
            Self::Defs => "defs".to_owned(),
            Self::Def(index) => format!("defs[{index}]"),
            Self::DefProp(index, prop) => format!("defs[{index}].{}", def_prop_name(*prop)),
            Self::Components => "components".to_owned(),
            Self::Component { id, .. } => format!("components[{id}]"),
            Self::ComponentProp { id, prop, .. } => {
                format!("components[{id}].{}", component_prop_name(*prop))
            }
            Self::DocumentValue { id, value, .. } => format!("components[{id}].values[{value}]"),
            Self::DocumentValueProp {
                id, value, prop, ..
            } => format!(
                "components[{id}].values[{value}].{}",
                document_value_prop_name(*prop)
            ),
        }
    }

    fn json_segments(&self) -> Vec<Seg> {
        match self {
            Self::Flow => vec![Seg::Name("flow".to_owned())],
            Self::FlowProp(FlowProp::Start) => vec![Seg::Name("start".to_owned())],
            Self::FlowProp(prop) => vec![
                Seg::Name("flow".to_owned()),
                Seg::Name(flow_prop_name(*prop).to_owned()),
            ],
            Self::Trigger => vec![Seg::Name("trigger".to_owned())],
            Self::TriggerProp(prop) => vec![
                Seg::Name("trigger".to_owned()),
                Seg::Name(trigger_prop_name(*prop).to_owned()),
            ],
            Self::TriggerExample(index) => vec![
                Seg::Name("trigger".to_owned()),
                Seg::Name("examples".to_owned()),
                Seg::Index(*index),
            ],
            Self::Steps => vec![Seg::Name("steps".to_owned())],
            Self::Step(step) => vec![Seg::Name("steps".to_owned()), Seg::Index(*step)],
            Self::StepProp(step, prop) => vec![
                Seg::Name("steps".to_owned()),
                Seg::Index(*step),
                Seg::Name(step_json_name(*prop).to_owned()),
            ],
            Self::StepActor(step, index) => vec![
                Seg::Name("steps".to_owned()),
                Seg::Index(*step),
                Seg::Name("action_actors".to_owned()),
                Seg::Index(*index),
            ],
            Self::Field(step, field) => vec![
                Seg::Name("steps".to_owned()),
                Seg::Index(*step),
                Seg::Name("fields".to_owned()),
                Seg::Index(*field),
            ],
            Self::FieldProp(step, field, prop) => vec![
                Seg::Name("steps".to_owned()),
                Seg::Index(*step),
                Seg::Name("fields".to_owned()),
                Seg::Index(*field),
                Seg::Name(field_prop_name(*prop).to_owned()),
            ],
            Self::FieldOption(step, field, index) => vec![
                Seg::Name("steps".to_owned()),
                Seg::Index(*step),
                Seg::Name("fields".to_owned()),
                Seg::Index(*field),
                Seg::Name("options".to_owned()),
                Seg::Index(*index),
            ],
            Self::Action(step, action) => vec![
                Seg::Name("steps".to_owned()),
                Seg::Index(*step),
                Seg::Name("actions".to_owned()),
                Seg::Index(*action),
            ],
            Self::ActionProp(step, action, prop) => vec![
                Seg::Name("steps".to_owned()),
                Seg::Index(*step),
                Seg::Name("actions".to_owned()),
                Seg::Index(*action),
                Seg::Name(action_prop_name(*prop).to_owned()),
            ],
            Self::ActionRequire(step, action, index) => vec![
                Seg::Name("steps".to_owned()),
                Seg::Index(*step),
                Seg::Name("actions".to_owned()),
                Seg::Index(*action),
                Seg::Name("requires".to_owned()),
                Seg::Index(*index),
            ],
            Self::EffectInAction(step, action, index) => vec![
                Seg::Name("steps".to_owned()),
                Seg::Index(*step),
                Seg::Name("actions".to_owned()),
                Seg::Index(*action),
                Seg::Name("effects".to_owned()),
                Seg::Index(*index),
            ],
            Self::EffectInStep(step, index) => vec![
                Seg::Name("steps".to_owned()),
                Seg::Index(*step),
                Seg::Name("on_enter".to_owned()),
                Seg::Index(*index),
            ],
            Self::Decisions => vec![Seg::Name("decisions".to_owned())],
            Self::Decision(decision) => {
                vec![Seg::Name("decisions".to_owned()), Seg::Index(*decision)]
            }
            Self::DecisionProp(decision, prop) => vec![
                Seg::Name("decisions".to_owned()),
                Seg::Index(*decision),
                Seg::Name(decision_prop_name(*prop).to_owned()),
            ],
            Self::ConditionArg(decision, parts) => {
                let mut segments = vec![
                    Seg::Name("decisions".to_owned()),
                    Seg::Index(*decision),
                    Seg::Name("condition".to_owned()),
                ];
                for part in parts {
                    segments.push(Seg::Name("args".to_owned()));
                    segments.push(Seg::Index(*part));
                }
                segments
            }
            Self::Ends => vec![Seg::Name("ends".to_owned())],
            Self::End(index) => vec![Seg::Name("ends".to_owned()), Seg::Index(*index)],
            Self::EndProp(index, prop) => vec![
                Seg::Name("ends".to_owned()),
                Seg::Index(*index),
                Seg::Name(end_prop_name(*prop).to_owned()),
            ],
            Self::Defs => vec![Seg::Name("defs".to_owned())],
            Self::Def(index) => vec![Seg::Name("defs".to_owned()), Seg::Index(*index)],
            Self::DefProp(index, prop) => vec![
                Seg::Name("defs".to_owned()),
                Seg::Index(*index),
                Seg::Name(def_prop_name(*prop).to_owned()),
            ],
            Self::Components => vec![Seg::Name("components".to_owned())],
            Self::Component { id, .. } => {
                vec![Seg::Name("components".to_owned()), Seg::Key(id.clone())]
            }
            Self::ComponentProp { id, prop, .. } => vec![
                Seg::Name("components".to_owned()),
                Seg::Key(id.clone()),
                Seg::Name(component_prop_name(*prop).to_owned()),
            ],
            Self::DocumentValue { id, value, .. } => vec![
                Seg::Name("components".to_owned()),
                Seg::Key(id.clone()),
                Seg::Name("values".to_owned()),
                Seg::Index(*value),
            ],
            Self::DocumentValueProp {
                id, value, prop, ..
            } => {
                let mut segments = vec![
                    Seg::Name("components".to_owned()),
                    Seg::Key(id.clone()),
                    Seg::Name("values".to_owned()),
                    Seg::Index(*value),
                ];
                match prop {
                    DocumentValueProp::Field => segments.push(Seg::Name("field".to_owned())),
                    DocumentValueProp::Source => segments.push(Seg::Name("source".to_owned())),
                    DocumentValueProp::SourcePath => {
                        segments.push(Seg::Name("source".to_owned()));
                        segments.push(Seg::Name("path".to_owned()));
                    }
                    DocumentValueProp::SourceValue => {
                        segments.push(Seg::Name("source".to_owned()));
                        segments.push(Seg::Name("value".to_owned()));
                    }
                }
                segments
            }
        }
    }

    fn optional_argument(&self) -> Option<(String, &'static str)> {
        match self {
            Self::FlowProp(FlowProp::Description) => Some(("flow".to_owned(), "description")),
            Self::TriggerProp(TriggerProp::NotWhen) => Some(("trigger".to_owned(), "not_when")),
            Self::TriggerProp(TriggerProp::Examples) => Some(("trigger".to_owned(), "examples")),
            Self::StepProp(step, prop) => {
                let argument = match prop {
                    StepProp::Instruction => "instruction",
                    StepProp::Actors => "actors",
                    StepProp::Fields => "fields",
                    StepProp::Actions => "actions",
                    StepProp::OnEnter => "on_enter",
                    StepProp::Id | StepProp::Name => return None,
                };
                Some((format!("steps[{step}]"), argument))
            }
            Self::FieldProp(step, field, prop) => {
                let argument = match prop {
                    FieldProp::Kind => "kind",
                    FieldProp::Required => "required",
                    FieldProp::Options => "options",
                    FieldProp::Help => "help",
                    FieldProp::Id | FieldProp::Label => return None,
                };
                Some((format!("steps[{step}].fields[{field}]"), argument))
            }
            Self::ActionProp(step, action, prop) => {
                let argument = match prop {
                    ActionProp::Requires => "requires",
                    ActionProp::Actor => "actor",
                    ActionProp::Effects => "effects",
                    ActionProp::Id | ActionProp::Label | ActionProp::GoesTo => return None,
                };
                Some((format!("steps[{step}].actions[{action}]"), argument))
            }
            Self::ComponentProp { id, prop, .. } => {
                let argument = match prop {
                    ComponentProp::Message => "message",
                    ComponentProp::Values => "values",
                    ComponentProp::Id
                    | ComponentProp::Name
                    | ComponentProp::Document
                    | ComponentProp::GoesTo => return None,
                };
                Some((format!("components[{id}]"), argument))
            }
            _ => None,
        }
    }
}

fn flow_prop_name(prop: FlowProp) -> &'static str {
    match prop {
        FlowProp::Id => "id",
        FlowProp::Name => "name",
        FlowProp::Description => "description",
        FlowProp::Start => "start",
    }
}

fn trigger_prop_name(prop: TriggerProp) -> &'static str {
    match prop {
        TriggerProp::When => "when",
        TriggerProp::NotWhen => "not_when",
        TriggerProp::Examples => "examples",
    }
}

fn step_prop_name(prop: StepProp) -> &'static str {
    match prop {
        StepProp::Id => "id",
        StepProp::Name => "name",
        StepProp::Instruction => "instruction",
        StepProp::Actors => "actors",
        StepProp::Fields => "fields",
        StepProp::Actions => "actions",
        StepProp::OnEnter => "on_enter",
    }
}

fn step_json_name(prop: StepProp) -> &'static str {
    match prop {
        StepProp::Actors => "action_actors",
        other => step_prop_name(other),
    }
}

fn field_prop_name(prop: FieldProp) -> &'static str {
    match prop {
        FieldProp::Id => "id",
        FieldProp::Label => "label",
        FieldProp::Kind => "kind",
        FieldProp::Required => "required",
        FieldProp::Options => "options",
        FieldProp::Help => "help",
    }
}

fn action_prop_name(prop: ActionProp) -> &'static str {
    match prop {
        ActionProp::Id => "id",
        ActionProp::Label => "label",
        ActionProp::Requires => "requires",
        ActionProp::Actor => "actor",
        ActionProp::GoesTo => "goes_to",
        ActionProp::Effects => "effects",
    }
}

fn decision_prop_name(prop: DecisionProp) -> &'static str {
    match prop {
        DecisionProp::Id => "id",
        DecisionProp::Condition => "condition",
        DecisionProp::Then => "then",
        DecisionProp::Otherwise => "otherwise",
    }
}

fn end_prop_name(prop: EndProp) -> &'static str {
    match prop {
        EndProp::Id => "id",
        EndProp::Result => "result",
        EndProp::EndsService => "ends_service",
    }
}

fn def_prop_name(prop: DefProp) -> &'static str {
    match prop {
        DefProp::Name => "name",
        DefProp::Source => "source",
    }
}

fn component_prop_name(prop: ComponentProp) -> &'static str {
    match prop {
        ComponentProp::Id => "id",
        ComponentProp::Name => "name",
        ComponentProp::Document => "document",
        ComponentProp::Message => "message",
        ComponentProp::Values => "values",
        ComponentProp::GoesTo => "goes_to",
    }
}

fn document_value_prop_name(prop: DocumentValueProp) -> &'static str {
    match prop {
        DocumentValueProp::Field => "field",
        DocumentValueProp::Source => "source",
        DocumentValueProp::SourcePath => "source.path",
        DocumentValueProp::SourceValue => "source.value",
    }
}

#[derive(Debug, Clone)]
enum NewValue {
    Text(String),
    Step(Step),
    OptionalText(Option<String>),
    Bool(bool),
    Actor(ActionActor),
    OptionalActor(Option<ActionActor>),
    Actors(Vec<ActionActor>),
    Kind(FieldKind),
    Field(Field),
    Fields(Vec<Field>),
    Action(Action),
    Actions(Vec<Action>),
    Decision(Decision),
    Rule(Rule),
    Destination(Destination),
    Effect(Effect),
    Effects(Vec<Effect>),
    End(End),
    Def(Def),
    Flow(Flow),
    Trigger(Trigger),
    Texts(Vec<String>),
    Component(Component),
    DocumentValues(Vec<DocumentValue>),
    DocumentValue(DocumentValue),
    DocumentSourceWhole(DocumentSource),
    SourceValue(Value),
}

fn parse_new_value(slot: &Slot, value: &Value) -> Result<NewValue, String> {
    let typed = |name: &str| format!("`{}` expects {name}", slot.path());
    match slot {
        Slot::Flow => from_json(value).map(NewValue::Flow),
        Slot::FlowProp(prop) => match prop {
            FlowProp::Id | FlowProp::Name | FlowProp::Start => from_json(value).map(NewValue::Text),
            FlowProp::Description => from_json(value).map(NewValue::OptionalText),
        },
        Slot::Trigger => from_json(value).map(NewValue::Trigger),
        Slot::TriggerProp(prop) => match prop {
            TriggerProp::When => from_json(value).map(NewValue::Text),
            TriggerProp::NotWhen => from_json(value).map(NewValue::OptionalText),
            TriggerProp::Examples => from_json(value).map(NewValue::Texts),
        },
        Slot::TriggerExample(_) => from_json(value).map(NewValue::Text),
        Slot::Step(_) => from_json(value).map(NewValue::Step),
        Slot::StepProp(_, prop) => match prop {
            StepProp::Id | StepProp::Name => from_json(value).map(NewValue::Text),
            StepProp::Instruction => from_json(value).map(NewValue::OptionalText),
            StepProp::Actors => from_json(value).map(NewValue::Actors),
            StepProp::Fields => from_json(value).map(NewValue::Fields),
            StepProp::Actions => from_json(value).map(NewValue::Actions),
            StepProp::OnEnter => from_json(value).map(NewValue::Effects),
        },
        Slot::StepActor(_, _) => from_json(value).map(NewValue::Actor),
        Slot::Field(_, _) => from_json(value).map(NewValue::Field),
        Slot::FieldProp(_, _, prop) => match prop {
            FieldProp::Id | FieldProp::Label => from_json(value).map(NewValue::Text),
            FieldProp::Kind => from_json(value).map(NewValue::Kind),
            FieldProp::Required => from_json(value).map(NewValue::Bool),
            FieldProp::Options => from_json(value).map(NewValue::Texts),
            FieldProp::Help => from_json(value).map(NewValue::OptionalText),
        },
        Slot::FieldOption(_, _, _) => from_json(value).map(NewValue::Text),
        Slot::Action(_, _) => from_json(value).map(NewValue::Action),
        Slot::ActionProp(_, _, prop) => match prop {
            ActionProp::Id | ActionProp::Label => from_json(value).map(NewValue::Text),
            ActionProp::Requires => from_json(value).map(NewValue::Texts),
            ActionProp::Actor => from_json(value).map(NewValue::OptionalActor),
            ActionProp::GoesTo => from_json(value).map(NewValue::Destination),
            ActionProp::Effects => from_json(value).map(NewValue::Effects),
        },
        Slot::ActionRequire(_, _, _) => from_json(value).map(NewValue::Text),
        Slot::EffectInAction(_, _, _) | Slot::EffectInStep(_, _) => {
            from_json(value).map(NewValue::Effect)
        }
        Slot::Decision(_) => from_json(value).map(NewValue::Decision),
        Slot::DecisionProp(_, prop) => match prop {
            DecisionProp::Id => from_json(value).map(NewValue::Text),
            DecisionProp::Condition => from_json(value).map(NewValue::Rule),
            DecisionProp::Then | DecisionProp::Otherwise => {
                from_json(value).map(NewValue::Destination)
            }
        },
        Slot::ConditionArg(_, _) => from_json(value).map(NewValue::Rule),
        Slot::End(_) => from_json(value).map(NewValue::End),
        Slot::EndProp(_, prop) => match prop {
            EndProp::Id => from_json(value).map(NewValue::Text),
            EndProp::Result => from_json(value).map(NewValue::OptionalText),
            EndProp::EndsService => from_json(value).map(NewValue::Bool),
        },
        Slot::Def(_) => from_json(value).map(NewValue::Def),
        Slot::DefProp(_, prop) => match prop {
            DefProp::Name | DefProp::Source => from_json(value).map(NewValue::Text),
        },
        Slot::Component { .. } => from_json(value).map(NewValue::Component),
        Slot::ComponentProp { prop, .. } => match prop {
            ComponentProp::Id | ComponentProp::Name | ComponentProp::Document => {
                from_json(value).map(NewValue::Text)
            }
            ComponentProp::Message => from_json(value).map(NewValue::OptionalText),
            ComponentProp::Values => from_json(value).map(NewValue::DocumentValues),
            ComponentProp::GoesTo => from_json(value).map(NewValue::Destination),
        },
        Slot::DocumentValue { .. } => from_json(value).map(NewValue::DocumentValue),
        Slot::DocumentValueProp { prop, .. } => match prop {
            DocumentValueProp::Field | DocumentValueProp::SourcePath => {
                from_json(value).map(NewValue::Text)
            }
            DocumentValueProp::Source => from_json(value).map(NewValue::DocumentSourceWhole),
            DocumentValueProp::SourceValue => {
                if value.is_string() || value.is_boolean() {
                    Ok(NewValue::SourceValue(value.clone()))
                } else {
                    Err(typed("text or a boolean"))
                }
            }
        },
        Slot::Components | Slot::Decisions | Slot::Steps | Slot::Ends | Slot::Defs => {
            Err(typed("an edited item, not the whole collection"))
        }
    }
}

fn from_json<T: serde::de::DeserializeOwned>(value: &Value) -> Result<T, String> {
    serde_json::from_value(value.clone()).map_err(|error| error.to_string())
}

impl NewValue {
    fn source(&self, slot: &Slot) -> Option<String> {
        Some(match self {
            Self::Text(text) => {
                if matches!(slot, Slot::DefProp(_, DefProp::Source)) {
                    text.clone()
                } else {
                    serialize::text(text)
                }
            }
            Self::Step(step) => serialize::step(step),
            Self::OptionalText(Some(text)) => serialize::text(text),
            Self::OptionalText(None) => return None,
            Self::OptionalActor(Some(actor)) => serialize::text(actor.as_text()),
            Self::OptionalActor(None) => return None,
            Self::Bool(value) => serialize::boolean(*value),
            Self::Actor(actor) => serialize::text(actor.as_text()),
            Self::Actors(actors) => serialize::actors(actors),
            Self::Kind(kind) => serialize::field_kind(*kind),
            Self::Field(field) => serialize::field(field),
            Self::Fields(fields) => emit_node_list(fields.iter().map(serialize::field).collect()),
            Self::Action(action) => serialize::action(action),
            Self::Actions(actions) => {
                emit_node_list(actions.iter().map(serialize::action).collect())
            }
            Self::Decision(decision) => serialize::decision(decision),
            Self::Rule(rule) => serialize::rule(rule),
            Self::Destination(destination) => serialize::destination(destination),
            Self::Effect(effect) => serialize::effect(effect),
            Self::Effects(effects) => {
                emit_node_list(effects.iter().map(serialize::effect).collect())
            }
            Self::End(end) => serialize::end(end),
            Self::Def(definition) => serialize::def_source(definition),
            Self::Flow(flow) => {
                let ir = Ir {
                    schema_version: crate::ir::SCHEMA_VERSION,
                    flow: flow.clone(),
                    trigger: Trigger {
                        when: String::new(),
                        not_when: None,
                        examples: Vec::new(),
                    },
                    start: String::new(),
                    steps: Vec::new(),
                    decisions: Vec::new(),
                    components: Vec::new(),
                    ends: Vec::new(),
                    defs: Vec::new(),
                };
                serialize::flow(&ir)
            }
            Self::Trigger(trigger) => serialize::trigger(trigger),
            Self::Texts(texts) => serialize::text_list(texts),
            Self::Component(component) => serialize::component(component),
            Self::DocumentValues(values) => {
                emit_node_list(values.iter().map(serialize::document_value).collect())
            }
            Self::DocumentValue(value) => serialize::document_value(value),
            Self::DocumentSourceWhole(_) => return None,
            Self::SourceValue(value) => match value {
                Value::String(text) => serialize::text(text),
                Value::Bool(flag) => serialize::boolean(*flag),
                _ => return None,
            },
        })
    }

    fn json(&self) -> Value {
        match self {
            Self::Text(text) => json!(text),
            Self::Step(step) => serde_json::to_value(step).unwrap_or(Value::Null),
            Self::OptionalText(value) => json!(value),
            Self::Bool(value) => json!(value),
            Self::OptionalActor(value) => json!(value),
            Self::Kind(kind) => serde_json::to_value(kind).unwrap_or(Value::Null),
            Self::Field(field) => serde_json::to_value(field).unwrap_or(Value::Null),
            Self::Fields(fields) => serde_json::to_value(fields).unwrap_or(Value::Null),
            Self::Action(action) => serde_json::to_value(action).unwrap_or(Value::Null),
            Self::Actions(actions) => serde_json::to_value(actions).unwrap_or(Value::Null),
            Self::Decision(decision) => serde_json::to_value(decision).unwrap_or(Value::Null),
            Self::Rule(rule) => serde_json::to_value(rule).unwrap_or(Value::Null),
            Self::Destination(destination) => {
                serde_json::to_value(destination).unwrap_or(Value::Null)
            }
            Self::Effect(effect) => serde_json::to_value(effect).unwrap_or(Value::Null),
            Self::Effects(effects) => serde_json::to_value(effects).unwrap_or(Value::Null),
            Self::End(end) => serde_json::to_value(end).unwrap_or(Value::Null),
            Self::Def(definition) => serde_json::to_value(definition).unwrap_or(Value::Null),
            Self::Flow(flow) => serde_json::to_value(flow).unwrap_or(Value::Null),
            Self::Trigger(trigger) => serde_json::to_value(trigger).unwrap_or(Value::Null),
            Self::Texts(texts) => serde_json::to_value(texts).unwrap_or(Value::Null),
            Self::Actor(actor) => serde_json::to_value(actor).unwrap_or(Value::Null),
            Self::Actors(actors) => serde_json::to_value(actors).unwrap_or(Value::Null),
            Self::Component(component) => serde_json::to_value(component).unwrap_or(Value::Null),
            Self::DocumentValues(values) => serde_json::to_value(values).unwrap_or(Value::Null),
            Self::DocumentValue(value) => serde_json::to_value(value).unwrap_or(Value::Null),
            Self::DocumentSourceWhole(source) => {
                serde_json::to_value(source).unwrap_or(Value::Null)
            }
            Self::SourceValue(value) => value.clone(),
        }
    }

    fn is_missing_default(&self) -> bool {
        match self {
            Self::OptionalText(None) | Self::OptionalActor(None) => true,
            Self::Bool(false) => true,
            Self::Kind(FieldKind::Text) => true,
            Self::Actors(actors) => actors.as_slice() == [ActionActor::Agent],
            Self::Texts(texts) => texts.is_empty(),
            Self::Fields(fields) => fields.is_empty(),
            Self::Actions(actions) => actions.is_empty(),
            Self::Effects(effects) => effects.is_empty(),
            Self::DocumentValues(values) => values.is_empty(),
            _ => false,
        }
    }
}

fn emit_node_list(items: Vec<String>) -> String {
    if items.is_empty() {
        return "[]".to_owned();
    }
    let mut text = String::from("[\n");
    for item in items {
        text.push_str("    ");
        text.push_str(&spans::reindent(&item, "    "));
        text.push_str(",\n");
    }
    text.push(']');
    text
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ListKind {
    Steps,
    Decisions,
    Components,
    DocumentValues,
    Defs,
    Examples,
    Actors,
    Fields,
    Actions,
    OnEnter,
    Requires,
    Effects,
    Options,
}

#[derive(Debug, Clone)]
struct ListRef {
    kind: ListKind,
    base: String,
}

fn container_slot(slot: &Slot) -> Option<ListRef> {
    let (kind, base) = match slot {
        Slot::Steps => (ListKind::Steps, "steps".to_owned()),
        Slot::Decisions => (ListKind::Decisions, "decisions".to_owned()),
        Slot::Defs => (ListKind::Defs, "defs".to_owned()),
        Slot::TriggerProp(TriggerProp::Examples) => {
            (ListKind::Examples, "trigger.examples".to_owned())
        }
        Slot::StepProp(step, StepProp::Actors) => {
            (ListKind::Actors, format!("steps[{step}].actors"))
        }
        Slot::StepProp(step, StepProp::Fields) => {
            (ListKind::Fields, format!("steps[{step}].fields"))
        }
        Slot::StepProp(step, StepProp::Actions) => {
            (ListKind::Actions, format!("steps[{step}].actions"))
        }
        Slot::StepProp(step, StepProp::OnEnter) => {
            (ListKind::OnEnter, format!("steps[{step}].on_enter"))
        }
        Slot::ActionProp(step, action, ActionProp::Requires) => (
            ListKind::Requires,
            format!("steps[{step}].actions[{action}].requires"),
        ),
        Slot::ActionProp(step, action, ActionProp::Effects) => (
            ListKind::Effects,
            format!("steps[{step}].actions[{action}].effects"),
        ),
        Slot::FieldProp(step, field, FieldProp::Options) => (
            ListKind::Options,
            format!("steps[{step}].fields[{field}].options"),
        ),
        Slot::Components => (ListKind::Components, "components".to_owned()),
        Slot::ComponentProp {
            id,
            prop: ComponentProp::Values,
            ..
        } => (ListKind::DocumentValues, format!("components[{id}].values")),
        _ => return None,
    };
    Some(ListRef { kind, base })
}

fn item_slot(slot: &Slot) -> Option<(ListRef, usize)> {
    let (kind, base, index) = match slot {
        Slot::Step(index) => (ListKind::Steps, "steps".to_owned(), *index),
        Slot::Decision(index) => (ListKind::Decisions, "decisions".to_owned(), *index),
        Slot::Def(index) => (ListKind::Defs, "defs".to_owned(), *index),
        Slot::TriggerExample(index) => (ListKind::Examples, "trigger.examples".to_owned(), *index),
        Slot::StepActor(step, index) => (ListKind::Actors, format!("steps[{step}].actors"), *index),
        Slot::Field(step, index) => (ListKind::Fields, format!("steps[{step}].fields"), *index),
        Slot::Action(step, index) => (ListKind::Actions, format!("steps[{step}].actions"), *index),
        Slot::EffectInStep(step, index) => {
            (ListKind::OnEnter, format!("steps[{step}].on_enter"), *index)
        }
        Slot::EffectInAction(step, action, index) => (
            ListKind::Effects,
            format!("steps[{step}].actions[{action}].effects"),
            *index,
        ),
        Slot::ActionRequire(step, action, index) => (
            ListKind::Requires,
            format!("steps[{step}].actions[{action}].requires"),
            *index,
        ),
        Slot::FieldOption(step, field, index) => (
            ListKind::Options,
            format!("steps[{step}].fields[{field}].options"),
            *index,
        ),
        Slot::Component { index, .. } => (ListKind::Components, "components".to_owned(), *index),
        Slot::DocumentValue { id, value, .. } => (
            ListKind::DocumentValues,
            format!("components[{id}].values"),
            *value,
        ),
        _ => return None,
    };
    Some((ListRef { kind, base }, index))
}

fn parse_list_item(kind: ListKind, value: &Value) -> Result<NewValue, String> {
    match kind {
        ListKind::Steps => from_json(value).map(NewValue::Step),
        ListKind::Decisions => from_json(value).map(NewValue::Decision),
        ListKind::Defs => from_json(value).map(NewValue::Def),
        ListKind::Examples | ListKind::Requires | ListKind::Options => {
            from_json(value).map(NewValue::Text)
        }
        ListKind::Actors => from_json(value).map(NewValue::Actor),
        ListKind::Fields => from_json(value).map(NewValue::Field),
        ListKind::Actions => from_json(value).map(NewValue::Action),
        ListKind::OnEnter | ListKind::Effects => from_json(value).map(NewValue::Effect),
        ListKind::Components => from_json(value).map(NewValue::Component),
        ListKind::DocumentValues => from_json(value).map(NewValue::DocumentValue),
    }
}

fn list_item_source(kind: ListKind, value: &NewValue) -> Result<String, String> {
    match (kind, value) {
        (ListKind::Steps, NewValue::Step(step)) => Ok(serialize::step(step)),
        (ListKind::Decisions, NewValue::Decision(decision)) => Ok(serialize::decision(decision)),
        (ListKind::Defs, NewValue::Def(definition)) => Ok(serialize::def_source(definition)),
        (ListKind::Examples | ListKind::Requires | ListKind::Options, NewValue::Text(text)) => {
            Ok(serialize::text(text))
        }
        (ListKind::Actors, NewValue::Actor(actor)) => Ok(serialize::text(actor.as_text())),
        (ListKind::Fields, NewValue::Field(field)) => Ok(serialize::field(field)),
        (ListKind::Actions, NewValue::Action(action)) => Ok(serialize::action(action)),
        (ListKind::OnEnter | ListKind::Effects, NewValue::Effect(effect)) => {
            Ok(serialize::effect(effect))
        }
        (ListKind::Components, NewValue::Component(component)) => {
            Ok(serialize::component(component))
        }
        (ListKind::DocumentValues, NewValue::DocumentValue(value)) => {
            Ok(serialize::document_value(value))
        }
        _ => Err("the edit value does not match the target collection".to_owned()),
    }
}

#[derive(Debug, Clone)]
enum StructuralKind {
    Insert { index: usize, value: NewValue },
    Remove { index: usize },
    Move { from: usize, to: usize },
}

#[derive(Debug, Clone)]
struct StructuralOp {
    list: ListRef,
    kind: StructuralKind,
    edit: usize,
}

enum Planned {
    Set {
        edit: usize,
        slot: Slot,
        value: NewValue,
    },
    Insert {
        edit: usize,
        list: ListRef,
        index: usize,
        value: NewValue,
    },
    Remove {
        edit: usize,
        slot: Slot,
    },
    RemoveOptional {
        edit: usize,
        slot: Slot,
    },
    Move {
        edit: usize,
        list: ListRef,
        from: usize,
        to: usize,
    },
}

fn apply_edits(
    source: &str,
    index: &SpanIndex,
    base_ir: &Ir,
    edits: &[LowerEdit],
) -> Result<Prepared, Vec<LowerIssue>> {
    if edits.is_empty() {
        return Ok(Prepared {
            candidate: source.to_owned(),
            expected: base_ir.clone(),
            applied: Vec::new(),
        });
    }
    if edits.iter().any(|edit| edit.op == EditOp::Rename) {
        if edits.len() != 1 {
            return Err(vec![LowerIssue::new(
                "ambiguous_batch",
                "a rename must be sent alone so its references cannot race another edit",
            )]);
        }
        return apply_rename(source, index, base_ir, edits.first().expect("one edit"));
    }
    let mut issues = Vec::new();
    let mut planned = Vec::with_capacity(edits.len());
    for (position, edit) in edits.iter().enumerate() {
        match plan_edit(position, edit, base_ir) {
            Ok(item) => planned.push(item),
            Err(issue) => issues.push(issue),
        }
    }
    if !issues.is_empty() {
        return Err(issues);
    }
    check_conflicts(&planned)?;
    let mut document = serde_json::to_value(base_ir).expect("the IR is serializable");
    let base_document = document.clone();
    let mut applied = Vec::with_capacity(edits.len());
    let structural: Vec<StructuralOp> = planned
        .iter()
        .filter_map(|item| match item {
            Planned::Insert {
                edit,
                list,
                index,
                value,
            } => Some(StructuralOp {
                list: list.clone(),
                kind: StructuralKind::Insert {
                    index: *index,
                    value: value.clone(),
                },
                edit: *edit,
            }),
            Planned::Move {
                edit,
                list,
                from,
                to,
            } => Some(StructuralOp {
                list: list.clone(),
                kind: StructuralKind::Move {
                    from: *from,
                    to: *to,
                },
                edit: *edit,
            }),
            Planned::Remove { edit, slot } => item_slot(slot).map(|(list, index)| StructuralOp {
                list,
                kind: StructuralKind::Remove { index },
                edit: *edit,
            }),
            _ => None,
        })
        .collect();
    let mut patches = Vec::new();
    let mapping = apply_structural(
        source,
        index,
        &base_document,
        &mut document,
        &structural,
        &mut applied,
        &mut patches,
    )
    .map_err(|issue| vec![issue])?;
    for item in &planned {
        match item {
            Planned::Set { edit, slot, value } => {
                if let Err(issue) = apply_set(
                    source,
                    index,
                    base_ir,
                    &mut document,
                    &base_document,
                    &mapping,
                    *edit,
                    slot,
                    value,
                    &mut patches,
                ) {
                    return Err(vec![issue]);
                }
                applied.push(slot.path());
            }
            Planned::RemoveOptional { edit, slot } => {
                if let Err(issue) = apply_remove_optional(
                    index,
                    &mut document,
                    &base_document,
                    &mapping,
                    *edit,
                    slot,
                    &mut patches,
                ) {
                    return Err(vec![issue]);
                }
                applied.push(slot.path());
            }
            Planned::Insert { .. } | Planned::Move { .. } | Planned::Remove { .. } => {}
        }
    }
    normalize_document(&mut document);
    let expected: Ir = serde_json::from_value(document).map_err(|error| {
        vec![LowerIssue::new(
            "invalid_document",
            format!("the edited document is not valid IR: {error}"),
        )]
    })?;
    let candidate = spans::apply_patches(source, &patches)
        .map_err(|error| vec![LowerIssue::new("ambiguous_patch", error)])?;
    Ok(Prepared {
        candidate,
        expected,
        applied,
    })
}

fn plan_edit(position: usize, edit: &LowerEdit, ir: &Ir) -> Result<Planned, LowerIssue> {
    let path = edit.path.as_str();
    let slot = parse_slot(path, ir)
        .map_err(|message| LowerIssue::new("unknown_path", message).at(position, path))?;
    let reject_extra = |allowed: &[&str]| -> Result<(), LowerIssue> {
        let extra = match edit.op {
            EditOp::Set => edit.index.is_some() || edit.to.is_some() || edit.id.is_some(),
            EditOp::Insert => edit.to.is_some() || edit.id.is_some(),
            EditOp::Remove => {
                edit.value.is_some()
                    || edit.index.is_some()
                    || edit.to.is_some()
                    || edit.id.is_some()
            }
            EditOp::Move => edit.value.is_some() || edit.id.is_some(),
            EditOp::Rename => edit.value.is_some() || edit.index.is_some() || edit.to.is_some(),
        };
        if extra {
            return Err(LowerIssue::new(
                "invalid_edit",
                format!(
                    "a `{}` edit accepts only {}",
                    edit.op.as_text(),
                    allowed.join(", ")
                ),
            )
            .at(position, path));
        }
        Ok(())
    };
    match edit.op {
        EditOp::Set => {
            reject_extra(&["path", "value"])?;
            let value = edit.value.as_ref().ok_or_else(|| {
                LowerIssue::new("invalid_edit", "a `set` edit needs `value`").at(position, path)
            })?;
            if matches!(
                slot,
                Slot::Steps | Slot::Decisions | Slot::Defs | Slot::Ends | Slot::Components
            ) {
                return Err(LowerIssue::new(
                    "unsupported_edit",
                    "replace one item at a time; setting a whole collection is not a visual command",
                )
                .at(position, path));
            }
            let value = parse_new_value(&slot, value)
                .map_err(|message| LowerIssue::new("unknown_value", message).at(position, path))?;
            Ok(Planned::Set {
                edit: position,
                slot,
                value,
            })
        }
        EditOp::Insert => {
            reject_extra(&["path", "index", "value"])?;
            let value = edit.value.as_ref().ok_or_else(|| {
                LowerIssue::new("invalid_edit", "an `insert` edit needs `value`").at(position, path)
            })?;
            let list = container_slot(&slot).ok_or_else(|| {
                LowerIssue::new(
                    "unsupported_edit",
                    "`insert` targets a list collection, not this path",
                )
                .at(position, path)
            })?;
            let index = edit.index.ok_or_else(|| {
                LowerIssue::new("invalid_edit", "an `insert` edit needs `index`").at(position, path)
            })? as usize;
            let value = parse_list_item(list.kind, value)
                .map_err(|message| LowerIssue::new("unknown_value", message).at(position, path))?;
            Ok(Planned::Insert {
                edit: position,
                list,
                index,
                value,
            })
        }
        EditOp::Remove => {
            reject_extra(&["path"])?;
            if let Some((list, _)) = item_slot(&slot) {
                let _ = list;
                return Ok(Planned::Remove {
                    edit: position,
                    slot,
                });
            }
            if slot.optional_argument().is_some() {
                return Ok(Planned::RemoveOptional {
                    edit: position,
                    slot,
                });
            }
            Err(LowerIssue::new(
                "unsupported_edit",
                "this path cannot be removed on its own; point the edge somewhere else or use a required value",
            )
            .at(position, path))
        }
        EditOp::Move => {
            reject_extra(&["path", "index", "to"])?;
            let list = container_slot(&slot).ok_or_else(|| {
                LowerIssue::new(
                    "unsupported_edit",
                    "`move` targets a list collection, not this path",
                )
                .at(position, path)
            })?;
            let from = edit.index.ok_or_else(|| {
                LowerIssue::new("invalid_edit", "a `move` edit needs `index`").at(position, path)
            })? as usize;
            let to = edit.to.ok_or_else(|| {
                LowerIssue::new("invalid_edit", "a `move` edit needs `to`").at(position, path)
            })? as usize;
            Ok(Planned::Move {
                edit: position,
                list,
                from,
                to,
            })
        }
        EditOp::Rename => Err(LowerIssue::new(
            "unsupported_edit",
            "a rename is handled by the rename contract, not by the generic edit planner",
        )
        .at(position, path)),
    }
}

fn check_conflicts(planned: &[Planned]) -> Result<(), Vec<LowerIssue>> {
    let mut issues = Vec::new();
    let mut set_paths: Vec<(usize, String)> = Vec::new();
    let mut structural: BTreeMap<String, (bool, bool, bool)> = BTreeMap::new();
    let mut removed: BTreeSet<(String, usize)> = BTreeSet::new();
    for item in planned {
        match item {
            Planned::Set { edit, slot, .. } | Planned::RemoveOptional { edit, slot } => {
                let path = slot.path();
                for (other_edit, other) in &set_paths {
                    if related(&path, other) {
                        issues.push(
                            LowerIssue::new(
                                "duplicate_target",
                                format!(
                                    "edits {} and {} touch the same declaration or one contains the other",
                                    other_edit, edit
                                ),
                            )
                            .at(*edit, &path),
                        );
                    }
                }
                set_paths.push((*edit, path));
            }
            Planned::Insert {
                edit, list, index, ..
            } => {
                let entry = structural
                    .entry(list.base.clone())
                    .or_insert((false, false, false));
                entry.0 = true;
                let _ = (edit, index);
            }
            Planned::Remove { edit, slot } => {
                if let Some((list, index)) = item_slot(slot) {
                    if !removed.insert((list.base.clone(), index)) {
                        issues.push(
                            LowerIssue::new("duplicate_target", "the same item was removed twice")
                                .at(*edit, &slot.path()),
                        );
                    }
                    let entry = structural
                        .entry(list.base.clone())
                        .or_insert((false, false, false));
                    entry.1 = true;
                }
            }
            Planned::Move { edit, list, .. } => {
                let entry = structural
                    .entry(list.base.clone())
                    .or_insert((false, false, false));
                entry.2 = true;
                let _ = edit;
            }
        }
    }
    for (base, (insert, remove, moved)) in &structural {
        if (*insert && *remove) || (*moved && (*insert || *remove)) {
            issues.push(LowerIssue::new(
                "ambiguous_batch",
                format!(
                    "`{base}` mixes inserting, removing and moving in one request; send one structural command at a time"
                ),
            ));
        }
        for (edit, path) in &set_paths {
            if path == base || path.starts_with(&format!("{base}[")) {
                issues.push(
                    LowerIssue::new(
                        "ambiguous_list_edit",
                        format!(
                            "`{base}` is edited structurally and by value in the same request; send them separately"
                        ),
                    )
                    .at(*edit, path),
                );
            }
        }
    }
    if issues.is_empty() {
        Ok(())
    } else {
        Err(issues)
    }
}

fn related(left: &str, right: &str) -> bool {
    left == right || descendant(left, right) || descendant(right, left)
}

fn descendant(child: &str, parent: &str) -> bool {
    child.starts_with(parent)
        && child
            .get(parent.len()..)
            .is_some_and(|rest| rest.starts_with('.') || rest.starts_with('['))
}

fn apply_structural(
    source: &str,
    index: &SpanIndex,
    base_document: &Value,
    document: &mut Value,
    operations: &[StructuralOp],
    applied: &mut Vec<String>,
    patches: &mut Vec<Patch>,
) -> Result<BTreeMap<String, Vec<Option<usize>>>, LowerIssue> {
    let mut groups: BTreeMap<String, Vec<StructuralOp>> = BTreeMap::new();
    for operation in operations {
        groups
            .entry(operation.list.base.clone())
            .or_default()
            .push(operation.clone());
    }
    let mut order: Vec<String> = groups.keys().cloned().collect();
    order.sort_by_key(|path| tokenize(path).map(|tokens| tokens.len()).unwrap_or(0));
    let mut mapping: BTreeMap<String, Vec<Option<usize>>> = BTreeMap::new();
    for base in order {
        let operations = groups.get(&base).expect("the group exists");
        let operations: &[StructuralOp] = operations.as_slice();
        let base_tokens =
            tokenize(&base).map_err(|message| LowerIssue::new("unknown_path", message))?;
        let Some(Value::Array(base_items)) = value_at(base_document, &base_tokens) else {
            return Err(LowerIssue::new(
                "missing_target",
                format!("`{base}` is not a list in the typed document"),
            ));
        };
        let base_len = base_items.len();
        let kind = operations
            .first()
            .expect("every group has an operation")
            .list
            .kind;
        let mut inserts: BTreeMap<usize, Vec<(usize, &NewValue)>> = BTreeMap::new();
        let mut removals: BTreeSet<usize> = BTreeSet::new();
        let mut movement: Option<(usize, usize)> = None;
        for operation in operations {
            match &operation.kind {
                StructuralKind::Insert { index: at, value } => {
                    if *at > base_len {
                        return Err(LowerIssue::new(
                            "missing_target",
                            format!("`{base}` has {base_len} items and cannot insert at {at}"),
                        )
                        .at(operation.edit, &base));
                    }
                    inserts
                        .entry(*at)
                        .or_default()
                        .push((operation.edit, value));
                }
                StructuralKind::Remove { index: at } => {
                    if *at >= base_len {
                        return Err(LowerIssue::new(
                            "missing_target",
                            format!("`{base}` has {base_len} items and cannot remove {at}"),
                        )
                        .at(operation.edit, &base));
                    }
                    removals.insert(*at);
                }
                StructuralKind::Move { from, to } => {
                    if kind_is_top_level(kind) && kind != ListKind::Components {
                        return Err(LowerIssue::new(
                            "unsupported_edit",
                            "top-level declarations cannot be reordered by a visual command",
                        )
                        .at(operation.edit, &base));
                    }
                    if *from >= base_len || *to >= base_len {
                        return Err(LowerIssue::new(
                            "missing_target",
                            format!("`{base}` has {base_len} items and cannot move {from} to {to}"),
                        )
                        .at(operation.edit, &base));
                    }
                    movement = Some((*from, *to));
                }
            }
        }
        let mut final_items: Vec<Value> = Vec::with_capacity(base_len + inserts.len());
        let mut positions: Vec<Option<usize>> = vec![None; base_len];
        if let Some((from, to)) = movement {
            final_items.extend(base_items.iter().cloned());
            let moved = final_items.remove(from);
            final_items.insert(to, moved);
            for (base_index, _) in base_items.iter().enumerate() {
                let current = if base_index == from {
                    to
                } else if from < to && base_index > from && base_index <= to {
                    base_index - 1
                } else if to < from && base_index >= to && base_index < from {
                    base_index + 1
                } else {
                    base_index
                };
                positions[base_index] = Some(current);
            }
        } else {
            for at in 0..=base_len {
                if let Some(values) = inserts.get(&at) {
                    for (_, value) in values {
                        final_items.push(value.json());
                    }
                }
                if at == base_len {
                    break;
                }
                if !removals.contains(&at) {
                    positions[at] = Some(final_items.len());
                    final_items.push(base_items[at].clone());
                }
            }
        }
        let current_tokens = translate(&base_tokens, &mapping, base_document).map_err(|_| {
            LowerIssue::new(
                "missing_target",
                format!("`{base}` was removed by another edit"),
            )
        })?;
        if !set_at(document, &current_tokens, Value::Array(final_items)) {
            return Err(LowerIssue::new(
                "missing_target",
                format!("`{}` was not found", current_tokens_path(&current_tokens)),
            ));
        }
        mapping.insert(base.clone(), positions);
        let (source_patches, paths) =
            structural_source_patches(source, index, &base, kind, &inserts, &removals, movement)?;
        applied.extend(paths);
        patches.extend(source_patches);
    }
    Ok(mapping)
}

fn kind_is_top_level(kind: ListKind) -> bool {
    matches!(
        kind,
        ListKind::Steps | ListKind::Decisions | ListKind::Components | ListKind::Defs
    )
}

fn current_tokens_path(tokens: &[Seg]) -> String {
    let mut path = String::new();
    for token in tokens {
        match token {
            Seg::Name(name) => {
                if !path.is_empty() {
                    path.push('.');
                }
                path.push_str(name);
            }
            Seg::Index(value) => path.push_str(&format!("[{value}]")),
            Seg::Key(value) => path.push_str(&format!("[{value}]")),
        }
    }
    path
}

fn translate(
    tokens: &[Seg],
    mapping: &BTreeMap<String, Vec<Option<usize>>>,
    base_document: &Value,
) -> Result<Vec<Seg>, ()> {
    let mut base_prefix: Vec<Seg> = Vec::new();
    let mut current: Vec<Seg> = Vec::new();
    for token in tokens {
        match token {
            Seg::Name(name) => {
                base_prefix.push(Seg::Name(name.clone()));
                current.push(Seg::Name(name.clone()));
            }
            Seg::Index(value) => {
                let base = current_tokens_path(&base_prefix);
                let mapped = match mapping.get(&base) {
                    Some(positions) => positions.get(*value).copied().flatten(),
                    None => Some(*value),
                };
                let Some(mapped) = mapped else {
                    return Err(());
                };
                base_prefix.push(Seg::Index(*value));
                current.push(Seg::Index(mapped));
            }
            Seg::Key(id) => {
                let parent = value_at(base_document, &base_prefix).ok_or(())?;
                let original = parent
                    .as_array()
                    .ok_or(())?
                    .iter()
                    .position(|item| item.get("id").and_then(Value::as_str) == Some(id.as_str()))
                    .ok_or(())?;
                let base = current_tokens_path(&base_prefix);
                let mapped = match mapping.get(&base) {
                    Some(positions) => positions.get(original).copied().flatten(),
                    None => Some(original),
                };
                let Some(mapped) = mapped else {
                    return Err(());
                };
                base_prefix.push(Seg::Key(id.clone()));
                current.push(Seg::Index(mapped));
            }
        }
    }
    Ok(current)
}

fn value_at<'a>(document: &'a Value, tokens: &[Seg]) -> Option<&'a Value> {
    let mut current = document;
    for token in tokens {
        match token {
            Seg::Name(name) => current = current.get(name)?,
            Seg::Index(index) => current = current.get(*index)?,
            Seg::Key(id) => {
                let items = current.as_array()?;
                let position = items
                    .iter()
                    .position(|item| item.get("id").and_then(Value::as_str) == Some(id.as_str()))?;
                current = current.get(position)?;
            }
        }
    }
    Some(current)
}

fn set_at(document: &mut Value, tokens: &[Seg], value: Value) -> bool {
    if tokens.is_empty() {
        *document = value;
        return true;
    }
    let mut current = document;
    for token in &tokens[..tokens.len() - 1] {
        match token {
            Seg::Name(name) => {
                let Some(next) = current.get_mut(name) else {
                    return false;
                };
                current = next;
            }
            Seg::Index(index) => {
                let Some(next) = current.get_mut(*index) else {
                    return false;
                };
                current = next;
            }
            Seg::Key(id) => {
                let Some(position) = current.as_array().and_then(|items| {
                    items.iter().position(|item| {
                        item.get("id").and_then(Value::as_str) == Some(id.as_str())
                    })
                }) else {
                    return false;
                };
                let Some(next) = current.get_mut(position) else {
                    return false;
                };
                current = next;
            }
        }
    }
    match tokens.last().expect("a token exists") {
        Seg::Name(name) => match current {
            Value::Object(map) => {
                map.insert(name.clone(), value);
                true
            }
            _ => false,
        },
        Seg::Index(index) => match current {
            Value::Array(items) if *index < items.len() => {
                items[*index] = value;
                true
            }
            _ => false,
        },
        Seg::Key(id) => match current {
            Value::Array(items) => {
                let Some(position) = items
                    .iter()
                    .position(|item| item.get("id").and_then(Value::as_str) == Some(id.as_str()))
                else {
                    return false;
                };
                items[position] = value;
                true
            }
            _ => false,
        },
    }
}

fn structural_source_patches(
    source: &str,
    index: &SpanIndex,
    base: &str,
    kind: ListKind,
    inserts: &BTreeMap<usize, Vec<(usize, &NewValue)>>,
    removals: &BTreeSet<usize>,
    movement: Option<(usize, usize)>,
) -> Result<(Vec<Patch>, Vec<String>), LowerIssue> {
    let mut patches = Vec::new();
    let mut applied = Vec::new();
    if kind_is_top_level(kind) {
        let paths = match kind {
            ListKind::Steps => &index.step_paths,
            ListKind::Decisions => &index.decision_paths,
            ListKind::Components => &index.component_paths,
            ListKind::Defs => &index.def_paths,
            _ => unreachable!("top-level kinds are covered"),
        };
        if let Some((from, to)) = movement {
            let mut segments: Vec<(u32, u32)> = Vec::with_capacity(paths.len());
            for path in paths {
                let node = index.node(path).ok_or_else(|| {
                    LowerIssue::new("missing_target", format!("`{path}` has no source span"))
                })?;
                segments.push((
                    spans::attached_start(source, node.start as usize) as u32,
                    node.end,
                ));
            }
            let mut order: Vec<usize> = (0..segments.len()).collect();
            let moved = order.remove(from);
            order.insert(to, moved);
            for (position, source_index) in order.iter().enumerate() {
                if position == *source_index {
                    continue;
                }
                let text = source
                    .get(segments[*source_index].0 as usize..segments[*source_index].1 as usize)
                    .unwrap_or("")
                    .to_owned();
                patches.push(Patch::replace(
                    segments[position].0,
                    segments[position].1,
                    text,
                ));
            }
            applied.push(format!("{base}[{from}]->[{to}]"));
            return Ok((patches, applied));
        }
        for (at, values) in inserts {
            for (_, value) in values {
                let block = list_item_source(kind, value)
                    .map_err(|message| LowerIssue::new("unknown_value", message))?;
                let point = if *at < paths.len() {
                    let node = index.node(&paths[*at]).ok_or_else(|| {
                        LowerIssue::new(
                            "missing_target",
                            format!("`{}` has no source span", paths[*at]),
                        )
                    })?;
                    spans::attached_start(source, node.start as usize) as u32
                } else if let Some(last) = paths.last() {
                    index.node(last).map(|node| node.end).ok_or_else(|| {
                        LowerIssue::new("missing_target", format!("`{last}` has no source span"))
                    })?
                } else {
                    index.node("flow").map(|node| node.end).ok_or_else(|| {
                        LowerIssue::new("missing_target", "the flow has no source span")
                    })?
                };
                let text = if *at < paths.len() {
                    format!("{block}\n\n")
                } else {
                    format!("\n\n{block}")
                };
                patches.push(Patch::insert(point, text));
                applied.push(format!("{base}[{at}]"));
            }
        }
        for at in removals {
            let path = paths.get(*at).ok_or_else(|| {
                LowerIssue::new("missing_target", format!("`{base}` has no item {at}"))
            })?;
            let node = index.node(path).ok_or_else(|| {
                LowerIssue::new("missing_target", format!("`{path}` has no source span"))
            })?;
            let start = spans::attached_start(source, node.start as usize) as u32;
            patches.push(Patch::replace(start, node.end, ""));
            applied.push(format!("{base}[{at}]"));
        }
        return Ok((patches, applied));
    }
    let Some(frame) = index.list(base) else {
        if !removals.is_empty() || movement.is_some() {
            return Err(LowerIssue::new(
                "missing_target",
                format!("`{base}` is not present in the source"),
            ));
        }
        if inserts.keys().any(|at| *at != 0) {
            return Err(LowerIssue::new(
                "missing_target",
                format!("`{base}` is empty and only accepts an insert at 0"),
            ));
        }
        let mut values = Vec::new();
        for items in inserts.values() {
            for (_, value) in items {
                values.push(value);
            }
        }
        let (call, argument) = split_parent(base)?;
        let list_text = match kind {
            ListKind::Examples | ListKind::Options | ListKind::Requires => {
                let mut texts = Vec::new();
                for value in &values {
                    if let NewValue::Text(text) = value {
                        texts.push(text.clone());
                    }
                }
                serialize::text_list(&texts)
            }
            ListKind::Actors => {
                let mut actors = Vec::new();
                for value in &values {
                    if let NewValue::Actor(actor) = value {
                        actors.push(*actor);
                    }
                }
                serialize::actors(&actors)
            }
            _ => {
                let mut items = Vec::new();
                for value in &values {
                    items.push(
                        list_item_source(kind, value)
                            .map_err(|message| LowerIssue::new("unknown_value", message))?,
                    );
                }
                emit_node_list(items)
            }
        };
        patches.push(add_argument(source, index, &call, argument, &list_text)?);
        for _ in &values {
            applied.push(format!("{base}[0]"));
        }
        return Ok((patches, applied));
    };
    let items = &frame.items;
    let list_indent = spans::line_indent(source, frame.start as usize);
    if let Some((from, to)) = movement {
        let mut order: Vec<usize> = (0..items.len()).collect();
        let moved = order.remove(from);
        order.insert(to, moved);
        let item_indent = items
            .first()
            .map(|item| spans::line_indent(source, item.start as usize))
            .unwrap_or_else(|| format!("{list_indent}    "));
        let mut text = String::from("[\n");
        for item in order {
            let raw = source
                .get(items[item].start as usize..items[item].end as usize)
                .unwrap_or("");
            text.push_str(&item_indent);
            text.push_str(&spans::reindent(raw.trim_end(), &item_indent));
            text.push_str(",\n");
        }
        text.push_str(&list_indent);
        text.push(']');
        patches.push(Patch::replace(frame.start, frame.end, text));
        applied.push(format!("{base}[{from}]->[{to}]"));
        return Ok((patches, applied));
    }
    if !removals.is_empty() {
        if removals.len() == items.len() {
            patches.push(Patch::replace(frame.start + 1, frame.end - 1, ""));
            for at in removals {
                applied.push(format!("{base}[{at}]"));
            }
            return Ok((patches, applied));
        }
        let removed: Vec<usize> = removals.iter().copied().collect();
        let mut runs: Vec<(usize, usize)> = Vec::new();
        for at in &removed {
            match runs.last_mut() {
                Some((_, end)) if *end + 1 == *at => *end = *at,
                _ => runs.push((*at, *at)),
            }
        }
        for (first, last) in runs {
            let (start, mut end) = if first == 0 {
                (items[0].start, items[last + 1].start)
            } else {
                (items[first - 1].end, items[last].end)
            };
            if first > 0 && last + 1 == items.len() {
                let mut cursor = end as usize;
                while source
                    .get(cursor..)
                    .and_then(|rest| rest.chars().next())
                    .is_some_and(char::is_whitespace)
                {
                    cursor += source[cursor..]
                        .chars()
                        .next()
                        .map(char::len_utf8)
                        .unwrap_or(1);
                }
                if source
                    .get(cursor..)
                    .is_some_and(|rest| rest.starts_with(','))
                {
                    end = (cursor + 1) as u32;
                }
            }
            patches.push(Patch::replace(start, end, ""));
        }
        for at in removals {
            applied.push(format!("{base}[{at}]"));
        }
        return Ok((patches, applied));
    }
    let item_indent = items
        .first()
        .map(|item| spans::line_indent(source, item.start as usize))
        .unwrap_or_else(|| format!("{list_indent}    "));
    if items.is_empty() {
        let mut interior = String::new();
        for values in inserts.values() {
            for (_, value) in values {
                let raw = list_item_source(kind, value)
                    .map_err(|message| LowerIssue::new("unknown_value", message))?;
                interior.push('\n');
                interior.push_str(&item_indent);
                interior.push_str(&spans::reindent(&raw, &item_indent));
                interior.push(',');
            }
        }
        interior.push('\n');
        interior.push_str(&list_indent);
        patches.push(Patch::replace(frame.start + 1, frame.end - 1, interior));
        for (at, values) in inserts {
            for _ in values {
                applied.push(format!("{base}[{at}]"));
            }
        }
        return Ok((patches, applied));
    }
    for (at, values) in inserts {
        for (_, value) in values {
            let raw = list_item_source(kind, value)
                .map_err(|message| LowerIssue::new("unknown_value", message))?;
            if *at < items.len() {
                patches.push(Patch::insert(
                    items[*at].start,
                    format!("{},\n{item_indent}", spans::reindent(&raw, &item_indent)),
                ));
            } else {
                patches.push(Patch::insert(
                    items[items.len() - 1].end,
                    format!(",\n{item_indent}{}", spans::reindent(&raw, &item_indent)),
                ));
            }
            applied.push(format!("{base}[{at}]"));
        }
    }
    Ok((patches, applied))
}

fn split_parent(base: &str) -> Result<(String, &str), LowerIssue> {
    let Some(position) = base.rfind('.') else {
        return Err(LowerIssue::new(
            "missing_target",
            format!("`{base}` has no parent call"),
        ));
    };
    let parent = base[..position].to_owned();
    let argument = &base[position + 1..];
    Ok((parent, argument))
}

fn add_argument(
    source: &str,
    index: &SpanIndex,
    call: &str,
    argument: &str,
    value: &str,
) -> Result<Patch, LowerIssue> {
    let frame = index.call(call).ok_or_else(|| {
        LowerIssue::new(
            "missing_target",
            format!("`{call}` is not present in the source"),
        )
    })?;
    let call_indent = spans::line_indent(source, frame.start as usize);
    let argument_indent = frame
        .args
        .first()
        .map(|first| spans::line_indent(source, first.start as usize))
        .unwrap_or_else(|| format!("{call_indent}    "));
    let rendered = spans::reindent(value, &argument_indent);
    if frame.args.is_empty() {
        return Ok(Patch::replace(
            frame.open,
            frame.close,
            format!("\n{argument_indent}{argument} = {rendered},\n{call_indent}"),
        ));
    }
    let last = frame
        .args
        .iter()
        .max_by_key(|argument| argument.end)
        .expect("the call has arguments");
    let between = source
        .get(last.end as usize..frame.close as usize)
        .unwrap_or("");
    if let Some(comma) = between.find(',') {
        Ok(Patch::insert(
            last.end + comma as u32 + 1,
            format!("\n{argument_indent}{argument} = {rendered},"),
        ))
    } else {
        Ok(Patch::insert(
            last.end,
            format!(",\n{argument_indent}{argument} = {rendered}"),
        ))
    }
}

fn remove_argument(
    index: &SpanIndex,
    call: &str,
    argument: &str,
) -> Result<Vec<Patch>, LowerIssue> {
    let frame = index.call(call).ok_or_else(|| {
        LowerIssue::new(
            "missing_target",
            format!("`{call}` is not present in the source"),
        )
    })?;
    let Some(position) = frame
        .args
        .iter()
        .position(|candidate| candidate.name == argument)
    else {
        return Ok(Vec::new());
    };
    if frame.args.len() == 1 {
        return Ok(vec![Patch::replace(frame.open, frame.close, "")]);
    }
    if position + 1 < frame.args.len() {
        return Ok(vec![Patch::replace(
            frame.args[position].start,
            frame.args[position + 1].start,
            "",
        )]);
    }
    Ok(vec![Patch::replace(
        frame.args[position - 1].end,
        frame.args[position].end,
        "",
    )])
}

#[allow(clippy::too_many_arguments)]
fn apply_document_source_set(
    source: &str,
    index: &SpanIndex,
    base_ir: &Ir,
    document: &mut Value,
    base_document: &Value,
    mapping: &BTreeMap<String, Vec<Option<usize>>>,
    edit: usize,
    component_id: &str,
    component_index: usize,
    value_index: usize,
    value: &NewValue,
    patches: &mut Vec<Patch>,
) -> Result<(), LowerIssue> {
    let path = format!("components[{component_id}].values[{value_index}].source");
    let NewValue::DocumentSourceWhole(new_source) = value else {
        return Err(
            LowerIssue::new("unknown_value", "`source` expects a source object").at(edit, &path),
        );
    };
    let Some(mut document_value) = base_ir
        .components
        .get(component_index)
        .and_then(|component| match component {
            Component::SendDocument { values, .. } => values.get(value_index).cloned(),
        })
    else {
        return Err(LowerIssue::new(
            "missing_target",
            format!("`components[{component_id}].values[{value_index}]` does not exist"),
        )
        .at(edit, &path));
    };
    document_value.source = new_source.clone();
    let slot = Slot::DocumentValue {
        id: component_id.to_owned(),
        index: component_index,
        value: value_index,
    };
    let segments = slot.json_segments();
    let current = translate(&segments, mapping, base_document).map_err(|_| {
        LowerIssue::new(
            "missing_target",
            format!("`{path}` was removed by another edit"),
        )
        .at(edit, &path)
    })?;
    if !set_at(
        document,
        &current,
        serde_json::to_value(&document_value).unwrap_or(Value::Null),
    ) {
        return Err(LowerIssue::new(
            "missing_target",
            format!("`{path}` is not in the typed document"),
        )
        .at(edit, &path));
    }
    let node_path = format!("components[{component_id}].values[{value_index}]");
    let Some(node) = index.node(&node_path) else {
        return Err(LowerIssue::new(
            "missing_target",
            format!("`{node_path}` is not in the source"),
        )
        .at(edit, &path));
    };
    let indent = spans::line_indent(source, node.start as usize);
    let rendered = spans::reindent(&serialize::document_value(&document_value), &indent);
    let existing = source
        .get(node.start as usize..node.end as usize)
        .unwrap_or("");
    if existing != rendered {
        patches.push(Patch::replace(node.start, node.end, rendered));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn apply_set(
    source: &str,
    index: &SpanIndex,
    base_ir: &Ir,
    document: &mut Value,
    base_document: &Value,
    mapping: &BTreeMap<String, Vec<Option<usize>>>,
    edit: usize,
    slot: &Slot,
    value: &NewValue,
    patches: &mut Vec<Patch>,
) -> Result<(), LowerIssue> {
    let path = slot.path();
    if matches!(slot, Slot::End(_) | Slot::EndProp(_, _)) {
        return apply_end_set(source, index, base_ir, document, edit, slot, value, patches);
    }
    if let Slot::DocumentValueProp {
        id,
        index: component_index,
        value: value_index,
        prop: DocumentValueProp::Source,
    } = slot
    {
        return apply_document_source_set(
            source,
            index,
            base_ir,
            document,
            base_document,
            mapping,
            edit,
            id,
            *component_index,
            *value_index,
            value,
            patches,
        );
    }
    let segments = slot.json_segments();
    let current = translate(&segments, mapping, base_document).map_err(|_| {
        LowerIssue::new(
            "missing_target",
            format!("`{path}` was removed by another edit"),
        )
        .at(edit, &path)
    })?;
    if !set_at(document, &current, value.json()) {
        return Err(LowerIssue::new(
            "missing_target",
            format!("`{path}` is not in the typed document"),
        )
        .at(edit, &path));
    }
    let Some(node) = index.node(&path) else {
        let Some((call, argument)) = slot.optional_argument() else {
            return Err(LowerIssue::new(
                "missing_target",
                format!("`{path}` is not in the source"),
            )
            .at(edit, &path));
        };
        if value.is_missing_default() {
            return Ok(());
        }
        let Some(text) = value.source(slot) else {
            return Ok(());
        };
        let patch = add_argument(source, index, &call, argument, &text)?;
        patches.push(patch);
        return Ok(());
    };
    match value.source(slot) {
        Some(text) => {
            let indent = spans::line_indent(source, node.start as usize);
            let mut rendered = spans::reindent(&text, &indent);
            if path.starts_with("defs[") && path.contains(".source") {
                rendered = text;
            }
            let existing = source
                .get(node.start as usize..node.end as usize)
                .unwrap_or("");
            if existing != rendered {
                patches.push(Patch::replace(node.start, node.end, rendered));
            }
        }
        None => {
            let Some((call, argument)) = slot.optional_argument() else {
                return Err(LowerIssue::new(
                    "unknown_value",
                    format!("`{path}` cannot be removed"),
                )
                .at(edit, &path));
            };
            patches.extend(remove_argument(index, &call, argument)?);
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn apply_end_set(
    source: &str,
    index: &SpanIndex,
    base_ir: &Ir,
    document: &mut Value,
    edit: usize,
    slot: &Slot,
    value: &NewValue,
    patches: &mut Vec<Patch>,
) -> Result<(), LowerIssue> {
    let (position, property) = match slot {
        Slot::End(position) => (*position, None),
        Slot::EndProp(position, prop) => (*position, Some(*prop)),
        _ => unreachable!("only end slots reach this function"),
    };
    let path = slot.path();
    let Some(mut end) = base_ir.ends.get(position).cloned() else {
        return Err(LowerIssue::new(
            "missing_target",
            format!("`ends[{position}]` does not exist"),
        )
        .at(edit, &path));
    };
    match property {
        None => match value {
            NewValue::End(replacement) => end = replacement.clone(),
            _ => {
                return Err(
                    LowerIssue::new("unknown_value", "the end expects an end object")
                        .at(edit, &path),
                );
            }
        },
        Some(EndProp::Id) => match value {
            NewValue::Text(id) => end.id = id.clone(),
            _ => {
                return Err(LowerIssue::new("unknown_value", "`id` expects text").at(edit, &path));
            }
        },
        Some(EndProp::Result) => match value {
            NewValue::OptionalText(result) => end.result = result.clone(),
            _ => {
                return Err(
                    LowerIssue::new("unknown_value", "`result` expects text or null")
                        .at(edit, &path),
                );
            }
        },
        Some(EndProp::EndsService) => match value {
            NewValue::Bool(ends) => end.ends_service = *ends,
            _ => {
                return Err(
                    LowerIssue::new("unknown_value", "`ends_service` expects a boolean")
                        .at(edit, &path),
                );
            }
        },
    }
    let old_id = base_ir.ends[position].id.clone();
    rewrite_end_destinations(document, &old_id, &end);
    let mut occurrences = 0usize;
    for reference in index.end_refs(&old_id) {
        let indent = spans::line_indent(source, reference.call_start as usize);
        let rendered = spans::reindent(&serialize::end(&end), &indent);
        patches.push(Patch::replace(
            reference.call_start,
            reference.call_end,
            rendered,
        ));
        occurrences += 1;
    }
    if occurrences == 0 {
        return Err(LowerIssue::new(
            "missing_target",
            format!("end `{old_id}` has no source occurrence"),
        )
        .at(edit, &path));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn apply_remove_optional(
    index: &SpanIndex,
    document: &mut Value,
    base_document: &Value,
    mapping: &BTreeMap<String, Vec<Option<usize>>>,
    edit: usize,
    slot: &Slot,
    patches: &mut Vec<Patch>,
) -> Result<(), LowerIssue> {
    let path = slot.path();
    let Some((call, argument)) = slot.optional_argument() else {
        return Err(
            LowerIssue::new("unsupported_edit", format!("`{path}` cannot be removed"))
                .at(edit, &path),
        );
    };
    let segments = slot.json_segments();
    let current = translate(&segments, mapping, base_document).map_err(|_| {
        LowerIssue::new(
            "missing_target",
            format!("`{path}` was removed by another edit"),
        )
        .at(edit, &path)
    })?;
    if !set_at(document, &current, default_json(slot)) {
        return Err(LowerIssue::new(
            "missing_target",
            format!("`{path}` is not in the typed document"),
        )
        .at(edit, &path));
    }
    patches.extend(remove_argument(index, &call, argument)?);
    Ok(())
}

fn default_json(slot: &Slot) -> Value {
    match slot {
        Slot::StepProp(_, StepProp::Actors) => json!(["agent"]),
        Slot::TriggerProp(TriggerProp::Examples)
        | Slot::StepProp(_, StepProp::Fields)
        | Slot::StepProp(_, StepProp::Actions)
        | Slot::StepProp(_, StepProp::OnEnter)
        | Slot::FieldProp(_, _, FieldProp::Options)
        | Slot::ActionProp(_, _, ActionProp::Requires)
        | Slot::ActionProp(_, _, ActionProp::Effects)
        | Slot::ComponentProp {
            prop: ComponentProp::Values,
            ..
        } => json!([]),
        Slot::FieldProp(_, _, FieldProp::Kind) => json!("text"),
        Slot::FieldProp(_, _, FieldProp::Required) => json!(false),
        _ => Value::Null,
    }
}

fn rewrite_end_destinations(document: &mut Value, old_id: &str, end: &End) {
    let replacement = serde_json::to_value(Destination::End {
        id: end.id.clone(),
        result: end.result.clone(),
        ends_service: end.ends_service,
    })
    .unwrap_or(Value::Null);
    if let Some(steps) = document.get_mut("steps").and_then(Value::as_array_mut) {
        for step in steps {
            if let Some(actions) = step.get_mut("actions").and_then(Value::as_array_mut) {
                for action in actions {
                    if let Some(destination) = action.get_mut("goes_to") {
                        rewrite_destination(destination, old_id, &replacement);
                    }
                }
            }
        }
    }
    if let Some(decisions) = document.get_mut("decisions").and_then(Value::as_array_mut) {
        for decision in decisions {
            for branch in ["then", "otherwise"] {
                if let Some(destination) = decision.get_mut(branch) {
                    rewrite_destination(destination, old_id, &replacement);
                }
            }
        }
    }
    if let Some(components) = document.get_mut("components").and_then(Value::as_array_mut) {
        for component in components {
            if let Some(destination) = component.get_mut("goes_to") {
                rewrite_destination(destination, old_id, &replacement);
            }
        }
    }
}

fn rewrite_destination(destination: &mut Value, old_id: &str, replacement: &Value) {
    let matches = destination
        .get("kind")
        .and_then(Value::as_str)
        .is_some_and(|kind| kind == "end")
        && destination
            .get("id")
            .and_then(Value::as_str)
            .is_some_and(|id| id == old_id);
    if matches {
        *destination = replacement.clone();
    }
}

fn normalize_document(document: &mut Value) {
    normalize_effects(document);
    normalize_definitions(document);
    let ends = collect_ends(document);
    if let Value::Object(map) = document {
        map.insert("ends".to_owned(), Value::Array(ends));
    }
}

fn normalize_effects(document: &mut Value) {
    if let Some(steps) = document.get_mut("steps").and_then(Value::as_array_mut) {
        for step in steps {
            if let Some(effects) = step.get_mut("on_enter").and_then(Value::as_array_mut) {
                for effect in effects {
                    normalize_effect(effect);
                }
            }
            if let Some(actions) = step.get_mut("actions").and_then(Value::as_array_mut) {
                for action in actions {
                    if let Some(effects) = action.get_mut("effects").and_then(Value::as_array_mut) {
                        for effect in effects {
                            normalize_effect(effect);
                        }
                    }
                }
            }
        }
    }
}

fn normalize_effect(effect: &mut Value) {
    let is_calendar = effect
        .get("kind")
        .and_then(Value::as_str)
        .is_some_and(|kind| kind == "sync_calendar");
    if !is_calendar {
        return;
    }
    for key in ["start", "end", "title", "location", "executor"] {
        if let Some(value) = effect.get_mut(key)
            && value.as_str().is_some_and(|text| text.trim().is_empty())
        {
            *value = Value::Null;
        }
    }
}

fn normalize_definitions(document: &mut Value) {
    if let Some(defs) = document.get_mut("defs").and_then(Value::as_array_mut) {
        for definition in defs {
            let trimmed = definition
                .get("source")
                .and_then(Value::as_str)
                .map(|source| source.trim_end().to_owned());
            if let Some(trimmed) = trimmed {
                definition["source"] = Value::String(trimmed);
            }
        }
    }
}

fn collect_ends(document: &Value) -> Vec<Value> {
    let mut ends: Vec<Value> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let mut push = |destination: &Value| {
        let is_end = destination
            .get("kind")
            .and_then(Value::as_str)
            .is_some_and(|kind| kind == "end");
        if !is_end {
            return;
        }
        let Some(id) = destination.get("id").and_then(Value::as_str) else {
            return;
        };
        if seen.iter().any(|seen| seen == id) {
            return;
        }
        seen.push(id.to_owned());
        ends.push(json!({
            "id": id,
            "result": destination.get("result").cloned().unwrap_or(Value::Null),
            "ends_service": destination.get("ends_service").cloned().unwrap_or(json!(false)),
        }));
    };
    if let Some(steps) = document.get("steps").and_then(Value::as_array) {
        for step in steps {
            if let Some(actions) = step.get("actions").and_then(Value::as_array) {
                for action in actions {
                    if let Some(destination) = action.get("goes_to") {
                        push(destination);
                    }
                }
            }
        }
    }
    if let Some(decisions) = document.get("decisions").and_then(Value::as_array) {
        for decision in decisions {
            for branch in ["then", "otherwise"] {
                if let Some(destination) = decision.get(branch) {
                    push(destination);
                }
            }
        }
    }
    if let Some(components) = document.get("components").and_then(Value::as_array) {
        for component in components {
            if let Some(destination) = component.get("goes_to") {
                push(destination);
            }
        }
    }
    ends
}

fn apply_rename(
    source: &str,
    index: &SpanIndex,
    base_ir: &Ir,
    edit: &LowerEdit,
) -> Result<Prepared, Vec<LowerIssue>> {
    let position = 0usize;
    let path = edit.path.as_str();
    let slot = parse_slot(path, base_ir)
        .map_err(|message| vec![LowerIssue::new("unknown_path", message).at(position, path)])?;
    if edit.value.is_some() || edit.index.is_some() || edit.to.is_some() {
        return Err(vec![
            LowerIssue::new(
                "invalid_edit",
                "a `rename` edit accepts only `path` and `id`",
            )
            .at(position, path),
        ]);
    }
    let Some(new_id) = edit.id.clone() else {
        return Err(vec![
            LowerIssue::new("invalid_edit", "a `rename` edit needs `id`").at(position, path),
        ]);
    };
    if !valid_id(&new_id) {
        return Err(vec![
            LowerIssue::new(
                "invalid_value",
                format!("`{new_id}` is not a valid id: use lowercase letters, digits and `_`, from 2 to 64 characters"),
            )
            .at(position, path),
        ]);
    }
    let renamed = RenameTarget::read(&slot, base_ir)
        .map_err(|message| vec![LowerIssue::new("unsupported_edit", message).at(position, path)])?;
    if renamed.old == new_id {
        return Ok(Prepared {
            candidate: source.to_owned(),
            expected: base_ir.clone(),
            applied: Vec::new(),
        });
    }
    if let Some(collision) = collision(&renamed, base_ir, &new_id) {
        return Err(vec![
            LowerIssue::new(
                "duplicate_id",
                format!("`{new_id}` already names {collision}; a rename cannot create an ambiguous target"),
            )
            .at(position, path),
        ]);
    }
    let opaque = match &renamed.kind {
        RenameKind::Def(_, definition) => contains_identifier(
            def_body(&definition.source),
            &renamed.old,
        )
        .then(|| {
            format!(
                "the opaque body of `def {}` mentions `{}`; edit the body explicitly before renaming the function",
                definition.name, renamed.old
            )
        }),
        RenameKind::Step(_, step) => base_ir
            .defs
            .iter()
            .find(|definition| contains_identifier(def_body(&definition.source), &step.id))
            .map(|definition| {
                format!(
                    "the opaque body of `def {}` mentions `{}`; edit the body explicitly before renaming the step",
                    definition.name, step.id
                )
            }),
        RenameKind::Field(step, _field, id) => {
            let variable = format!("{}.{}", base_ir.steps[*step].id, id);
            base_ir
                .defs
                .iter()
                .find(|definition| def_body(&definition.source).contains(&variable))
                .map(|definition| {
                    format!(
                        "the opaque body of `def {}` mentions `{}`; edit the body explicitly before renaming the field",
                        definition.name, variable
                    )
                })
        }
        _ => None,
    };
    if let Some(message) = opaque {
        return Err(vec![
            LowerIssue::new("opaque_rename", message).at(position, path),
        ]);
    }
    let mut document = serde_json::to_value(base_ir).expect("the IR is serializable");
    rename_document(&mut document, &renamed, &new_id);
    normalize_document(&mut document);
    let expected: Ir = serde_json::from_value(document).map_err(|error| {
        vec![LowerIssue::new(
            "invalid_document",
            format!("the renamed document is not valid IR: {error}"),
        )]
    })?;
    let patches = rename_patches(source, index, base_ir, &renamed, &new_id)?;
    let candidate = spans::apply_patches(source, &patches)
        .map_err(|error| vec![LowerIssue::new("ambiguous_patch", error)])?;
    Ok(Prepared {
        candidate,
        expected,
        applied: vec![slot.path()],
    })
}

struct RenameTarget {
    kind: RenameKind,
    old: String,
}

enum RenameKind {
    Flow,
    Step(usize, Step),
    Decision(usize, Decision),
    Component(usize, Component),
    End(usize, End),
    Def(usize, Def),
    Field(usize, usize, String),
}

impl RenameTarget {
    fn read(slot: &Slot, ir: &Ir) -> Result<Self, String> {
        match slot {
            Slot::Flow | Slot::FlowProp(FlowProp::Id) => Ok(Self {
                kind: RenameKind::Flow,
                old: ir.flow.id.clone(),
            }),
            Slot::Step(index) | Slot::StepProp(index, StepProp::Id) => {
                let step = ir
                    .steps
                    .get(*index)
                    .cloned()
                    .ok_or_else(|| format!("`steps[{index}]` does not exist"))?;
                Ok(Self {
                    old: step.id.clone(),
                    kind: RenameKind::Step(*index, step),
                })
            }
            Slot::Decision(index) | Slot::DecisionProp(index, DecisionProp::Id) => {
                let decision = ir
                    .decisions
                    .get(*index)
                    .cloned()
                    .ok_or_else(|| format!("`decisions[{index}]` does not exist"))?;
                Ok(Self {
                    old: decision.id.clone(),
                    kind: RenameKind::Decision(*index, decision),
                })
            }
            Slot::End(index) | Slot::EndProp(index, EndProp::Id) => {
                let end = ir
                    .ends
                    .get(*index)
                    .cloned()
                    .ok_or_else(|| format!("`ends[{index}]` does not exist"))?;
                Ok(Self {
                    old: end.id.clone(),
                    kind: RenameKind::End(*index, end),
                })
            }
            Slot::Def(index) | Slot::DefProp(index, DefProp::Name) => {
                let definition = ir
                    .defs
                    .get(*index)
                    .cloned()
                    .ok_or_else(|| format!("`defs[{index}]` does not exist"))?;
                Ok(Self {
                    old: definition.name.clone(),
                    kind: RenameKind::Def(*index, definition),
                })
            }
            Slot::Component { index, .. }
            | Slot::ComponentProp {
                index,
                prop: ComponentProp::Id,
                ..
            } => {
                let component = ir
                    .components
                    .get(*index)
                    .cloned()
                    .ok_or_else(|| format!("`components[{index}]` does not exist"))?;
                Ok(Self {
                    old: component.id().to_owned(),
                    kind: RenameKind::Component(*index, component),
                })
            }
            Slot::Field(step, field) | Slot::FieldProp(step, field, FieldProp::Id) => {
                let found = ir
                    .steps
                    .get(*step)
                    .and_then(|step| step.fields.get(*field))
                    .ok_or_else(|| format!("`steps[{step}].fields[{field}]` does not exist"))?;
                Ok(Self {
                    old: found.id.clone(),
                    kind: RenameKind::Field(*step, *field, found.id.clone()),
                })
            }
            _ => Err(format!("`{}` is not a rename target", slot.path())),
        }
    }
}

fn contains_identifier(text: &str, identifier: &str) -> bool {
    if identifier.is_empty() {
        return false;
    }
    let mut cursor = 0usize;
    while let Some(offset) = text[cursor..].find(identifier) {
        let position = cursor + offset;
        let before = text[..position].chars().next_back();
        let after = text[position + identifier.len()..].chars().next();
        let before_word = before.is_some_and(is_word);
        let after_word = after.is_some_and(is_word);
        if !before_word && !after_word {
            return true;
        }
        cursor = position + identifier.len();
    }
    false
}

fn is_word(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

fn def_body(source: &str) -> &str {
    source
        .split_once(':')
        .map(|(_, body)| body)
        .unwrap_or(source)
}

fn valid_id(id: &str) -> bool {
    let mut characters = id.chars();
    matches!(characters.next(), Some(first) if first.is_ascii_lowercase())
        && (2..=64).contains(&id.len())
        && characters.all(|character| {
            character.is_ascii_lowercase() || character.is_ascii_digit() || character == '_'
        })
}

fn collision(target: &RenameTarget, ir: &Ir, new_id: &str) -> Option<String> {
    let same_step = |step: usize| {
        ir.steps
            .iter()
            .enumerate()
            .find(|(index, candidate)| *index != step && candidate.id == new_id)
            .map(|_| "another step".to_owned())
    };
    let same_decision = |decision: usize| {
        ir.decisions
            .iter()
            .enumerate()
            .find(|(index, candidate)| *index != decision && candidate.id == new_id)
            .map(|_| "another decision".to_owned())
    };
    let same_end = |end: usize| {
        ir.ends
            .iter()
            .enumerate()
            .find(|(index, candidate)| *index != end && candidate.id == new_id)
            .map(|_| "another end".to_owned())
    };
    let same_component = |component: usize| {
        ir.components
            .iter()
            .enumerate()
            .find(|(index, candidate)| *index != component && candidate.id() == new_id)
            .map(|_| "another component".to_owned())
    };
    let any_component = || {
        ir.components
            .iter()
            .find(|candidate| candidate.id() == new_id)
            .map(|_| "a component".to_owned())
    };
    match &target.kind {
        RenameKind::Flow => None,
        RenameKind::Step(index, _) => same_step(*index)
            .or_else(|| {
                ir.decisions
                    .iter()
                    .find(|d| d.id == new_id)
                    .map(|_| "a decision".to_owned())
            })
            .or_else(any_component)
            .or_else(|| {
                ir.ends
                    .iter()
                    .find(|e| e.id == new_id)
                    .map(|_| "an end".to_owned())
            }),
        RenameKind::Decision(index, _) => same_decision(*index)
            .or_else(|| {
                ir.steps
                    .iter()
                    .find(|s| s.id == new_id)
                    .map(|_| "a step".to_owned())
            })
            .or_else(any_component)
            .or_else(|| {
                ir.ends
                    .iter()
                    .find(|e| e.id == new_id)
                    .map(|_| "an end".to_owned())
            }),
        RenameKind::Component(index, _) => same_component(*index)
            .or_else(|| {
                ir.steps
                    .iter()
                    .find(|s| s.id == new_id)
                    .map(|_| "a step".to_owned())
            })
            .or_else(|| {
                ir.decisions
                    .iter()
                    .find(|d| d.id == new_id)
                    .map(|_| "a decision".to_owned())
            })
            .or_else(|| {
                ir.ends
                    .iter()
                    .find(|e| e.id == new_id)
                    .map(|_| "an end".to_owned())
            }),
        RenameKind::End(index, _) => same_end(*index)
            .or_else(|| {
                ir.steps
                    .iter()
                    .find(|s| s.id == new_id)
                    .map(|_| "a step".to_owned())
            })
            .or_else(any_component)
            .or_else(|| {
                ir.decisions
                    .iter()
                    .find(|d| d.id == new_id)
                    .map(|_| "a decision".to_owned())
            }),
        RenameKind::Def(index, _) => ir
            .defs
            .iter()
            .enumerate()
            .find(|(position, definition)| *position != *index && definition.name == new_id)
            .map(|_| "another function".to_owned()),
        RenameKind::Field(step, field, _) => ir
            .steps
            .get(*step)
            .and_then(|step| {
                step.fields
                    .iter()
                    .enumerate()
                    .find(|(position, candidate)| position != field && candidate.id == new_id)
            })
            .map(|_| "another field of the step".to_owned()),
    }
}

fn rename_document(document: &mut Value, target: &RenameTarget, new_id: &str) {
    match &target.kind {
        RenameKind::Flow => {
            if let Some(flow) = document.get_mut("flow") {
                flow["id"] = Value::String(new_id.to_owned());
            }
        }
        RenameKind::Step(index, step) => {
            document["steps"][*index]["id"] = Value::String(new_id.to_owned());
            if step.id != new_id
                && document
                    .get("start")
                    .and_then(Value::as_str)
                    .is_some_and(|start| start == step.id)
            {
                document["start"] = Value::String(new_id.to_owned());
            }
            rename_destinations(document, "step", &step.id, new_id);
            rename_rule_step_fields(document, &step.id, new_id);
            rename_component_source_prefix(document, &step.id, new_id);
            rewrite_effect_variables(document, &step.id, new_id, false);
        }
        RenameKind::Decision(index, decision) => {
            document["decisions"][*index]["id"] = Value::String(new_id.to_owned());
            rename_destinations(document, "decision", &decision.id, new_id);
        }
        RenameKind::Component(index, component) => {
            document["components"][*index]["id"] = Value::String(new_id.to_owned());
            rename_destinations(document, "component", component.id(), new_id);
        }
        RenameKind::End(index, end) => {
            document["ends"][*index]["id"] = Value::String(new_id.to_owned());
            rename_end_destinations(document, &end.id, new_id);
        }
        RenameKind::Def(index, definition) => {
            document["defs"][*index]["name"] = Value::String(new_id.to_owned());
            let header = format!("def {}", definition.name);
            if let Some(rest) = definition.source.strip_prefix(&header) {
                document["defs"][*index]["source"] = Value::String(format!("def {new_id}{rest}"));
            }
            rename_functions(document, &definition.name, new_id);
        }
        RenameKind::Field(step, field, id) => {
            document["steps"][*step]["fields"][*field]["id"] = Value::String(new_id.to_owned());
            rename_requirements(document, *step, id, new_id);
            rename_rule_field(
                document,
                &format!("{}.{}", ir_step_id(document, *step), id),
                new_id,
            );
            rename_component_source_exact(
                document,
                &format!("{}.{}", ir_step_id(document, *step), id),
                &format!("{}.{}", ir_step_id(document, *step), new_id),
            );
            let step_id = ir_step_id(document, *step);
            rewrite_effect_variables(
                document,
                &format!("{step_id}.{id}"),
                &format!("{step_id}.{new_id}"),
                true,
            );
        }
    }
}

fn ir_step_id(document: &Value, step: usize) -> String {
    document["steps"][step]["id"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

fn rename_component_source_prefix(document: &mut Value, old: &str, new: &str) {
    let Some(components) = document.get_mut("components").and_then(Value::as_array_mut) else {
        return;
    };
    for component in components {
        let Some(values) = component.get_mut("values").and_then(Value::as_array_mut) else {
            continue;
        };
        for value in values {
            let Some(source) = value.get_mut("source") else {
                continue;
            };
            let kind = source.get("kind").and_then(Value::as_str).unwrap_or("");
            if kind != "collected" && kind != "collected_equals" {
                continue;
            }
            if let Some(path) = source
                .get("path")
                .and_then(Value::as_str)
                .map(str::to_owned)
                && let Some(rest) = path.strip_prefix(&format!("{old}."))
            {
                source["path"] = Value::String(format!("{new}.{rest}"));
            }
        }
    }
}

fn rename_component_source_exact(document: &mut Value, old: &str, new: &str) {
    let Some(components) = document.get_mut("components").and_then(Value::as_array_mut) else {
        return;
    };
    for component in components {
        let Some(values) = component.get_mut("values").and_then(Value::as_array_mut) else {
            continue;
        };
        for value in values {
            let Some(source) = value.get_mut("source") else {
                continue;
            };
            let kind = source.get("kind").and_then(Value::as_str).unwrap_or("");
            if kind != "collected" && kind != "collected_equals" {
                continue;
            }
            if source
                .get("path")
                .and_then(Value::as_str)
                .is_some_and(|path| path == old)
            {
                source["path"] = Value::String(new.to_owned());
            }
        }
    }
}

fn rename_destinations(document: &mut Value, kind: &str, old: &str, new: &str) {
    if let Some(steps) = document.get_mut("steps").and_then(Value::as_array_mut) {
        for step in steps {
            if let Some(actions) = step.get_mut("actions").and_then(Value::as_array_mut) {
                for action in actions {
                    if let Some(destination) = action.get_mut("goes_to") {
                        rename_destination(destination, kind, old, new);
                    }
                }
            }
        }
    }
    if let Some(decisions) = document.get_mut("decisions").and_then(Value::as_array_mut) {
        for decision in decisions {
            for branch in ["then", "otherwise"] {
                if let Some(destination) = decision.get_mut(branch) {
                    rename_destination(destination, kind, old, new);
                }
            }
        }
    }
    if let Some(components) = document.get_mut("components").and_then(Value::as_array_mut) {
        for component in components {
            if let Some(destination) = component.get_mut("goes_to") {
                rename_destination(destination, kind, old, new);
            }
        }
    }
}

fn rename_destination(destination: &mut Value, kind: &str, old: &str, new: &str) {
    let matches = destination
        .get("kind")
        .and_then(Value::as_str)
        .is_some_and(|candidate| candidate == kind)
        && destination
            .get("id")
            .and_then(Value::as_str)
            .is_some_and(|id| id == old);
    if matches {
        destination["id"] = Value::String(new.to_owned());
    }
}

fn rename_end_destinations(document: &mut Value, old: &str, new: &str) {
    let update = |destination: &mut Value| {
        let matches = destination
            .get("kind")
            .and_then(Value::as_str)
            .is_some_and(|kind| kind == "end")
            && destination
                .get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| id == old);
        if matches {
            destination["id"] = Value::String(new.to_owned());
        }
    };
    if let Some(steps) = document.get_mut("steps").and_then(Value::as_array_mut) {
        for step in steps {
            if let Some(actions) = step.get_mut("actions").and_then(Value::as_array_mut) {
                for action in actions {
                    if let Some(destination) = action.get_mut("goes_to") {
                        update(destination);
                    }
                }
            }
        }
    }
    if let Some(decisions) = document.get_mut("decisions").and_then(Value::as_array_mut) {
        for decision in decisions {
            for branch in ["then", "otherwise"] {
                if let Some(destination) = decision.get_mut(branch) {
                    update(destination);
                }
            }
        }
    }
    if let Some(components) = document.get_mut("components").and_then(Value::as_array_mut) {
        for component in components {
            if let Some(destination) = component.get_mut("goes_to") {
                update(destination);
            }
        }
    }
}

fn rename_functions(document: &mut Value, old: &str, new: &str) {
    if let Some(decisions) = document.get_mut("decisions").and_then(Value::as_array_mut) {
        for decision in decisions {
            if let Some(condition) = decision.get_mut("condition") {
                rewrite_rule_function(condition, old, new);
            }
        }
    }
}

fn rewrite_rule_function(rule: &mut Value, old: &str, new: &str) {
    let is_function = rule
        .get("kind")
        .and_then(Value::as_str)
        .is_some_and(|kind| kind == "function");
    if is_function
        && rule
            .get("name")
            .and_then(Value::as_str)
            .is_some_and(|name| name == old)
    {
        rule["name"] = Value::String(new.to_owned());
    }
    if let Some(arguments) = rule.get_mut("args").and_then(Value::as_array_mut) {
        for argument in arguments {
            rewrite_rule_function(argument, old, new);
        }
    }
}

fn rename_rule_step_fields(document: &mut Value, old: &str, new: &str) {
    if let Some(decisions) = document.get_mut("decisions").and_then(Value::as_array_mut) {
        for decision in decisions {
            if let Some(condition) = decision.get_mut("condition") {
                rewrite_rule_field_prefix(condition, old, new);
            }
        }
    }
}

fn rewrite_rule_field_prefix(rule: &mut Value, old: &str, new: &str) {
    if let Some(field) = rule.get("field").and_then(Value::as_str) {
        let prefix = format!("{old}.");
        if let Some(rest) = field.strip_prefix(&prefix) {
            rule["field"] = Value::String(format!("{new}.{rest}"));
        }
    }
    if let Some(arguments) = rule.get_mut("args").and_then(Value::as_array_mut) {
        for argument in arguments {
            rewrite_rule_field_prefix(argument, old, new);
        }
    }
}

fn rename_rule_field(document: &mut Value, old: &str, new: &str) {
    let step = old
        .split_once('.')
        .map(|(step, _)| step.to_owned())
        .unwrap_or_default();
    if let Some(decisions) = document.get_mut("decisions").and_then(Value::as_array_mut) {
        for decision in decisions {
            if let Some(condition) = decision.get_mut("condition") {
                rewrite_rule_exact_field(condition, old, &format!("{step}.{new}"));
            }
        }
    }
}

fn rewrite_rule_exact_field(rule: &mut Value, old: &str, new: &str) {
    if rule
        .get("field")
        .and_then(Value::as_str)
        .is_some_and(|field| field == old)
    {
        rule["field"] = Value::String(new.to_owned());
    }
    if let Some(arguments) = rule.get_mut("args").and_then(Value::as_array_mut) {
        for argument in arguments {
            rewrite_rule_exact_field(argument, old, new);
        }
    }
}

fn rename_requirements(document: &mut Value, step: usize, old: &str, new: &str) {
    let Some(actions) = document["steps"][step]
        .get_mut("actions")
        .and_then(Value::as_array_mut)
    else {
        return;
    };
    for action in actions {
        if let Some(requires) = action.get_mut("requires").and_then(Value::as_array_mut) {
            for requirement in requires {
                if requirement.as_str().is_some_and(|value| value == old) {
                    *requirement = Value::String(new.to_owned());
                }
            }
        }
    }
}

fn rewrite_effect_variables(document: &mut Value, old: &str, new: &str, exact: bool) {
    if let Some(steps) = document.get_mut("steps").and_then(Value::as_array_mut) {
        for step in steps {
            if let Some(effects) = step.get_mut("on_enter").and_then(Value::as_array_mut) {
                for effect in effects {
                    rewrite_effect_variables_in(effect, old, new, exact);
                }
            }
            if let Some(actions) = step.get_mut("actions").and_then(Value::as_array_mut) {
                for action in actions {
                    if let Some(effects) = action.get_mut("effects").and_then(Value::as_array_mut) {
                        for effect in effects {
                            rewrite_effect_variables_in(effect, old, new, exact);
                        }
                    }
                }
            }
        }
    }
}

fn rewrite_effect_variables_in(effect: &mut Value, old: &str, new: &str, exact: bool) {
    let kind = effect.get("kind").and_then(Value::as_str).unwrap_or("");
    let fields: &[&str] = match kind {
        "message_to_customer" => &["text"],
        "notify_whatsapp" => &["message"],
        "sync_calendar" => &["start", "end", "title", "location", "executor"],
        _ => &[],
    };
    for field in fields {
        let current = effect
            .get(*field)
            .and_then(Value::as_str)
            .map(str::to_owned);
        if let Some(text) = current {
            let rewritten = rewrite_variables(&text, old, new, exact);
            if rewritten != text {
                effect[*field] = Value::String(rewritten);
            }
        }
    }
}

fn rewrite_variables(text: &str, old: &str, new: &str, exact: bool) -> String {
    let mut output = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(opening) = rest.find('{') {
        output.push_str(&rest[..opening]);
        let after = &rest[opening + 1..];
        let Some(closing) = after.find('}') else {
            output.push_str(&rest[opening..]);
            return output;
        };
        let variable = &after[..closing];
        let trimmed = variable.trim();
        let matched = if exact {
            trimmed == old
        } else {
            trimmed == old || trimmed.starts_with(&format!("{old}."))
        };
        if matched && trimmed.starts_with(old) {
            let leading = &variable[..variable.len() - variable.trim_start().len()];
            let trailing = &variable[variable.trim_end().len()..];
            output.push('{');
            output.push_str(leading);
            output.push_str(new);
            output.push_str(&trimmed[old.len()..]);
            output.push_str(trailing);
            output.push('}');
        } else {
            output.push('{');
            output.push_str(variable);
            output.push('}');
        }
        rest = &after[closing + 1..];
    }
    output.push_str(rest);
    output
}

fn rename_patches(
    source: &str,
    index: &SpanIndex,
    base_ir: &Ir,
    target: &RenameTarget,
    new_id: &str,
) -> Result<Vec<Patch>, Vec<LowerIssue>> {
    let mut patches = Vec::new();
    let path = match &target.kind {
        RenameKind::Flow => "flow".to_owned(),
        RenameKind::Step(step, _) => format!("steps[{step}]"),
        RenameKind::Decision(decision, _) => format!("decisions[{decision}]"),
        RenameKind::Component(_, component) => format!("components[{}]", component.id()),
        RenameKind::End(end, _) => format!("ends[{end}]"),
        RenameKind::Def(definition, _) => format!("defs[{definition}]"),
        RenameKind::Field(step, field, _) => format!("steps[{step}].fields[{field}]"),
    };
    match &target.kind {
        RenameKind::Flow => {
            replace_node(
                source,
                index,
                "flow.id",
                &serialize::text(new_id),
                &mut patches,
            )?;
        }
        RenameKind::Step(step, value) => {
            replace_node(
                source,
                index,
                &format!("steps[{step}].id"),
                &serialize::text(new_id),
                &mut patches,
            )?;
            if base_ir.start == value.id {
                replace_node(
                    source,
                    index,
                    "flow.start",
                    &serialize::text(new_id),
                    &mut patches,
                )?;
            }
            for destination in &index.destinations {
                if destination.value == value.id {
                    replace_literal(
                        source,
                        destination.start,
                        destination.end,
                        &serialize::text(new_id),
                        &mut patches,
                    );
                }
            }
            for field in &index.rule_fields {
                if let Some(rest) = field.value.strip_prefix(&format!("{}.", value.id)) {
                    replace_literal(
                        source,
                        field.start,
                        field.end,
                        &serialize::text(&format!("{new_id}.{rest}")),
                        &mut patches,
                    );
                }
            }
            for collected in &index.document_sources {
                if let Some(rest) = collected.value.strip_prefix(&format!("{}.", value.id)) {
                    replace_literal(
                        source,
                        collected.start,
                        collected.end,
                        &serialize::text(&format!("{new_id}.{rest}")),
                        &mut patches,
                    );
                }
            }
            for interpolation in &index.interpolations {
                let rewritten = rewrite_variables(&interpolation.value, &value.id, new_id, false);
                if rewritten != interpolation.value {
                    replace_literal(
                        source,
                        interpolation.start,
                        interpolation.end,
                        &serialize::text(&rewritten),
                        &mut patches,
                    );
                }
            }
        }
        RenameKind::Decision(decision, value) => {
            replace_node(
                source,
                index,
                &format!("decisions[{decision}].id"),
                &serialize::text(new_id),
                &mut patches,
            )?;
            for destination in &index.destinations {
                if destination.value == value.id {
                    replace_literal(
                        source,
                        destination.start,
                        destination.end,
                        &serialize::text(new_id),
                        &mut patches,
                    );
                }
            }
        }
        RenameKind::Component(_, value) => {
            replace_node(
                source,
                index,
                &format!("components[{}].id", value.id()),
                &serialize::text(new_id),
                &mut patches,
            )?;
            for destination in &index.destinations {
                if destination.value == value.id() {
                    replace_literal(
                        source,
                        destination.start,
                        destination.end,
                        &serialize::text(new_id),
                        &mut patches,
                    );
                }
            }
        }
        RenameKind::End(_, value) => {
            let mut occurrences = 0usize;
            for reference in index.end_refs(&value.id) {
                replace_literal(
                    source,
                    reference.id_start,
                    reference.id_end,
                    &serialize::text(new_id),
                    &mut patches,
                );
                occurrences += 1;
            }
            if occurrences == 0 {
                return Err(vec![LowerIssue::new(
                    "missing_target",
                    format!("end `{}` has no source occurrence", value.id),
                )]);
            }
        }
        RenameKind::Def(definition, value) => {
            replace_node(
                source,
                index,
                &format!("defs[{}].name", *definition),
                new_id,
                &mut patches,
            )?;
            for reference in &index.function_names {
                if reference.value == value.name {
                    replace_literal(
                        source,
                        reference.start,
                        reference.end,
                        &serialize::text(new_id),
                        &mut patches,
                    );
                }
            }
        }
        RenameKind::Field(step, field, id) => {
            replace_node(
                source,
                index,
                &format!("steps[{step}].fields[{field}].id"),
                &serialize::text(new_id),
                &mut patches,
            )?;
            for requirement in &index.requires {
                if requirement.step == *step && requirement.value == *id {
                    replace_literal(
                        source,
                        requirement.start,
                        requirement.end,
                        &serialize::text(new_id),
                        &mut patches,
                    );
                }
            }
            let variable = format!("{}.{}", base_ir.steps[*step].id, id);
            for collected in &index.document_sources {
                if collected.value == variable {
                    replace_literal(
                        source,
                        collected.start,
                        collected.end,
                        &serialize::text(&format!("{}.{}", base_ir.steps[*step].id, new_id)),
                        &mut patches,
                    );
                }
            }
            for rule_field in &index.rule_fields {
                if rule_field.value == variable {
                    replace_literal(
                        source,
                        rule_field.start,
                        rule_field.end,
                        &serialize::text(&format!("{}.{}", base_ir.steps[*step].id, new_id)),
                        &mut patches,
                    );
                }
            }
            for interpolation in &index.interpolations {
                let rewritten = rewrite_variables(
                    &interpolation.value,
                    &variable,
                    &format!("{}.{}", base_ir.steps[*step].id, new_id),
                    true,
                );
                if rewritten != interpolation.value {
                    replace_literal(
                        source,
                        interpolation.start,
                        interpolation.end,
                        &serialize::text(&rewritten),
                        &mut patches,
                    );
                }
            }
        }
    }
    if patches.iter().any(|patch| patch.start == patch.end) {
        return Err(vec![LowerIssue::new(
            "ambiguous_patch",
            "the rename produced an empty source replacement",
        )]);
    }
    let mut seen: BTreeSet<(u32, u32)> = BTreeSet::new();
    for patch in &patches {
        if !seen.insert((patch.start, patch.end)) {
            return Err(vec![LowerIssue::new(
                "duplicate_target",
                format!("the rename would replace `{path}` twice"),
            )]);
        }
    }
    Ok(patches)
}

fn replace_node(
    source: &str,
    index: &SpanIndex,
    path: &str,
    text: &str,
    patches: &mut Vec<Patch>,
) -> Result<(), Vec<LowerIssue>> {
    let node = index.node(path).ok_or_else(|| {
        vec![LowerIssue::new(
            "missing_target",
            format!("`{path}` is not present in the source"),
        )]
    })?;
    let existing = source
        .get(node.start as usize..node.end as usize)
        .unwrap_or("");
    if existing != text {
        patches.push(Patch::replace(node.start, node.end, text));
    }
    Ok(())
}

fn replace_literal(source: &str, start: u32, end: u32, text: &str, patches: &mut Vec<Patch>) {
    let existing = source.get(start as usize..end as usize).unwrap_or("");
    if existing != text {
        patches.push(Patch::replace(start, end, text));
    }
}
