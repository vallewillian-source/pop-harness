use std::fmt::Write as _;
use std::io::Write as _;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use clap::{Args, Subcommand};
use poph_mcp::catalogue::Catalogue;
use poph_mcp::catalogue::spec::{ToolSpec, Toolset};
use poph_mcp::executor::{
    ApiBody, ApiExecutor, ApiRequest, ApiResponse, ExecutorError, MultipartPart,
};
use poph_mcp::policy::{self, Effective, ExternalActions, Level};
use poph_mcp::server::{McpServer, RequestSettings, SettingsSource};
use poph_mcp::{prompts, resources};
use poph_types::Secret;
use rand_core::{OsRng, RngCore};
use reqwest13 as reqwest;
use rmcp::ServiceExt;
use rmcp::model::{Prompt, PromptArgument, Resource, ResourceTemplate};
use serde_json::{Value, json};

use crate::config;

const DEFAULT_TOKEN_ENV: &str = "POPH_MCP_TOKEN";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Subcommand)]
pub enum McpAction {
    #[command(
        about = "Serves MCP over standard input and output, forwarding tool calls to a running Harness server",
        after_help = "The bearer token is read from an environment variable and sent to the server's /admin/v1 API, which enforces the token's access level and organization isolation; use a REST token accepted by that API."
    )]
    Stdio(StdioArgs),
    #[command(
        about = "Prints the MCP catalogue (toolsets, tools, resources, prompts and exclusions)"
    )]
    Catalogue(CatalogueArgs),
}

#[derive(Debug, Args)]
pub struct StdioArgs {
    #[arg(
        long,
        value_name = "URL",
        help = "Base URL of the Harness server; https, or plain http for loopback hosts (127.0.0.1, localhost, ::1)"
    )]
    pub url: String,

    #[arg(
        long,
        default_value = DEFAULT_TOKEN_ENV,
        value_name = "NAME",
        help = "Name of the environment variable that holds the bearer token; the token is never accepted as an argument"
    )]
    pub token_env: String,

    #[arg(
        long,
        hide = true,
        value_name = "TOKEN",
        help = "Refused: pass the token through the environment variable named by --token-env"
    )]
    pub token: Option<String>,
}

#[derive(Debug, Args)]
pub struct CatalogueArgs {
    #[arg(
        long,
        default_value = "markdown",
        value_parser = ["json", "markdown"],
        help = "Output format"
    )]
    pub format: String,
}

pub fn run(action: McpAction, environment: &config::Environment) -> ExitCode {
    match action {
        McpAction::Catalogue(args) => run_catalogue(args),
        McpAction::Stdio(args) => run_stdio(args, environment),
    }
}

fn run_catalogue(args: CatalogueArgs) -> ExitCode {
    let catalogue = match local_catalogue() {
        Ok(catalogue) => catalogue,
        Err(error) => {
            eprintln!("poph mcp catalogue: {error}");
            return ExitCode::from(1);
        }
    };
    let text = if args.format == "json" {
        let document = catalogue_json(&catalogue);
        format!(
            "{}\n",
            serde_json::to_string_pretty(&document).unwrap_or_else(|_| "{}".to_string())
        )
    } else {
        catalogue_markdown(&catalogue)
    };
    let _ = std::io::stdout().write_all(text.as_bytes());
    ExitCode::SUCCESS
}

fn local_catalogue() -> Result<Catalogue, String> {
    let openapi = serde_json::to_value(poph_server::openapi())
        .map_err(|error| format!("could not serialize the OpenAPI document: {error}"))?;
    poph_server::mcp::catalogue_from_openapi(&openapi)
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn table_cell(text: &str) -> String {
    one_line(text).replace('|', "\\|")
}

fn optional_cell(text: Option<&str>) -> String {
    match text {
        Some(value) => table_cell(value),
        None => String::new(),
    }
}

fn inline_code(text: &str) -> String {
    if text.contains('`') {
        format!("`` {text} ``")
    } else {
        format!("`{text}`")
    }
}

fn tool_annotations_json(spec: &ToolSpec) -> Value {
    let annotations = spec.annotations();
    json!({
        "title": annotations.title,
        "read_only": annotations.read_only_hint.unwrap_or(false),
        "destructive": annotations.destructive_hint.unwrap_or(false),
        "idempotent": annotations.idempotent_hint.unwrap_or(false),
        "open_world": annotations.open_world_hint.unwrap_or(false),
    })
}

fn tool_json(spec: &ToolSpec) -> Value {
    let level = policy::required_level(spec);
    let operations: Vec<Value> = spec
        .operations()
        .map(|(method, path)| json!({"method": method, "path": path}))
        .collect();
    json!({
        "name": spec.name,
        "title": spec.title,
        "description": spec.description,
        "toolset": spec.toolset.id(),
        "method": spec.method.as_str().to_ascii_uppercase(),
        "path": spec.path_template,
        "operations": operations,
        "effect": spec.effect.to_string(),
        "level": level.as_str(),
        "annotations": tool_annotations_json(spec),
    })
}

fn resource_json(resource: &Resource) -> Value {
    json!({
        "uri": resource.uri,
        "name": resource.name,
        "title": resource.title,
        "description": resource.description,
        "mime_type": resource.mime_type,
    })
}

fn template_json(template: &ResourceTemplate) -> Value {
    json!({
        "uri_template": template.uri_template,
        "name": template.name,
        "title": template.title,
        "description": template.description,
        "mime_type": template.mime_type,
    })
}

fn prompt_argument_json(argument: &PromptArgument) -> Value {
    json!({
        "name": argument.name,
        "description": argument.description,
        "required": argument.required.unwrap_or(false),
    })
}

fn prompt_json(prompt: &Prompt) -> Value {
    let arguments: Vec<Value> = prompt
        .arguments
        .as_ref()
        .map(|arguments| arguments.iter().map(prompt_argument_json).collect())
        .unwrap_or_default();
    json!({
        "name": prompt.name,
        "title": prompt.title,
        "description": prompt.description,
        "arguments": arguments,
    })
}

fn toolset_tools(catalogue: &Catalogue, toolset: Toolset) -> usize {
    catalogue
        .specs()
        .filter(|spec| spec.toolset == toolset)
        .count()
}

fn toolsets_json(catalogue: &Catalogue) -> Vec<Value> {
    Toolset::ALL
        .iter()
        .map(|toolset| {
            json!({
                "id": toolset.id(),
                "description": toolset.description(),
                "default_enabled": toolset.default_enabled(),
                "default_writes_enabled": toolset.default_writes_enabled(),
                "tools": toolset_tools(catalogue, *toolset),
            })
        })
        .collect()
}

fn exclusions_json() -> Vec<Value> {
    Catalogue::exclusions()
        .iter()
        .map(|(method, path, reason)| json!({"method": method, "path": path, "reason": reason}))
        .collect()
}

fn catalogue_json(catalogue: &Catalogue) -> Value {
    let resources_list = resources::list();
    let templates_list = resources::templates();
    let prompts_list = prompts::list();
    let exclusions = exclusions_json();
    json!({
        "server": {
            "name": "pop-harness",
            "version": env!("CARGO_PKG_VERSION"),
        },
        "protocol_versions": poph_mcp::server::supported_protocol_versions(),
        "toolsets": toolsets_json(catalogue),
        "tools": catalogue.specs().map(tool_json).collect::<Vec<_>>(),
        "resources": resources_list.iter().map(resource_json).collect::<Vec<_>>(),
        "resource_templates": templates_list.iter().map(template_json).collect::<Vec<_>>(),
        "prompts": prompts_list.iter().map(prompt_json).collect::<Vec<_>>(),
        "exclusions": exclusions,
        "counts": {
            "toolsets": Toolset::ALL.len(),
            "tools": catalogue.len(),
            "resources": resources_list.len(),
            "resource_templates": templates_list.len(),
            "prompts": prompts_list.len(),
            "exclusions": Catalogue::exclusions().len(),
        },
    })
}

fn on_off(value: bool) -> &'static str {
    if value { "on" } else { "off" }
}

fn render_overview(out: &mut String, catalogue: &Catalogue) {
    let resources_list = resources::list();
    let templates_list = resources::templates();
    let prompts_list = prompts::list();
    let versions = poph_mcp::server::supported_protocol_versions();
    let preferred = versions
        .first()
        .map(|version| format!("{version} (preferred)"))
        .unwrap_or_default();
    let others = versions
        .iter()
        .skip(1)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    let protocols = if others.is_empty() {
        preferred
    } else {
        format!("{preferred}, {others}")
    };
    let _ = writeln!(out, "# MCP reference");
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "Generated by `poph mcp catalogue --format markdown`. Regenerate it with that command instead of editing it by hand."
    );
    let _ = writeln!(out);
    let _ = writeln!(out, "## Summary");
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "- Server: `pop-harness` `{}`",
        env!("CARGO_PKG_VERSION")
    );
    let _ = writeln!(out, "- Protocol versions: {protocols}");
    let _ = writeln!(out, "- Toolsets: {}", Toolset::ALL.len());
    let _ = writeln!(out, "- Tools: {}", catalogue.len());
    let _ = writeln!(out, "- Static resources: {}", resources_list.len());
    let _ = writeln!(out, "- Resource templates: {}", templates_list.len());
    let _ = writeln!(out, "- Prompts: {}", prompts_list.len());
    let _ = writeln!(out, "- Exclusions: {}", Catalogue::exclusions().len());
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "Levels run from `read` to `write`, `admin` and `platform`. Effects are `read`, `write`, `destructive` and `external`. The annotations follow the MCP tool annotation hints: read-only, destructive, idempotent and open-world."
    );
    let _ = writeln!(out);
}

fn render_toolsets(out: &mut String, catalogue: &Catalogue) {
    let _ = writeln!(out, "## Toolsets");
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "| Toolset | Description | Default reads | Default writes | Tools |"
    );
    let _ = writeln!(out, "| --- | --- | --- | --- | --- |");
    for toolset in Toolset::ALL {
        let _ = writeln!(
            out,
            "| `{}` | {} | {} | {} | {} |",
            toolset.id(),
            table_cell(toolset.description()),
            on_off(toolset.default_enabled()),
            on_off(toolset.default_writes_enabled()),
            toolset_tools(catalogue, toolset),
        );
    }
    let _ = writeln!(out);
}

fn render_tool(out: &mut String, spec: &ToolSpec) {
    let annotations = spec.annotations();
    let level = policy::required_level(spec);
    let _ = writeln!(out, "#### `{}`", spec.name);
    let _ = writeln!(out);
    let _ = writeln!(out, "- Title: {}", one_line(&spec.title));
    let _ = writeln!(out, "- Level: `{}`", level.as_str());
    let _ = writeln!(out, "- Effect: `{}`", spec.effect);
    let _ = writeln!(
        out,
        "- Annotations: read-only `{}`, destructive `{}`, idempotent `{}`, open-world `{}`",
        annotations.read_only_hint.unwrap_or(false),
        annotations.destructive_hint.unwrap_or(false),
        annotations.idempotent_hint.unwrap_or(false),
        annotations.open_world_hint.unwrap_or(false),
    );
    let operations: Vec<String> = spec
        .operations()
        .map(|(method, path)| inline_code(&format!("{method} {path}")))
        .collect();
    let _ = writeln!(out, "- Operations: {}", operations.join(", "));
    let _ = writeln!(out, "- Description: {}", one_line(&spec.description));
    let _ = writeln!(out);
}

fn render_tools(out: &mut String, catalogue: &Catalogue) {
    let _ = writeln!(out, "## Tools");
    let _ = writeln!(out);
    for toolset in Toolset::ALL {
        let specs: Vec<&ToolSpec> = catalogue
            .specs()
            .filter(|spec| spec.toolset == toolset)
            .collect();
        if specs.is_empty() {
            continue;
        }
        let _ = writeln!(out, "### `{}`", toolset.id());
        let _ = writeln!(out);
        let _ = writeln!(out, "{}", one_line(toolset.description()));
        let _ = writeln!(out);
        for spec in specs {
            render_tool(out, spec);
        }
    }
}

fn render_resources(out: &mut String) {
    let _ = writeln!(out, "## Resources");
    let _ = writeln!(out);
    let _ = writeln!(out, "### Static resources");
    let _ = writeln!(out);
    let _ = writeln!(out, "| URI | Name | Title | MIME type | Description |");
    let _ = writeln!(out, "| --- | --- | --- | --- | --- |");
    for resource in resources::list() {
        let _ = writeln!(
            out,
            "| {} | `{}` | {} | {} | {} |",
            inline_code(&resource.uri),
            resource.name,
            optional_cell(resource.title.as_deref()),
            resource
                .mime_type
                .as_deref()
                .map(inline_code)
                .unwrap_or_default(),
            optional_cell(resource.description.as_deref()),
        );
    }
    let _ = writeln!(out);
    let _ = writeln!(out, "### Resource templates");
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "| URI template | Name | Title | MIME type | Description |"
    );
    let _ = writeln!(out, "| --- | --- | --- | --- | --- |");
    for template in resources::templates() {
        let _ = writeln!(
            out,
            "| {} | `{}` | {} | {} | {} |",
            inline_code(&template.uri_template),
            template.name,
            optional_cell(template.title.as_deref()),
            template
                .mime_type
                .as_deref()
                .map(inline_code)
                .unwrap_or_default(),
            optional_cell(template.description.as_deref()),
        );
    }
    let _ = writeln!(out);
}

fn render_prompts(out: &mut String) {
    let _ = writeln!(out, "## Prompts");
    let _ = writeln!(out);
    for prompt in prompts::list() {
        let _ = writeln!(out, "### `{}`", prompt.name);
        let _ = writeln!(out);
        if let Some(title) = prompt.title.as_deref() {
            let _ = writeln!(out, "- Title: {}", one_line(title));
        }
        if let Some(description) = prompt.description.as_deref() {
            let _ = writeln!(out, "- Description: {}", one_line(description));
        }
        let arguments = prompt.arguments.as_deref().unwrap_or_default();
        if arguments.is_empty() {
            let _ = writeln!(out, "- Arguments: none");
        } else {
            let _ = writeln!(out, "- Arguments:");
            for argument in arguments {
                let required = argument.required.unwrap_or(false);
                let label = if required { "required" } else { "optional" };
                let description = argument
                    .description
                    .as_deref()
                    .map(one_line)
                    .unwrap_or_default();
                if description.is_empty() {
                    let _ = writeln!(out, "  - `{}` ({label})", argument.name);
                } else {
                    let _ = writeln!(out, "  - `{}` ({label}): {description}", argument.name);
                }
            }
        }
        let _ = writeln!(out);
    }
}

fn render_exclusions(out: &mut String) {
    let _ = writeln!(out, "## Exclusions");
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "OpenAPI operations that are not exposed as MCP tools or resources, with the reason."
    );
    let _ = writeln!(out);
    let _ = writeln!(out, "| Method | Path | Reason |");
    let _ = writeln!(out, "| --- | --- | --- |");
    for (method, path, reason) in Catalogue::exclusions() {
        let _ = writeln!(
            out,
            "| `{method}` | {} | {} |",
            inline_code(path),
            table_cell(reason)
        );
    }
    let _ = writeln!(out);
}

fn catalogue_markdown(catalogue: &Catalogue) -> String {
    let mut out = String::new();
    render_overview(&mut out, catalogue);
    render_toolsets(&mut out, catalogue);
    render_tools(&mut out, catalogue);
    render_resources(&mut out);
    render_prompts(&mut out);
    render_exclusions(&mut out);
    out
}

fn validate_base_url(raw: &str) -> Result<String, String> {
    let url =
        reqwest::Url::parse(raw).map_err(|_| "the --url value is not a valid URL".to_string())?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err(
            "the URL must not carry credentials; pass the token through the environment variable"
                .to_string(),
        );
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err("the URL must not carry a query or a fragment".to_string());
    }
    let host = url
        .host_str()
        .ok_or_else(|| "the URL has no host".to_string())?
        .to_ascii_lowercase();
    let loopback = matches!(host.as_str(), "127.0.0.1" | "localhost" | "::1" | "[::1]");
    match url.scheme() {
        "https" => {}
        "http" if loopback => {}
        "http" => {
            return Err(format!(
                "plain http is allowed only for loopback hosts (127.0.0.1, localhost, ::1); use https for `{host}`"
            ));
        }
        scheme => {
            return Err(format!(
                "unsupported URL scheme `{scheme}`; use https or loopback http"
            ));
        }
    }
    let mut base = url.to_string();
    while base.ends_with('/') {
        base.pop();
    }
    Ok(base)
}

fn build_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .connect_timeout(REQUEST_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|error| format!("could not build the HTTP client: {}", error.without_url()))
}

fn bearer(token: &Secret) -> String {
    format!("Bearer {}", token.expose())
}

async fn fetch_catalogue(
    client: &reqwest::Client,
    base: &str,
    token: &Secret,
) -> Result<Catalogue, String> {
    let url = format!("{base}/openapi.json");
    let response = client
        .get(&url)
        .header(reqwest::header::ACCEPT, "application/json")
        .header(reqwest::header::AUTHORIZATION, bearer(token))
        .send()
        .await
        .map_err(|error| {
            format!(
                "could not fetch the OpenAPI document: {}",
                error.without_url()
            )
        })?;
    let status = response.status();
    if status.as_u16() == 401 {
        return Err(
            "the server rejected the token with HTTP 401; use a token accepted by /admin/v1"
                .to_string(),
        );
    }
    if !status.is_success() {
        return Err(format!(
            "could not fetch the OpenAPI document: HTTP {}",
            status.as_u16()
        ));
    }
    let body = response.bytes().await.map_err(|error| {
        format!(
            "could not read the OpenAPI document: {}",
            error.without_url()
        )
    })?;
    let openapi: Value = serde_json::from_slice(&body)
        .map_err(|_| "the server answered an invalid JSON OpenAPI document".to_string())?;
    poph_server::mcp::catalogue_from_openapi(&openapi)
}

async fn resolve_org(
    client: &reqwest::Client,
    base: &str,
    token: &Secret,
) -> Result<Option<String>, String> {
    let url = format!("{base}/admin/v1/orgs");
    let response = client
        .get(&url)
        .header(reqwest::header::ACCEPT, "application/json")
        .header(reqwest::header::AUTHORIZATION, bearer(token))
        .send()
        .await
        .map_err(|error| {
            format!(
                "could not resolve the organization of the token: {}",
                error.without_url()
            )
        })?;
    let status = response.status();
    if status.as_u16() == 401 {
        return Err(
            "the server rejected the token with HTTP 401; use a token accepted by /admin/v1"
                .to_string(),
        );
    }
    if !status.is_success() {
        return Ok(None);
    }
    let body = response.bytes().await.map_err(|error| {
        format!(
            "could not read the organization list: {}",
            error.without_url()
        )
    })?;
    let value: Value = serde_json::from_slice(&body)
        .map_err(|_| "the server answered an invalid JSON organization list".to_string())?;
    let items = value
        .get("items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let has_next = value
        .get("next_cursor")
        .and_then(Value::as_str)
        .is_some_and(|cursor| !cursor.is_empty());
    if items.len() == 1
        && !has_next
        && let Some(id) = items[0].get("id").and_then(Value::as_str)
    {
        return Ok(Some(id.to_owned()));
    }
    Ok(None)
}

struct RemoteExecutor {
    base: String,
    client: reqwest::Client,
    token: Secret,
}

fn header_value<'a>(value: &'a str, field: &str) -> Result<&'a str, ExecutorError> {
    if value.contains('\r') || value.contains('\n') || value.contains('"') {
        return Err(ExecutorError::InvalidRequest(format!(
            "the multipart {field} contains illegal characters"
        )));
    }
    Ok(value)
}

fn encode_multipart(parts: &[MultipartPart]) -> Result<(String, Vec<u8>), ExecutorError> {
    let mut random = [0_u8; 16];
    OsRng.fill_bytes(&mut random);
    let mut boundary = String::from("poph-mcp-");
    for byte in random {
        boundary.push_str(&format!("{byte:02x}"));
    }
    let mut body = Vec::new();
    for part in parts {
        let name = header_value(&part.name, "part name")?;
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        match part.filename.as_deref() {
            Some(filename) => {
                let filename = header_value(filename, "filename")?;
                body.extend_from_slice(
                    format!(
                        "Content-Disposition: form-data; name=\"{name}\"; filename=\"{filename}\"\r\n"
                    )
                    .as_bytes(),
                );
            }
            None => {
                body.extend_from_slice(
                    format!("Content-Disposition: form-data; name=\"{name}\"\r\n").as_bytes(),
                );
            }
        }
        if let Some(content_type) = part.content_type.as_deref() {
            let content_type = header_value(content_type, "content type")?;
            body.extend_from_slice(format!("Content-Type: {content_type}\r\n").as_bytes());
        }
        body.extend_from_slice(b"\r\n");
        body.extend_from_slice(&part.data);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    Ok((boundary, body))
}

#[async_trait]
impl ApiExecutor for RemoteExecutor {
    async fn call(&self, request: ApiRequest) -> Result<ApiResponse, ExecutorError> {
        let mut url =
            reqwest::Url::parse(&format!("{}{}", self.base, request.path)).map_err(|_| {
                ExecutorError::InvalidRequest(
                    "the tool path could not be turned into a URL".to_owned(),
                )
            })?;
        if !request.query.is_empty() {
            let mut pairs = url.query_pairs_mut();
            for (name, value) in &request.query {
                pairs.append_pair(name, value);
            }
        }
        let method = reqwest::Method::from_bytes(request.method.as_str().as_bytes())
            .map_err(|_| ExecutorError::InvalidRequest("the tool method is invalid".to_owned()))?;
        let mut builder = self
            .client
            .request(method, url)
            .header(reqwest::header::ACCEPT, "application/json");
        for (name, value) in &request.headers {
            let parsed =
                reqwest::header::HeaderName::from_bytes(name.as_bytes()).map_err(|_| {
                    ExecutorError::InvalidRequest("the tool sent an invalid header name".to_owned())
                })?;
            if !parsed.as_str().eq_ignore_ascii_case("If-Match") {
                return Err(ExecutorError::InvalidRequest(format!(
                    "header `{parsed}` is not allowed on tool requests"
                )));
            }
            let value = reqwest::header::HeaderValue::from_str(value).map_err(|_| {
                ExecutorError::InvalidRequest("the tool sent an invalid header value".to_owned())
            })?;
            builder = builder.header(parsed, value);
        }
        let authorization = request.authorization.as_ref().unwrap_or(&self.token);
        builder = builder.header(reqwest::header::AUTHORIZATION, bearer(authorization));
        builder = match &request.body {
            ApiBody::Empty => builder,
            ApiBody::Json(value) => builder.json(value),
            ApiBody::Multipart(parts) => {
                let (boundary, bytes) = encode_multipart(parts)?;
                builder
                    .header(
                        reqwest::header::CONTENT_TYPE,
                        format!("multipart/form-data; boundary={boundary}"),
                    )
                    .body(bytes)
            }
            ApiBody::Raw(data, content_type) => builder
                .header(reqwest::header::CONTENT_TYPE, content_type.clone())
                .body(data.clone()),
        };
        let response = builder.send().await.map_err(|error| {
            ExecutorError::Transport(format!("HTTP request failed: {}", error.without_url()))
        })?;
        let status = response.status().as_u16();
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let body = response.bytes().await.map_err(|error| {
            ExecutorError::Transport(format!(
                "could not read the HTTP response: {}",
                error.without_url()
            ))
        })?;
        Ok(ApiResponse {
            status,
            content_type,
            body: body.to_vec(),
        })
    }
}

struct BridgeSettings {
    org_id: Option<String>,
    authorization: Secret,
}

impl SettingsSource for BridgeSettings {
    fn settings(&self) -> RequestSettings {
        let effective = Effective::for_level(Level::Platform)
            .with_write_toolsets(Toolset::ALL)
            .with_external_actions(ExternalActions::Off);
        RequestSettings {
            enabled: true,
            effective,
            org_id: self.org_id.clone(),
            authorization: Some(self.authorization.clone()),
            actor: "mcp-stdio".to_string(),
            actor_kind: "mcp_stdio".to_string(),
            platform_authority: false,
            url_toolsets: None,
        }
    }
}

fn run_stdio(args: StdioArgs, environment: &config::Environment) -> ExitCode {
    if args.token.is_some() {
        eprintln!(
            "poph mcp stdio: refusing a token given as an argument; set the environment variable named by --token-env instead"
        );
        return ExitCode::from(2);
    }
    let token_env = args.token_env.trim();
    if token_env.is_empty() {
        eprintln!("poph mcp stdio: --token-env needs a variable name");
        return ExitCode::from(2);
    }
    let Some(token_value) = environment
        .get(token_env)
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
    else {
        eprintln!(
            "poph mcp stdio: environment variable {token_env} is not set; export the token there or name another variable with --token-env"
        );
        return ExitCode::from(2);
    };
    let base = match validate_base_url(&args.url) {
        Ok(base) => base,
        Err(error) => {
            eprintln!("poph mcp stdio: {error}");
            return ExitCode::from(2);
        }
    };
    let client = match build_client() {
        Ok(client) => client,
        Err(error) => {
            eprintln!("poph mcp stdio: {error}");
            return ExitCode::from(1);
        }
    };
    let token = Secret::new(token_value.to_string());
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("poph mcp stdio: could not start the runtime: {error}");
            return ExitCode::from(1);
        }
    };
    runtime.block_on(async move {
        let catalogue = match fetch_catalogue(&client, &base, &token).await {
            Ok(catalogue) => catalogue,
            Err(error) => {
                eprintln!("poph mcp stdio: {error}");
                return ExitCode::from(1);
            }
        };
        let org_id = match resolve_org(&client, &base, &token).await {
            Ok(org_id) => org_id,
            Err(error) => {
                eprintln!("poph mcp stdio: {error}");
                return ExitCode::from(1);
            }
        };
        let executor = Arc::new(RemoteExecutor {
            base,
            client,
            token: token.clone(),
        });
        let settings = Arc::new(BridgeSettings {
            org_id,
            authorization: token,
        });
        let server = McpServer::new(catalogue, executor, settings);
        let service = match server.serve(rmcp::transport::stdio()).await {
            Ok(service) => service,
            Err(error) => {
                eprintln!("poph mcp stdio: {error}");
                return ExitCode::from(1);
            }
        };
        if let Err(error) = service.waiting().await {
            eprintln!("poph mcp stdio: {error}");
            return ExitCode::from(1);
        }
        ExitCode::SUCCESS
    })
}
