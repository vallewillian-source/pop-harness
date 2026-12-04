use crate::{auth::Identity, error::ApiError, state::ServerState};
use poph_store::NewAuditEntry;
use poph_types::OrgId;

pub(super) fn actor_kind(identity: &Identity) -> &'static str {
    if identity.is_external() {
        "human"
    } else {
        "admin_token"
    }
}

pub(super) fn register(
    state: &ServerState,
    identity: &Identity,
    org: Option<OrgId>,
    action: &str,
    entity: &str,
    id: String,
) -> Result<(), ApiError> {
    state.store.audit().register(
        org,
        NewAuditEntry {
            actor_kind: actor_kind(identity).into(),
            actor_id: Some(identity.actor_id()),
            action: action.into(),
            entity: entity.into(),
            entity_id: Some(id),
            detail_json: "{}".into(),
        },
    )?;
    Ok(())
}
