use std::time::{Duration, Instant};

use starlark::environment::{FrozenModule, Globals, GlobalsBuilder, LibraryExtension, Module};
use starlark::eval::Evaluator;
use starlark::syntax::{AstModule, Dialect, DialectTypes};
use starlark::values::Value;
use starlark::values::none::NoneType;
use starlark::values::tuple::UnpackTuple;

pub const DECLARATIONS: &[&str] = &["flow", "step", "decision", "send_document"];

pub const VALUES: &[&str] = &[
    "trigger",
    "field",
    "action",
    "end",
    "function",
    "document_value",
];

pub const EFFECTS: &[&str] = &[
    "message_to_customer",
    "notify_whatsapp",
    "forward",
    "sync_calendar",
];

pub const COMBINATORS: &[&str] = &[
    "equal",
    "different",
    "greater",
    "less",
    "contains",
    "empty",
    "all_of",
    "any_of",
    "not_",
];

pub const CONSTANTS: &[&str] = &["True", "False", "None"];

pub const PURE_FUNCTIONS: &[&str] = &[
    "abs",
    "all",
    "any",
    "bool",
    "dict",
    "enumerate",
    "float",
    "int",
    "len",
    "list",
    "max",
    "min",
    "range",
    "reversed",
    "sorted",
    "str",
    "tuple",
    "zip",
];

pub fn allowed_names() -> Vec<&'static str> {
    let mut names = Vec::new();
    names.extend_from_slice(DECLARATIONS);
    names.extend_from_slice(VALUES);
    names.extend_from_slice(EFFECTS);
    names.extend_from_slice(COMBINATORS);
    names.extend_from_slice(CONSTANTS);
    names.extend_from_slice(PURE_FUNCTIONS);
    names
}

pub fn is_allowed_name(name: &str) -> bool {
    DECLARATIONS.contains(&name)
        || VALUES.contains(&name)
        || EFFECTS.contains(&name)
        || COMBINATORS.contains(&name)
        || CONSTANTS.contains(&name)
        || PURE_FUNCTIONS.contains(&name)
}

pub fn dialect() -> Dialect {
    Dialect {
        enable_def: true,
        enable_lambda: false,
        enable_load: false,
        enable_keyword_only_arguments: true,
        enable_positional_only_arguments: false,
        enable_types: DialectTypes::Disable,
        enable_load_reexport: false,
        enable_top_level_stmt: false,
        enable_f_strings: false,
        _non_exhaustive: (),
    }
}

#[starlark::starlark_module]
fn declarations(builder: &mut GlobalsBuilder) {
    fn flow<'v>(#[starlark(kwargs)] _kwargs: Value<'v>) -> starlark::Result<NoneType> {
        Ok(NoneType)
    }

    fn step<'v>(#[starlark(kwargs)] _kwargs: Value<'v>) -> starlark::Result<NoneType> {
        Ok(NoneType)
    }

    fn decision<'v>(#[starlark(kwargs)] _kwargs: Value<'v>) -> starlark::Result<NoneType> {
        Ok(NoneType)
    }

    fn send_document<'v>(#[starlark(kwargs)] _kwargs: Value<'v>) -> starlark::Result<NoneType> {
        Ok(NoneType)
    }

    fn trigger<'v>(#[starlark(kwargs)] _kwargs: Value<'v>) -> starlark::Result<NoneType> {
        Ok(NoneType)
    }

    fn field<'v>(
        _id: &str,
        _label: &str,
        #[starlark(kwargs)] _kwargs: Value<'v>,
    ) -> starlark::Result<NoneType> {
        Ok(NoneType)
    }

    fn action<'v>(
        _id: &str,
        _label: &str,
        #[starlark(kwargs)] _kwargs: Value<'v>,
    ) -> starlark::Result<NoneType> {
        Ok(NoneType)
    }

    fn end<'v>(_id: &str, #[starlark(kwargs)] _kwargs: Value<'v>) -> starlark::Result<NoneType> {
        Ok(NoneType)
    }

    fn function(_name: &str) -> starlark::Result<NoneType> {
        Ok(NoneType)
    }

    fn document_value<'v>(
        _field: &str,
        #[starlark(kwargs)] _kwargs: Value<'v>,
    ) -> starlark::Result<NoneType> {
        Ok(NoneType)
    }

    fn message_to_customer(_text: &str) -> starlark::Result<NoneType> {
        Ok(NoneType)
    }

    fn notify_whatsapp<'v>(#[starlark(kwargs)] _kwargs: Value<'v>) -> starlark::Result<NoneType> {
        Ok(NoneType)
    }

    fn forward(_department: &str) -> starlark::Result<NoneType> {
        Ok(NoneType)
    }

    fn sync_calendar<'v>(
        _operation: &str,
        #[starlark(kwargs)] _kwargs: Value<'v>,
    ) -> starlark::Result<NoneType> {
        Ok(NoneType)
    }

    fn equal(_field: &str, _value: &str) -> starlark::Result<NoneType> {
        Ok(NoneType)
    }

    fn different(_field: &str, _value: &str) -> starlark::Result<NoneType> {
        Ok(NoneType)
    }

    fn greater(_field: &str, _value: &str) -> starlark::Result<NoneType> {
        Ok(NoneType)
    }

    fn less(_field: &str, _value: &str) -> starlark::Result<NoneType> {
        Ok(NoneType)
    }

    fn contains(_field: &str, _value: &str) -> starlark::Result<NoneType> {
        Ok(NoneType)
    }

    fn empty(_field: &str) -> starlark::Result<NoneType> {
        Ok(NoneType)
    }

    fn all_of<'v>(#[starlark(args)] _args: UnpackTuple<Value<'v>>) -> starlark::Result<NoneType> {
        Ok(NoneType)
    }

    fn any_of<'v>(#[starlark(args)] _args: UnpackTuple<Value<'v>>) -> starlark::Result<NoneType> {
        Ok(NoneType)
    }

    fn not_<'v>(_a: Value<'v>) -> starlark::Result<NoneType> {
        Ok(NoneType)
    }
}

pub fn environment() -> Globals {
    GlobalsBuilder::extended_by(&[LibraryExtension::StructType])
        .with(declarations)
        .build()
}

pub struct Deadlines {
    pub until: Instant,
}

pub fn parse_ast(source: &str, name: &str) -> Result<AstModule, starlark::Error> {
    AstModule::parse(name, source.to_owned(), &dialect())
}

pub struct StarlarkLimits {
    pub max_ticks: u64,
    pub max_heap_bytes: usize,
    pub max_callstack: usize,
    pub deadline: Duration,
}

pub fn load_module(
    source: &str,
    name: &str,
    limits: &StarlarkLimits,
) -> Result<FrozenModule, starlark::Error> {
    let ast = parse_ast(source, name)?;
    let environment = environment();
    let deadline = Instant::now() + limits.deadline;
    let (max_ticks, max_heap, max_callstack) = (
        limits.max_ticks,
        limits.max_heap_bytes,
        limits.max_callstack,
    );
    Module::with_temp_heap(|module| {
        let mut eval = Evaluator::new(&module);
        eval.set_max_tick_count(max_ticks)
            .map_err(starlark::Error::new_other)?;
        eval.set_max_heap_size(max_heap)
            .map_err(starlark::Error::new_other)?;
        eval.set_max_callstack_size(max_callstack)
            .map_err(starlark::Error::new_other)?;
        eval.set_check_cancelled(Box::new(move || Instant::now() > deadline));
        eval.eval_module(ast, &environment)?;
        drop(eval);
        module.freeze().map_err(starlark::Error::new_other)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closed_list_is_exactly_the_document_one() {
        let expected = [
            "flow",
            "step",
            "decision",
            "send_document",
            "trigger",
            "field",
            "action",
            "end",
            "function",
            "document_value",
            "message_to_customer",
            "notify_whatsapp",
            "forward",
            "sync_calendar",
            "equal",
            "different",
            "greater",
            "less",
            "contains",
            "empty",
            "all_of",
            "any_of",
            "not_",
            "True",
            "False",
            "None",
            "abs",
            "all",
            "any",
            "bool",
            "dict",
            "enumerate",
            "float",
            "int",
            "len",
            "list",
            "max",
            "min",
            "range",
            "reversed",
            "sorted",
            "str",
            "tuple",
            "zip",
        ];
        assert_eq!(allowed_names(), expected.to_vec());
        assert_eq!(allowed_names().len(), 44);
        for name in [
            "time", "open", "random", "os", "socket", "print", "load", "eval", "fail",
        ] {
            assert!(!is_allowed_name(name), "{name} cannot exist in the dialect");
        }
    }

    #[test]
    fn dialect_refuses_what_the_parser_already_refuses() {
        for source in [
            "load(\"x.star\", \"y\")\n",
            "for x in [1]:\n    pass\n",
            "if x == 1:\n    pass\n",
            "f = lambda: 1\n",
            "s = f\"{1}\"\n",
            "def gira(data):\n    while True: pass\n",
        ] {
            assert!(
                parse_ast(source, "t.star").is_err(),
                "o dialeto tinha de recusar: {source:?}"
            );
        }
        assert!(parse_ast("x = 1\n", "t.star").is_ok());
    }
}
