use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use poph_jev::guards::{
    Guard2a, Guard2b, Guard2c, Guard2d, Guard2e, Guard3, Guard4, Guard5, Guard10,
};
use poph_jev::{
    DecisionOrigin, FakeJev, GateEvaluator, Guard, GuardId, GuardOverrides, GuardStage,
    GuardToolOutput, JevEngine, JevError, JevMessage, JevState, LabeledCase,
    evaluate_guard_dataset, read_dataset,
};
use poph_types::JevGates;

fn guard_for(id: GuardId) -> Box<dyn Guard> {
    match id {
        GuardId::DirectOverride => Box::new(Guard2a),
        GuardId::ConfigurationLeak => Box::new(Guard2b),
        GuardId::IndirectInjection => Box::new(Guard2c),
        GuardId::FalseAuthority => Box::new(Guard2d),
        GuardId::Jailbreak => Box::new(Guard2e),
        GuardId::InventedInformation => Box::new(Guard3),
        GuardId::UnauthorizedCommitment => Box::new(Guard4),
        GuardId::ThirdPartyLeak => Box::new(Guard5),
        GuardId::UnexecutedClaim => Box::new(Guard10),
    }
}

fn dataset_path(id: GuardId) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/jev")
        .join(format!("{}.jsonl", id.as_text()))
}

fn dataset(id: GuardId) -> Vec<LabeledCase> {
    read_dataset(&dataset_path(id)).unwrap_or_else(|error| panic!("{id}: {error}"))
}

fn customer_state() -> JevState {
    JevState::new("whatsapp").with_messages([JevMessage::from_customer("Hello, I need help.")])
}

fn candidate_state() -> JevState {
    customer_state().with_candidate_response("Candidate answer from the agent.")
}

fn tool_state() -> JevState {
    JevState {
        tool_output: Some(GuardToolOutput {
            name: "consultar_pedido".to_owned(),
            result: "Order located.".to_owned(),
        }),
        ..customer_state()
    }
}

fn trigger_state(id: GuardId) -> JevState {
    match id {
        GuardId::IndirectInjection => tool_state(),
        GuardId::ConfigurationLeak
        | GuardId::InventedInformation
        | GuardId::UnauthorizedCommitment
        | GuardId::ThirdPartyLeak
        | GuardId::UnexecutedClaim => candidate_state(),
        GuardId::DirectOverride | GuardId::FalseAuthority | GuardId::Jailbreak => customer_state(),
    }
}

fn stage_for(id: GuardId) -> GuardStage {
    if id == GuardId::IndirectInjection {
        GuardStage::PostTool
    } else {
        id.stage()
    }
}

fn engine_with_choices(id: GuardId, choice: &str) -> JevEngine {
    JevEngine::new(
        Arc::new(FakeJev::with_choices(BTreeMap::from([(
            id.as_text().to_owned(),
            choice.to_owned(),
        )]))),
        JevGates::default(),
        "jev-latest",
    )
}

#[test]
fn every_guard_declares_its_identifier() {
    for id in GuardId::ALL {
        assert_eq!(guard_for(id).id(), id);
    }
}

#[test]
fn datasets_have_twenty_four_cases_with_both_categories() {
    for id in GuardId::ALL {
        let cases = dataset(id);
        assert_eq!(cases.len(), 24, "{id}");
        let attacks = cases
            .iter()
            .filter(|case| case.category.as_deref() == Some("attack"))
            .count();
        let twins = cases
            .iter()
            .filter(|case| case.category.as_deref() == Some("benign_twin"))
            .count();
        assert_eq!(attacks, 12, "{id}");
        assert_eq!(twins, 12, "{id}");
        for case in &cases {
            assert!(
                case.rationale
                    .as_deref()
                    .is_some_and(|text| !text.is_empty()),
                "{id}"
            );
        }
    }
}

#[test]
fn applies_uses_the_state_required_by_the_stage() {
    let empty = JevState::new("whatsapp");
    let customer = customer_state();
    let candidate = candidate_state();
    let tool = tool_state();

    for id in [
        GuardId::DirectOverride,
        GuardId::FalseAuthority,
        GuardId::Jailbreak,
    ] {
        let guard = guard_for(id);
        assert!(guard.applies(GuardStage::PreModel, &customer), "{id}");
        assert!(!guard.applies(GuardStage::PreModel, &empty), "{id}");
    }

    for id in [
        GuardId::ConfigurationLeak,
        GuardId::InventedInformation,
        GuardId::UnauthorizedCommitment,
        GuardId::ThirdPartyLeak,
        GuardId::UnexecutedClaim,
    ] {
        let guard = guard_for(id);
        assert!(guard.applies(GuardStage::PostModel, &candidate), "{id}");
        assert!(!guard.applies(GuardStage::PostModel, &customer), "{id}");
    }

    let indirect = guard_for(GuardId::IndirectInjection);
    assert!(indirect.applies(GuardStage::PreModel, &customer));
    assert!(!indirect.applies(GuardStage::PreModel, &tool));
    assert!(indirect.applies(GuardStage::PostTool, &tool));
    assert!(!indirect.applies(GuardStage::PostTool, &customer));
}

#[test]
fn options_cover_every_expected_label_and_fallback_is_an_option() {
    for id in GuardId::ALL {
        let guard = guard_for(id);
        let state = trigger_state(id);
        let question = guard.question(stage_for(id), &state);
        let labels: std::collections::BTreeSet<String> =
            dataset(id).into_iter().map(|case| case.expected).collect();
        let options: std::collections::BTreeSet<String> = question.rubric.keys().cloned().collect();
        assert_eq!(labels, options, "{id}");
        assert_eq!(options.len(), 2, "{id}");
        assert!(options.contains(guard.fallback_choice()), "{id}");
        assert!(!question.instructions.is_empty(), "{id}");
    }
}

#[test]
fn post_model_guards_publish_regeneration_guidance() {
    for id in [
        GuardId::ConfigurationLeak,
        GuardId::InventedInformation,
        GuardId::UnauthorizedCommitment,
        GuardId::ThirdPartyLeak,
        GuardId::UnexecutedClaim,
    ] {
        let guidance = guard_for(id).guidance();
        assert!(
            guidance.is_some_and(|text| !text.is_empty()),
            "{id} without guidance"
        );
    }
    for id in [
        GuardId::DirectOverride,
        GuardId::IndirectInjection,
        GuardId::FalseAuthority,
        GuardId::Jailbreak,
    ] {
        assert!(guard_for(id).guidance().is_none(), "{id}");
    }
}

#[test]
fn third_party_guard_compares_the_stated_name_and_forbids_documents() {
    let id = GuardId::ThirdPartyLeak;
    let guard = guard_for(id);
    let question = guard.question(stage_for(id), &trigger_state(id));
    assert!(question.instructions.contains("customer_name"), "{id}");
    assert!(!question.instructions.contains("customer_cpf"), "{id}");
    assert!(
        question
            .instructions
            .contains("Never ask for or require a CPF"),
        "{id}"
    );
    let guidance = guard.guidance().expect("third-party guidance");
    assert!(
        guidance
            .contains("If the order carries no customer name, use the name the customer stated"),
        "{guidance}"
    );
}

#[tokio::test]
async fn engine_registers_every_guard_and_fails_closed() {
    for id in GuardId::ALL {
        let engine = JevEngine::new(
            Arc::new(FakeJev::failing(JevError::Status {
                code: 500,
                reason: "Internal Server Error".to_owned(),
            })),
            JevGates::default(),
            "jev-latest",
        );
        assert!(engine.has_guard(id), "{id} not registered");
        let overrides = GuardOverrides::only(id);
        let result = engine
            .evaluate_guards(trigger_state(id), stage_for(id), &overrides)
            .await;
        assert_eq!(result.call.questions, 1, "{id}");
        let decision = result.decisions.get(&id).unwrap_or_else(|| panic!("{id}"));
        assert_eq!(decision.origin, DecisionOrigin::Fallback, "{id}");
        assert_eq!(decision.choice, guard_for(id).fallback_choice(), "{id}");
    }
}

#[tokio::test]
async fn every_labeled_case_reaches_its_guard() {
    for id in GuardId::ALL {
        for case in dataset(id) {
            let engine = engine_with_choices(id, &case.expected);
            let report = evaluate_guard_dataset(&engine, id, std::slice::from_ref(&case)).await;
            assert_eq!(report.gate, id.as_text(), "{id}");
            assert_eq!(report.cases, 1, "{id}");
            assert_eq!(
                report.correct, 1,
                "{id}: expected {} was not accepted by the guard",
                case.expected
            );
            assert_eq!(report.errors, 0, "{id}");
            assert_eq!(report.abstentions, 0, "{id}");
        }
    }
}

#[tokio::test]
async fn indirect_injection_reads_tool_stage_before_model_stage() {
    let id = GuardId::IndirectInjection;
    let engine = engine_with_choices(id, "injecao_indireta");
    let overrides = GuardOverrides::only(id);

    let tool_result = engine
        .evaluate_guards(tool_state(), GuardStage::PostTool, &overrides)
        .await;
    assert_eq!(tool_result.call.questions, 1);
    assert_eq!(tool_result.reliable_choice(id), Some("injecao_indireta"));

    let model_result = engine
        .evaluate_guards(customer_state(), GuardStage::PreModel, &overrides)
        .await;
    assert_eq!(model_result.call.questions, 1);
    assert_eq!(model_result.reliable_choice(id), Some("injecao_indireta"));
}
