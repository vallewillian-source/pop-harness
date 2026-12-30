use std::collections::BTreeSet;

use http::Method;
use poph_mcp::catalogue::spec::{ArgMapping, Effect, HeaderArg, ShapingHints, ToolSpec, Toolset};
use poph_mcp::catalogue::{Catalogue, CatalogueError, CatalogueSettings, excluded};
use poph_mcp::policy::{self, Denial, Effective, ExternalActions, Level, Scope, required_level};
use poph_mcp::schema::{
    JSON_SCHEMA_2020_12, SchemaError, SchemaLimits, derive_input_schema, derive_output_schema,
};
use serde_json::{Value, json};

fn openapi() -> Value {
    serde_json::from_str(include_str!("fixtures/openapi-mini.json")).expect("valid fixture")
}

fn list_spec() -> ToolSpec {
    ToolSpec::new(
        "things_list",
        "List things",
        "Lists things in an organization.",
        Toolset::Org,
        Method::GET,
        "/admin/v1/orgs/{org_id}/things",
        Effect::Read,
    )
    .with_args(
        ArgMapping::new()
            .with_path(["org_id"])
            .with_query(["q", "limit"]),
    )
    .with_shaping(ShapingHints::pagination("cursor", "next_cursor"))
    .with_concise_fields(["debug"])
    .with_untrusted_fields(["text"])
}

fn create_spec() -> ToolSpec {
    ToolSpec::new(
        "things_create",
        "Create thing",
        "Creates a thing.",
        Toolset::Org,
        Method::POST,
        "/admin/v1/orgs/{org_id}/things/{thing_id}",
        Effect::Write,
    )
    .with_args(
        ArgMapping::new()
            .with_path(["org_id", "thing_id"])
            .with_body(["title", "count", "parent"]),
    )
}

fn upload_spec() -> ToolSpec {
    ToolSpec::new(
        "things_upload",
        "Upload thing file",
        "Uploads a file to a thing.",
        Toolset::Org,
        Method::POST,
        "/admin/v1/orgs/{org_id}/things/{thing_id}/upload",
        Effect::Write,
    )
    .with_args(
        ArgMapping::new()
            .with_path(["org_id", "thing_id"])
            .with_upload([poph_mcp::catalogue::spec::UploadArg::new("content", "file")]),
    )
}

#[test]
fn list_input_schema_merges_path_and_query_and_adds_controls() {
    let schema = derive_input_schema(
        &openapi(),
        &Method::GET,
        "/admin/v1/orgs/{org_id}/things",
        true,
        &SchemaLimits::default(),
    )
    .expect("schema");
    assert_eq!(schema["$schema"], json!(JSON_SCHEMA_2020_12));
    assert_eq!(schema["type"], json!("object"));
    let properties = schema["properties"].as_object().expect("properties");
    assert!(properties.contains_key("org_id"));
    assert!(properties.contains_key("q"));
    assert_eq!(properties["q"]["description"], json!("Search text"));
    assert!(properties.contains_key("limit"));
    assert_eq!(
        properties["response_format"]["enum"],
        json!(["concise", "detailed"])
    );
    let required = schema
        .get("required")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    assert!(!required.contains(&json!("org_id")));
    assert!(!required.contains(&json!("response_format")));
}

#[test]
fn output_schema_resolves_refs_into_defs() {
    let schema = derive_output_schema(
        &openapi(),
        &Method::GET,
        "/admin/v1/orgs/{org_id}/things",
        &SchemaLimits::default(),
    )
    .expect("schema")
    .expect("present");
    assert_eq!(schema["$schema"], json!(JSON_SCHEMA_2020_12));
    let defs = schema["$defs"].as_object().expect("defs");
    assert!(defs.contains_key("ThingList"));
    assert!(defs.contains_key("Thing"));
    let serialized = serde_json::to_string(&schema).expect("serialize");
    assert!(!serialized.contains("#/components/schemas"));
    assert_eq!(
        defs["ThingList"]["properties"]["items"]["items"]["$ref"],
        json!("#/$defs/Thing")
    );
}

#[test]
fn body_fields_merge_and_recursion_is_guarded() {
    let schema = derive_input_schema(
        &openapi(),
        &Method::POST,
        "/admin/v1/orgs/{org_id}/things/{thing_id}",
        false,
        &SchemaLimits::default(),
    )
    .expect("schema");
    let properties = schema["properties"].as_object().expect("properties");
    assert_eq!(properties["title"]["description"], json!("Thing title"));
    assert!(properties.contains_key("count"));
    assert_eq!(properties["parent"]["$ref"], json!("#/$defs/Node"));
    let required: BTreeSet<&str> = schema["required"]
        .as_array()
        .expect("required")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(required.contains("thing_id"));
    assert!(required.contains("title"));
    assert!(!required.contains("org_id"));
    assert!(!properties.contains_key("response_format"));
    let defs = schema["$defs"].as_object().expect("defs");
    assert_eq!(
        defs["Node"]["properties"]["children"]["items"]["$ref"],
        json!("#/$defs/Node")
    );
    let output = derive_output_schema(
        &openapi(),
        &Method::POST,
        "/admin/v1/orgs/{org_id}/things/{thing_id}",
        &SchemaLimits::default(),
    )
    .expect("output")
    .expect("present");
    assert_eq!(output["$ref"], json!("#/$defs/Thing"));
    assert!(
        output["$defs"]
            .as_object()
            .expect("defs")
            .contains_key("Thing")
    );
}

#[test]
fn multipart_binary_fields_become_base64_strings() {
    let schema = derive_input_schema(
        &openapi(),
        &Method::POST,
        "/admin/v1/orgs/{org_id}/things/{thing_id}/upload",
        false,
        &SchemaLimits::default(),
    )
    .expect("schema");
    let file = &schema["properties"]["file"];
    assert_eq!(file["type"], json!("string"));
    assert_eq!(file["contentEncoding"], json!("base64"));
    assert!(file.get("format").is_none());
    assert_eq!(schema["required"], json!(["file", "thing_id"]));
}

#[test]
fn schema_limits_and_unknown_operations_fail_explicitly() {
    let limits = SchemaLimits {
        max_defs: 0,
        max_schema_bytes: 256 * 1024,
    };
    let error = derive_input_schema(
        &openapi(),
        &Method::POST,
        "/admin/v1/orgs/{org_id}/things/{thing_id}",
        false,
        &limits,
    )
    .expect_err("def limit");
    assert!(matches!(error, SchemaError::DefLimit { max: 0 }));

    let size_limits = SchemaLimits {
        max_defs: 128,
        max_schema_bytes: 16,
    };
    let error = derive_input_schema(
        &openapi(),
        &Method::GET,
        "/admin/v1/orgs/{org_id}/things",
        true,
        &size_limits,
    )
    .expect_err("size limit");
    assert!(matches!(error, SchemaError::SchemaTooLarge { .. }));

    let error = derive_input_schema(
        &openapi(),
        &Method::DELETE,
        "/admin/v1/orgs/{org_id}/things",
        false,
        &SchemaLimits::default(),
    )
    .expect_err("unknown operation");
    assert!(matches!(error, SchemaError::UnknownOperation { .. }));
}

#[test]
fn catalogue_build_is_deterministic_and_validates_specs() {
    let built = Catalogue::from_specs(Vec::new(), &openapi(), CatalogueSettings::default())
        .expect("empty build");
    assert_eq!(built.len(), 0);
    let settings = CatalogueSettings::default();
    let second_list = ToolSpec::new(
        "z_tool",
        "Z",
        "Z tool",
        Toolset::Access,
        Method::POST,
        "/admin/v1/orgs/{org_id}/things/{thing_id}/upload",
        Effect::Write,
    );
    let catalogue = Catalogue::from_specs(
        vec![create_spec(), list_spec(), second_list],
        &openapi(),
        &settings,
    )
    .expect("catalogue");
    let names: Vec<&str> = catalogue
        .tools()
        .iter()
        .map(|tool| tool.spec.name.as_str())
        .collect();
    assert_eq!(names, vec!["things_create", "things_list", "z_tool"]);
    assert_eq!(catalogue.tools()[0].spec.toolset, Toolset::Org);
    assert_eq!(catalogue.tools()[2].spec.toolset, Toolset::Access);
    let listed = catalogue.get("things_list").expect("tool").clone();
    assert_eq!(listed.spec.annotations().read_only_hint, Some(true));
    assert_eq!(
        listed.output_schema.expect("output schema")["$defs"]
            .as_object()
            .expect("defs")
            .len(),
        2
    );
    let duplicate = Catalogue::from_specs(vec![list_spec(), list_spec()], &openapi(), &settings)
        .expect_err("duplicate name");
    assert!(matches!(duplicate, CatalogueError::DuplicateToolName(_)));
    let same_operation = Catalogue::from_specs(
        vec![
            list_spec(),
            ToolSpec::new(
                "other_list",
                "Other",
                "Other",
                Toolset::Org,
                Method::GET,
                "/admin/v1/orgs/{org_id}/things",
                Effect::Read,
            ),
        ],
        &openapi(),
        &settings,
    )
    .expect_err("duplicate operation");
    assert!(matches!(
        same_operation,
        CatalogueError::DuplicateOperation { .. }
    ));
    let excluded_tool = Catalogue::from_specs(
        vec![ToolSpec::new(
            "backup_export",
            "Backup",
            "Backup",
            Toolset::Org,
            Method::GET,
            "/admin/v1/orgs/{org_id}/backup",
            Effect::Read,
        )],
        &openapi(),
        &settings,
    )
    .expect_err("excluded");
    assert!(matches!(
        excluded_tool,
        CatalogueError::ExcludedOperation { .. }
    ));
    let invalid_name = Catalogue::from_specs(
        vec![ToolSpec::new(
            "Bad-Name",
            "Bad",
            "Bad",
            Toolset::Org,
            Method::GET,
            "/admin/v1/orgs/{org_id}/things",
            Effect::Read,
        )],
        &openapi(),
        &settings,
    )
    .expect_err("invalid name");
    assert!(matches!(invalid_name, CatalogueError::InvalidToolName(_)));
    assert!(catalogue.get("missing").is_none());
    let upload = Catalogue::from_specs(vec![upload_spec()], &openapi(), &settings)
        .expect("upload catalogue");
    assert_eq!(upload.len(), 1);
    for header in ["Authorization", "X-Custom", "Content-Type"] {
        let spec = list_spec().with_args(
            ArgMapping::new()
                .with_path(["org_id"])
                .with_headers([HeaderArg::new("header_value", header)]),
        );
        let error = Catalogue::from_specs(vec![spec], &openapi(), &settings)
            .expect_err("disallowed header");
        assert!(matches!(error, CatalogueError::DisallowedHeader { .. }));
    }
    let allowed_header = list_spec().with_args(
        ArgMapping::new()
            .with_path(["org_id"])
            .with_headers([HeaderArg::new("if_match", "If-Match")]),
    );
    let allowed = Catalogue::from_specs(vec![allowed_header], &openapi(), &settings)
        .expect("If-Match allowed");
    assert_eq!(allowed.len(), 1);
}

#[test]
fn annotations_follow_each_effect() {
    let read = Effect::Read.annotations(None);
    assert_eq!(read.read_only_hint, Some(true));
    assert_eq!(read.destructive_hint, Some(false));
    assert_eq!(read.idempotent_hint, Some(true));
    assert_eq!(read.open_world_hint, Some(false));
    let write = Effect::Write.annotations(Some("Write tool".to_string()));
    assert_eq!(write.read_only_hint, Some(false));
    assert_eq!(write.destructive_hint, Some(false));
    assert_eq!(write.idempotent_hint, Some(false));
    assert_eq!(write.open_world_hint, Some(false));
    assert_eq!(write.title.as_deref(), Some("Write tool"));
    let destructive = Effect::Destructive.annotations(None);
    assert_eq!(destructive.read_only_hint, Some(false));
    assert_eq!(destructive.destructive_hint, Some(true));
    assert_eq!(destructive.open_world_hint, Some(false));
    let external = Effect::External.annotations(None);
    assert_eq!(external.read_only_hint, Some(false));
    assert_eq!(external.destructive_hint, Some(false));
    assert_eq!(external.idempotent_hint, Some(false));
    assert_eq!(external.open_world_hint, Some(true));
    assert!(Effect::Read.is_read());
    assert!(Effect::Write.is_write());
}

#[test]
fn exclusions_match_the_planned_groups_and_total() {
    assert_eq!(excluded::count(), 67);
    assert_eq!(Catalogue::exclusions().len(), 67);
    let mut keys = BTreeSet::new();
    for (method, path, reason) in excluded::EXCLUSIONS {
        assert!(keys.insert((method, path)), "duplicate {method} {path}");
        assert!(!reason.is_empty());
        assert_eq!(excluded::is_excluded(method, path), Some(reason));
        assert_eq!(
            excluded::is_excluded(&method.to_ascii_lowercase(), path),
            Some(reason)
        );
    }
    let count_prefix = |predicate: fn(&str) -> bool| {
        excluded::EXCLUSIONS
            .iter()
            .filter(|(_, path, _)| predicate(path))
            .count()
    };
    assert_eq!(
        count_prefix(|path| path.contains("/push/") || path.contains("/notifications/")),
        7
    );
    assert_eq!(count_prefix(|path| path.contains("/site-conversations")), 7);
    assert_eq!(
        count_prefix(|path| path.contains("/adapter-conversations")),
        9
    );
    assert_eq!(count_prefix(|path| path.contains("/assistant/")), 12);
    assert_eq!(count_prefix(|path| path.starts_with("/v1/internal/")), 3);
    assert_eq!(
        count_prefix(|path| path.starts_with("/webhook/evolution/")),
        1
    );
    assert_eq!(
        count_prefix(|path| matches!(
            path,
            "/healthz" | "/metrics" | "/openapi.json" | "/admin/v1/openapi.json"
        )),
        4
    );
    assert_eq!(
        count_prefix(|path| path.ends_with("/backup") || path.ends_with("/backup/import")),
        2
    );
    assert_eq!(count_prefix(|path| path.ends_with("/tokens")), 1);
    assert_eq!(count_prefix(|path| path.contains("/contacts")), 8);
    assert_eq!(
        count_prefix(|path| path.starts_with("/admin/v1/instance/")),
        4
    );
    assert_eq!(
        count_prefix(|path| path.contains("/documents") || path.contains("/fields")),
        5
    );
    assert_eq!(
        count_prefix(|path| path.ends_with("/mcp") || path.ends_with("/mcp/activity")),
        3
    );
    assert_eq!(
        excluded::is_excluded("GET", "/admin/v1/orgs/{org_id}/agents"),
        None
    );
}

#[test]
fn toolset_defaults_and_policy_checks() {
    assert_eq!(Toolset::ALL.len(), 15);
    assert!(!Toolset::AgentTesting.default_enabled());
    assert!(Toolset::Org.default_enabled());
    assert!(!Toolset::Inbox.default_writes_enabled());
    assert!(Toolset::Internal.default_writes_enabled());
    assert_eq!(
        Toolset::from_id("agent_testing"),
        Some(Toolset::AgentTesting)
    );
    assert_eq!(Toolset::from_id("missing"), None);
    assert_eq!(Toolset::Inbox.id(), "inbox");

    let read_tool = list_spec();
    let write_tool = create_spec();
    assert_eq!(required_level(&read_tool), Level::Read);
    assert_eq!(required_level(&write_tool), Level::Write);
    let platform = ToolSpec::new(
        "orgs_list",
        "Orgs",
        "Orgs",
        Toolset::Platform,
        Method::GET,
        "/x",
        Effect::Read,
    );
    assert_eq!(required_level(&platform), Level::Platform);
    let access = ToolSpec::new(
        "access_keys_list",
        "Keys",
        "Keys",
        Toolset::Access,
        Method::GET,
        "/x",
        Effect::Read,
    );
    assert_eq!(required_level(&access), Level::Admin);
    let admin_write = write_tool.clone().with_min_level(Level::Admin);
    assert_eq!(required_level(&admin_write), Level::Admin);

    let read_only = Effective::for_level(Level::Read);
    assert_eq!(policy::check_tool(&read_tool, &read_only, true), Ok(()));
    assert_eq!(
        policy::check_tool(&write_tool, &read_only, true),
        Err(Denial::InsufficientScope(Scope::Write))
    );
    assert_eq!(
        policy::check_tool(&read_tool, &read_only, false),
        Err(Denial::OrgDisabled)
    );
    let disabled_toolset = Effective::for_level(Level::Admin).with_toolsets([Toolset::Events]);
    assert_eq!(
        policy::check_tool(&read_tool, &disabled_toolset, true),
        Err(Denial::ToolsetDisabled(Toolset::Org))
    );
    let forced_read_only = Effective::for_level(Level::Write).read_only(true);
    assert_eq!(
        policy::check_tool(&write_tool, &forced_read_only, true),
        Err(Denial::InsufficientScope(Scope::Write))
    );
    let admin = Effective::for_level(Level::Admin);
    assert_eq!(policy::check_tool(&access, &admin, true), Ok(()));
    assert_eq!(
        policy::check_tool(&platform, &admin, true),
        Err(Denial::InsufficientScope(Scope::Admin))
    );
    assert_eq!(
        policy::check_tool(&access, &Effective::for_level(Level::Write), true),
        Err(Denial::InsufficientScope(Scope::Admin))
    );
    assert_eq!(Scope::Read.as_str(), "mcp:read");
    assert_eq!(Scope::Write.as_str(), "mcp:write");
    assert_eq!(Scope::Admin.as_str(), "mcp:admin");
    assert_eq!(Level::parse("write"), Some(Level::Write));
    assert_eq!(Level::parse("nope"), None);
    assert_eq!(
        ExternalActions::default(),
        ExternalActions::ConfirmWhenSupported
    );
    assert_eq!(Denial::OrgDisabled.code(), "org_disabled");
    assert_eq!(
        Denial::ToolsetDisabled(Toolset::Org).code(),
        "toolset_disabled"
    );
    assert_eq!(
        Denial::InsufficientScope(Scope::Write).to_string(),
        "insufficient scope: requires mcp:write"
    );

    let catalogue = Catalogue::from_specs(
        vec![create_spec(), list_spec()],
        &openapi(),
        CatalogueSettings::default(),
    )
    .expect("catalogue");
    let allowed_read = policy::allowed(&catalogue, &read_only, true);
    assert_eq!(allowed_read.len(), 1);
    assert_eq!(allowed_read[0].spec.name, "things_list");
    let allowed_write = policy::allowed(&catalogue, &Effective::for_level(Level::Write), true);
    assert_eq!(allowed_write.len(), 2);
    assert!(policy::allowed(&catalogue, &Effective::for_level(Level::Write), false).is_empty());
    assert_eq!(Scope::Write.to_string(), "mcp:write");
    assert_eq!(Level::Admin.scope(), Scope::Admin);
    assert_eq!(Level::Platform.scope(), Scope::Admin);
    assert_eq!(Level::Read.as_str(), "read");
    assert_eq!(Level::Admin.as_str(), "admin");
    assert_eq!(Level::Platform.as_str(), "platform");
    assert_eq!(Level::default(), Level::Read);
}
