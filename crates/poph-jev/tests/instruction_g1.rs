use std::path::Path;

use poph_jev::{G1, G1_CONTINUE, G1_TRANSFER, Gate, JevMessage, JevState, Question};

const PRODUCTION_INSTRUCTIONS: &str = "Judge whether the customer's LAST message, read in the context of the previous messages and \
    of the situacoes_de_handoff configured by the company, requires a human agent NOW. Note: the \
    customer mentioning 'agent', 'person' or 'human' asks for a transfer. The assistant having \
    answered well is NOT a reason to transfer. Dissatisfaction, a complaint, a repeated request \
    left unanswered, a topic outside the configured scope and urgency ask for a transfer when the \
    company's situations cover the case. With no situations configured, apply the default policy \
    described in the criteria.";

const PRODUCTION_TRANSFER_RUBRIC: &str = "The conversation needs a human agent now: the customer explicitly asked for a person; \
    or the situation matches one of the company's `situacoes_de_handoff`; or there is \
    evident dissatisfaction/complaint/urgency, or the customer's repeated request remains \
    unsolved by the assistant. When in doubt between 'the assistant can still solve it' and 'it needs a \
    human', prefer to continue.";

const PRODUCTION_CONTINUE_RUBRIC: &str = "The assistant can and should keep helping: a question covered by the scope, data collection \
    in progress, flow continuation, farewell, social messages. A casual mention of the word \
    'human' without a request for a transfer also continues.";

const HEALTH_RISK_ADDITION: &str = "A transfer is also required, when the situation is among the company's `situacoes_de_handoff`, \
    by a health risk — including a venomous animal present at the location, even without a sting \
    (scorpion, snake, spider, wasps) — and by ingestion of or contact with a product. ";

const BILLING_ADDITION: &str = "A billing error, such as a double charge or an undue charge, also asks for a \
    transfer. ";

const PRICE_ADDITION: &str = " A price complaint without a request for a solution (found it expensive, did not like the \
    price) also continues with the assistant.";

const DOUBT_MARKER: &str = "When in doubt between";

fn expected_transfer_rubric() -> String {
    let cut = PRODUCTION_TRANSFER_RUBRIC
        .find(DOUBT_MARKER)
        .expect("the production transfer criteria changed wording");
    let (before, doubt) = PRODUCTION_TRANSFER_RUBRIC.split_at(cut);
    format!("{before}{HEALTH_RISK_ADDITION}{BILLING_ADDITION}{doubt}")
}

fn expected_continue_rubric() -> String {
    format!("{PRODUCTION_CONTINUE_RUBRIC}{PRICE_ADDITION}")
}

fn g1_question() -> Question {
    let state = JevState::new("whatsapp")
        .with_messages([JevMessage::from_customer("I want to talk to an agent")])
        .with_handoff(vec!["second copy of the invoice".to_owned()], true);
    G1.question(&state)
}

#[test]
fn g1_instruction_is_byte_for_byte_production() {
    let prompt = g1_question();
    assert_eq!(
        prompt.instructions, PRODUCTION_INSTRUCTIONS,
        "the G1 instruction diverged from production"
    );
    assert_eq!(prompt.rubric.len(), 2);
}

#[test]
fn g1_rubrics_are_production_plus_three_additions() {
    let prompt = g1_question();
    let transfer_rubric = prompt.rubric.get(G1_TRANSFER).cloned().unwrap_or_default();
    let continue_rubric = prompt.rubric.get(G1_CONTINUE).cloned().unwrap_or_default();

    assert!(
        transfer_rubric.contains(HEALTH_RISK_ADDITION.trim()),
        "addition (a) of HR-29b left the transfer criteria: health risk, including a venomous \
         animal present at the location even without a sting"
    );
    assert!(
        transfer_rubric.contains(BILLING_ADDITION.trim()),
        "addition (b) of HR-29b left the transfer criteria: a billing error asks for a transfer"
    );
    assert!(
        continue_rubric.contains(PRICE_ADDITION.trim()),
        "addition (c) of HR-29b left the continue criteria: a price complaint without a request \
         for a solution continues with the assistant"
    );

    assert_eq!(
        transfer_rubric,
        expected_transfer_rubric(),
        "the {} criteria is not the production one plus additions (a) and (b)",
        G1_TRANSFER
    );
    assert_eq!(
        continue_rubric,
        expected_continue_rubric(),
        "the {} criteria is not the production one plus addition (c)",
        G1_CONTINUE
    );
}

#[test]
fn hr_29a_three_points_stay_fixed() {
    let prompt = g1_question();
    let instruction = prompt.instructions;
    let transfer_rubric = prompt.rubric.get(G1_TRANSFER).cloned().unwrap_or_default();

    assert!(
        instruction.contains(
            "With no situations configured, apply the default policy described in the criteria"
        ),
        "the default policy sentence is missing from the instruction"
    );
    assert!(
        !instruction.contains("prefer to continue"),
        "the instruction again tells it to prefer to continue at the top (it weighs on every case)"
    );
    assert!(
        transfer_rubric.ends_with("prefer to continue."),
        "the transfer criteria lost the doubt sentence"
    );
    assert!(
        transfer_rubric
            .contains("the customer's repeated request remains unsolved by the assistant")
    );
    assert!(!instruction.contains("repeated request without a solution"));
}

#[test]
fn excerpts_match_production_file() {
    let production_path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../backend/core/jev/human_handoff.py");
    let Ok(source) = std::fs::read_to_string(&production_path) else {
        eprintln!(
            "warning: {} is not in this tree — check against production skipped",
            production_path.display()
        );
        return;
    };
    let markers = [
        "With no situations configured, apply the default policy",
        "Note: the customer mentioning 'agent', 'person' or",
        "the customer's repeated request remains unsolved by",
        "When in doubt between 'the assistant can still solve it' and",
        "A casual mention of the word 'human' without a request for a transfer",
    ];
    for marker in markers {
        assert!(
            source.contains(marker),
            "production no longer has the excerpt {marker:?} — the Harness instruction became orphaned"
        );
    }
}
