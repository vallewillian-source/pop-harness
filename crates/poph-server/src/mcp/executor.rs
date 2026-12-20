use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use axum::http::Request;
use axum::http::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE};
use poph_mcp::executor::{
    ApiBody, ApiExecutor, ApiRequest, ApiResponse, ExecutorError, MultipartPart,
};
use rand_core::{OsRng, RngCore};
use tower::ServiceExt;

const MAX_INNER_RESPONSE_BYTES: usize = 128 * 1024 * 1024;

#[derive(Clone)]
pub struct InProcessExecutor {
    router: Router,
}

impl InProcessExecutor {
    pub fn new(router: Router) -> Self {
        Self { router }
    }
}

fn encode_component(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.as_bytes() {
        let safe = byte.is_ascii_alphanumeric() || matches!(*byte, b'-' | b'_' | b'.' | b'~');
        if safe {
            out.push(*byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn build_target(path: &str, query: &[(String, String)]) -> Result<String, ExecutorError> {
    if path.chars().any(char::is_whitespace) {
        return Err(ExecutorError::InvalidRequest(
            "the tool path contains whitespace".to_owned(),
        ));
    }
    let path = if path.starts_with('/') {
        path.to_owned()
    } else {
        format!("/{path}")
    };
    if query.is_empty() {
        return Ok(path);
    }
    let pairs: Vec<String> = query
        .iter()
        .map(|(name, value)| format!("{}={}", encode_component(name), encode_component(value)))
        .collect();
    Ok(format!("{path}?{}", pairs.join("&")))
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
impl ApiExecutor for InProcessExecutor {
    async fn call(&self, request: ApiRequest) -> Result<ApiResponse, ExecutorError> {
        let target = build_target(&request.path, &request.query)?;
        let mut builder = Request::builder().method(request.method).uri(target);
        let body = match request.body {
            ApiBody::Empty => Body::empty(),
            ApiBody::Json(value) => {
                let bytes = serde_json::to_vec(&value).map_err(|error| {
                    ExecutorError::InvalidRequest(format!("could not serialize the body: {error}"))
                })?;
                builder = builder.header(CONTENT_TYPE, "application/json");
                Body::from(bytes)
            }
            ApiBody::Multipart(parts) => {
                let (boundary, bytes) = encode_multipart(&parts)?;
                builder = builder.header(
                    CONTENT_TYPE,
                    format!("multipart/form-data; boundary={boundary}"),
                );
                Body::from(bytes)
            }
            ApiBody::Raw(data, content_type) => {
                builder = builder.header(CONTENT_TYPE, content_type);
                Body::from(data)
            }
        };
        builder = builder.header(ACCEPT, "application/json");
        for (name, value) in &request.headers {
            let name = axum::http::HeaderName::from_bytes(name.as_bytes()).map_err(|_| {
                ExecutorError::InvalidRequest("the tool sent an invalid header name".to_owned())
            })?;
            if !name.as_str().eq_ignore_ascii_case("If-Match") {
                return Err(ExecutorError::InvalidRequest(format!(
                    "header `{name}` is not allowed on tool requests"
                )));
            }
            let value = axum::http::HeaderValue::from_str(value).map_err(|_| {
                ExecutorError::InvalidRequest("the tool sent an invalid header value".to_owned())
            })?;
            builder = builder.header(name, value);
        }
        if let Some(authorization) = request.authorization.as_ref() {
            builder = builder.header(AUTHORIZATION, authorization.expose());
        }
        let mut built = builder
            .body(body)
            .map_err(|error| ExecutorError::InvalidRequest(error.to_string()))?;
        built.extensions_mut().insert(crate::api::McpOrigin);
        let response = super::audit::with_audit_via(self.router.clone().oneshot(built))
            .await
            .map_err(|never| match never {})?;
        let status = response.status().as_u16();
        let content_type = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let body = axum::body::to_bytes(response.into_body(), MAX_INNER_RESPONSE_BYTES)
            .await
            .map_err(|error| {
                ExecutorError::Transport(format!("could not read the inner response: {error}"))
            })?;
        Ok(ApiResponse {
            status,
            content_type,
            body: body.to_vec(),
        })
    }
}
