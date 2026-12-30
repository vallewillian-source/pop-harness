use std::collections::BTreeMap;

use axum::Json;
use axum::Router;
use axum::extract::State;
use axum::routing::get;
use serde::Serialize;
use utoipa::ToSchema;

use crate::auth::Identity;
use crate::error::ApiError;
use crate::state::ServerState;
use crate::update_check::UpdateStatus;

#[doc = " State of the daily check of the public release file. Visible only to administrators of the installation."]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct InstanceUpdateJson {
    #[doc = " True when the daily public release check is enabled in this installation."]
    pub enabled: bool,
    #[doc = " Installed binary version."]
    pub current_version: String,
    #[doc = " Latest version read from the public release file; null before the first successful check."]
    pub latest_version: Option<String>,
    #[doc = " True when `latest_version` is newer than `current_version`."]
    pub available: bool,
    #[doc = " True when `available` is true and the release file marks the release as urgent."]
    pub urgent: bool,
    #[doc = " Instant of the last successful check, in milliseconds since 1970; null before the first one."]
    pub checked_at: Option<i64>,
    #[doc = " Release notes from the public release file, by locale; empty when the file carries none."]
    pub notes: BTreeMap<String, String>,
    #[doc = " Public release page address from the release file; null when absent."]
    pub url: Option<String>,
    #[doc = " Update command from the release file; null when absent."]
    pub command: Option<String>,
}

impl From<UpdateStatus> for InstanceUpdateJson {
    fn from(status: UpdateStatus) -> Self {
        Self {
            enabled: status.enabled,
            current_version: status.current_version,
            latest_version: status.latest_version,
            available: status.available,
            urgent: status.urgent,
            checked_at: status.checked_at,
            notes: status.notes,
            url: status.url,
            command: status.command,
        }
    }
}

pub fn routes() -> Router<ServerState> {
    Router::new().route("/admin/v1/instance/update", get(show))
}

#[doc = " `GET /admin/v1/instance/update` — state of the daily public release check: whether it is enabled, the installed and latest seen versions, whether an update is available and urgent, when the last successful check happened, and the release notes, address and command published in the public release file. Requires a platform identity; an org identity answers `403`."]
#[utoipa::path(
    get,
    path = "/admin/v1/instance/update",
    tag = "instance",
    operation_id = "instance_update_show",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Update check state and the latest release fields seen", body = InstanceUpdateJson),
        (status = 401, description = "No token", body = crate::error::ErrorResponse),
        (status = 403, description = "Org token or insufficient level (requires a platform identity)", body = crate::error::ErrorResponse)
    )
)]
pub async fn show(
    State(state): State<ServerState>,
    identity: Identity,
) -> Result<Json<InstanceUpdateJson>, ApiError> {
    identity.require_global()?;
    let status = state.update_check().status(crate::VERSION);
    Ok(Json(InstanceUpdateJson::from(status)))
}

#[cfg(test)]
mod tests {
    use super::InstanceUpdateJson;
    use crate::update_check::UpdateStatus;
    use serde_json::json;
    use std::collections::BTreeMap;

    #[test]
    fn body_publishes_the_documented_fields() {
        let body = InstanceUpdateJson::from(UpdateStatus {
            enabled: true,
            current_version: "0.5.0".to_owned(),
            latest_version: Some("0.5.1".to_owned()),
            available: true,
            urgent: false,
            checked_at: Some(1_790_000_000_000),
            notes: BTreeMap::from([("en".to_owned(), "Faster replies".to_owned())]),
            url: Some("https://example.test/release".to_owned()),
            command: Some("bash deploy/update.sh".to_owned()),
        });
        let value = serde_json::to_value(&body).expect("json");
        assert_eq!(
            value,
            json!({
                "enabled": true,
                "current_version": "0.5.0",
                "latest_version": "0.5.1",
                "available": true,
                "urgent": false,
                "checked_at": 1_790_000_000_000i64,
                "notes": {"en": "Faster replies"},
                "url": "https://example.test/release",
                "command": "bash deploy/update.sh"
            })
        );
    }
}
