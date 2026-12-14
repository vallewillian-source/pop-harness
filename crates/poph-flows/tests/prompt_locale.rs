use poph_flows::engine::{State, start};
use poph_flows::ir::{Destination, Ir};
use poph_flows::locales::FlowsText;
use poph_flows::prompt::{BLOCK_CAP, render_block_with_locale};
use poph_types::{ExecutionStatus, PromptLocale};
use serde_json::Value as Json;

const CASES: &[(&str, PromptLocale)] = &[
    ("en", PromptLocale::En),
    ("pt-BR", PromptLocale::PtBr),
    ("es", PromptLocale::Es),
];

struct Case {
    ir: Ir,
    data: Json,
}

fn fixture(name: &str) -> String {
    let path = format!(
        "{}/tests/fixtures/locales/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"))
}

fn case(locale_file: &str) -> Case {
    let text = fixture(&format!("flow_{locale_file}.json"));
    let value: Json = serde_json::from_str(&text).expect("the fixture is JSON");
    let ir = Ir::from_json(&text).expect("the fixture is a valid IR");
    let data = value.get("state").cloned().unwrap_or(Json::Null);
    Case { ir, data }
}

fn state_at_start(case: &Case) -> State {
    let mut state = start(&case.ir).expect("the flow starts");
    state.current_node = Destination::Step {
        id: case.ir.start.clone(),
    };
    if let Json::Object(map) = &case.data {
        state.data = map.clone();
    }
    state
}

fn state_at_decision(case: &Case) -> State {
    let mut state = state_at_start(case);
    let id = case
        .ir
        .decisions
        .first()
        .expect("the fixture has a decision")
        .id
        .clone();
    state.current_node = Destination::Decision { id };
    state
}

fn state_at_end(case: &Case) -> State {
    let mut state = state_at_start(case);
    let end = case.ir.ends.last().expect("the fixture has an end");
    state.current_node = Destination::End {
        id: end.id.clone(),
        result: end.result.clone(),
        ends_service: end.ends_service,
    };
    state
}

fn state_inactive(case: &Case) -> State {
    let mut state = state_at_start(case);
    state.status = ExecutionStatus::Completed;
    state
}

fn write_golden(name: &str, text: &str) {
    use std::io::Write as _;
    let path = format!(
        "{}/tests/fixtures/locales/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    let mut file = std::fs::File::create(&path).expect("creates the golden");
    file.write_all(text.as_bytes()).expect("writes the golden");
}

fn compare(case: &Case, state: State, locale: PromptLocale, name: &str) {
    let actual = render_block_with_locale(&case.ir, &state, locale);
    if std::env::var_os("POPH_BLESS").is_some() {
        write_golden(name, &actual);
        return;
    }
    assert_eq!(actual, fixture(name), "{name}");
}

#[test]
fn active_step_block_matches_the_golden_in_every_language() {
    for (file, locale) in CASES {
        let case = case(file);
        let state = state_at_start(&case);
        compare(&case, state, *locale, &format!("step_{file}.txt"));
    }
}

#[test]
fn inactive_execution_block_matches_the_golden_in_every_language() {
    for (file, locale) in CASES {
        let case = case(file);
        let state = state_inactive(&case);
        compare(&case, state, *locale, &format!("inactive_{file}.txt"));
    }
}

#[test]
fn decision_state_block_matches_the_golden_in_every_language() {
    for (file, locale) in CASES {
        let case = case(file);
        let state = state_at_decision(&case);
        compare(&case, state, *locale, &format!("decision_{file}.txt"));
    }
}

#[test]
fn end_state_block_matches_the_golden_in_every_language() {
    for (file, locale) in CASES {
        let case = case(file);
        let state = state_at_end(&case);
        compare(&case, state, *locale, &format!("end_{file}.txt"));
    }
}

#[test]
fn step_and_data_notice_use_the_fixed_localized_terms() {
    let case = case("pt-BR");
    let state = state_at_start(&case);
    let text = render_block_with_locale(&case.ir, &state, PromptLocale::PtBr);
    let catalogue = FlowsText::of(PromptLocale::PtBr);
    assert!(
        text.contains(
            catalogue
                .current_step
                .split_once(" {}")
                .expect("template")
                .0
        )
    );
    assert!(text.contains(catalogue.actions_header));
    assert!(text.contains(catalogue.data_notice));
    assert!(!text.contains(FlowsText::of(PromptLocale::En).actions_header));
    assert!(!text.contains(FlowsText::of(PromptLocale::En).data_notice));
}

#[test]
fn large_flow_is_truncated_at_the_cap_in_portuguese() {
    let case = case("large_pt-BR");
    let state = state_at_start(&case);
    let text = render_block_with_locale(&case.ir, &state, PromptLocale::PtBr);
    assert!(text.chars().count() <= BLOCK_CAP);
    assert!(text.chars().count() > BLOCK_CAP - 500);
    assert!(text.ends_with('…'));
    assert!(text.contains(&case.ir.steps[0].id));
    let map_lines = text.lines().filter(|line| line.starts_with("- ")).count();
    assert!(map_lines > 0);
    assert!(map_lines < case.ir.steps.len());
}

#[test]
fn every_language_renders_the_same_number_of_blocks() {
    let sizes: Vec<usize> = CASES
        .iter()
        .map(|(file, locale)| {
            let case = case(file);
            let state = state_at_start(&case);
            render_block_with_locale(&case.ir, &state, *locale)
                .lines()
                .count()
        })
        .collect();
    assert_eq!(sizes.len(), 3);
    assert!(sizes.iter().all(|size| *size > 0));
    assert!(sizes.windows(2).all(|pair| pair[0] == pair[1]));
}
