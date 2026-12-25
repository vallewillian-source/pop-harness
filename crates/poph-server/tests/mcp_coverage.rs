use std::collections::{BTreeMap, BTreeSet};

use poph_mcp::catalogue::excluded;
use poph_mcp::catalogue::spec::{ToolSpec, Toolset};
use poph_mcp::catalogue::{Catalogue, CatalogueSettings};
use poph_mcp::resources;
use serde_json::Value;

const EXPECTED_OPENAPI_OPERATIONS: usize = 210;
const EXPECTED_TOOL_OPERATIONS: usize = 153;
const EXPECTED_RESOURCE_OPERATIONS: usize = 5;
const EXPECTED_MAPPED_TOTAL: usize = 158;
const EXPECTED_EXCLUSIONS: usize = 58;
const EXPECTED_OPENAPI_EXCLUSIONS: usize = 52;
const EXPECTED_OUTSIDE_OPENAPI_EXCLUSIONS: usize = 6;
const EXPECTED_TOOLS: usize = 142;
const EXPECTED_TOOLSETS: usize = 15;
const EXPECTED_INBOX_TOOLS: usize = 17;
const EXPECTED_INBOX_OPERATIONS: usize = 18;

const OUTSIDE_OPENAPI: [(&str, &str); EXPECTED_OUTSIDE_OPENAPI_EXCLUSIONS] = [
    ("GET", "/v1/internal/calendars/context/{case_id}"),
    ("GET", "/v1/internal/calendars/agents"),
    ("POST", "/v1/internal/actors/offboard"),
    ("POST", "/webhook/evolution/{org_id}/{instance}"),
    ("GET", "/openapi.json"),
    ("GET", "/admin/v1/openapi.json"),
];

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

fn valid_tool_name(name: &str) -> bool {
    let mut characters = name.chars();
    let Some(first) = characters.next() else {
        return false;
    };
    name.len() <= 64
        && first.is_ascii_lowercase()
        && characters.all(|character| {
            character.is_ascii_lowercase() || character.is_ascii_digit() || character == '_'
        })
}

fn tool_operations(catalogue: &Catalogue) -> BTreeMap<(String, String), Vec<String>> {
    let mut mapped: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
    for spec in catalogue.specs() {
        for (method, path) in spec.operations() {
            mapped
                .entry((method, path.to_owned()))
                .or_default()
                .push(spec.name.clone());
        }
    }
    mapped
}

fn assert_tool_names(catalogue: &Catalogue) {
    let mut names = BTreeSet::new();
    for tool in catalogue.tools() {
        let spec: &ToolSpec = &tool.spec;
        assert!(
            valid_tool_name(&spec.name),
            "tool name `{}` must match ^[a-z][a-z0-9_]*$ and be at most 64 characters",
            spec.name
        );
        assert!(
            names.insert(spec.name.clone()),
            "duplicate tool name `{}`",
            spec.name
        );
        assert!(
            !spec.title.trim().is_empty(),
            "tool `{}` has an empty title",
            spec.name
        );
        assert!(
            !spec.description.trim().is_empty(),
            "tool `{}` has an empty description",
            spec.name
        );
    }
    assert_eq!(names.len(), EXPECTED_TOOLS);
}

#[test]
fn mcp_coverage_is_strict_and_every_operation_is_mapped_or_excluded_once() {
    let openapi = serde_json::to_value(poph_server::openapi()).expect("openapi json");
    let operations = operations(&openapi);
    assert_eq!(operations.len(), EXPECTED_OPENAPI_OPERATIONS);

    let catalogue =
        Catalogue::build(&openapi, CatalogueSettings::default()).expect("catalogue builds");
    assert_tool_names(&catalogue);
    assert_eq!(catalogue.len(), EXPECTED_TOOLS);

    let mapped_tools = tool_operations(&catalogue);
    for (operation, tools) in &mapped_tools {
        assert_eq!(
            tools.len(),
            1,
            "operation {} {} is mapped by more than one tool: {tools:?}",
            operation.0,
            operation.1
        );
        assert!(
            operations.contains(operation),
            "tool `{}` maps operation {} {} that is not in the OpenAPI document",
            tools[0],
            operation.0,
            operation.1
        );
    }
    assert_eq!(
        catalogue.covered_operations().len(),
        mapped_tools.len(),
        "covered_operations must not collapse duplicate operations"
    );

    let resource_operations: BTreeSet<(String, String)> = resources::COVERED_OPERATIONS
        .iter()
        .map(|(method, path)| (method.to_string(), path.to_string()))
        .collect();
    assert_eq!(
        resource_operations.len(),
        EXPECTED_RESOURCE_OPERATIONS,
        "resource-covered operations must be unique"
    );
    for operation in &resource_operations {
        assert!(
            operations.contains(operation),
            "resource maps operation {} {} that is not in the OpenAPI document",
            operation.0,
            operation.1
        );
        assert!(
            !mapped_tools.contains_key(operation),
            "operation {} {} is covered by both a resource and a tool",
            operation.0,
            operation.1
        );
    }

    let exclusions = Catalogue::exclusions();
    assert_eq!(exclusions.len(), EXPECTED_EXCLUSIONS);
    let excluded: BTreeSet<(String, String)> = exclusions
        .iter()
        .map(|(method, path, reason)| {
            assert!(
                !reason.trim().is_empty(),
                "exclusion {method} {path} needs a reason"
            );
            (method.to_string(), path.to_string())
        })
        .collect();
    assert_eq!(excluded.len(), exclusions.len(), "duplicate exclusions");
    for operation in &resource_operations {
        assert!(
            !excluded.contains(operation),
            "operation {} {} is both resource-covered and excluded",
            operation.0,
            operation.1
        );
    }

    let outside_openapi: BTreeSet<(String, String)> = OUTSIDE_OPENAPI
        .iter()
        .map(|(method, path)| (method.to_string(), path.to_string()))
        .collect();
    let excluded_outside: BTreeSet<(String, String)> =
        excluded.difference(&operations).cloned().collect();
    assert_eq!(
        excluded_outside, outside_openapi,
        "exclusions outside the OpenAPI document must stay the documented non-OpenAPI routes"
    );
    for (method, path) in &OUTSIDE_OPENAPI {
        assert!(
            excluded.contains(&(method.to_string(), path.to_string())),
            "manual route {method} {path} must stay excluded"
        );
    }

    let excluded_in_openapi: BTreeSet<(String, String)> =
        excluded.intersection(&operations).cloned().collect();
    let mut mapped_total = 0_usize;
    let mut tool_mapped = 0_usize;
    let mut resource_mapped = 0_usize;
    let mut unmapped = Vec::new();
    let mut excluded_and_mapped = Vec::new();
    for operation in &operations {
        let by_tool = mapped_tools.contains_key(operation);
        let by_resource = resource_operations.contains(operation);
        let is_excluded = excluded.contains(operation);
        if is_excluded && (by_tool || by_resource) {
            excluded_and_mapped.push(operation.clone());
        }
        if is_excluded {
            continue;
        }
        if by_tool {
            tool_mapped += 1;
            mapped_total += 1;
        } else if by_resource {
            resource_mapped += 1;
            mapped_total += 1;
        } else {
            unmapped.push(operation.clone());
        }
    }
    assert!(
        unmapped.is_empty(),
        "OpenAPI operations without an MCP tool, resource or exclusion: {unmapped:?}"
    );
    for (method, path) in &excluded_and_mapped {
        assert!(
            excluded::is_folded(method, path),
            "operation {method} {path} is mapped and excluded; only folded reads may be both"
        );
    }
    assert_eq!(excluded_and_mapped.len(), 1);
    assert_eq!(
        excluded_and_mapped[0],
        ("GET".to_string(), "/healthz".to_string())
    );

    let toolsets: BTreeSet<Toolset> = catalogue.specs().map(|spec| spec.toolset).collect();
    assert_eq!(toolsets.len(), EXPECTED_TOOLSETS);
    for toolset in Toolset::ALL {
        assert!(
            catalogue.specs().any(|spec| spec.toolset == toolset),
            "toolset `{toolset}` has no tools"
        );
    }

    let inbox_tools: Vec<_> = catalogue
        .tools()
        .iter()
        .filter(|tool| tool.spec.toolset == Toolset::Inbox)
        .collect();
    assert_eq!(inbox_tools.len(), EXPECTED_INBOX_TOOLS);
    let inbox_operations: BTreeSet<(String, String)> = inbox_tools
        .iter()
        .flat_map(|tool| {
            tool.spec
                .operations()
                .map(|(method, path)| (method, path.to_owned()))
        })
        .collect();
    assert_eq!(inbox_operations.len(), EXPECTED_INBOX_OPERATIONS);

    assert_eq!(mapped_total, EXPECTED_MAPPED_TOTAL);
    assert_eq!(tool_mapped, EXPECTED_TOOL_OPERATIONS);
    assert_eq!(resource_mapped, EXPECTED_RESOURCE_OPERATIONS);
    assert_eq!(tool_mapped + resource_mapped, EXPECTED_MAPPED_TOTAL);
    assert_eq!(excluded_in_openapi.len(), EXPECTED_OPENAPI_EXCLUSIONS);
    assert_eq!(excluded_outside.len(), EXPECTED_OUTSIDE_OPENAPI_EXCLUSIONS);
    assert_eq!(mapped_total + excluded_in_openapi.len(), operations.len());

    println!(
        "mcp coverage: operations={} mapped={} tool_mapped={} resource_mapped={} excluded={} excluded_in_openapi={} excluded_outside_openapi={} unmapped={} tools={} toolsets={}",
        operations.len(),
        mapped_total,
        tool_mapped,
        resource_mapped,
        excluded.len(),
        excluded_in_openapi.len(),
        excluded_outside.len(),
        unmapped.len(),
        catalogue.len(),
        toolsets.len()
    );
}
