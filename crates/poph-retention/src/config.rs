use serde_json::Value;

use crate::error::RetentionError;

pub const DAY_MS: i64 = 86_400_000;

pub const MAX_DAYS: u32 = 36_500;

pub fn days_of_org(org: &str, config_json: &str, default_days: u32) -> Result<u32, RetentionError> {
    let error = |reason: String| RetentionError::InvalidConfig {
        org: org.to_owned(),
        reason,
    };
    let text = config_json.trim();
    if text.is_empty() {
        return Ok(default_days);
    }
    let value: Value = serde_json::from_str(text)
        .map_err(|e| error(format!("the configuration is not valid JSON ({e})")))?;
    let Some(root) = value.as_object() else {
        return Err(error("the configuration is not a JSON object".to_owned()));
    };
    let Some(retention) = root.get("retention") else {
        return Ok(default_days);
    };
    let Some(retention) = retention.as_object() else {
        return Err(error("`retention` must be an object".to_owned()));
    };
    let Some(days) = retention.get("days") else {
        return Ok(default_days);
    };
    if let Some(negative) = days.as_i64().filter(|n| *n < 0) {
        return Err(error(format!(
            "`retention.days` cannot be negative ({negative})"
        )));
    }
    let Some(n) = days.as_u64() else {
        return Err(error(format!(
            "`retention.days` must be an integer from 0 to {MAX_DAYS} (received: {days})"
        )));
    };
    if n > u64::from(MAX_DAYS) {
        return Err(error(format!(
            "`retention.days` exceeds the maximum of {MAX_DAYS} days (received: {n})"
        )));
    }
    Ok(n as u32)
}

pub fn cutoff_ms(now_ms: i64, days: u32) -> Option<i64> {
    if days == 0 {
        return None;
    }
    Some(now_ms.saturating_sub(i64::from(days).saturating_mul(DAY_MS)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORG: &str = "org-teste";

    #[test]
    fn without_config_uses_default() {
        assert_eq!(days_of_org(ORG, "{}", 30), Ok(30));
        assert_eq!(days_of_org(ORG, "", 30), Ok(30));
        assert_eq!(days_of_org(ORG, r#"{"limites":{}}"#, 30), Ok(30));
        assert_eq!(days_of_org(ORG, r#"{"retention":{}}"#, 30), Ok(30));
    }

    #[test]
    fn zero_means_never_delete() {
        assert_eq!(days_of_org(ORG, r#"{"retention":{"days":0}}"#, 30), Ok(0));
    }

    #[test]
    fn explicit_value_beats_default() {
        assert_eq!(days_of_org(ORG, r#"{"retention":{"days":90}}"#, 30), Ok(90));
    }

    #[test]
    fn invalid_value_is_error_never_deletes_all() {
        for bad in [
            r#"{"retention":{"days":-1}}"#,
            r#"{"retention":{"days":"30"}}"#,
            r#"{"retention":{"days":30.5}}"#,
            r#"{"retention":{"days":null}}"#,
            r#"{"retention":{"days":99999}}"#,
            r#"{"retention":"30"}"#,
            r#"[1,2]"#,
            r#"{"retention":"#,
        ] {
            let result = days_of_org(ORG, bad, 30);
            assert!(
                matches!(result, Err(RetentionError::InvalidConfig { .. })),
                "it should refuse {bad}, got {result:?}"
            );
        }
    }

    #[test]
    fn negative_message_is_readable() {
        let error = days_of_org(ORG, r#"{"retention":{"days":-7}}"#, 30).unwrap_err();
        let text = error.to_string();
        assert!(text.contains("cannot be negative"), "{text}");
        assert!(text.contains("Nothing was deleted"), "{text}");
    }

    #[test]
    fn cutoff_subtracts_days_and_zero_has_no_cutoff() {
        let now = 1_795_131_511_000;
        assert_eq!(cutoff_ms(now, 0), None);
        assert_eq!(cutoff_ms(now, 30), Some(now - 30 * DAY_MS));
        assert_eq!(cutoff_ms(0, 30), Some(-30 * DAY_MS));
    }
}
