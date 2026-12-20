use std::collections::{BTreeMap, BTreeSet};

use http::Method;
use serde_json::{Map, Value, json};
use thiserror::Error;

use crate::catalogue::spec::{BodyArg, HeaderArg, PathVariant, UploadArg};

pub const JSON_SCHEMA_2020_12: &str = "https://json-schema.org/draft/2020-12/schema";

#[derive(Clone, Copy, Debug, Default)]
pub struct InputArgs<'a> {
    pub headers: &'a [HeaderArg],
    pub path_variants: &'a [PathVariant],
    pub body_args: &'a [BodyArg],
    pub uploads: &'a [UploadArg],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SchemaLimits {
    pub max_defs: usize,
    pub max_schema_bytes: usize,
}

impl Default for SchemaLimits {
    fn default() -> Self {
        Self {
            max_defs: 128,
            max_schema_bytes: 256 * 1024,
        }
    }
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum SchemaError {
    #[error("operation {method} {path} is not in the OpenAPI document")]
    UnknownOperation { method: String, path: String },
    #[error("unsupported schema reference: {0}")]
    UnsupportedRef(String),
    #[error("schema reference target not found: {0}")]
    MissingRef(String),
    #[error("schema definition limit exceeded (max {max})")]
    DefLimit { max: usize },
    #[error("schema size limit exceeded ({size} bytes, max {max})")]
    SchemaTooLarge { size: usize, max: usize },
    #[error("invalid OpenAPI document: {0}")]
    InvalidOpenApi(String),
}

fn operation<'a>(
    openapi: &'a Value,
    method: &Method,
    path_template: &str,
) -> Result<&'a Value, SchemaError> {
    let method_key = method.as_str().to_ascii_lowercase();
    openapi
        .get("paths")
        .and_then(Value::as_object)
        .and_then(|paths| paths.get(path_template))
        .and_then(Value::as_object)
        .and_then(|item| item.get(&method_key))
        .filter(|value| value.is_object())
        .ok_or_else(|| SchemaError::UnknownOperation {
            method: method.as_str().to_string(),
            path: path_template.to_string(),
        })
}

fn decode_pointer(reference: &str) -> Result<Vec<String>, SchemaError> {
    if reference == "#" {
        return Ok(Vec::new());
    }
    let Some(rest) = reference.strip_prefix("#/") else {
        return Err(SchemaError::UnsupportedRef(reference.to_string()));
    };
    Ok(rest
        .split('/')
        .map(|token| token.replace("~1", "/").replace("~0", "~"))
        .collect())
}

fn resolve_pointer<'a>(root: &'a Value, tokens: &[String]) -> Option<&'a Value> {
    let mut current = root;
    for token in tokens {
        match current {
            Value::Object(map) => current = map.get(token)?,
            Value::Array(items) => current = items.get(token.parse::<usize>().ok()?)?,
            _ => return None,
        }
    }
    Some(current)
}

fn resolve_component<'a>(openapi: &'a Value, value: &'a Value) -> Result<&'a Value, SchemaError> {
    let mut current = value;
    let mut seen = Vec::new();
    while let Some(reference) = current.get("$ref").and_then(Value::as_str) {
        if seen.iter().any(|item: &String| item == reference) {
            return Err(SchemaError::UnsupportedRef(reference.to_string()));
        }
        seen.push(reference.to_string());
        let tokens = decode_pointer(reference)?;
        current = resolve_pointer(openapi, &tokens)
            .ok_or_else(|| SchemaError::MissingRef(reference.to_string()))?;
    }
    Ok(current)
}

fn sanitize_def_name(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '_' || character == '-' {
                character
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "schema".to_string()
    } else {
        cleaned
    }
}

struct RefContext<'a> {
    openapi: &'a Value,
    limits: &'a SchemaLimits,
    defs: Map<String, Value>,
    ref_names: BTreeMap<String, String>,
}

impl<'a> RefContext<'a> {
    fn new(openapi: &'a Value, limits: &'a SchemaLimits) -> Self {
        Self {
            openapi,
            limits,
            defs: Map::new(),
            ref_names: BTreeMap::new(),
        }
    }

    fn define(&mut self, reference: &str) -> Result<String, SchemaError> {
        if let Some(name) = self.ref_names.get(reference) {
            return Ok(name.clone());
        }
        let tokens = decode_pointer(reference)?;
        let target = resolve_pointer(self.openapi, &tokens)
            .ok_or_else(|| SchemaError::MissingRef(reference.to_string()))?;
        let base = tokens
            .last()
            .map(|token| sanitize_def_name(token))
            .unwrap_or_else(|| "schema".to_string());
        let mut name = base.clone();
        let mut counter = 2;
        while self.defs.contains_key(&name) {
            name = format!("{base}_{counter}");
            counter += 1;
        }
        if self.defs.len() >= self.limits.max_defs {
            return Err(SchemaError::DefLimit {
                max: self.limits.max_defs,
            });
        }
        self.defs.insert(name.clone(), Value::Object(Map::new()));
        self.ref_names.insert(reference.to_string(), name.clone());
        let resolved = self.inline(target)?;
        self.defs.insert(name.clone(), resolved);
        Ok(name)
    }

    fn inline(&mut self, schema: &Value) -> Result<Value, SchemaError> {
        match schema {
            Value::Object(map) => {
                if let Some(Value::String(reference)) = map.get("$ref") {
                    let name = self.define(reference)?;
                    let mut out = Map::new();
                    out.insert(
                        "$ref".to_string(),
                        Value::String(format!("#/$defs/{}", sanitize_def_name(&name))),
                    );
                    for (key, value) in map {
                        if key != "$ref" {
                            out.insert(key.clone(), self.inline(value)?);
                        }
                    }
                    return Ok(Value::Object(out));
                }
                let mut out = Map::new();
                for (key, value) in map {
                    out.insert(key.clone(), self.inline(value)?);
                }
                Ok(Value::Object(out))
            }
            Value::Array(items) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    out.push(self.inline(item)?);
                }
                Ok(Value::Array(out))
            }
            other => Ok(other.clone()),
        }
    }

    fn take_defs(&mut self) -> Map<String, Value> {
        std::mem::take(&mut self.defs)
    }
}

fn pick_content(content: Option<&Map<String, Value>>) -> Option<(String, &Value)> {
    let content = content?;
    if let Some(media) = content.get("application/json") {
        return Some(("application/json".to_string(), media));
    }
    if let Some((media_type, media)) = content
        .iter()
        .find(|(media_type, _)| media_type.ends_with("+json") || media_type.contains("json"))
    {
        return Some((media_type.clone(), media));
    }
    if let Some(media) = content.get("multipart/form-data") {
        return Some(("multipart/form-data".to_string(), media));
    }
    content
        .iter()
        .next()
        .map(|(media_type, media)| (media_type.clone(), media))
}

fn transform_multipart_property(schema: &mut Value, name: &str) {
    let Some(map) = schema.as_object_mut() else {
        return;
    };
    if map.get("format").and_then(Value::as_str) == Some("binary") {
        map.remove("format");
        map.insert("type".to_string(), Value::String("string".to_string()));
        map.insert(
            "contentEncoding".to_string(),
            Value::String("base64".to_string()),
        );
        if matches!(name, "file" | "content" | "avatar") && !map.contains_key("description") {
            map.insert(
                "description".to_string(),
                Value::String("Base64-encoded file content.".to_string()),
            );
        }
    }
}

fn ensure_size(schema: &Map<String, Value>, limits: &SchemaLimits) -> Result<(), SchemaError> {
    let size = serde_json::to_string(schema)
        .map_err(|error| SchemaError::InvalidOpenApi(error.to_string()))?
        .len();
    if size > limits.max_schema_bytes {
        return Err(SchemaError::SchemaTooLarge {
            size,
            max: limits.max_schema_bytes,
        });
    }
    Ok(())
}

pub fn derive_input_schema(
    openapi: &Value,
    method: &Method,
    path_template: &str,
    response_format: bool,
    limits: &SchemaLimits,
) -> Result<Map<String, Value>, SchemaError> {
    derive_input_schema_with_args(
        openapi,
        method,
        path_template,
        InputArgs::default(),
        response_format,
        limits,
    )
}

pub fn derive_input_schema_with_args(
    openapi: &Value,
    method: &Method,
    path_template: &str,
    args: InputArgs<'_>,
    response_format: bool,
    limits: &SchemaLimits,
) -> Result<Map<String, Value>, SchemaError> {
    let path_item = openapi
        .get("paths")
        .and_then(Value::as_object)
        .and_then(|paths| paths.get(path_template))
        .and_then(Value::as_object)
        .ok_or_else(|| SchemaError::UnknownOperation {
            method: method.as_str().to_string(),
            path: path_template.to_string(),
        })?;
    let operation = operation(openapi, method, path_template)?;
    let mut context = RefContext::new(openapi, limits);
    let mut properties = Map::new();
    let mut required = BTreeSet::new();
    let mut parameters: BTreeMap<(String, String), &Value> = BTreeMap::new();
    for source in [path_item.get("parameters"), operation.get("parameters")] {
        if let Some(Value::Array(list)) = source {
            for raw in list {
                let parameter = resolve_component(openapi, raw)?;
                let Some(name) = parameter.get("name").and_then(Value::as_str) else {
                    continue;
                };
                let Some(location) = parameter.get("in").and_then(Value::as_str) else {
                    continue;
                };
                parameters.insert((location.to_string(), name.to_string()), parameter);
            }
        }
    }
    for ((location, name), parameter) in parameters {
        let header_mapping = if location == "header" {
            args.headers
                .iter()
                .find(|mapping| mapping.header.eq_ignore_ascii_case(&name))
        } else {
            None
        };
        if location != "path" && location != "query" && header_mapping.is_none() {
            continue;
        }
        let mut parameter_schema = if let Some(schema) = parameter.get("schema") {
            context.inline(schema)?
        } else if let Some(schema) = parameter
            .get("content")
            .and_then(|content| content.get("application/json"))
            .and_then(|media| media.get("schema"))
        {
            context.inline(schema)?
        } else {
            json!({"type": "string"})
        };
        let mapped_description = header_mapping.and_then(|mapping| mapping.description.as_deref());
        let parameter_description = parameter.get("description").and_then(Value::as_str);
        if let Some(map) = parameter_schema.as_object_mut() {
            if let Some(description) = mapped_description {
                map.insert(
                    "description".to_string(),
                    Value::String(description.to_string()),
                );
            } else if let Some(description) = parameter_description
                && !map.contains_key("description")
            {
                map.insert(
                    "description".to_string(),
                    Value::String(description.to_string()),
                );
            }
        }
        let property_name = header_mapping
            .map(|mapping| mapping.argument.clone())
            .unwrap_or(name);
        let is_required = if location == "path" {
            property_name != "org_id"
        } else {
            parameter.get("required").and_then(Value::as_bool) == Some(true)
        };
        if is_required {
            required.insert(property_name.clone());
        }
        properties.insert(property_name, parameter_schema);
    }
    if let Some(raw_body) = operation.get("requestBody") {
        let body = resolve_component(openapi, raw_body)?;
        let content = body.get("content").and_then(Value::as_object);
        if let Some((media_type, media)) = pick_content(content)
            && let Some(raw_schema) = media.get("schema")
        {
            let multipart = media_type.starts_with("multipart/");
            let resolved_schema = resolve_component(openapi, raw_schema)?;
            let is_object = resolved_schema
                .get("type")
                .and_then(Value::as_str)
                .is_some_and(|kind| kind == "object")
                || resolved_schema
                    .get("properties")
                    .is_some_and(Value::is_object);
            let mut merged = false;
            if is_object {
                if let Some(body_properties) =
                    resolved_schema.get("properties").and_then(Value::as_object)
                {
                    merged = true;
                    for (property_name, property_schema) in body_properties {
                        let mut transformed = context.inline(property_schema)?;
                        if multipart {
                            transform_multipart_property(&mut transformed, property_name);
                        }
                        properties.insert(property_name.clone(), transformed);
                    }
                }
                if let Some(Value::Array(body_required)) = resolved_schema.get("required") {
                    for item in body_required {
                        if let Some(name) = item.as_str() {
                            required.insert(name.to_string());
                        }
                    }
                }
            }
            if !merged {
                let transformed = context.inline(resolved_schema)?;
                properties.insert("body".to_string(), transformed);
                if body.get("required").and_then(Value::as_bool) == Some(true) {
                    required.insert("body".to_string());
                }
            }
        }
    }
    required.remove("org_id");
    if let Some(upload) = args.uploads.first()
        && properties.contains_key("body")
        && !properties.contains_key(&upload.argument)
    {
        if let Some(mut body_schema) = properties.remove("body") {
            transform_multipart_property(&mut body_schema, &upload.argument);
            properties.insert(upload.argument.clone(), body_schema);
        }
        if required.remove("body") && !upload.optional {
            required.insert(upload.argument.clone());
        }
    }
    for variant in args.path_variants {
        required.remove(&variant.argument);
        let entry = properties
            .entry(variant.argument.clone())
            .or_insert_with(|| json!({"type": "string"}));
        if let Some(map) = entry.as_object_mut() {
            if !map.contains_key("type") {
                map.insert("type".to_string(), Value::String("string".to_string()));
            }
            if let Some(description) = &variant.description {
                map.insert(
                    "description".to_string(),
                    Value::String(description.clone()),
                );
            }
        }
    }
    for body_arg in args.body_args {
        required.remove(&body_arg.argument);
        if body_arg.argument == body_arg.field && body_arg.description.is_none() {
            continue;
        }
        let mut schema = properties
            .get(&body_arg.field)
            .cloned()
            .unwrap_or_else(|| json!({"type": "string"}));
        if let Some(description) = &body_arg.description
            && let Some(map) = schema.as_object_mut()
        {
            map.insert(
                "description".to_string(),
                Value::String(description.clone()),
            );
        }
        properties.insert(body_arg.argument.clone(), schema);
    }
    if !properties.contains_key("org_id") {
        properties.insert(
            "org_id".to_string(),
            json!({
                "type": "string",
                "description": "Organization identifier. Defaults to the caller's organization."
            }),
        );
    }
    if response_format {
        properties.insert(
            "response_format".to_string(),
            json!({
                "type": "string",
                "enum": ["concise", "detailed"],
                "description": "Response detail level; concise omits large fields."
            }),
        );
    }
    let mut schema = Map::new();
    schema.insert(
        "$schema".to_string(),
        Value::String(JSON_SCHEMA_2020_12.to_string()),
    );
    schema.insert("type".to_string(), Value::String("object".to_string()));
    schema.insert("properties".to_string(), Value::Object(properties));
    if !required.is_empty() {
        schema.insert(
            "required".to_string(),
            Value::Array(required.into_iter().map(Value::String).collect()),
        );
    }
    let defs = context.take_defs();
    if !defs.is_empty() {
        schema.insert("$defs".to_string(), Value::Object(defs));
    }
    ensure_size(&schema, limits)?;
    Ok(schema)
}

pub fn add_required_integer_argument(
    schema: &mut Map<String, Value>,
    name: &str,
    description: &str,
) {
    if let Some(properties) = schema.get_mut("properties").and_then(Value::as_object_mut) {
        properties.insert(
            name.to_string(),
            json!({
                "type": "integer",
                "minimum": 0,
                "description": description,
            }),
        );
    }
    let required = schema
        .entry("required".to_string())
        .or_insert_with(|| Value::Array(Vec::new()));
    if let Some(items) = required.as_array_mut()
        && !items.iter().any(|item| item.as_str() == Some(name))
    {
        items.push(Value::String(name.to_string()));
    }
}

pub fn derive_output_schema(
    openapi: &Value,
    method: &Method,
    path_template: &str,
    limits: &SchemaLimits,
) -> Result<Option<Map<String, Value>>, SchemaError> {
    let operation = operation(openapi, method, path_template)?;
    let Some(responses) = operation.get("responses").and_then(Value::as_object) else {
        return Ok(None);
    };
    let mut statuses: Vec<(u16, &Value)> = responses
        .iter()
        .filter_map(|(status, response)| {
            let code = status.parse::<u16>().ok()?;
            (200..300).contains(&code).then_some((code, response))
        })
        .collect();
    statuses.sort_by_key(|(code, _)| *code);
    for (_, raw_response) in statuses {
        let response = resolve_component(openapi, raw_response)?;
        let content = response.get("content").and_then(Value::as_object);
        let Some((_, media)) = pick_content(content) else {
            continue;
        };
        let Some(raw_schema) = media.get("schema") else {
            continue;
        };
        let mut context = RefContext::new(openapi, limits);
        let inlined = context.inline(raw_schema)?;
        let mut schema = match inlined {
            Value::Object(map) => map,
            Value::Bool(true) => Map::new(),
            Value::Bool(false) => {
                return Err(SchemaError::InvalidOpenApi(
                    "response schema cannot be false".to_string(),
                ));
            }
            _ => {
                return Err(SchemaError::InvalidOpenApi(
                    "response schema must be an object".to_string(),
                ));
            }
        };
        schema
            .entry("$schema".to_string())
            .or_insert_with(|| Value::String(JSON_SCHEMA_2020_12.to_string()));
        let defs = context.take_defs();
        if !defs.is_empty() {
            schema.insert("$defs".to_string(), Value::Object(defs));
        }
        ensure_size(&schema, limits)?;
        return Ok(Some(schema));
    }
    Ok(None)
}
