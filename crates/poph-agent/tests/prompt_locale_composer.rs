use poph_agent::composer::{compose_secure_instructions, effective_instructions_text};
use poph_store::Instructions;
use poph_types::{AgentId, OrgId, StructuredInstructions};

const EN_FULL: (&str, &str) = (
    include_str!("fixtures/locales/composer_en_full.json"),
    include_str!("fixtures/locales/composer_en_full.expected.txt"),
);
const PT_FULL: (&str, &str) = (
    include_str!("fixtures/locales/composer_ptbr_full.json"),
    include_str!("fixtures/locales/composer_ptbr_full.expected.txt"),
);
const ES_FULL: (&str, &str) = (
    include_str!("fixtures/locales/composer_es_full.json"),
    include_str!("fixtures/locales/composer_es_full.expected.txt"),
);
const PT_CASUAL: (&str, &str) = (
    include_str!("fixtures/locales/composer_ptbr_tone_casual.json"),
    include_str!("fixtures/locales/composer_ptbr_tone_casual.expected.txt"),
);
const PT_TECHNICAL: (&str, &str) = (
    include_str!("fixtures/locales/composer_ptbr_tone_technical.json"),
    include_str!("fixtures/locales/composer_ptbr_tone_technical.expected.txt"),
);
const PT_FRIENDLY: (&str, &str) = (
    include_str!("fixtures/locales/composer_ptbr_tone_friendly.json"),
    include_str!("fixtures/locales/composer_ptbr_tone_friendly.expected.txt"),
);

fn composed(entry: &str) -> String {
    compose_secure_instructions(
        &StructuredInstructions::from_tolerant_json(entry).expect("fixture JSON parses"),
    )
}

fn row(
    markdown: &str,
    derived_from_json: bool,
    structured_json: &str,
    version: u64,
) -> Instructions {
    Instructions {
        agent_id: AgentId::generate(),
        org_id: OrgId::generate(),
        structured_json: structured_json.to_owned(),
        markdown: markdown.to_owned(),
        derived_from_json,
        version,
        created_at: 0,
        updated_at: 0,
    }
}

fn without_backticked(text: &str) -> String {
    let mut cleaned = String::new();
    for (index, segment) in text.split('`').enumerate() {
        if index % 2 == 0 {
            cleaned.push_str(segment);
        }
    }
    cleaned
}

fn english_words_found(text: &str) -> Vec<String> {
    const WORDS: &[&str] = &[
        "the",
        "you",
        "your",
        "never",
        "when",
        "customer",
        "answer",
        "language",
        "tone",
        "format",
        "scope",
        "available",
        "tools",
    ];
    let tokens: Vec<String> = without_backticked(text)
        .split(|character: char| !character.is_alphabetic())
        .filter(|token| !token.is_empty())
        .map(|token| token.to_lowercase())
        .collect();
    let mut found: Vec<String> = tokens
        .iter()
        .filter(|token| WORDS.contains(&token.as_str()))
        .cloned()
        .collect();
    if tokens
        .windows(2)
        .any(|pair| pair[0] == "do" && pair[1] == "not")
    {
        found.push("do not".to_owned());
    }
    found.sort();
    found.dedup();
    found
}

#[test]
fn ptbr_full_fixture_matches_byte_for_byte() {
    assert_eq!(composed(PT_FULL.0), PT_FULL.1);
}

#[test]
fn ptbr_tone_variants_cover_every_enum_value() {
    assert_eq!(composed(PT_CASUAL.0), PT_CASUAL.1);
    assert_eq!(composed(PT_TECHNICAL.0), PT_TECHNICAL.1);
    assert_eq!(composed(PT_FRIENDLY.0), PT_FRIENDLY.1);
}

#[test]
fn en_full_fixture_stays_byte_identical_to_the_pre_change_capture() {
    assert_eq!(composed(EN_FULL.0), EN_FULL.1);
}

#[test]
fn es_full_fixture_matches_byte_for_byte() {
    assert_eq!(composed(ES_FULL.0), ES_FULL.1);
}

#[test]
fn ptbr_output_has_no_english_prose() {
    for (entry, _) in [PT_FULL, PT_CASUAL, PT_TECHNICAL, PT_FRIENDLY] {
        let found = english_words_found(&composed(entry));
        assert!(found.is_empty(), "English prose words found: {found:?}");
    }
}

#[test]
fn six_rules_and_four_clauses_keep_numbering_in_each_language() {
    for output in [
        composed(EN_FULL.0),
        composed(PT_FULL.0),
        composed(ES_FULL.0),
    ] {
        for number in 1..=6 {
            let prefix = format!("{number}. ");
            assert!(
                output.lines().any(|line| line.starts_with(&prefix)),
                "missing rule {number}"
            );
        }
        let rule_three = output
            .lines()
            .find(|line| line.starts_with("3. "))
            .expect("rule 3 present");
        let clause = rule_three
            .strip_prefix("3. ")
            .expect("rule 3 prefix")
            .split(": ")
            .next()
            .expect("clause head");
        assert_eq!(
            output.matches(clause).count(),
            4,
            "the conditional clause appears in rules 3, 4, 5 and 6"
        );
    }
}

#[test]
fn effective_text_recomposes_only_derived_rows_with_explicit_language() {
    let hand = row(
        "Hand written prompt.\n\nKeep me exactly.",
        false,
        PT_FULL.0,
        2,
    );
    assert_eq!(
        effective_instructions_text(&hand),
        "Hand written prompt.\n\nKeep me exactly."
    );

    let legacy = row(
        "Stored text stays.",
        true,
        r#"{"identity":{"name":"Marina"}}"#,
        5,
    );
    assert_eq!(effective_instructions_text(&legacy), "Stored text stays.");

    let stale_pt = row(EN_FULL.1, true, PT_FULL.0, 3);
    assert_eq!(effective_instructions_text(&stale_pt), PT_FULL.1);
    assert_eq!(stale_pt.markdown, EN_FULL.1);
    assert_eq!(stale_pt.version, 3);

    let stale_en = row("stale text", true, EN_FULL.0, 1);
    assert_eq!(effective_instructions_text(&stale_en), EN_FULL.1);

    let stale_es = row("stale text", true, ES_FULL.0, 1);
    assert_eq!(effective_instructions_text(&stale_es), ES_FULL.1);

    let broken = row("Stored text stays.", true, "not json", 4);
    assert_eq!(effective_instructions_text(&broken), "Stored text stays.");
}

#[test]
fn language_change_recomposes_with_the_new_locale_scaffolding() {
    let mut data =
        StructuredInstructions::from_tolerant_json(PT_FULL.0).expect("fixture JSON parses");
    let portuguese = compose_secure_instructions(&data);
    assert_eq!(portuguese, PT_FULL.1);

    data.tone.language = "es".to_owned();
    let spanish = compose_secure_instructions(&data);
    assert_ne!(spanish, portuguese);
    for heading in ES_FULL.1.lines().filter(|line| line.starts_with("## ")) {
        assert!(spanish.contains(heading), "missing heading {heading}");
    }

    let saved = row(&portuguese, true, &data.to_json(), 2);
    assert_eq!(effective_instructions_text(&saved), spanish);
}
