use crate::{
    auth::Identity,
    error::{ApiError, id_from_url as parse_path_id},
    state::ServerState,
};
use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use poph_types::OrgId;
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;

#[derive(Deserialize)]
pub struct OrgPath {
    org_id: String,
}
#[derive(Deserialize)]
pub struct ConversationQuery {
    from: Option<String>,
    to: Option<String>,
    agent_id: Option<String>,
    channel: Option<String>,
    tz_offset_minutes: Option<String>,
}
#[derive(Serialize, ToSchema)]
pub struct SummaryJson {
    total: i64,
    open: i64,
    transferred: i64,
    closed: i64,
    avg_messages_per_conversation: Option<f64>,
    conversation_to_case_rate: Option<f64>,
}
#[derive(Serialize, ToSchema)]
pub struct DayJson {
    date: String,
    total: i64,
    open: i64,
    transferred: i64,
    closed: i64,
}
#[derive(Serialize, ToSchema)]
pub struct AgentJson {
    agent_id: Option<String>,
    agent_name: Option<String>,
    total: i64,
    open: i64,
    transferred: i64,
    closed: i64,
}
#[derive(Serialize, ToSchema)]
pub struct ChannelJson {
    channel: String,
    total: i64,
}
#[derive(Serialize, ToSchema)]
pub struct ConversationReportJson {
    summary: SummaryJson,
    by_day: Vec<DayJson>,
    by_agent: Vec<AgentJson>,
    by_channel: Vec<ChannelJson>,
}

struct ReportInputs {
    from: i64,
    to: i64,
    agent: Option<String>,
    channel: Option<String>,
    offset: i64,
}

fn report_with_anchor<F>(
    store: &poph_store::Store,
    org: OrgId,
    inputs: ReportInputs,
    anchor: F,
) -> Result<ConversationReportJson, ApiError>
where
    F: FnOnce(&poph_store::Store, OrgId) -> Result<Option<poph_types::AgentId>, ApiError>,
{
    let result = store.conversation_analytics().report(
        org,
        inputs.from,
        inputs.to,
        inputs.agent,
        inputs.channel,
        inputs.offset,
    )?;
    let no_assistant_anchor = anchor(store, org)?.map(|id| id.to_string());
    Ok(render_report(result, no_assistant_anchor.as_deref()))
}

fn render_report(
    result: poph_store::ConversationReport,
    no_assistant_anchor: Option<&str>,
) -> ConversationReportJson {
    let counts = result.summary.counts;
    ConversationReportJson {
        summary: SummaryJson {
            total: counts.total,
            open: counts.open,
            transferred: counts.transferred,
            closed: counts.closed,
            avg_messages_per_conversation: result.summary.avg_messages_per_conversation,
            conversation_to_case_rate: result.summary.conversation_to_case_rate,
        },
        by_day: result
            .by_day
            .into_iter()
            .map(|d| DayJson {
                date: d.date,
                total: d.counts.total,
                open: d.counts.open,
                transferred: d.counts.transferred,
                closed: d.counts.closed,
            })
            .collect(),
        by_agent: result
            .by_agent
            .into_iter()
            .map(|a| {
                let mapped = no_assistant_anchor == Some(a.agent_id.as_str());
                AgentJson {
                    agent_id: (!mapped).then_some(a.agent_id),
                    agent_name: (!mapped).then_some(a.agent_name),
                    total: a.counts.total,
                    open: a.counts.open,
                    transferred: a.counts.transferred,
                    closed: a.counts.closed,
                }
            })
            .collect(),
        by_channel: result
            .by_channel
            .into_iter()
            .map(|c| ChannelJson {
                channel: c.channel,
                total: c.total,
            })
            .collect(),
    }
}

#[utoipa::path(get, path = "/admin/v1/orgs/{org_id}/analytics/conversations", tag = "analytics", operation_id = "conversation_analytics", security(("bearer" = [])), params(("org_id" = String, Path), ("from" = i64, Query), ("to" = i64, Query), ("agent_id" = Option<String>, Query), ("channel" = Option<String>, Query), ("tz_offset_minutes" = Option<i64>, Query)), responses((status = 200, body = ConversationReportJson), (status = 422, body = crate::error::ErrorResponse), (status = 404, body = crate::error::ErrorResponse)))]
pub async fn report(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<OrgPath>,
    Query(query): Query<ConversationQuery>,
) -> Result<Json<ConversationReportJson>, ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    identity.require_org(org)?;
    let from = parse("from", query.from.as_deref())?;
    let to = parse("to", query.to.as_deref())?;
    if from >= to {
        return Err(invalid("from", "from must be before to."));
    }
    let offset = match query.tz_offset_minutes.as_deref() {
        Some(value) => parse("tz_offset_minutes", Some(value))?,
        None => 0,
    };
    if !(-840..=840).contains(&offset) {
        return Err(invalid("tz_offset_minutes", "must be between -840 and 840"));
    }
    state.store.orgs().get(org)?;
    let optional = |value: Option<String>| value.filter(|s| !s.is_empty());
    let body = report_with_anchor(
        &state.store,
        org,
        ReportInputs {
            from,
            to,
            agent: optional(query.agent_id),
            channel: optional(query.channel),
            offset,
        },
        |store, org| Ok(store.agents().no_assistant_anchor(org)?),
    )?;
    Ok(Json(body))
}
fn parse(field: &'static str, value: Option<&str>) -> Result<i64, ApiError> {
    value
        .ok_or_else(|| invalid(field, "Field required"))?
        .trim()
        .parse()
        .map_err(|_| invalid(field, "Input should be a valid integer"))
}
fn invalid(field: &'static str, reason: &str) -> ApiError {
    ApiError::new(
        StatusCode::UNPROCESSABLE_ENTITY,
        "validation_error",
        format!("field `{field}` is invalid"),
    )
    .with_details(json!({"field":field,"reason":reason}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use poph_store::{IntegrationOwner, NewConversation, NewOrg, Store};
    use poph_types::HarnessConfig;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn report_reads_the_snapshot_before_resolving_the_anchor() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let folder = std::env::temp_dir().join(format!(
            "poph-analytics-order-{}-{stamp}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("data")).expect("data folder");
        let mut config = HarnessConfig::default();
        config.data.directory = folder.join("data");
        let store = Store::open(&config).expect("store");
        let org = store
            .orgs()
            .create(NewOrg {
                name: "Org".to_owned(),
                slug: "org".to_owned(),
                config_json: String::new(),
            })
            .expect("org")
            .id;
        let mut created_anchor = None;
        let body = report_with_anchor(
            &store,
            org,
            ReportInputs {
                from: 0,
                to: 4_000_000_000_000,
                agent: None,
                channel: None,
                offset: 0,
            },
            |store, org| {
                let integration = store
                    .create_org_integration(
                        org,
                        IntegrationOwner::None,
                        "whatsapp".to_owned(),
                        "active".to_owned(),
                        json!({}),
                        None,
                    )
                    .expect("anchor integration");
                let anchor = store
                    .agents()
                    .no_assistant_anchor(org)
                    .expect("read anchor")
                    .expect("anchor exists");
                assert_eq!(anchor, integration.agent_id);
                store
                    .conversations()
                    .create(
                        org,
                        NewConversation {
                            agent_id: anchor,
                            integration_id: Some(integration.id.parse().expect("integration id")),
                            channel: "whatsapp".to_owned(),
                            external_peer: Some("5511999990000".to_owned()),
                            target_department: None,
                        },
                    )
                    .expect("anchor conversation");
                created_anchor = Some(anchor);
                Ok(None)
            },
        )
        .expect("report");
        let anchor = created_anchor.expect("closure created the anchor");
        let raw = serde_json::to_string(&body).expect("json");
        assert!(body.by_agent.is_empty(), "{raw}");
        assert!(!raw.contains(&anchor.to_string()), "{raw}");
        assert!(!raw.contains("Channel without an assistant"), "{raw}");
        let _ = fs::remove_dir_all(&folder);
    }
}
