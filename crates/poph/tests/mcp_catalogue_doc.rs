use std::process::Command;

use serde_json::Value;

fn catalogue_output(format: &str) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_poph"))
        .args(["mcp", "catalogue", "--format", format])
        .env_clear()
        .output()
        .expect("runs poph mcp catalogue");
    assert!(
        output.status.success(),
        "poph mcp catalogue --format {format} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("catalogue output is UTF-8")
}

#[test]
fn markdown_catalogue_matches_docs_reference_mcp_md() {
    let generated = catalogue_output("markdown");
    let committed = include_str!("../../../docs/reference/mcp.md");
    assert_eq!(
        generated, committed,
        "docs/reference/mcp.md is stale; regenerate it with `poph mcp catalogue --format markdown > docs/reference/mcp.md`"
    );
}

#[test]
fn json_catalogue_lists_every_section() {
    let raw = catalogue_output("json");
    let document: Value = serde_json::from_str(&raw).expect("catalogue JSON");
    assert_eq!(document["server"]["name"], "pop-harness");
    assert_eq!(document["server"]["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(
        document["protocol_versions"],
        serde_json::json!(["2026-07-28", "2025-11-25"])
    );
    assert_eq!(document["counts"]["toolsets"], 15);
    assert_eq!(document["counts"]["tools"], 142);
    assert_eq!(document["counts"]["resources"], 2);
    assert_eq!(document["counts"]["resource_templates"], 9);
    assert_eq!(document["counts"]["prompts"], 7);
    assert_eq!(document["counts"]["exclusions"], 59);
    assert_eq!(document["tools"].as_array().map(Vec::len), Some(142));
    assert_eq!(document["toolsets"].as_array().map(Vec::len), Some(15));
    assert_eq!(document["exclusions"].as_array().map(Vec::len), Some(59));
    for tool in document["tools"].as_array().expect("tools array") {
        assert!(tool["name"].is_string());
        assert!(tool["title"].is_string());
        assert!(tool["description"].is_string());
        assert!(tool["toolset"].is_string());
        assert!(tool["method"].is_string());
        assert!(tool["path"].is_string());
        assert!(tool["effect"].is_string());
        assert!(tool["level"].is_string());
        assert!(tool["annotations"]["read_only"].is_boolean());
        assert!(tool["annotations"]["destructive"].is_boolean());
        assert!(tool["annotations"]["idempotent"].is_boolean());
        assert!(tool["annotations"]["open_world"].is_boolean());
        assert!(
            !tool["operations"]
                .as_array()
                .expect("operations array")
                .is_empty()
        );
    }
    for exclusion in document["exclusions"].as_array().expect("exclusions array") {
        assert!(exclusion["method"].is_string());
        assert!(exclusion["path"].is_string());
        assert!(
            !exclusion["reason"]
                .as_str()
                .expect("reason")
                .trim()
                .is_empty()
        );
    }
}
