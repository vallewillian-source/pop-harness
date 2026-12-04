use poph_flows::{Code, Limits, RuleLimits, Severity, compile, format_with};
use poph_types::config::FlowsConfig;

const EXAMPLE: &str = include_str!("../../../tests/flows/examples/schedule_visit.star");

fn script_size(size: usize) -> String {
    let base = format!("{EXAMPLE}\n# ");
    let missing = size.saturating_sub(base.len() + 1);
    format!("{base}{}\n", "x".repeat(missing))
}

fn nodes_of_example() -> usize {
    let ir = compile(EXAMPLE, &Limits::default())
        .ir
        .expect("the example compiles with the defaults");
    ir.steps.len() + ir.decisions.len() + ir.ends.len()
}

fn errors_with_code(source: &str, limits: &Limits, code: Code) -> bool {
    compile(source, limits)
        .diagnostics
        .iter()
        .any(|d| d.code == code && d.severity == Severity::Error)
}

#[test]
fn compiler_defaults_follow_default_configuration() {
    let default = FlowsConfig::default();
    let limits = Limits::default();
    assert_eq!(
        limits.max_source_bytes as u64, default.max_source_bytes,
        "script size: compiler and configuration defaults"
    );
    assert_eq!(
        limits.max_nodes as u32, default.max_nodes,
        "nodes per flow: compiler and configuration defaults"
    );
    let rule = RuleLimits::default();
    assert_eq!(rule.max_ticks, default.max_rule_ticks);
    assert_eq!(rule.max_heap_bytes as u64, default.max_rule_heap);
}

#[test]
fn from_config_maps_each_compiler_field() {
    let cfg = FlowsConfig {
        max_source_bytes: 40_960,
        max_nodes: 17,
        ..FlowsConfig::default()
    };
    let limits = Limits::from_config(&cfg);
    assert_eq!(limits.max_source_bytes, 40_960);
    assert_eq!(limits.max_nodes, 17);
    let default = Limits::default();
    assert_eq!(limits.max_ticks, default.max_ticks);
    assert_eq!(limits.max_heap_bytes, default.max_heap_bytes);
    assert_eq!(limits.max_callstack, default.max_callstack);
    assert_eq!(limits.load_deadline, default.load_deadline);
}

#[test]
fn from_config_maps_rule_limits() {
    let cfg = FlowsConfig {
        max_rule_ticks: 2_500,
        max_rule_heap: 262_144,
        ..FlowsConfig::default()
    };
    let rule = RuleLimits::from_config(&cfg);
    assert_eq!(rule.max_ticks, 2_500);
    assert_eq!(rule.max_heap_bytes, 262_144);
    let default = RuleLimits::default();
    assert_eq!(rule.max_callstack, default.max_callstack);
    assert_eq!(rule.deadline, default.deadline);
}

#[test]
fn script_of_40_kib_passes_when_configuration_raises_cap_to_64_kib() {
    let source = script_size(40 * 1024);
    assert!(source.len() > 32 * 1024 && source.len() < 64 * 1024);
    let cfg = FlowsConfig {
        max_source_bytes: 65_536,
        ..FlowsConfig::default()
    };
    let limits = Limits::from_config(&cfg);
    assert!(
        compile(&source, &limits).ir.is_some(),
        "40 KiB under the 64 KiB ceiling has to compile"
    );
}

#[test]
fn script_of_40_kib_refused_with_default() {
    let source = script_size(40 * 1024);
    let limits = Limits::from_config(&FlowsConfig::default());
    assert!(errors_with_code(&source, &limits, Code::SourceTooLarge));
}

#[test]
fn script_of_40_kib_refused_with_cap_of_32_kib() {
    let source = script_size(40 * 1024);
    let cfg = FlowsConfig {
        max_source_bytes: 32_768,
        ..FlowsConfig::default()
    };
    let limits = Limits::from_config(&cfg);
    assert!(
        errors_with_code(&source, &limits, Code::SourceTooLarge),
        "40 KiB under the 32 KiB ceiling has to fail with FLX02"
    );
    assert!(compile(&source, &limits).ir.is_none());
}

#[test]
fn node_cap_from_configuration_refuses_what_exceeds_it() {
    let nodes = nodes_of_example();
    let squeeze = Limits::from_config(&FlowsConfig {
        max_nodes: u32::try_from(nodes - 1).unwrap(),
        ..FlowsConfig::default()
    });
    assert!(
        errors_with_code(EXAMPLE, &squeeze, Code::NodeLimit),
        "one node over the ceiling has to fail with FLX27"
    );
    let limit = Limits::from_config(&FlowsConfig {
        max_nodes: u32::try_from(nodes).unwrap(),
        ..FlowsConfig::default()
    });
    assert!(
        compile(EXAMPLE, &limit).ir.is_some(),
        "at the exact limit the flow compiles"
    );
}

#[test]
fn format_with_uses_same_cap_as_compiler() {
    let source = script_size(40 * 1024);
    let cfg = FlowsConfig {
        max_source_bytes: 32_768,
        ..FlowsConfig::default()
    };
    assert!(format_with(&source, &Limits::from_config(&cfg)).is_err());
    let raised = FlowsConfig {
        max_source_bytes: 65_536,
        ..FlowsConfig::default()
    };
    assert!(format_with(&source, &Limits::from_config(&raised)).is_ok());
}
