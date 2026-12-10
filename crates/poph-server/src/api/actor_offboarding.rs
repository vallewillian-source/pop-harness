#![doc = "Internal actor offboarding driven by the external identity service. removes the department memberships, pending invites and push subscriptions of one actor, releases the conversations assigned to it as `system`, advances the actor's issuing cutoff and hides every actor write until a new authenticated session."]
#![doc = ""]
#![doc = "`POST /v1/internal/actors/offboard` is not part of the public Console gateway. The body carries only `event_id`, `actor_id` and `cutoff` (RFC3339); the tenant comes only from the verified `org_id` claim. The token must be an external identity with the exact scope `poph:actor-offboard`, no role and an organization. Repeating a committed `event_id` answers success without reapplying, and an event whose cutoff is not newer than the stored cutoff answers `409`."]
use axum::Json;
use axum::Router;
use axum::extract::State;
use axum::extract::rejection::JsonRejection;
use axum::routing::post;
use serde::{Deserialize, Serialize};

use super::authz::offboarding_org;
use crate::auth::Identity;
use crate::error::ApiError;
use crate::state::ServerState;

const LIMIT_ID: usize = 200;
const SECONDS_PER_DAY: i64 = 86_400;

pub fn routes() -> Router<ServerState> {
    Router::new().route("/v1/internal/actors/offboard", post(offboard))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BodyOffboard {
    event_id: String,
    actor_id: String,
    cutoff: String,
}

#[derive(Debug, Serialize)]
pub struct RemovedJson {
    department_memberships: u64,
    department_invites: u64,
    push_subscriptions: u64,
    conversation_assignments: u64,
}

#[derive(Debug, Serialize)]
pub struct OffboardJson {
    event_id: String,
    org_id: String,
    actor_id: String,
    cutoff_at: i64,
    applied: bool,
    removed: RemovedJson,
}

pub async fn offboard(
    State(e): State<ServerState>,
    ident: Identity,
    body: Result<Json<BodyOffboard>, JsonRejection>,
) -> Result<Json<OffboardJson>, ApiError> {
    let org = offboarding_org(&ident)?;
    let Json(data) = body.map_err(|_| {
        ApiError::invalid(
            "invalid JSON body: use {\"event_id\": \"...\", \"actor_id\": \"user:...\", \"cutoff\": \"2026-01-01T00:00:00Z\"}",
        )
    })?;
    let event_id = required_id(&data.event_id, "event_id")?;
    let actor_id = required_id(&data.actor_id, "actor_id")?;
    let cutoff_at = parse_rfc3339(&data.cutoff).ok_or_else(|| {
        ApiError::validation(
            "cutoff",
            "provide an RFC3339 timestamp such as 2026-01-01T00:00:00Z",
        )
    })?;
    let receipt = e
        .store
        .actor_offboarding()
        .apply(org, event_id, actor_id, cutoff_at)?;
    Ok(Json(OffboardJson {
        event_id: receipt.event_id,
        org_id: receipt.org_id.to_string(),
        actor_id: receipt.actor_id,
        cutoff_at: receipt.cutoff_at,
        applied: receipt.applied,
        removed: RemovedJson {
            department_memberships: receipt.memberships_removed,
            department_invites: receipt.invites_expired,
            push_subscriptions: receipt.push_removed,
            conversation_assignments: receipt.conversations_unassigned,
        },
    }))
}

fn required_id<'a>(value: &'a str, field: &'static str) -> Result<&'a str, ApiError> {
    let value = value.trim();
    if value.is_empty() || value.chars().count() > LIMIT_ID {
        return Err(ApiError::validation(
            field,
            format!("provide 1 to {LIMIT_ID} characters"),
        ));
    }
    Ok(value)
}

fn parse_rfc3339(text: &str) -> Option<i64> {
    let text = text.trim();
    let (date, time) = text.split_once('T').or_else(|| text.split_once('t'))?;
    let mut date_parts = date.split('-');
    let year: i64 = date_parts.next()?.parse().ok()?;
    let month: u32 = date_parts.next()?.parse().ok()?;
    let day: u32 = date_parts.next()?.parse().ok()?;
    if date_parts.next().is_some() || !(1..=9999).contains(&year) || !(1..=12).contains(&month) {
        return None;
    }
    if day == 0 || day > days_in_month(year, month) {
        return None;
    }
    let (clock, offset) = split_offset(time)?;
    let mut clock_parts = clock.split(':');
    let hour: u32 = clock_parts.next()?.parse().ok()?;
    let minute: u32 = clock_parts.next()?.parse().ok()?;
    let seconds = clock_parts.next()?;
    let (second_text, fraction) = match seconds.split_once('.') {
        Some((second, fraction)) => (second, Some(fraction)),
        None => (seconds, None),
    };
    if let Some(fraction) = fraction
        && (fraction.is_empty() || !fraction.bytes().all(|byte| byte.is_ascii_digit()))
    {
        return None;
    }
    let rounds_up = fraction.is_some_and(|fraction| fraction.bytes().any(|byte| byte != b'0'));
    let second: u32 = second_text.parse().ok()?;
    if clock_parts.next().is_some() || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let days = days_from_civil(year, month, day);
    let seconds_of_day = i64::from(hour) * 3_600 + i64::from(minute) * 60 + i64::from(second);
    let epoch = days.checked_mul(SECONDS_PER_DAY)?;
    let epoch = epoch.checked_add(seconds_of_day)? - offset;
    let epoch = if rounds_up {
        epoch.checked_add(1)?
    } else {
        epoch
    };
    (epoch >= 0).then_some(epoch)
}

fn split_offset(time: &str) -> Option<(&str, i64)> {
    if let Some(clock) = time.strip_suffix('Z').or_else(|| time.strip_suffix('z')) {
        return Some((clock, 0));
    }
    let position = time.rfind(['+', '-'])?;
    if position == 0 {
        return None;
    }
    let (clock, offset) = time.split_at(position);
    let sign = if offset.starts_with('+') { 1 } else { -1 };
    let (hours, minutes) = offset[1..].split_once(':')?;
    if hours.len() != 2 || minutes.len() != 2 {
        return None;
    }
    let hours: i64 = hours.parse().ok()?;
    let minutes: i64 = minutes.parse().ok()?;
    if hours > 23 || minutes > 59 {
        return None;
    }
    Some((clock, sign * (hours * 3_600 + minutes * 60)))
}

fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap(year) => 29,
        _ => 28,
    }
}

fn is_leap(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let month_of_year = i64::from((month + 9) % 12);
    let day_of_year = (153 * month_of_year + 2) / 5 + i64::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_utc_offsets_and_fractions() {
        assert_eq!(parse_rfc3339("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_rfc3339("1970-01-01T00:00:00.000Z"), Some(0));
        assert_eq!(parse_rfc3339("1970-01-01T00:00:00.250Z"), Some(1));
        assert_eq!(parse_rfc3339("1970-01-01T00:00:00.999999Z"), Some(1));
        assert_eq!(parse_rfc3339("1970-01-01T02:00:00+02:00"), Some(0));
        assert_eq!(parse_rfc3339("1969-12-31T23:00:00-01:00"), Some(0));
        assert_eq!(parse_rfc3339("2024-02-29T12:34:56Z"), Some(1_709_210_096));
        assert_eq!(parse_rfc3339("2024-02-29T12:34:56.5Z"), Some(1_709_210_097));
    }

    #[test]
    fn rejects_incomplete_or_impossible_timestamps() {
        for text in [
            "",
            "2026-01-01",
            "2026-01-01T00:00:00",
            "2026-13-01T00:00:00Z",
            "2026-02-30T00:00:00Z",
            "2026-01-01T24:00:00Z",
            "2026-01-01T00:60:00Z",
            "2026-01-01T00:00:61Z",
            "2026-01-01T00:00:00+2:00",
            "2026-01-01T00:00:00.Z",
            "1969-12-31T23:59:59Z",
        ] {
            assert_eq!(parse_rfc3339(text), None, "accepted `{text}`");
        }
    }
}
