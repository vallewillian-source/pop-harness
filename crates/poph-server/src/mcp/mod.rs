use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::routing::{any, get};
use poph_mcp::catalogue::spec::{ToolSpec, Toolset};
use poph_mcp::catalogue::{Catalogue, CatalogueSettings};
use poph_mcp::policy::Level;
use poph_mcp::server::{McpServer, ServerLimits};
use rand_core::{OsRng, RngCore};
use rmcp::model::RequestStateCodec;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};

use crate::state::ServerState;

pub mod audit;
pub mod auth;
pub mod executor;
pub mod settings;

use auth::GateState;
use executor::InProcessExecutor;
use settings::McpSettingsSource;

fn required_level_for_tool(spec: &ToolSpec) -> Level {
    let authority = auth::policy_level(crate::api::authz::required_level(
        spec.method.as_str(),
        &spec.path_template,
    ));
    let floor = match spec.toolset {
        Toolset::Platform => Some(Level::Platform),
        Toolset::Access => Some(Level::Admin),
        _ => None,
    };
    let computed = floor.map_or(authority, |floor| floor.max(authority));
    spec.min_level
        .map_or(computed, |minimum| computed.max(minimum))
}

pub fn catalogue_from_openapi(openapi: &serde_json::Value) -> Result<Catalogue, String> {
    let mut catalogue = Catalogue::build(openapi, CatalogueSettings::default())
        .map_err(|error| format!("could not build the MCP catalogue: {error}"))?;
    catalogue.apply_min_levels(|spec| Some(required_level_for_tool(spec)));
    Ok(catalogue)
}

pub fn build_catalogue(_state: &ServerState) -> Result<Catalogue, String> {
    let openapi = serde_json::to_value(crate::api::document())
        .map_err(|error| format!("could not serialize the OpenAPI document: {error}"))?;
    catalogue_from_openapi(&openapi)
}

fn request_state_codec() -> Arc<RequestStateCodec> {
    let mut key = [0_u8; 32];
    OsRng.fill_bytes(&mut key);
    Arc::new(RequestStateCodec::try_new(key.to_vec()).expect("a 32-byte request state key"))
}

fn mcp_service(state: &ServerState, rest: Router, catalogue: &Catalogue) -> (Router, GateState) {
    let limits = ServerLimits {
        shaping: poph_mcp::shaping::ShapingConfig {
            max_result_chars: state.config.mcp.max_result_chars,
            max_inline_bytes: state.config.mcp.max_inline_bytes,
        },
        max_upload_bytes: state
            .config
            .mcp
            .max_upload_bytes
            .min(usize::try_from(state.config.media.max_file_bytes).unwrap_or(usize::MAX)),
        rate_limits: poph_mcp::limiter::RateLimits {
            per_minute: state.config.mcp.rate_limit_per_minute,
            write_per_minute: state.config.mcp.write_rate_limit_per_minute,
        },
        confirmation_ttl: Duration::from_secs(300),
        confirmation_capacity: 10_000,
    };
    let executor = Arc::new(InProcessExecutor::new(rest));
    let settings = Arc::new(McpSettingsSource::new(state.clone()));
    let server = McpServer::new(catalogue.clone(), executor, settings)
        .with_limits(limits)
        .with_audit(Arc::new(audit::McpAudit::new(state.clone())))
        .with_request_state_codec(request_state_codec());
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_sse_keep_alive(None)
        .with_max_request_body_bytes(auth::max_body_bytes(&state.config.mcp))
        .disable_allowed_hosts();
    let service: StreamableHttpService<McpServer, LocalSessionManager> =
        StreamableHttpService::new(move || Ok(server.clone()), Default::default(), config);
    let router = Router::new().route_service("/mcp", service);
    let gate = GateState {
        state: state.clone(),
        catalogue: Arc::new(catalogue.clone()),
    };
    (router, gate)
}

fn host_gate_layer(router: Router, state: &ServerState) -> Router {
    router.layer(axum::middleware::from_fn_with_state(
        state.clone(),
        auth::host_gate,
    ))
}

fn protected_resource_routes(rest: Router, state: &ServerState) -> Router {
    let routes = Router::new()
        .route(
            "/.well-known/oauth-protected-resource",
            get(auth::protected_resource_metadata),
        )
        .route(
            "/.well-known/oauth-protected-resource/mcp",
            get(auth::protected_resource_metadata),
        )
        .with_state(state.clone());
    rest.merge(host_gate_layer(routes, state))
}

fn disabled_mcp_router(state: &ServerState) -> Router {
    let router = Router::new()
        .route("/mcp", any(auth::disabled_endpoint))
        .with_state(state.clone());
    host_gate_layer(router, state)
}

fn attach_disabled(state: ServerState, rest: Router) -> Router {
    let base = protected_resource_routes(rest, &state);
    base.merge(disabled_mcp_router(&state))
}

pub fn attach(state: ServerState, rest: Router) -> Router {
    match build_catalogue(&state) {
        Ok(catalogue) => attach_with_catalogue(state, rest, catalogue),
        Err(error) => {
            tracing::error!(
                %error,
                "the MCP catalogue did not build; the MCP endpoint stays unavailable"
            );
            attach_disabled(state, rest)
        }
    }
}

pub fn attach_with_catalogue(state: ServerState, rest: Router, mut catalogue: Catalogue) -> Router {
    catalogue.apply_min_levels(|spec| Some(required_level_for_tool(spec)));
    let base = protected_resource_routes(rest.clone(), &state);
    if !state.config.mcp.enabled {
        return base.merge(disabled_mcp_router(&state));
    }
    let (mcp_router, gate) = mcp_service(&state, rest, &catalogue);
    let layered = host_gate_layer(
        mcp_router.layer(axum::middleware::from_fn_with_state(gate, auth::gate)),
        &state,
    );
    base.merge(layered)
}

pub fn allow_log_event(metadata: &tracing::Metadata<'_>) -> bool {
    let target = metadata.target();
    let rmcp_target = target == "rmcp" || target.starts_with("rmcp::");
    !rmcp_target || *metadata.level() <= tracing::Level::WARN
}
