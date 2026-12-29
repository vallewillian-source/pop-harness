use serde::{Deserialize, Serialize};

use crate::cache::sha256_of_source;
use crate::compiler::{Limits, compile_with_anchors};
use crate::diagnostics::Diagnostic;
use crate::ir::Ir;

pub mod lower;
pub mod serialize;
pub mod spans;

pub use lower::{
    EditOp, LOWERING_VERSION, LowerEdit, LowerIssue, LowerRequest, LowerStatus, Lowered,
    SemanticEquality, lower,
};
pub use spans::{SourceSpan, SpanKind};

pub const PROJECTION_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnchorKind {
    Flow,
    Trigger,
    Step,
    Field,
    Action,
    Destination,
    Decision,
    Component,
    End,
    Def,
}

impl AnchorKind {
    pub fn as_text(self) -> &'static str {
        match self {
            Self::Flow => "flow",
            Self::Trigger => "trigger",
            Self::Step => "step",
            Self::Field => "field",
            Self::Action => "action",
            Self::Destination => "destination",
            Self::Decision => "decision",
            Self::Component => "component",
            Self::End => "end",
            Self::Def => "def",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Anchor {
    pub path: String,
    pub kind: AnchorKind,
    pub id: String,
    pub start: u32,
    pub end: u32,
    pub line: u32,
    pub column: u32,
    pub end_line: u32,
    pub end_column: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectionStatus {
    Valid,
    Invalid,
    Stopped,
}

impl ProjectionStatus {
    pub fn as_text(self) -> &'static str {
        match self {
            Self::Valid => "valid",
            Self::Invalid => "invalid",
            Self::Stopped => "stopped",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectionStop {
    pub code: String,
    pub message: String,
    pub actual: u64,
    pub limit: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Projection {
    pub version: u32,
    pub status: ProjectionStatus,
    pub digest: String,
    pub source: String,
    pub ir: Option<Ir>,
    pub anchors: Vec<Anchor>,
    pub spans: Vec<SourceSpan>,
    pub diagnostics: Vec<Diagnostic>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop: Option<ProjectionStop>,
}

impl Projection {
    pub fn is_valid(&self) -> bool {
        self.status == ProjectionStatus::Valid
    }

    pub fn anchor(&self, path: &str) -> Option<&Anchor> {
        self.anchors.iter().find(|anchor| anchor.path == path)
    }

    pub fn slice(&self, path: &str) -> Option<&str> {
        let anchor = self.anchor(path)?;
        self.source.get(anchor.start as usize..anchor.end as usize)
    }

    pub fn replace_anchor(&self, path: &str, replacement: &str) -> Option<String> {
        let anchor = self.anchor(path)?;
        let start = anchor.start as usize;
        let end = anchor.end as usize;
        if end > self.source.len()
            || start > end
            || !self.source.is_char_boundary(start)
            || !self.source.is_char_boundary(end)
        {
            return None;
        }
        let mut edited =
            String::with_capacity(self.source.len() - (end - start) + replacement.len());
        edited.push_str(&self.source[..start]);
        edited.push_str(replacement);
        edited.push_str(&self.source[end..]);
        Some(edited)
    }
}

pub fn project(source: &str, limits: &Limits) -> Projection {
    let (compiled, mut anchors) = compile_with_anchors(source, limits);
    anchors.sort_by_key(|anchor| (anchor.start, anchor.end));
    let stopped = source.len() > limits.max_source_bytes;
    let index = if stopped { None } else { spans::index(source) };
    let source_spans = index
        .as_ref()
        .map(|index| index.spans(source))
        .unwrap_or_default();
    let mut diagnostics = compiled.diagnostics;
    attach_editor_paths(source, index.as_ref(), &anchors, &mut diagnostics);
    let status = if stopped {
        ProjectionStatus::Stopped
    } else if compiled.ir.is_some() && !diagnostics.iter().any(Diagnostic::is_error) {
        ProjectionStatus::Valid
    } else {
        ProjectionStatus::Invalid
    };
    let stop = stopped.then(|| ProjectionStop {
        code: crate::diagnostics::Code::SourceTooLarge.as_text().to_owned(),
        message: format!(
            "The script has {} bytes and the projection limit is {} bytes; the document is kept unchanged and must be split before it can be projected.",
            source.len(),
            limits.max_source_bytes
        ),
        actual: source.len() as u64,
        limit: limits.max_source_bytes as u64,
    });
    Projection {
        version: PROJECTION_VERSION,
        status,
        digest: sha256_of_source(source),
        source: source.to_owned(),
        ir: compiled.ir,
        anchors,
        spans: source_spans,
        diagnostics,
        stop,
    }
}

fn attach_editor_paths(
    source: &str,
    index: Option<&spans::SpanIndex>,
    anchors: &[Anchor],
    diagnostics: &mut [Diagnostic],
) {
    if anchors.is_empty() && index.is_none() {
        return;
    }
    let starts = spans::line_starts(source);
    for diagnostic in diagnostics {
        if diagnostic.path.is_some() {
            continue;
        }
        let (Some(line), Some(column)) = (diagnostic.line, diagnostic.column) else {
            continue;
        };
        let Some(offset) = spans::offset_of(&starts, source, line, column) else {
            continue;
        };
        if let Some(index) = index
            && let Some(node) = index.innermost(offset as u32)
        {
            diagnostic.path = Some(node.path.clone());
            continue;
        }
        if let Some(anchor) = innermost(anchors, offset) {
            diagnostic.path = Some(anchor.path.clone());
        }
    }
}

fn innermost(anchors: &[Anchor], offset: usize) -> Option<&Anchor> {
    anchors
        .iter()
        .filter(|anchor| (anchor.start as usize) <= offset && offset < anchor.end as usize)
        .min_by_key(|anchor| (anchor.end - anchor.start, std::cmp::Reverse(anchor.start)))
}
