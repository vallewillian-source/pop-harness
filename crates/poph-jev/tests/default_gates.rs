use poph_jev::GateOverrides;
use poph_types::JevGates;

fn effective_gates(text: &str) -> JevGates {
    GateOverrides::from_json(text)
        .expect("the override is read")
        .with_base(JevGates::default_value())
}

#[test]
fn agent_without_override_inherits_default() {
    assert!(GateOverrides::from_json("{}").is_none());
    assert!(JevGates::default_value().g3);
    assert!(JevGates::default_value().g5);
    assert!(JevGates::default_value().g8);
}

#[test]
fn agent_can_disable_g3_or_g5_without_touching_the_other() {
    let g3_off = effective_gates(r#"{"g3": false}"#);
    assert!(!g3_off.g3, "g3 false in the agent turns G3 off");
    assert!(g3_off.g5, "G5 stays at the default");

    let g5_off = effective_gates(r#"{"gates": {"g5": false}}"#);
    assert!(!g5_off.g5, "g5 false in the nested format turns G5 off");
    assert!(g5_off.g3, "G3 stays at the default");
}

#[test]
fn agent_can_disable_g8_without_touching_g3_or_g5() {
    let g8_off = effective_gates(r#"{"g8": false}"#);
    assert!(!g8_off.g8, "g8 false in the agent turns G8 off");
    assert!(g8_off.g3 && g8_off.g5, "G3 and G5 stay at the default");
    let g8_off_nested = effective_gates(r#"{"gates": {"g8": false}}"#);
    assert!(
        !g8_off_nested.g8,
        "g8 false in the nested format turns G8 off"
    );
}

#[test]
fn active_false_disables_all_agent_gates() {
    assert_eq!(effective_gates(r#"{"active": false}"#), JevGates::default());
}

#[test]
fn other_gate_override_keeps_defaults() {
    let only_g1 = effective_gates(r#"{"g1": true}"#);
    assert!(only_g1.g1);
    assert!(
        only_g1.g3 && only_g1.g5 && only_g1.g8,
        "G3, G5 and G8 stay at the default"
    );
    assert!(!only_g1.g4 && !only_g1.g6 && !only_g1.g7);
}

#[test]
fn stored_g2_override_is_ignored_without_error() {
    assert!(GateOverrides::from_json(r#"{"g2": true}"#).is_none());
    assert!(GateOverrides::from_json(r#"{"gates": {"g2": false}}"#).is_none());
    assert_eq!(
        effective_gates(r#"{"g1": true, "gates": {"g2": true}}"#),
        effective_gates(r#"{"g1": true}"#)
    );
}

#[test]
fn agent_can_disable_g9_without_touching_the_others() {
    let g9_off = effective_gates(r#"{"g9": false}"#);
    assert!(!g9_off.g9, "g9 false in the agent turns G9 off");
    assert!(
        g9_off.g3 && g9_off.g5 && g9_off.g8,
        "G3, G5 and G8 stay at the default"
    );
    let g9_off_nested = effective_gates(r#"{"gates": {"g9": false}}"#);
    assert!(
        !g9_off_nested.g9,
        "g9 false in the nested format turns G9 off"
    );
    assert!(
        effective_gates(r#"{"g1": true}"#).g9,
        "an override of another gate does not turn G9 off the default"
    );
}
