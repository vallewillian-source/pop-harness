use std::collections::BTreeSet;

use poph_mcp::catalogue::{Catalogue, CatalogueSettings};
use serde_json::Value;

fn operations(openapi: &Value) -> BTreeSet<(String, String)> {
    let mut output = BTreeSet::new();
    let Some(paths) = openapi.get("paths").and_then(Value::as_object) else {
        return output;
    };
    for (path, item) in paths {
        let Some(item) = item.as_object() else {
            continue;
        };
        for (method, operation) in item {
            let method = method.to_ascii_uppercase();
            if matches!(
                method.as_str(),
                "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD" | "OPTIONS"
            ) && operation.is_object()
            {
                output.insert((method, path.clone()));
            }
        }
    }
    output
}

#[test]
fn mcp_coverage_report_prints_counts_and_exclusions_exist_in_openapi() {
    let openapi = serde_json::to_value(poph_server::openapi()).expect("openapi json");
    let operations = operations(&openapi);
    let catalogue =
        Catalogue::build(&openapi, CatalogueSettings::default()).expect("catalogue builds");
    let mapped: BTreeSet<(String, String)> = catalogue.covered_operations().into_iter().collect();

    let excluded: BTreeSet<(String, String)> = Catalogue::exclusions()
        .iter()
        .map(|(method, path, _)| (method.to_string(), path.to_string()))
        .collect();
    let unmapped: Vec<&(String, String)> = operations
        .iter()
        .filter(|operation| !mapped.contains(*operation) && !excluded.contains(*operation))
        .collect();
    let inbox_tools: Vec<_> = catalogue
        .tools()
        .iter()
        .filter(|tool| tool.spec.toolset == poph_mcp::catalogue::spec::Toolset::Inbox)
        .collect();
    assert_eq!(inbox_tools.len(), 17);
    let inbox_operations: BTreeSet<(String, String)> = inbox_tools
        .iter()
        .flat_map(|tool| {
            tool.spec
                .operations()
                .map(|(method, path)| (method, path.to_owned()))
        })
        .collect();
    assert_eq!(inbox_operations.len(), 18);
    println!(
        "mcp coverage: operations={} mapped={} excluded={} unmapped={}",
        operations.len(),
        mapped.len(),
        excluded.len(),
        unmapped.len()
    );
    let outside_openapi: BTreeSet<(String, String)> = [
        ("GET", "/v1/internal/calendars/context/{case_id}"),
        ("GET", "/v1/internal/calendars/agents"),
        ("POST", "/v1/internal/actors/offboard"),
        ("POST", "/webhook/evolution/{org_id}/{instance}"),
        ("GET", "/openapi.json"),
        ("GET", "/admin/v1/openapi.json"),
    ]
    .into_iter()
    .map(|(method, path)| (method.to_string(), path.to_string()))
    .collect();
    let missing: BTreeSet<(String, String)> = excluded.difference(&operations).cloned().collect();
    assert_eq!(
        missing, outside_openapi,
        "exclusions outside the OpenAPI document must stay the documented non-OpenAPI routes"
    );
    for (method, path) in &outside_openapi {
        assert!(
            excluded.contains(&(method.clone(), path.clone())),
            "manual route {method} {path} must stay excluded"
        );
    }
}
