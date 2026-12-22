pub const MACOS_BASE_USER_AGENT: &str =
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko)";

pub const WINDOWS_BASE_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko)";

pub fn user_agent_suffix(app_version: &str, profile_id: &str) -> String {
    format!(" PopHarnessDesktop/{app_version} ({profile_id})")
}

pub fn macos_user_agent(app_version: &str, profile_id: &str) -> String {
    format!(
        "{MACOS_BASE_USER_AGENT}{}",
        user_agent_suffix(app_version, profile_id)
    )
}

pub fn windows_user_agent(
    webview_version: &str,
    app_version: &str,
    profile_id: &str,
) -> Option<String> {
    let major = webview_version.split('.').next()?;
    if major.is_empty() || !major.chars().all(|character| character.is_ascii_digit()) {
        return None;
    }
    Some(format!(
        "{WINDOWS_BASE_USER_AGENT} Chrome/{major}.0.0.0 Safari/537.36 Edg/{major}.0.0.0{}",
        user_agent_suffix(app_version, profile_id)
    ))
}
