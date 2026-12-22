use poph_desktop_tauri_core::user_agent::{
    MACOS_BASE_USER_AGENT, WINDOWS_BASE_USER_AGENT, macos_user_agent, user_agent_suffix,
    windows_user_agent,
};

#[test]
fn user_agent_suffix_matches_the_desktop_contract() {
    assert_eq!(
        user_agent_suffix("0.3.0", "pop-harness"),
        " PopHarnessDesktop/0.3.0 (pop-harness)"
    );
}

#[test]
fn macos_user_agent_appends_the_suffix_to_the_wkwebview_base() {
    let agent = macos_user_agent("0.3.0", "pop-harness");
    assert_eq!(
        agent,
        format!("{MACOS_BASE_USER_AGENT} PopHarnessDesktop/0.3.0 (pop-harness)")
    );
    assert!(agent.starts_with("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)"));
    assert!(agent.ends_with("PopHarnessDesktop/0.3.0 (pop-harness)"));
}

#[test]
fn windows_user_agent_uses_the_installed_webview2_major_version() {
    let agent = windows_user_agent("131.0.2903.112", "0.3.0", "pop-harness")
        .expect("numeric webview version");
    assert_eq!(
        agent,
        format!(
            "{WINDOWS_BASE_USER_AGENT} Chrome/131.0.0.0 Safari/537.36 Edg/131.0.0.0 PopHarnessDesktop/0.3.0 (pop-harness)"
        )
    );
    assert_eq!(windows_user_agent("", "0.3.0", "pop-harness"), None);
    assert_eq!(
        windows_user_agent("not-a-version", "0.3.0", "pop-harness"),
        None
    );
}
