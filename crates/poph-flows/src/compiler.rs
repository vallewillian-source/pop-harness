use std::time::Duration;

pub(crate) mod form;

use poph_types::config::FlowsConfig;

use crate::authoring::Anchor;
use crate::diagnostics::{Code, Diagnostic};
use crate::ir::Ir;
use crate::language::{StarlarkLimits, load_module, parse_ast};

pub const MAX_SOURCE_BYTES: usize = 32 * 1024;
pub const MAX_TICKS: u64 = 5_000_000;
pub const MAX_HEAP_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_CALLSTACK: usize = 128;
pub const LOAD_DEADLINE: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    pub max_source_bytes: usize,
    pub max_nodes: usize,
    pub max_ticks: u64,
    pub max_heap_bytes: usize,
    pub max_callstack: usize,
    pub load_deadline: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_source_bytes: MAX_SOURCE_BYTES,
            max_nodes: form::MAX_NODES,
            max_ticks: MAX_TICKS,
            max_heap_bytes: MAX_HEAP_BYTES,
            max_callstack: MAX_CALLSTACK,
            load_deadline: LOAD_DEADLINE,
        }
    }
}

impl Limits {
    pub fn from_config(flows: &FlowsConfig) -> Self {
        Self {
            max_source_bytes: usize::try_from(flows.max_source_bytes).unwrap_or(usize::MAX),
            max_nodes: usize::try_from(flows.max_nodes).unwrap_or(usize::MAX),
            ..Self::default()
        }
    }

    fn starlark(&self) -> StarlarkLimits {
        StarlarkLimits {
            max_ticks: self.max_ticks,
            max_heap_bytes: self.max_heap_bytes,
            max_callstack: self.max_callstack,
            deadline: self.load_deadline,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Compiled {
    pub ir: Option<Ir>,
    pub diagnostics: Vec<Diagnostic>,
}

impl Compiled {
    pub fn has_error(&self) -> bool {
        self.diagnostics.iter().any(Diagnostic::is_error)
    }

    pub fn errors(&self) -> impl Iterator<Item = &Diagnostic> {
        self.diagnostics.iter().filter(|d| d.is_error())
    }

    pub fn warnings(&self) -> impl Iterator<Item = &Diagnostic> {
        self.diagnostics.iter().filter(|d| !d.is_error())
    }

    pub fn ir(&self) -> Result<&Ir, &[Diagnostic]> {
        match &self.ir {
            Some(ir) => Ok(ir),
            None => Err(&self.diagnostics),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadFailure {
    Form(Vec<Diagnostic>),
    Divergent { flow: String, reason: String },
}

impl LoadFailure {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Form(_) => "invalid_flow",
            Self::Divergent { .. } => "ir_divergent",
        }
    }
}

pub fn compile(source: &str, limits: &Limits) -> Compiled {
    compile_with_anchors(source, limits).0
}

pub fn compile_with_anchors(source: &str, limits: &Limits) -> (Compiled, Vec<Anchor>) {
    let mut diagnostics = Vec::new();

    if source.len() > limits.max_source_bytes {
        diagnostics.push(Diagnostic::error(
            Code::SourceTooLarge,
            format!(
                "The script has {} bytes and the limit is {} bytes ({} KB). Move long texts out of the instructions or split the flow in two.",
                source.len(),
                limits.max_source_bytes,
                limits.max_source_bytes / 1024
            ),
            1,
            1,
        ));
        return (
            Compiled {
                ir: None,
                diagnostics,
            },
            Vec::new(),
        );
    }

    let module = match parse_ast(source, "flow.star") {
        Ok(module) => module,
        Err(error) => {
            diagnostics.push(parse_diagnostic(&error));
            return (
                Compiled {
                    ir: None,
                    diagnostics,
                },
                Vec::new(),
            );
        }
    };

    let (ir, mut form_diagnostics, anchors) = form::compile(source, &module);
    diagnostics.append(&mut form_diagnostics);

    let ir = match ir {
        Some(ir)
            if ir.steps.len() + ir.decisions.len() + ir.components.len() + ir.ends.len()
                > limits.max_nodes =>
        {
            let nodes = ir.steps.len() + ir.decisions.len() + ir.components.len() + ir.ends.len();
            diagnostics.push(Diagnostic::error(
                Code::NodeLimit,
                format!(
                    "The flow has {nodes} nodes and the limit is {}. Merge similar steps or split the flow.",
                    limits.max_nodes
                ),
                1,
                1,
            ));
            None
        }
        other => other,
    };

    if ir.is_some()
        && let Err(error) = load_module(source, "flow.star", &limits.starlark())
    {
        diagnostics.push(load_diagnostic(&error));
        return (
            Compiled {
                ir: None,
                diagnostics,
            },
            anchors,
        );
    }

    (Compiled { ir, diagnostics }, anchors)
}

pub fn load(stored_ir: &Ir, source: &str, limits: &Limits) -> Result<Ir, LoadFailure> {
    let compiled = compile(source, limits);
    let Some(recompiled) = compiled.ir else {
        return Err(LoadFailure::Form(compiled.diagnostics));
    };
    if recompiled == *stored_ir {
        return Ok(recompiled);
    }
    Err(LoadFailure::Divergent {
        flow: stored_ir.flow.id.clone(),
        reason: differences(stored_ir, &recompiled),
    })
}

fn differences(stored: &Ir, recompiled: &Ir) -> String {
    let mut parts: Vec<&str> = Vec::new();
    if stored.schema_version != recompiled.schema_version {
        parts.push("the schema version");
    }
    if stored.flow != recompiled.flow {
        parts.push("the flow header");
    }
    if stored.trigger != recompiled.trigger {
        parts.push("the trigger");
    }
    if stored.start != recompiled.start {
        parts.push("the start step");
    }
    if stored.steps != recompiled.steps {
        parts.push("the steps");
    }
    if stored.decisions != recompiled.decisions {
        parts.push("the decisions");
    }
    if stored.components != recompiled.components {
        parts.push("the components");
    }
    if stored.ends != recompiled.ends {
        parts.push("the ends");
    }
    if stored.defs != recompiled.defs {
        parts.push("the rule functions");
    }
    if parts.is_empty() {
        return "the stored structure differs from the recompilation of the text".to_owned();
    }
    format!(
        "the stored structure differs from the recompilation of the text in {}",
        parts.join(", ")
    )
}

fn parse_diagnostic(error: &starlark::Error) -> Diagnostic {
    let (line, column) = error_position(error);
    let text = error.to_string();
    let lowercase = text.to_lowercase();
    let (code, message) = if lowercase.contains("not allowed in this dialect")
        || lowercase.contains("reserved keyword")
        || lowercase.contains("cannot be used outside")
        || lowercase.contains("must only occur at the top")
        || lowercase.contains("not supported")
    {
        let what = if lowercase.contains("load") {
            "`load`"
        } else if lowercase.contains("lambda") {
            "`lambda`"
        } else if lowercase.contains("f-string") || lowercase.contains("f_string") {
            "f-string"
        } else if lowercase.contains("for") {
            "`for`"
        } else if lowercase.contains("if") {
            "`if`"
        } else if lowercase.contains("while") {
            "`while`"
        } else if lowercase.contains("class") {
            "`class`"
        } else if lowercase.contains("try") {
            "`try`"
        } else {
            "this construct"
        };
        (
            Code::Dialect,
            format!(
                "{what} is not part of the flow language. A flow describes steps, fields, actions and rules; free calculation only inside `def {}(data)`.",
                "my_rule"
            ),
        )
    } else {
        let summary = text.lines().next().unwrap_or(&text).trim().to_owned();
        (
            Code::Syntax,
            format!("Syntax error in the script: {summary}"),
        )
    };
    Diagnostic::error(code, message, line, column)
}

fn load_diagnostic(error: &starlark::Error) -> Diagnostic {
    let (line, column) = error_position(error);
    let text = error.to_string();
    let lowercase = text.to_lowercase();
    if lowercase.contains("tick")
        || lowercase.contains("heap")
        || lowercase.contains("callstack")
        || lowercase.contains("cancelled")
        || lowercase.contains("stack overflow")
        || lowercase.contains("recursion")
    {
        return Diagnostic::error(
            Code::LoadLimit,
            "The script ran too much while loading (ticks, memory, depth or the 1 s deadline). The top of the file must hold only declarations; check whether a `def` has a long loop.",
            line,
            column,
        );
    }
    if lowercase.contains("not found") {
        return Diagnostic::error(
            Code::UnknownName,
            format!("The script uses a name that does not exist in the flow language: {text}"),
            line,
            column,
        );
    }
    let summary = text.lines().next().unwrap_or(&text).trim().to_owned();
    Diagnostic::error(
        Code::Syntax,
        format!("The script did not load: {summary}"),
        line,
        column,
    )
}

fn error_position(error: &starlark::Error) -> (u32, u32) {
    match error.span() {
        Some(span) => {
            let resolved = span.resolve_span();
            (
                resolved.begin.line as u32 + 1,
                resolved.begin.column as u32 + 1,
            )
        }
        None => (1, 1),
    }
}
