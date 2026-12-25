use std::collections::BTreeMap;
use std::sync::Mutex;

use poph_evolution::EvolutionError;
use poph_store::{
    AddressBookName as StoreAddressBookName, ContactObservation as StoreObservation,
    ObservationSource as StoreObservationSource, StoreError,
};
use poph_types::{
    AddressBookName, ContactObservation, DomainError, IntegrationId, ObservationSource, OrgId,
};
use serde_json::Value;
use tokio::sync::oneshot;

use crate::contact_sync::CONTACT_SYNC_BLOCK_SIZE;
use crate::state::ServerState;

#[derive(Default)]
pub(crate) struct Pending {
    pub(crate) observations: BTreeMap<String, StoreObservation>,
    pub(crate) waiters: Vec<oneshot::Sender<Result<(), ()>>>,
}

pub(crate) struct ChannelDetails {
    pub(crate) phone: Option<String>,
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poison| poison.into_inner())
}

fn digits(value: &str) -> Option<String> {
    let digits: String = value.chars().filter(char::is_ascii_digit).collect();
    (!digits.is_empty()).then_some(digits)
}

pub(crate) fn load_channel_details(
    state: &ServerState,
    org: OrgId,
    integration: IntegrationId,
) -> Option<ChannelDetails> {
    let channel = state.store.channel_integration(org, integration).ok()??;
    if channel.kind != "whatsapp" || channel.status == "archived" {
        return None;
    }
    let admin = state
        .store
        .get_integration(org, channel.agent_id, integration)
        .ok()?;
    let phone = admin
        .configuration
        .get("phone")
        .and_then(Value::as_str)
        .and_then(digits);
    Some(ChannelDetails { phone })
}

pub(crate) fn channel_phone(
    state: &ServerState,
    org: OrgId,
    integration: IntegrationId,
) -> Option<String> {
    load_channel_details(state, org, integration).and_then(|details| details.phone)
}

pub(crate) fn observation_key(observation: &ContactObservation) -> String {
    if let Some(phone) = observation.phone.as_deref().and_then(digits) {
        return format!("phone:{phone}");
    }
    format!("key:{}", observation.external_key)
}

pub(crate) fn merge_observations(old: StoreObservation, new: StoreObservation) -> StoreObservation {
    let (older, newer) = if new.observed_at >= old.observed_at {
        (old, new)
    } else {
        (new, old)
    };
    StoreObservation {
        external_key: newer.external_key,
        phone: newer.phone.or(older.phone),
        alias: newer.alias.or(older.alias),
        address_book_name: match newer.address_book_name {
            StoreAddressBookName::Keep => older.address_book_name,
            other => other,
        },
        business_name: newer.business_name.or(older.business_name),
        profile_name: newer.profile_name.or(older.profile_name),
        details: newer.details.or(older.details),
        source: newer.source,
        line_phone: newer.line_phone.or(older.line_phone),
        observed_at: newer.observed_at,
    }
}

pub(crate) fn to_store(observation: ContactObservation) -> StoreObservation {
    StoreObservation {
        external_key: observation.external_key,
        phone: observation.phone,
        alias: observation.alias,
        address_book_name: match observation.address_book_name {
            AddressBookName::Keep => StoreAddressBookName::Keep,
            AddressBookName::Clear => StoreAddressBookName::Clear,
            AddressBookName::Set(name) => StoreAddressBookName::Set(name),
        },
        business_name: observation.business_name,
        profile_name: observation.profile_name,
        details: observation.details,
        source: match observation.source {
            ObservationSource::AddressBookEvent => StoreObservationSource::AddressBookEvent,
            ObservationSource::Snapshot => StoreObservationSource::Snapshot,
            ObservationSource::Message => StoreObservationSource::Message,
            ObservationSource::Profile => StoreObservationSource::Profile,
        },
        line_phone: observation.line_phone,
        observed_at: observation.observed_at,
    }
}

pub(crate) fn store_code(error: &StoreError) -> &'static str {
    match error {
        StoreError::Domain(DomainError::NotFound { .. }) => "not_found",
        StoreError::Domain(DomainError::Conflict { .. }) => "conflict",
        StoreError::Domain(DomainError::Validation { .. }) => "validation",
        StoreError::Domain(DomainError::InvalidId { .. }) => "invalid_id",
        StoreError::Domain(_) => "domain",
        StoreError::Sqlite(_) => "database",
        StoreError::WriterClosed => "writer_closed",
        StoreError::OpenFailed { .. } => "open_failed",
        StoreError::Internal(_) => "internal",
        StoreError::PublicationKeyReused { .. } => "publication_key_reused",
        StoreError::FlowLimitPerOrg { .. } => "flow_limit",
        _ => "store",
    }
}

pub(crate) fn evolution_code(error: &EvolutionError) -> &'static str {
    match error {
        EvolutionError::InvalidConfiguration(_) => "configuration",
        EvolutionError::Response { .. } => "evolution_response",
        EvolutionError::Network(_) => "network",
        EvolutionError::AttachmentTooLarge { .. } => "attachment_too_large",
        EvolutionError::AttachmentExpired(_) => "attachment_expired",
        EvolutionError::InvalidResponse(_) => "invalid_response",
        EvolutionError::ResponseTooLarge { .. } => "response_too_large",
        EvolutionError::BlobUnreadable { .. } => "blob_unreadable",
    }
}

pub(crate) fn is_missing_or_conflict(error: &StoreError) -> bool {
    matches!(
        error,
        StoreError::Domain(DomainError::NotFound { .. } | DomainError::Conflict { .. })
    )
}

pub(crate) fn observation_allowed(
    connected: Option<&str>,
    cut: Option<i64>,
    line_changed: bool,
    observation: &StoreObservation,
) -> bool {
    if let (Some(connected), Some(line)) = (connected, observation.line_phone.as_deref())
        && line != connected
    {
        return false;
    }
    if line_changed
        && matches!(
            (connected, observation.line_phone.as_deref()),
            (Some(_), Some(_))
        )
    {
        return true;
    }
    cut.is_none_or(|cut| observation.observed_at >= cut)
}

pub(crate) async fn write_pending(
    state: &ServerState,
    org: OrgId,
    integration: IntegrationId,
    observations: &BTreeMap<String, StoreObservation>,
) -> Result<(), &'static str> {
    let Some(details) = load_channel_details(state, org, integration) else {
        return Ok(());
    };
    let now = state.store.now();
    let sync_state = state
        .store
        .contacts()
        .sync_state(org, integration)
        .map_err(|error| store_code(&error))?;
    if sync_state.paused {
        return Ok(());
    }
    let report = match state.store.contacts().apply_connected_line(
        org,
        integration,
        details.phone.as_deref(),
        now,
    ) {
        Ok(report) => report,
        Err(error) if is_missing_or_conflict(&error) => return Ok(()),
        Err(error) => return Err(store_code(&error)),
    };
    let cut = report.ignore_before.or(sync_state.ignore_before);
    let line_changed = report.deleted > 0;
    let filtered: Vec<StoreObservation> = observations
        .values()
        .filter(|observation| {
            observation_allowed(details.phone.as_deref(), cut, line_changed, observation)
        })
        .cloned()
        .collect();
    if filtered.is_empty() {
        return Ok(());
    }
    for chunk in filtered.chunks(CONTACT_SYNC_BLOCK_SIZE) {
        match state
            .store
            .contacts()
            .apply_observations(org, integration, chunk)
        {
            Ok(_) => {}
            Err(error) if is_missing_or_conflict(&error) => return Ok(()),
            Err(error) => return Err(store_code(&error)),
        }
        tokio::task::yield_now().await;
    }
    Ok(())
}
