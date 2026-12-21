use std::time::Duration;

use axum::{
    Json,
    extract::{Path, State, rejection::JsonRejection},
    http::{HeaderMap, StatusCode},
};
use poph_evolution::{ATTACHMENT_CAP, EvolutionClient, EvolutionError};
use poph_store::AdminIntegration;
use poph_types::config::EvolutionInbound;
use poph_types::{AgentId, IntegrationId, OrgId};
use serde::Deserialize;
use serde_json::{Value, json};

use super::if_match_version;
use crate::{
    auth::Identity,
    error::{ApiError, id_from_url as parse_path_id},
    evolution::{
        EvolutionChannel, Registration, WhatsAppResolver, effective_instance_name, register_inbound,
    },
    state::ServerState,
};

#[derive(Deserialize)]
pub struct PathParams {
    org_id: String,
    agent_id: String,
    integration_id: String,
}
#[derive(Deserialize)]
pub struct OrgPathParams {
    org_id: String,
    integration_id: String,
}

#[doc = " Optional pairing body."]
#[derive(Deserialize, utoipa::ToSchema, Default)]
#[serde(deny_unknown_fields)]
#[schema(as = PairingData)]
pub struct PairingData {
    #[doc = " WhatsApp number that will pair, digits only with country code (`5511999998888`). Without it, the"]
    #[doc = " pairing is by QR; with it, Evolution also returns the 8-character code."]
    number: Option<String>,
}

struct Target {
    org: OrgId,
    id: IntegrationId,
    integration: AdminIntegration,
    instance: String,
    client: EvolutionClient,
    channel: EvolutionChannel,
}

impl Target {
    fn id(&self) -> &str {
        &self.integration.id
    }
}

fn resolve_target(
    e: &ServerState,
    org: OrgId,
    id: IntegrationId,
    integration: AdminIntegration,
) -> Result<Target, ApiError> {
    if !integration.kind.trim().eq_ignore_ascii_case("whatsapp") {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "integration_not_whatsapp",
            format!(
                "this integration is of type `{}`; only the `whatsapp` one has pairing, state and disconnection",
                integration.kind
            ),
        )
        .with_details(json!({ "kind": integration.kind })));
    }
    let declared = e.evolution_channel_for_integration(org, id).cloned();
    let instance = effective_instance_name(
        &integration.configuration,
        declared.as_ref().map(|channel| channel.instance.as_str()),
        id,
    );
    let resolver = e.whatsapp_resolver();
    if !resolver.owns_instance_uniquely(&instance, org, id)? {
        return Err(super::integrations::instance_name_conflict(&instance));
    }
    let resolved = resolver
        .by_integration_checked(org, id)?
        .filter(|channel| channel.instance == instance);
    let client = resolved
        .as_ref()
        .and_then(|channel| channel.client.clone())
        .filter(|client| client.instance() == instance)
        .or_else(|| {
            declared
                .as_ref()
                .filter(|channel| channel.instance == instance)
                .and_then(|channel| channel.client.clone())
                .filter(|client| client.instance() == instance)
        })
        .or_else(|| e.evolution_client(&instance));
    let Some(client) = client else {
        return Err(match e.evolution_runtime() {
            None => ApiError::new(
                StatusCode::CONFLICT,
                "whatsapp_not_configured",
                "this server has no Evolution environment (`[evolution].url_base` and `EVOLUTION_API_KEY`): the instance cannot be provisioned or paired",
            )
            .with_details(json!({ "integration_id": id.to_string() })),
            Some(_) => ApiError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "evolution_unavailable",
                "the server could not build the Evolution client for this instance; check the instance name and the `EVOLUTION_API_KEY` key",
            ),
        });
    };
    let channel = resolved.unwrap_or_else(|| EvolutionChannel {
        org,
        instance: instance.clone(),
        integration: id,
        secret: declared.and_then(|channel| channel.secret.clone()),
        client: Some(client.clone()),
        attachment_limit: ATTACHMENT_CAP,
    });
    Ok(Target {
        org,
        id,
        integration,
        instance,
        client,
        channel,
    })
}

fn target(e: &ServerState, ident: &Identity, c: &PathParams) -> Result<Target, ApiError> {
    let org: OrgId = parse_path_id(&c.org_id)?;
    ident.require_org(org)?;
    let agent_id: AgentId = parse_path_id(&c.agent_id)?;
    super::integrations::reject_reserved_agent(&e.store, org, agent_id)?;
    let id: IntegrationId = parse_path_id(&c.integration_id)?;
    let integration = e.store.get_integration(org, agent_id, id)?;
    resolve_target(e, org, id, integration)
}

fn org_target(e: &ServerState, ident: &Identity, c: &OrgPathParams) -> Result<Target, ApiError> {
    let org: OrgId = parse_path_id(&c.org_id)?;
    ident.require_org(org)?;
    let id: IntegrationId = parse_path_id(&c.integration_id)?;
    let integration = e.store.get_org_integration(org, id)?;
    resolve_target(e, org, id, integration)
}

fn precheck_org_disconnect(
    e: &ServerState,
    ident: &Identity,
    c: &OrgPathParams,
) -> Result<(), ApiError> {
    let org: OrgId = parse_path_id(&c.org_id)?;
    ident.require_org(org)?;
    let id: IntegrationId = parse_path_id(&c.integration_id)?;
    let integration = e.store.get_org_integration(org, id)?;
    super::integrations::require_manager_for_member_owned(e, ident, &integration)
}

fn inbound_state(
    resolver: &WhatsAppResolver,
    channel: &EvolutionChannel,
    mode: EvolutionInbound,
) -> &'static str {
    match mode {
        EvolutionInbound::Webhook => {
            if resolver.webhook_base_url().is_some()
                && channel.client.is_some()
                && channel
                    .secret
                    .as_ref()
                    .is_some_and(|secret| !secret.expose().trim().is_empty())
            {
                "ready"
            } else {
                "not_configured"
            }
        }
        EvolutionInbound::Websocket => {
            if channel.client.is_some() {
                "ready"
            } else {
                "not_configured"
            }
        }
    }
}

fn webhook_error(error: EvolutionError) -> ApiError {
    let mut details = json!({ "operation": "webhook" });
    if let EvolutionError::Response { status, .. } = &error {
        details["evolution_status"] = json!(status);
    }
    ApiError::new(
        StatusCode::BAD_GATEWAY,
        "webhook_registration_failed",
        format!("could not register the WhatsApp webhook: {error}"),
    )
    .with_details(details)
}

fn inbound_error(error: EvolutionError, mode: EvolutionInbound) -> ApiError {
    if mode == EvolutionInbound::Webhook {
        return webhook_error(error);
    }
    let mut details = json!({ "operation": "webhook_disable" });
    if let EvolutionError::Response { status, .. } = &error {
        details["evolution_status"] = json!(status);
    }
    ApiError::new(
        StatusCode::BAD_GATEWAY,
        "inbound_registration_failed",
        format!("could not disable the WhatsApp webhook for websocket inbound: {error}"),
    )
    .with_details(details)
}

fn check_version(target: &Target, h: &HeaderMap) -> Result<(), ApiError> {
    let version = if_match_version(h, "integration")?;
    if version != target.integration.version {
        return Err(ApiError::version_conflict(
            "integration",
            target.id(),
            version,
            target.integration.version,
        ));
    }
    Ok(())
}

fn write_state(e: &ServerState, target: &Target, state: &str) -> Result<(), ApiError> {
    let declared = e
        .evolution_channel_for_integration(target.org, target.id)
        .map(|channel| channel.instance.clone());
    let updated = e.store.set_integration_connection_state_for_instance(
        target.org,
        target.id,
        declared.as_deref(),
        &target.instance,
        state,
    )?;
    if !updated {
        return Err(super::integrations::instance_name_conflict(
            &target.instance,
        ));
    }
    Ok(())
}

pub(crate) fn evolution_error(error: EvolutionError, operation: &str) -> ApiError {
    match error {
        EvolutionError::Network(_) => ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "evolution_unavailable",
            format!("could not talk to Evolution in `{operation}`; try again"),
        ),
        EvolutionError::Response { status, message } => ApiError::new(
            StatusCode::BAD_GATEWAY,
            "evolution_refused",
            format!("Evolution refused `{operation}`: {message}"),
        )
        .with_details(json!({ "evolution_status": status })),
        EvolutionError::InvalidResponse(reason) => ApiError::new(
            StatusCode::BAD_GATEWAY,
            "evolution_invalid_response",
            format!("the Evolution response is not usable for `{operation}`: {reason}"),
        ),
        other => ApiError::new(
            StatusCode::BAD_GATEWAY,
            "evolution_failed",
            format!("failure in `{operation}` with Evolution: {other}"),
        ),
    }
}

pub(crate) fn already_disconnected(error: &EvolutionError) -> bool {
    if error.instance_not_found() {
        return true;
    }
    if let EvolutionError::Response { message, .. } = error {
        return message.to_ascii_lowercase().contains("is not connected");
    }
    false
}

fn invalid_number() -> ApiError {
    ApiError::new(
        StatusCode::UNPROCESSABLE_ENTITY,
        "invalid_number",
        "the number must have 10 to 15 digits only, with country code (`5511999998888`)",
    )
    .with_details(json!({ "field": "number" }))
}

fn text_value(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn created_pairing(body: &Value) -> (Option<String>, Option<String>, Option<String>, Option<u64>) {
    let qrcode = body.get("qrcode");
    let pairing_code = text_value(body.get("pairingCode"))
        .or_else(|| text_value(qrcode.and_then(|value| value.get("pairingCode"))));
    let qr_base64 = text_value(qrcode.and_then(|value| value.get("base64")))
        .or_else(|| text_value(body.get("base64")));
    let qr_text = text_value(qrcode.and_then(|value| value.get("code")))
        .or_else(|| text_value(body.get("code")));
    let counter = qrcode
        .and_then(|value| value.get("count"))
        .and_then(Value::as_u64)
        .or_else(|| body.get("count").and_then(Value::as_u64));
    (pairing_code, qr_base64, qr_text, counter)
}

async fn wait_instance_gone(client: &EvolutionClient) -> Result<(), ApiError> {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        match client.list_instances().await {
            Ok(body) => {
                let present = body.as_array().is_some_and(|items| {
                    items.iter().any(|item| {
                        item.get("instance")
                            .and_then(|instance| instance.get("instanceName"))
                            .or_else(|| item.get("instanceName"))
                            .and_then(Value::as_str)
                            == Some(client.instance())
                    })
                });
                if !present {
                    return Ok(());
                }
            }
            Err(error) if error.instance_not_found() => return Ok(()),
            Err(error) => {
                if std::time::Instant::now() >= deadline {
                    return Err(evolution_error(error, "delete instance"));
                }
            }
        }
        if std::time::Instant::now() >= deadline {
            return Err(ApiError::new(
                StatusCode::BAD_GATEWAY,
                "evolution_invalid_response",
                "the Evolution instance is still present after the delete; try again",
            )
            .with_details(json!({ "operation": "delete instance" })));
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

fn connection_state(raw: &str) -> &'static str {
    match raw {
        "open" => "connected",
        "connecting" => "awaiting_scan",
        "close" | "closed" => "disconnected",
        _ => "unknown",
    }
}

async fn optional_state(client: &EvolutionClient) -> Option<String> {
    client
        .connection_state()
        .await
        .ok()
        .map(|state| state.trim().to_ascii_lowercase())
}

async fn qrcode_for(
    e: ServerState,
    ident: Identity,
    target: Target,
    h: HeaderMap,
    body: Result<Json<PairingData>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    check_version(&target, &h)?;
    let number = match body.ok().and_then(|Json(data)| data.number) {
        None => None,
        Some(raw) => {
            let trimmed = raw.trim();
            if !(10..=15).contains(&trimmed.len())
                || !trimmed.chars().all(|character| character.is_ascii_digit())
            {
                return Err(invalid_number());
            }
            Some(trimmed.to_owned())
        }
    };

    let resolver = e.whatsapp_resolver();
    let mode = e.evolution_inbound();
    let previous_state = target.integration.connection_state.clone();
    if optional_state(&target.client).await.as_deref() == Some("open") {
        write_state(&e, &target, "connected")?;
        let inbound = if mode == EvolutionInbound::Websocket {
            match register_inbound(&e, &resolver, &target.channel).await {
                Ok(Registration::Registered) => "ready",
                Ok(Registration::NotConfigured) => "not_configured",
                Err(error) => return Err(inbound_error(error, mode)),
            }
        } else {
            inbound_state(&resolver, &target.channel, mode)
        };
        let phone = target.client.owner_phone().await;
        return Ok(Json(json!({
            "integration_id": target.id(),
            "instance": target.instance,
            "state": "open",
            "connection_state": "connected",
            "qrcode": Value::Null,
            "pairing_code": Value::Null,
            "phone": phone,
            "inbound": inbound,
        })));
    }

    let (created_code, created_base64, created_text, created_counter) =
        if let Some(number) = number.as_deref() {
            match target.client.delete().await {
                Ok(_) => {}
                Err(error) if error.instance_not_found() => {}
                Err(error) => return Err(evolution_error(error, "delete instance")),
            }
            wait_instance_gone(&target.client).await?;
            let created = target
                .client
                .create_instance_with_number(Some(number))
                .await
                .map_err(|error| evolution_error(error, "create instance"))?;
            created_pairing(&created)
        } else {
            match target.client.create_instance().await {
                Ok(_) => {}
                Err(error) if error.instance_already_exists() => {}
                Err(error) => return Err(evolution_error(error, "create instance")),
            }
            (None, None, None, None)
        };
    write_state(&e, &target, "awaiting_scan")?;
    if target.client.apply_instance_settings().await.is_err() {
        tokio::time::sleep(Duration::from_millis(500)).await;
        target
            .client
            .apply_instance_settings()
            .await
            .map_err(|error| evolution_error(error, "instance settings"))?;
    }
    let inbound = match register_inbound(&e, &resolver, &target.channel).await {
        Ok(Registration::Registered) => "ready",
        Ok(Registration::NotConfigured) => "not_configured",
        Err(error) => return Err(inbound_error(error, mode)),
    };

    let mut pairing = None;
    for attempt in 0..3 {
        let candidate = target
            .client
            .connect(number.as_deref())
            .await
            .map_err(|error| evolution_error(error, "pair"))?;
        if candidate.qr_base64.is_some()
            || candidate.qr_text.is_some()
            || candidate.pairing_code.is_some()
        {
            pairing = Some(candidate);
            break;
        }
        if attempt < 2 {
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }
    let (qr_base64, qr_text, qr_counter, pairing_code) = match pairing {
        Some(pairing) => (
            pairing.qr_base64.or(created_base64),
            pairing.qr_text.or(created_text),
            pairing.counter.or(created_counter),
            pairing.pairing_code.or(created_code),
        ),
        None if created_code.is_some() || created_base64.is_some() || created_text.is_some() => {
            (created_base64, created_text, created_counter, created_code)
        }
        None => {
            return Err(ApiError::new(
                StatusCode::BAD_GATEWAY,
                "evolution_without_qr",
                "Evolution answered the pairing without a QR and without a code; ask again in a few seconds",
            ));
        }
    };

    write_state(&e, &target, "awaiting_scan")?;
    if previous_state != "awaiting_scan" {
        super::audit::register(
            &e,
            &ident,
            Some(target.org),
            "whatsapp_qrcode",
            "integration",
            target.id().to_owned(),
        )?;
    }
    let phone = target.client.owner_phone().await;
    let mut response = json!({
        "integration_id": target.id(),
        "instance": target.instance,
        "state": "connecting",
        "connection_state": "awaiting_scan",
        "qrcode": {
            "base64": qr_base64,
            "code": qr_text,
            "count": qr_counter,
        },
        "expires_at": Value::Null,
        "pairing_code": pairing_code,
        "phone": phone,
        "inbound": inbound,
    });
    if number.is_some() && response["pairing_code"].is_null() {
        response["pairing_note"] = json!("unavailable");
    }
    Ok(Json(response))
}

#[utoipa::path(operation_id = "whatsapp_qrcode", post,path="/admin/v1/orgs/{org_id}/agents/{agent_id}/integrations/{integration_id}/whatsapp/qrcode",tag="integrations",params(("org_id"=String,Path),("agent_id"=String,Path),("integration_id"=String,Path),("If-Match"=String,Header)),security(("bearer"=[])),request_body=PairingData,responses((status=200,description="Pairing QR",body=Value),(status=412,description="Version conflict",body=crate::error::ErrorResponse)))]
pub async fn qrcode(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<PathParams>,
    h: HeaderMap,
    body: Result<Json<PairingData>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    let _guard = super::integrations::whatsapp_mutation_lock(&e)
        .lock_owned()
        .await;
    let target = target(&e, &ident, &c)?;
    qrcode_for(e, ident, target, h, body).await
}

#[utoipa::path(operation_id = "org_whatsapp_qrcode", post,path="/admin/v1/orgs/{org_id}/integrations/{integration_id}/whatsapp/qrcode",tag="integrations",params(("org_id"=String,Path),("integration_id"=String,Path),("If-Match"=String,Header)),security(("bearer"=[])),request_body=PairingData,responses((status=200,description="Pairing QR",body=Value),(status=412,description="Version conflict",body=crate::error::ErrorResponse),(status=409,description="Integration is not WhatsApp or the server has no Evolution runtime",body=crate::error::ErrorResponse)))]
pub async fn org_qrcode(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<OrgPathParams>,
    h: HeaderMap,
    body: Result<Json<PairingData>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    let _guard = super::integrations::whatsapp_mutation_lock(&e)
        .lock_owned()
        .await;
    let target = org_target(&e, &ident, &c)?;
    qrcode_for(e, ident, target, h, body).await
}

async fn status_for(e: ServerState, target: Target) -> Result<Json<Value>, ApiError> {
    let resolver = e.whatsapp_resolver();
    let mode = e.evolution_inbound();
    let inbound = inbound_state(&resolver, &target.channel, mode);
    let raw = match target.client.connection_state().await {
        Ok(state) => state.trim().to_ascii_lowercase(),
        Err(error) if error.instance_not_found() => {
            write_state(&e, &target, "disconnected")?;
            let phone = target.client.owner_phone().await;
            return Ok(Json(json!({
                "integration_id": target.id(),
                "instance": target.instance,
                "state": "close",
                "connection_state": "disconnected",
                "phone": phone,
                "inbound": inbound,
            })));
        }
        Err(error) => return Err(evolution_error(error, "state")),
    };
    let normalized = connection_state(&raw);
    write_state(&e, &target, normalized)?;
    let phone = target.client.owner_phone().await;
    Ok(Json(json!({
        "integration_id": target.id(),
        "instance": target.instance,
        "state": raw,
        "connection_state": normalized,
        "phone": phone,
        "inbound": inbound,
    })))
}

#[utoipa::path(operation_id = "whatsapp_state", get,path="/admin/v1/orgs/{org_id}/agents/{agent_id}/integrations/{integration_id}/whatsapp/state",tag="integrations",params(("org_id"=String,Path),("agent_id"=String,Path),("integration_id"=String,Path)),security(("bearer"=[])),responses((status=200,description="Connection state",body=Value)))]
pub async fn status(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<PathParams>,
) -> Result<Json<Value>, ApiError> {
    let _guard = super::integrations::whatsapp_mutation_lock(&e)
        .lock_owned()
        .await;
    let target = target(&e, &ident, &c)?;
    status_for(e, target).await
}

#[utoipa::path(operation_id = "org_whatsapp_state", get,path="/admin/v1/orgs/{org_id}/integrations/{integration_id}/whatsapp/state",tag="integrations",params(("org_id"=String,Path),("integration_id"=String,Path)),security(("bearer"=[])),responses((status=200,description="Connection state",body=Value),(status=409,description="Integration is not WhatsApp or the server has no Evolution runtime",body=crate::error::ErrorResponse)))]
pub async fn org_status(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<OrgPathParams>,
) -> Result<Json<Value>, ApiError> {
    let _guard = super::integrations::whatsapp_mutation_lock(&e)
        .lock_owned()
        .await;
    let target = org_target(&e, &ident, &c)?;
    status_for(e, target).await
}

async fn disconnect_for(
    e: ServerState,
    ident: Identity,
    target: Target,
    h: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    super::integrations::require_manager_for_member_owned(&e, &ident, &target.integration)?;
    check_version(&target, &h)?;
    let mut already = false;
    match target.client.disconnect().await {
        Ok(_) => {}
        Err(error) if already_disconnected(&error) => already = true,
        Err(error) => return Err(evolution_error(error, "disconnect")),
    }
    write_state(&e, &target, "disconnected")?;
    if !already {
        super::audit::register(
            &e,
            &ident,
            Some(target.org),
            "whatsapp_disconnect",
            "integration",
            target.id().to_owned(),
        )?;
    }
    let mut response = json!({
        "integration_id": target.id(),
        "instance": target.instance,
        "connection_state": "disconnected",
        "disconnected": true,
    });
    if already {
        response["already"] = json!("disconnected");
    }
    Ok(Json(response))
}

#[utoipa::path(operation_id = "whatsapp_disconnect", post,path="/admin/v1/orgs/{org_id}/agents/{agent_id}/integrations/{integration_id}/whatsapp/disconnect",tag="integrations",params(("org_id"=String,Path),("agent_id"=String,Path),("integration_id"=String,Path),("If-Match"=String,Header)),security(("bearer"=[])),responses((status=200,description="Instance disconnected",body=Value),(status=412,description="Version conflict",body=crate::error::ErrorResponse)))]
pub async fn disconnect(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<PathParams>,
    h: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let _guard = super::integrations::whatsapp_mutation_lock(&e)
        .lock_owned()
        .await;
    let target = target(&e, &ident, &c)?;
    disconnect_for(e, ident, target, h).await
}

#[utoipa::path(operation_id = "org_whatsapp_disconnect", post,path="/admin/v1/orgs/{org_id}/integrations/{integration_id}/whatsapp/disconnect",tag="integrations",params(("org_id"=String,Path),("integration_id"=String,Path),("If-Match"=String,Header)),security(("bearer"=[])),responses((status=200,description="Instance disconnected",body=Value),(status=403,description="Disconnecting a channel owned by a member requires the manager authority",body=crate::error::ErrorResponse),(status=412,description="Version conflict",body=crate::error::ErrorResponse),(status=409,description="Integration is not WhatsApp or the server has no Evolution runtime",body=crate::error::ErrorResponse)))]
pub async fn org_disconnect(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<OrgPathParams>,
    h: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    precheck_org_disconnect(&e, &ident, &c)?;
    let _guard = super::integrations::whatsapp_mutation_lock(&e)
        .lock_owned()
        .await;
    let target = org_target(&e, &ident, &c)?;
    disconnect_for(e, ident, target, h).await
}
