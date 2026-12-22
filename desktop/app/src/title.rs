use std::sync::OnceLock;
use tauri::{Manager, WebviewWindow};

static PRODUCT_NAME: OnceLock<String> = OnceLock::new();

pub fn set_product_name(name: &str) {
    let _ = PRODUCT_NAME.set(name.to_string());
}

pub fn product_name() -> Option<&'static str> {
    PRODUCT_NAME.get().map(|value| value.as_str())
}

pub fn resolve_title(title: &str, fallback: &str) -> String {
    if title.is_empty() {
        fallback.to_string()
    } else {
        title.to_string()
    }
}

pub fn resolved_title_for(window_label: &str, title: &str, current_title: &str) -> String {
    if window_label != "main" {
        return title.to_string();
    }
    if !title.is_empty() {
        return title.to_string();
    }
    match product_name() {
        Some(fallback) => resolve_title(title, fallback),
        None => resolve_title(title, current_title),
    }
}

pub fn handle_title_changed(window: WebviewWindow, title: String) {
    let current = window.title().unwrap_or_default();
    let resolved = resolved_title_for(window.label(), &title, &current);
    if resolved == current {
        return;
    }
    let app_handle = window.app_handle().clone();
    let _ = app_handle.run_on_main_thread(move || {
        let _ = window.set_title(&resolved);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_title_falls_back() {
        assert_eq!(
            resolve_title("", "POP Harness (Tauri)"),
            "POP Harness (Tauri)"
        );
    }

    #[test]
    fn non_empty_title_wins() {
        assert_eq!(
            resolve_title("(3) Inbox", "POP Harness (Tauri)"),
            "(3) Inbox"
        );
        assert_eq!(resolve_title(" ", "Fallback"), " ");
    }

    #[test]
    fn child_window_keeps_its_own_title() {
        assert_eq!(resolved_title_for("window-1", "", "ignored"), "");
        assert_eq!(resolved_title_for("window-1", "Child", "ignored"), "Child");
    }
}
