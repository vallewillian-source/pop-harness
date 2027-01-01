mod active_contact;
mod actor_offboarding;
mod adapter_chat;
mod agent_avatars;
mod agent_flows;
mod agents;
mod analytics;
pub mod assistant;
mod assistant_changes;
mod attachments;
mod audit;
pub(crate) mod authz;
mod avatars;
mod backup;
mod calendar_context;
mod capabilities;
mod cases;
mod categories;
mod cluster;
mod contact_conversations;
mod contact_profile;
mod contacts;
mod content;
mod conversation_analytics;
mod conversations;
mod department_invites;
mod departments;
mod document_fields;
pub mod document_links;
mod documents;
mod example_org;
pub(crate) mod files;
pub mod flow_authoring;
mod flow_publication;
mod flow_runs;
mod flows;
mod health;
mod instance_model;
mod instance_update;
mod instructions;
mod integrations;
mod internal_chat;
mod knowledge;
mod library;
mod manifests;
mod matrix;
pub mod matrix_as;
mod mcp_settings;
mod members;
mod notifications;
mod org_events;
mod orgs;
mod pagination;
mod products;
mod push;
mod reactions;
mod replies;
mod site_chat;
mod sla_analytics;
pub mod test_chat;
mod tokens;
mod ui_config;
mod usage;
mod whatsapp;

use axum::Router;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::IntoResponse;
use axum::routing::get;
use poph_store::Status;
use serde_json::json;

use crate::error::ApiError;
use crate::state::ServerState;

pub use authz::McpOrigin;
pub use backup::{LIMIT_IMPORT, LIMIT_IMPORT_BYTES};
pub use health::{HealthJson, MetricsJson};
pub use pagination::{ListJson, PageQuery, next_cursor};

pub(crate) fn tool_parts(raw: &str) -> (serde_json::Value, serde_json::Value) {
    let empty = || serde_json::Value::Array(Vec::new());
    match serde_json::from_str::<serde_json::Value>(raw) {
        Ok(serde_json::Value::Array(names)) => (serde_json::Value::Array(names), empty()),
        Ok(serde_json::Value::Object(map)) => (
            map.get("names").cloned().unwrap_or_else(empty),
            map.get("calls").cloned().unwrap_or_else(empty),
        ),
        _ => (empty(), empty()),
    }
}

pub fn router(state: ServerState) -> Router {
    let rest = rest_router(state.clone());
    crate::mcp::attach(state, rest)
}

#[doc(hidden)]
pub fn router_with_mcp_catalogue(
    state: ServerState,
    catalogue: poph_mcp::catalogue::Catalogue,
) -> Router {
    let rest = rest_router(state.clone());
    crate::mcp::attach_with_catalogue(state, rest, catalogue)
}

pub(crate) fn rest_router(state: ServerState) -> Router {
    let admin = Router::new()
        .route("/admin/v1/orgs", get(orgs::list).post(orgs::create))
        .route(
            "/admin/v1/orgs/example",
            axum::routing::post(example_org::create),
        )
        .route(
            "/admin/v1/orgs/{org_id}",
            get(orgs::show)
                .patch(orgs::update)
                .delete(orgs::delete),
        )
        .route(
            "/admin/v1/orgs/{org_id}/agents",
            get(agents::list).post(agents::create),
        )
        .route(
            "/admin/v1/orgs/{org_id}/agents/{agent_id}",
            get(agents::show)
                .patch(agents::update)
                .delete(agents::delete),
        )
        .route(
            "/admin/v1/orgs/{org_id}/agents/{agent_id}/avatar",
            get(agent_avatars::show)
                .put(agent_avatars::upload)
                .delete(agent_avatars::remove)
                .layer(axum::extract::DefaultBodyLimit::max(
                    agent_avatars::BODY_LIMIT,
                )),
        )
        .route(
            "/admin/v1/orgs/{org_id}/agents/{agent_id}/flows",
            get(agent_flows::list).put(agent_flows::replace),
        )
        .route(
            "/admin/v1/orgs/{org_id}/flows/validate",
            axum::routing::post(flows::validate_script),
        )
        .route(
            "/admin/v1/orgs/{org_id}/flows/authoring/project",
            axum::routing::post(flow_authoring::project),
        )
        .route(
            "/admin/v1/orgs/{org_id}/flows/authoring/lower",
            axum::routing::post(flow_authoring::lower),
        )
        .route(
            "/admin/v1/orgs/{org_id}/flows/authoring/simulate",
            axum::routing::post(flow_authoring::simulate),
        )
        .route(
            "/admin/v1/orgs/{org_id}/flow-publications",
            axum::routing::post(flow_publication::publish),
        )
        .route(
            "/admin/v1/orgs/{org_id}/flow-publications/status/{flow_id}",
            axum::routing::patch(flow_publication::status),
        )
        .route(
            "/admin/v1/orgs/{org_id}/flow-publications/{operation_id}",
            get(flow_publication::receipt),
        )
        .route(
            "/admin/v1/orgs/{org_id}/flows/format",
            axum::routing::post(flows::format),
        )
        .route(
            "/admin/v1/orgs/{org_id}/flows",
            get(flows::list).post(flows::create),
        )
        .route(
            "/admin/v1/orgs/{org_id}/flows/{flow_id}",
            get(flows::show)
                .patch(flows::update)
                .delete(flows::delete),
        )
        .route(
            "/admin/v1/orgs/{org_id}/flows/{flow_id}/publish",
            axum::routing::post(flows::publish),
        )
        .route(
            "/admin/v1/orgs/{org_id}/flows/{flow_id}/revisions",
            get(flows::list_revisions),
        )
        .route(
            "/admin/v1/orgs/{org_id}/flows/{flow_id}/revisions/{number}",
            get(flows::show_revision),
        )
        .route(
            "/admin/v1/orgs/{org_id}/flows/{flow_id}/diff",
            get(flows::diff),
        )
        .route(
            "/admin/v1/orgs/{org_id}/flows/{flow_id}/preview",
            get(flows::preview),
        )
        .route(
            "/admin/v1/orgs/{org_id}/flows/{flow_id}/runs",
            get(flow_runs::list),
        )
        .route(
            "/admin/v1/orgs/{org_id}/flows/{flow_id}/runs/{run_id}",
            get(flow_runs::show),
        )
        .route("/admin/v1/orgs/{org_id}/cases", get(cases::list))
        .route(
            "/admin/v1/orgs/{org_id}/cases/{case_id}",
            get(cases::show),
        )
        .route(
            "/admin/v1/orgs/{org_id}/cases/{case_id}/events",
            get(cases::events),
        )
        .route(
            "/admin/v1/orgs/{org_id}/cases/{case_id}/flow-runs",
            axum::routing::post(cases::start_flow),
        )
        .route(
            "/admin/v1/orgs/{org_id}/cases/{case_id}/flow-runs/{run_id}/actions",
            axum::routing::post(cases::apply_action),
        )
        .route(
            "/admin/v1/orgs/{org_id}/cases/{case_id}/flow-runs/{run_id}/abandon",
            axum::routing::post(cases::abandon),
        )
        .route(
            "/admin/v1/orgs/{org_id}/cases/{case_id}/close",
            axum::routing::post(cases::close),
        )
        .route("/admin/v1/orgs/{org_id}/analytics/conversations", get(conversation_analytics::report))
        .route("/admin/v1/orgs/{org_id}/analytics/sla", get(sla_analytics::report))
        .route("/admin/v1/orgs/{org_id}/usage/tokens", get(usage::tokens))
        .route(
            "/admin/v1/orgs/{org_id}/analytics/operational-summary",
            get(analytics::operational_summary),
        )
        .route(
            "/admin/v1/orgs/{org_id}/agents/{agent_id}/instructions",
            get(instructions::list).post(instructions::create),
        )
        .route(
            "/admin/v1/orgs/{org_id}/agents/{agent_id}/instructions/current",
            get(instructions::show)
                .patch(instructions::update)
                .delete(instructions::delete),
        )
        .route(
            "/admin/v1/orgs/{org_id}/knowledge",
            get(knowledge::list).post(knowledge::create),
        )
        .route(
            "/admin/v1/orgs/{org_id}/knowledge/{group_id}",
            get(knowledge::show)
                .patch(knowledge::update)
                .delete(knowledge::delete),
        )
        .route(
            "/admin/v1/orgs/{org_id}/knowledge/{group_id}/items",
            get(knowledge::list_items).post(knowledge::create_item),
        )
        .route(
            "/admin/v1/orgs/{org_id}/knowledge/{group_id}/items/{item_id}",
            get(knowledge::show_item)
                .patch(knowledge::update_item)
                .delete(knowledge::delete_item),
        )
        .route(
            "/admin/v1/orgs/{org_id}/agents/{agent_id}/knowledge/{group_id}",
            axum::routing::post(knowledge::link).delete(knowledge::unlink),
        )
        .route(
            "/admin/v1/orgs/{org_id}/agents/{agent_id}/knowledge/reindex",
            axum::routing::post(knowledge::reindex),
        )
        .route(
            "/admin/v1/orgs/{org_id}/agents/{agent_id}/integrations",
            get(integrations::list).post(integrations::create),
        )
        .route(
            "/admin/v1/orgs/{org_id}/agents/{agent_id}/integrations/{integration_id}",
            get(integrations::show)
                .patch(integrations::update)
                .delete(integrations::delete),
        )
        .route(
            "/admin/v1/orgs/{org_id}/agents/{agent_id}/integrations/{integration_id}/whatsapp/qrcode",
            axum::routing::post(whatsapp::qrcode),
        )
        .route(
            "/admin/v1/orgs/{org_id}/agents/{agent_id}/integrations/{integration_id}/whatsapp/state",
            get(whatsapp::status),
        )
        .route(
            "/admin/v1/orgs/{org_id}/agents/{agent_id}/integrations/{integration_id}/whatsapp/disconnect",
            axum::routing::post(whatsapp::disconnect),
        )
        .route(
            "/admin/v1/orgs/{org_id}/integrations",
            get(integrations::org_list).post(integrations::org_create),
        )
        .route(
            "/admin/v1/orgs/{org_id}/integrations/{integration_id}",
            get(integrations::org_show)
                .patch(integrations::org_update)
                .delete(integrations::org_delete),
        )
        .route(
            "/admin/v1/orgs/{org_id}/integrations/{integration_id}/whatsapp/qrcode",
            axum::routing::post(whatsapp::org_qrcode),
        )
        .route(
            "/admin/v1/orgs/{org_id}/integrations/{integration_id}/whatsapp/state",
            get(whatsapp::org_status),
        )
        .route(
            "/admin/v1/orgs/{org_id}/integrations/{integration_id}/whatsapp/disconnect",
            axum::routing::post(whatsapp::org_disconnect),
        )
        .route(
            "/admin/v1/orgs/{org_id}/backup",
            get(backup::export),
        )
        .route(
            "/admin/v1/orgs/{org_id}/backup/import",
            axum::routing::post(backup::import).layer(
                axum::extract::DefaultBodyLimit::max(backup::LIMIT_IMPORT),
            ),
        )
        .route(
            "/admin/v1/cluster/reload",
            axum::routing::post(cluster::reload),
        )
        .route(
            "/admin/v1/orgs/{org_id}/manifests",
            get(manifests::list),
        )
        .route(
            "/admin/v1/orgs/{org_id}/manifests/{kind}",
            get(manifests::show),
        )
        .route(
            "/admin/v1/orgs/{org_id}/tokens",
            get(tokens::list).post(tokens::create),
        )
        .route(
            "/admin/v1/orgs/{org_id}/tokens/{token_id}",
            get(tokens::show).delete(tokens::revoke),
        )
        .route(
            "/admin/v1/orgs/{org_id}/mcp",
            get(mcp_settings::show).put(mcp_settings::update),
        )
        .route(
            "/admin/v1/orgs/{org_id}/mcp/activity",
            get(mcp_settings::activity),
        )
        .route(
            "/admin/v1/orgs/{org_id}/categories",
            get(categories::list).post(categories::create),
        )
        .route(
            "/admin/v1/orgs/{org_id}/categories/{category_id}",
            get(categories::show)
                .patch(categories::update)
                .delete(categories::delete),
        )
        .route(
            "/admin/v1/orgs/{org_id}/agents/{agent_id}/files",
            get(library::list).post(library::create),
        )
        .route(
            "/admin/v1/orgs/{org_id}/agents/{agent_id}/files/{file_id}",
            get(library::show).delete(library::delete),
        )
        .route(
            "/admin/v1/orgs/{org_id}/agents/{agent_id}/files/{file_id}/content",
            get(library::content),
        )
        .route(
            "/admin/v1/orgs/{org_id}/agents/{agent_id}/files/{file_id}/fields",
            get(document_fields::show).put(document_fields::save),
        )
        .route(
            "/admin/v1/orgs/{org_id}/agents/{agent_id}/files/{file_id}/fields/preview",
            axum::routing::post(document_fields::preview),
        )
        .route(
            "/admin/v1/orgs/{org_id}/documents",
            get(documents::list),
        )
        .route(
            "/admin/v1/orgs/{org_id}/documents/{file_id}",
            get(documents::show),
        )
        .route(
            "/admin/v1/orgs/{org_id}/conversations",
            get(conversations::list),
        )
        .route(
            "/admin/v1/orgs/{org_id}/conversations/department-counts",
            get(conversations::department_counts),
        )
        .route(
            "/admin/v1/orgs/{org_id}/operation",
            get(conversations::operation),
        )
        .route(
            "/admin/v1/orgs/{org_id}/conversations/{conversation_id}",
            get(conversations::show),
        )
        .route(
            "/admin/v1/orgs/{org_id}/conversations/{conversation_id}/messages",
            get(conversations::messages).post(conversations::post_message),
        )
        .route(
            "/admin/v1/orgs/{org_id}/conversations/{conversation_id}/messages/{message_id}/reaction",
            axum::routing::put(reactions::set_reaction).delete(reactions::clear_reaction),
        )
        .route(
            "/admin/v1/orgs/{org_id}/conversations/{conversation_id}/reactions",
            get(reactions::batch),
        )
        .route(
            "/admin/v1/orgs/{org_id}/conversations/{conversation_id}/turns",
            get(conversations::turns),
        )
        .route(
            "/admin/v1/orgs/{org_id}/conversations/{conversation_id}/reopen",
            axum::routing::post(conversations::reopen),
        )
        .route(
            "/admin/v1/orgs/{org_id}/conversations/{conversation_id}/close",
            axum::routing::post(conversations::close),
        )
        .route(
            "/admin/v1/orgs/{org_id}/conversations/{conversation_id}/transfer",
            axum::routing::post(conversations::transfer),
        )
        .route(
            "/admin/v1/orgs/{org_id}/conversations/{conversation_id}/takeover",
            axum::routing::post(conversations::takeover),
        )
        .route(
            "/admin/v1/orgs/{org_id}/conversations/{conversation_id}/handback",
            axum::routing::post(conversations::handback),
        )
        .route(
            "/admin/v1/orgs/{org_id}/conversations/{conversation_id}/read",
            axum::routing::post(conversations::read),
        )
        .route(
            "/admin/v1/orgs/{org_id}/agents/{agent_id}/test-chat",
            get(test_chat::list).post(test_chat::create),
        )
        .route(
            "/admin/v1/orgs/{org_id}/agents/{agent_id}/test-chat/{conversation_id}",
            get(test_chat::history),
        )
        .route(
            "/admin/v1/orgs/{org_id}/agents/{agent_id}/test-chat/{conversation_id}/messages",
            axum::routing::post(test_chat::send_message)
                .layer(axum::extract::DefaultBodyLimit::max(24 * 1024 * 1024)),
        )
        .route(
            "/admin/v1/orgs/{org_id}/agents/{agent_id}/test-chat/{conversation_id}/reopen",
            axum::routing::post(test_chat::reopen),
        )
        .route(
            "/admin/v1/orgs/{org_id}/agents/{agent_id}/test-chat/{conversation_id}/messages/{message_id}/attachments/{attachment_id}/content",
            get(test_chat::attachment_content),
        )
        .route(
            "/admin/v1/orgs/{org_id}/products",
            get(products::list).post(products::create),
        )
        .route(
            "/admin/v1/orgs/{org_id}/products/{product_id}",
            get(products::show)
                .patch(products::update)
                .delete(products::delete),
        )
        .route(
            "/admin/v1/orgs/{org_id}/departments",
            get(departments::list).post(departments::create),
        )
        .route(
            "/admin/v1/orgs/{org_id}/departments/{department_id}",
            get(departments::show)
                .patch(departments::update)
                .delete(departments::delete),
        )
        .route(
            "/admin/v1/orgs/{org_id}/matrix",
            get(matrix::show).put(matrix::update),
        )
        .route(
            "/admin/v1/orgs/{org_id}/matrix/spaces",
            get(matrix::list_space).put(matrix::enable_space),
        )
        .route(
            "/admin/v1/orgs/{org_id}/matrix/spaces/{department_id}",
            axum::routing::delete(matrix::disable_space),
        )
        .route(
            "/admin/v1/orgs/{org_id}/capabilities",
            get(capabilities::show),
        )
        .merge(assistant::routes())
        .merge(assistant_changes::routes())
        .merge(adapter_chat::routes())
        .merge(site_chat::routes())
        .merge(calendar_context::routes())
        .merge(actor_offboarding::routes())
        .merge(attachments::routes())
        .merge(avatars::routes())
        .merge(contacts::routes())
        .merge(contact_profile::routes())
        .merge(instance_model::routes())
        .merge(instance_update::routes())
        .merge(contact_conversations::routes())
        .merge(active_contact::routes())
        .merge(files::routes(state.media_limit()))
        .merge(internal_chat::routes())
        .merge(members::routes())
        .merge(department_invites::routes())
        .merge(org_events::routes())
        .merge(notifications::routes())
        .merge(push::routes())
        .with_state(state.clone())
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            authz::middleware,
        ));

    Router::new()
        .merge(admin)
        .merge(matrix_as::routes())
        .merge(document_links::routes())
        .route("/healthz", get(health::healthz))
        .route("/metrics", get(health::metrics))
        .route(
            "/webhook/evolution/{org_id}/{instance}",
            axum::routing::post(crate::evolution::receive).layer(
                axum::extract::DefaultBodyLimit::max(poph_evolution::DEFAULT_BODY_CAP as usize),
            ),
        )
        .route("/openapi.json", get(health::openapi))
        .route("/admin/v1/openapi.json", get(health::openapi))
        .route("/admin/v1/ui-config", get(ui_config::show))
        .fallback(console_page_or_404)
        .method_not_allowed_fallback(method_not_allowed)
        .with_state(state.clone())
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            crate::forwarding::middleware,
        ))
        .layer(axum::middleware::from_fn_with_state(
            state,
            authz::mcp_gate_middleware,
        ))
}

async fn missing_route(uri: Uri) -> ApiError {
    let path = uri.path().to_owned();
    ApiError::new(
        StatusCode::NOT_FOUND,
        "not_found",
        format!("the route `{path}` does not exist"),
    )
    .with_details(json!({ "path": path }))
}

async fn console_page_or_404(method: Method, uri: Uri) -> axum::response::Response {
    if method == Method::GET || method == Method::HEAD {
        return crate::console::serve(&uri, &method);
    }
    missing_route(uri).await.into_response()
}

async fn method_not_allowed() -> ApiError {
    ApiError::new(
        StatusCode::METHOD_NOT_ALLOWED,
        "method_not_allowed",
        "method not allowed on this route",
    )
}

pub fn if_match_version(headers: &HeaderMap, entity: &str) -> Result<u64, ApiError> {
    let value = headers
        .get(axum::http::header::IF_MATCH)
        .ok_or_else(|| ApiError::if_match_required(entity))?;
    let text = value
        .to_str()
        .map_err(|_| ApiError::invalid("If-Match is not ASCII text"))?;
    let clean = text
        .trim()
        .trim_start_matches("W/")
        .trim_matches('"')
        .trim();
    clean.parse::<u64>().map_err(|_| {
        ApiError::invalid(format!(
            "If-Match `{text}` is not a numeric version (e.g.: 3)"
        ))
        .with_details(serde_json::json!({ "header": "If-Match", "value": text }))
    })
}

pub fn request_status(text: &str) -> Result<Status, ApiError> {
    match text {
        "active" => Ok(Status::Active),
        "inactive" => Ok(Status::Inactive),
        "archived" => Ok(Status::Archived),
        other => Err(ApiError::validation(
            "status",
            format!("`{other}` is not a status; use active, inactive or archived"),
        )),
    }
}

pub fn status_text(status: Status) -> &'static str {
    status.as_text()
}

pub fn document() -> utoipa::openapi::OpenApi {
    use utoipa::OpenApi as _;
    OpenApiDoc::openapi()
}

#[derive(utoipa::OpenApi)]
#[openapi(
    info(
        title = "POP Harness — API administrativa",
        description = "API `/admin/v1` of the multi-tenant agent engine. Token authentication (`Authorization: Bearer`), org scope, errors in `{code, message, details}` and cursor pagination.",
        version = env!("CARGO_PKG_VERSION")
    ),
    paths(
        integrations::list, integrations::show, integrations::create, integrations::update, integrations::delete,
        integrations::org_list, integrations::org_show, integrations::org_create, integrations::org_update, integrations::org_delete,
        manifests::list, manifests::show,
        cluster::reload,
        backup::export, backup::import,
        whatsapp::qrcode, whatsapp::status, whatsapp::disconnect,
        whatsapp::org_qrcode, whatsapp::org_status, whatsapp::org_disconnect,
        knowledge::link, knowledge::unlink, knowledge::reindex,
        knowledge::list_items, knowledge::show_item, knowledge::create_item, knowledge::update_item, knowledge::delete_item,
        knowledge::list, knowledge::show, knowledge::create, knowledge::update, knowledge::delete,
        agents::list, agents::show, agents::create, agents::update, agents::delete,
        agent_avatars::show, agent_avatars::upload, agent_avatars::remove,
        agent_flows::list, agent_flows::replace,
        instructions::list, instructions::show, instructions::create, instructions::update, instructions::delete,
        orgs::list,
        orgs::create,
        example_org::create,
        orgs::show,
        orgs::update,
        orgs::delete,
        tokens::list,
        tokens::create,
        tokens::show,
        tokens::revoke,
        mcp_settings::show,
        mcp_settings::update,
        mcp_settings::activity,
        categories::list,
        categories::create,
        categories::show,
        categories::update,
        categories::delete,
        departments::list,
        departments::create,
        departments::show,
        departments::update,
        departments::delete,
        library::create,
        library::list,
        library::show,
        library::content,
        library::delete,
        document_fields::show,
        document_fields::save,
        document_fields::preview,
        documents::list,
        documents::show,
        conversations::list,
        conversations::department_counts,
        conversations::operation,
        conversations::show,
        conversations::messages,
        conversations::post_message,
        files::upload_conversation_file,
        reactions::set_reaction,
        reactions::clear_reaction,
        reactions::batch,
        conversations::takeover,
        conversations::handback,
        conversations::read,
        attachments::content,
        avatars::avatar,
        org_events::events,
        org_events::page,
        conversations::turns,
        conversations::reopen,
        conversations::close,
        conversations::transfer,
        conversations::assign,
        members::list_members,
        members::replace_members,
        department_invites::list_mine,
        department_invites::list_department,
        department_invites::create,
        department_invites::accept,
        department_invites::decline,
        department_invites::revoke,
        internal_chat::create,
        internal_chat::list,
        internal_chat::messages,
        internal_chat::send_message,
        files::upload_internal_file,
        internal_chat::read,
        internal_chat::add_participants,
        internal_chat::leave,
        internal_chat::remove_participant,
        matrix::show,
        matrix::update,
        matrix::list_space,
        matrix::enable_space,
        matrix::disable_space,
        test_chat::create,
        test_chat::list,
        test_chat::history,
        test_chat::reopen,
        test_chat::send_message,
        test_chat::attachment_content,
        assistant::create,
        assistant::list,
        assistant::show,
        assistant::update,
        assistant::delete,
        assistant::send_message,
        assistant::cancel,
        assistant::ui_results,
        assistant_changes::list,
        assistant_changes::create,
        assistant_changes::remove,
        assistant_changes::approve,
        products::create,
        products::update,
        products::delete,
        products::list,
        products::show,
        flows::validate_script, flows::list, flows::create, flows::show, flows::update,
        flows::delete, flows::publish, flows::list_revisions, flows::show_revision,
        flows::diff, flows::preview, flows::format,
        flow_authoring::project,
        flow_authoring::lower,
        flow_authoring::simulate,
        flow_runs::list,
        flow_runs::show,
        flow_publication::publish,
        flow_publication::receipt,
        flow_publication::status,
        cases::list, cases::show, cases::events, cases::start_flow, cases::apply_action,
        cases::abandon, cases::close,
        push::key, push::subscribe, push::unsubscribe, push::lookup, push::remove_by_endpoint, push::send_test,
        notifications::decision,
        adapter_chat::create,
        adapter_chat::show,
        adapter_chat::write_message,
        adapter_chat::history,
        adapter_chat::submit_turn,
        adapter_chat::show_turn,
        adapter_chat::cancel_turn,
        adapter_chat::events,
        adapter_chat::agent_events,
        site_chat::create,
        site_chat::submit,
        site_chat::turn,
        site_chat::cancel,
        site_chat::events,
        site_chat::events_stream,
        site_chat::history,
        analytics::operational_summary,
        conversation_analytics::report,
        sla_analytics::report,
        usage::tokens,
        health::healthz,
        health::metrics,
        ui_config::show,
        capabilities::show,
        contacts::list,
        contacts::sources,
        contacts::detail,
        contacts::request_sync,
        contact_profile::refresh,
        contact_profile::avatar,
        instance_model::show,
        instance_model::update,
        instance_model::test_connection,
        instance_update::show,
        contact_conversations::channels,
        contact_conversations::start,
        active_contact::targets,
        active_contact::check,
        active_contact::open,
    ),
    components(schemas(
        integrations::IntegrationData,
        integrations::IntegrationJson,
        pagination::ListJson<integrations::IntegrationJson>,
        whatsapp::PairingData,
        knowledge::ItemData,
        knowledge::Data,
        agents::AgentData,
        agent_avatars::AgentAvatarUploadData,
        instructions::Data,
        crate::error::ErrorResponse,
        orgs::OrgJson,
        example_org::ExampleOrgJson,
        orgs::CreateOrg,
        orgs::UpdateOrg,
        tokens::TokenJson,
        tokens::CreateToken,
        tokens::TokenCreatedJson,
        products::ProductData,
        categories::CategoryJson,
        categories::CreateCategory,
        categories::UpdateCategory,
        departments::DepartmentJson,
        departments::CreateDepartment,
        departments::UpdateDepartment,
        pagination::ListJson<orgs::OrgJson>,
        orgs::InstanceStatusJson,
        pagination::ListJson<tokens::TokenJson>,
        mcp_settings::McpSettingsJson,
        mcp_settings::McpToolsetJson,
        mcp_settings::McpLimitsJson,
        mcp_settings::McpToolsetInput,
        mcp_settings::UpdateMcpSettings,
        mcp_settings::McpActivityJson,
        pagination::ListJson<mcp_settings::McpActivityJson>,
        org_events::OrgEventJson,
        org_events::OrgEventsPageJson,
        pagination::ListJson<categories::CategoryJson>,
        pagination::ListJson<departments::DepartmentJson>,
        library::FileJson,
        pagination::ListJson<library::FileJson>,
        document_fields::PageJson,
        document_fields::FieldJson,
        document_fields::UsageJson,
        document_fields::FieldsJson,
        document_fields::FieldsBody,
        document_fields::PreviewBody,
        documents::DocumentAgentJson,
        documents::DocumentSummaryFieldJson,
        documents::DocumentJson,
        pagination::ListJson<documents::DocumentJson>,
        test_chat::TestMessageData,
        files::FileUploadData,
        assistant::CreateThreadBody,
        assistant::UpdateThreadBody,
        assistant::MessageBody,
        assistant::UiResultBody,
        assistant_changes::CreateTrayItemBody,
        assistant_changes::ApproveBody,
        site_chat::CreateBody,
        site_chat::MessageBody,
        adapter_chat::CreateBody,
        adapter_chat::MessageBody,
        adapter_chat::TurnBody,
        conversations::BodyHumanMessage,
        department_invites::BodyCreateInvite,
        department_invites::InviteJson,
        department_invites::InviteListJson,
        conversations::BodyConversationRead,
        conversations::OperationSnapshotJson,
        internal_chat::BodyNewInternalConversation,
        internal_chat::BodyInternalMessage,
        internal_chat::BodyInternalParticipants,
        internal_chat::BodyInternalRead,
        matrix::MatrixStateJson,
        matrix::DelayJson,
        matrix::SpaceJson,
        matrix::SpacesJson,
        matrix::EnableDisable,
        matrix::EnableSpace,
        matrix::SpaceDisabledJson,
        health::HealthJson,
        health::MetricsJson,
        ui_config::UiConfigJson,
        ui_config::UiHelpJson,
        ui_config::UiLinkJson,
        sla_analytics::SlaReportJson, sla_analytics::AgeBucket, sla_analytics::StaleItem,
        conversation_analytics::ConversationReportJson, conversation_analytics::SummaryJson, conversation_analytics::DayJson, conversation_analytics::AgentJson, conversation_analytics::ChannelJson,
        analytics::OperationalSummaryJson,
        analytics::NodeCountJson,
        flow_authoring::ProjectionData,
        flow_authoring::ProjectionJson,
        flow_authoring::AnchorJson,
        flow_authoring::SpanJson,
        flow_authoring::DiagnosticJson,
        flow_authoring::StopJson,
        flow_authoring::LoweringData,
        flow_authoring::LoweringJson,
        flow_authoring::LowerEditJson,
        flow_authoring::LowerOpJson,
        flow_authoring::LowerIssueJson,
        flow_authoring::LowerSemanticJson,
        flow_publication::Submission,
        flow_publication::StatusData,
        flow_authoring::SimulationData,
        flow_authoring::SimulationActionData,
        flow_authoring::SimulationStopData,
        flow_authoring::SimulationJson,
        flow_authoring::SimulationStepJson,
        flow_authoring::SimulationStateJson,
        flow_authoring::SimulationFailureJson,
        flow_authoring::SimulationContextJson,
        flow_authoring::SimulationStopJson,
        flow_authoring::EffectIntentJson,
        flow_authoring::MissingFieldJson,
        flow_authoring::CandidateActionJson,
        flow_runs::RunSummaryJson,
        flow_runs::RunCaseJson,
        flow_runs::RunFlowJson,
        flow_runs::RunRevisionJson,
        flow_runs::RunEventJson,
        flow_runs::RunEventEffectJson,
        flow_runs::RunVisitedJson,
        flow_runs::RunVisitedActionJson,
        flow_runs::RunEffectJson,
        flow_runs::RunLinksJson,
        flow_runs::RunDetailJson,
        pagination::ListJson<flow_runs::RunSummaryJson>,
        pagination::ListJson<flow_runs::RunEventJson>,
        pagination::ListJson<flow_runs::RunEffectJson>,
        usage::TokenUsageJson, usage::AgentUsageJson, usage::DayUsageJson,
        contacts::ContactsListJson,
        contacts::ContactItemJson,
        contacts::ContactOriginJson,
        contacts::ContactLetterJson,
        contacts::ContactSyncJson,
        contacts::ContactSourcesJson,
        contacts::ContactSourceJson,
        contacts::ContactDetailJson,
        contacts::ContactOriginDetailJson,
        contacts::ContactConversationJson,
        contacts::ContactSyncRequest,
        contacts::ContactSyncAcceptedJson,
        instance_model::InstanceModelJson,
        instance_model::EffectiveModelJson,
        instance_model::SavedModelJson,
        instance_model::InstanceReloadJson,
        instance_model::ModelSourceJson,
        instance_model::ModelSettingsBody,
        instance_model::ModelTestBody,
        instance_model::ModelTestJson,
        instance_update::InstanceUpdateJson,
        contact_conversations::StartConversationBody,
        contact_conversations::StartedConversationJson,
        contact_conversations::ContactChannelsJson,
        contact_conversations::ContactChannelJson,
        active_contact::ActiveContactTargetBody,
        active_contact::ActiveContactDestinationBody,
        active_contact::ActiveContactExistingBody,
        active_contact::ActiveContactCheckBody,
        active_contact::ActiveContactOpenBody,
        active_contact::ActiveContactTargetJson,
        active_contact::ActiveContactOriginJson,
        active_contact::ActiveContactListItemJson,
        active_contact::ActiveContactSectionJson,
        active_contact::ActiveContactTargetsJson,
        active_contact::ActiveContactContactJson,
        active_contact::ActiveContactChannelJson,
        active_contact::ActiveContactDepartmentJson,
        active_contact::ActiveContactAttendantJson,
        active_contact::ActiveContactExistingJson,
        active_contact::ActiveContactAssistantJson,
        active_contact::ActiveContactCheckJson,
        active_contact::ActiveContactOpenedJson,
    )),
    tags(
        (name = "orgs", description = "Orgs (tenants)"),
        (name = "integrations", description = "Channel integrations: org-level and per-agent routes, pairing, state and disconnection"),
        (name = "tokens", description = "API access tokens"),
        (name = "mcp", description = "MCP endpoint settings and activity of the organization"),
        (name = "categories", description = "Product categories"),
        (name = "departments", description = "Departments"),
        (name = "department-invites", description = "Pending invites to a department, accepted or declined by the invited actor"),
        (name = "test-chat", description = "Console test chat (SSE and attachments)"),
        (name = "assistant", description = "Private console assistant threads, message stream and cancellation"),
        (name = "operation", description = "Health, metrics and contract"),
        (name = "backup", description = "Export and import the organization in a single file"),
        (name = "contacts", description = "Contacts of the organization and of each channel"),
        (name = "cluster", description = "Static routing between instances (cluster.toml)"),
        (name = "instance", description = "Instance model settings, provider test (managed mode) and update check"),
        (name = "matrix", description = "Matrix module: state per org and spaces per department"),
        (name = "flows", description = "Flows: script, validation, publishing, revisions, diff and preview"),
        (name = "documents", description = "Variable-field documents: fields of a PDF and the organization's PDF list"),
        (name = "cases", description = "Interaction Cases, flow executions and human actions"),
        (name = "internal-chat", description = "Internal chat between attendants: conversations, messages, reads and participants"),
        (name = "usage", description = "Aggregated token usage"),
        (name = "analytics", description = "Aggregated reading of the interaction: counters and active executions per node"),
        (name = "adapter-conversations", description = "Conversations of trusted adapters: e-mail and POP Bot, with an optional Case"),
        (name = "push", description = "Web Push subscriptions and notification decisions"),
    ),
    modifiers(&SecurityScheme)
)]
struct OpenApiDoc;

struct SecurityScheme;

impl utoipa::Modify for SecurityScheme {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        use utoipa::openapi::security::{Http, HttpAuthScheme, SecurityScheme};
        let components = openapi.components.get_or_insert_with(Default::default);
        components.add_security_scheme(
            "bearer",
            SecurityScheme::Http(Http::new(HttpAuthScheme::Bearer)),
        );
    }
}

#[cfg(test)]
mod tool_tests {
    use super::tool_parts;
    use serde_json::json;

    #[test]
    fn current_format_separates_names_and_calls() {
        let raw = json!({
            "names": ["consultar_base"],
            "calls": [{"name": "consultar_base", "state": "executed"}]
        })
        .to_string();
        let (names, call) = tool_parts(&raw);
        assert_eq!(names, json!(["consultar_base"]));
        assert_eq!(call.as_array().expect("lista").len(), 1);
    }

    #[test]
    fn old_turn_with_name_list_reads_without_error() {
        let (names, call) = tool_parts("[\"buscar_produto\",\"consultar_base\"]");
        assert_eq!(names, json!(["buscar_produto", "consultar_base"]));
        assert_eq!(call, json!([]));
    }

    #[test]
    fn unreadable_or_empty_value_becomes_empty_list() {
        for raw in ["", "is not json", "null", "{}"] {
            let (names, call) = tool_parts(raw);
            assert_eq!(names, json!([]), "names of `{raw}`");
            assert_eq!(call, json!([]), "calls of `{raw}`");
        }
    }
}
