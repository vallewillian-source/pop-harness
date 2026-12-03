use poph_agent::composer::compose_instructions;
use poph_types::StructuredInstructions;

const FIXTURES: &[(&str, &str, &str)] = &[
    (
        "exemplo_bia",
        include_str!("fixtures/composer/example_bia.json"),
        include_str!("fixtures/composer/example_bia.expected.txt"),
    ),
    (
        "vazio",
        include_str!("fixtures/composer/empty.json"),
        include_str!("fixtures/composer/empty.expected.txt"),
    ),
    (
        "so_empresa",
        include_str!("fixtures/composer/so_company.json"),
        include_str!("fixtures/composer/so_company.expected.txt"),
    ),
    (
        "so_papel",
        include_str!("fixtures/composer/so_role.json"),
        include_str!("fixtures/composer/so_role.expected.txt"),
    ),
    (
        "principios",
        include_str!("fixtures/composer/principles.json"),
        include_str!("fixtures/composer/principles.expected.txt"),
    ),
    (
        "tom_estranho",
        include_str!("fixtures/composer/tone_unusual.json"),
        include_str!("fixtures/composer/tone_unusual.expected.txt"),
    ),
    (
        "ferramentas",
        include_str!("fixtures/composer/tools.json"),
        include_str!("fixtures/composer/tools.expected.txt"),
    ),
    (
        "escopo",
        include_str!("fixtures/composer/scope.json"),
        include_str!("fixtures/composer/scope.expected.txt"),
    ),
    (
        "identity_without_description",
        include_str!("fixtures/composer/identity_without_description.json"),
        include_str!("fixtures/composer/identity_without_description.expected.txt"),
    ),
];

#[test]
fn byte_for_byte_parity_with_pop_atende() {
    for (name, entry, expected) in FIXTURES {
        let data = StructuredInstructions::from_tolerant_json(entry)
            .unwrap_or_else(|error| panic!("fixture `{name}` is not valid JSON: {error}"));
        let obtained = compose_instructions(&data);
        assert_eq!(
            obtained, *expected,
            "output different from the POP Atende reference in fixture `{name}`\n\
             --- obtained ---\n{obtained}\n--- expected ---\n{expected}"
        );
    }
}

#[test]
fn example_document_parity_has_666_characters_668_bytes() {
    let (_name, entry, expected) = FIXTURES
        .iter()
        .find(|(name, _, _)| *name == "exemplo_bia")
        .expect("fixtura exemplo_bia");
    let text = compose_instructions(&StructuredInstructions::from_tolerant_json(entry).unwrap());
    assert_eq!(text, *expected);
    assert_eq!(text.chars().count(), 666, "character count of §9.3");
    assert_eq!(text.len(), 668, "UTF-8 byte count of §9.3");
    assert!(
        !text.ends_with('\n'),
        "the composer text does not end in \\n"
    );
}

#[test]
fn composition_is_deterministic() {
    for (name, entry, _expected) in FIXTURES {
        let data = StructuredInstructions::from_tolerant_json(entry).unwrap();
        let first = compose_instructions(&data);
        let second_one = compose_instructions(&data);
        assert_eq!(
            first.as_bytes(),
            second_one.as_bytes(),
            "two compositions of fixture `{name}` diverged"
        );
    }
}

#[test]
fn case_edge_identity_without_name_nor_company_not_emits_header() {
    let data = StructuredInstructions::from_tolerant_json(
        r#"{"identity":{"role":"atendente","company_description":"perdida"}}"#,
    )
    .unwrap();
    let text = compose_instructions(&data);
    assert!(text.starts_with("\n## Tone and Communication\n"), "{text}");
    assert!(!text.contains("perdida"));
    assert!(
        !text.starts_with("# "),
        "there cannot be an identity header"
    );
}

#[test]
fn case_edge_company_without_name_has_two_spaces_header() {
    let data =
        StructuredInstructions::from_tolerant_json(r#"{"identity":{"company":"FixProLar"}}"#)
            .unwrap();
    let text = compose_instructions(&data);
    assert!(text.starts_with("#  at FixProLar\n"), "{text}");
}

#[test]
fn case_edge_tool_disabled_not_enters_markdown() {
    let data = StructuredInstructions::from_tolerant_json(
        r#"{"tools":[{"name":"enviar_arquivo","enabled":false,"when_to_use":"catalog"}]}"#,
    )
    .unwrap();
    let text = compose_instructions(&data);
    assert!(!text.contains("Available Tools"));
    assert!(!text.contains("enviar_arquivo"));
}

#[test]
fn case_edge_flow_steps_not_alter_output() {
    let without_steps: StructuredInstructions =
        StructuredInstructions::from_tolerant_json(r#"{"scope":{"does":"x"}}"#).unwrap();
    let with_steps: StructuredInstructions = StructuredInstructions::from_tolerant_json(
        r#"{"scope":{"does":"x"},"flow_steps":[{"name":"A","description":"B"}]}"#,
    )
    .unwrap();
    assert_eq!(
        compose_instructions(&without_steps),
        compose_instructions(&with_steps)
    );
}

#[test]
fn reads_legacy_double_encoding_from_jsonb() {
    let object = r#"{"identity":{"name":"Bia"}}"#;
    let double = serde_json::to_string(&serde_json::Value::String(object.to_owned())).unwrap();
    let data =
        StructuredInstructions::from_tolerant_json(&double).expect("reads the double encoding");
    assert_eq!(data.identity.name, "Bia");
}

#[test]
fn field_unknown_ignored_read() {
    let data = StructuredInstructions::from_tolerant_json(r#"{"linked_template_id":"tpl_1"}"#)
        .expect("ignora campo fora da V1");
    assert_eq!(data, StructuredInstructions::default());
}

#[test]
fn names_old_tool_are_refused_write() {
    let data = StructuredInstructions::from_tolerant_json(
        r#"{"tools":[{"name":"search_knowledge_base","enabled":true}]}"#,
    )
    .unwrap();
    let error = data
        .validate()
        .expect_err("a name outside V1 must be refused");
    let message = error.to_string();
    assert!(message.contains("search_knowledge_base"), "{message}");
    assert!(message.contains("consultar_base"), "{message}");
}

#[test]
fn tools_v1_are_accepted() {
    let data = StructuredInstructions::from_tolerant_json(
        r#"{"tools":[
            {"name":"consultar_base","enabled":true},
            {"name":"buscar_produto","enabled":true},
            {"name":"enviar_arquivo","enabled":true},
            {"name":"transferir","enabled":true},
            {"name":"cart_add_item","enabled":true},
            {"name":"cart_remove_item","enabled":true},
            {"name":"cart_summary","enabled":true},
            {"name":"cart_clear","enabled":true}
        ]}"#,
    )
    .unwrap();
    data.validate().expect("every V1 tool is accepted");
    assert_eq!(data.enabled_tools().len(), 8);
}

#[test]
fn tool_without_enabled_comes_enabled_as_contract() {
    let data =
        StructuredInstructions::from_tolerant_json(r#"{"tools":[{"name":"consultar_base"}]}"#)
            .unwrap();
    assert!(data.tools[0].enabled);
}
