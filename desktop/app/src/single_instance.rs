use poph_desktop_tauri_core::single_instance::{
    AcquireOutcome, SingleInstanceGuard, acquire as acquire_instance,
};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use tauri::AppHandle;

#[cfg(test)]
pub use poph_desktop_tauri_core::single_instance::LOCK_FILE_NAME;

static GUARDS: Mutex<Vec<SingleInstanceGuard>> = Mutex::new(Vec::new());
static APP_HANDLE: OnceLock<AppHandle> = OnceLock::new();
static PENDING_PRESENT: AtomicBool = AtomicBool::new(false);

pub fn bind_app_handle(app_handle: AppHandle) {
    let _ = APP_HANDLE.set(app_handle);
}

pub fn take_pending_present() -> bool {
    PENDING_PRESENT.swap(false, Ordering::SeqCst)
}

pub fn acquire(user_data_dir: &Path) -> bool {
    match acquire_instance(user_data_dir, handle_present_request) {
        AcquireOutcome::Primary(guard) => {
            GUARDS.lock().unwrap().push(guard);
            true
        }
        AcquireOutcome::Secondary => false,
    }
}

fn handle_present_request() {
    match APP_HANDLE.get() {
        Some(app_handle) => present_main_window(app_handle),
        None => {
            PENDING_PRESENT.store(true, Ordering::SeqCst);
        }
    }
}

pub fn present_main_window(app_handle: &AppHandle) {
    use tauri::Manager;
    let Some(window) = app_handle.get_webview_window("main") else {
        PENDING_PRESENT.store(true, Ordering::SeqCst);
        return;
    };
    #[cfg(target_os = "macos")]
    {
        let _ = app_handle.show();
    }
    let _ = window.show();
    let _ = window.unminimize();
    let _ = window.set_focus();
    crate::window_state::focus_webview(&window);
}

#[cfg(test)]
mod tests {
    use super::*;
    use poph_desktop_tauri_core::single_instance::{PRESENT_MESSAGE, is_present_message};
    use std::path::PathBuf;
    use std::sync::atomic::AtomicU64;

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(tag: &str) -> PathBuf {
        let unique = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "tau09-single-{tag}-{}-{unique}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn first_acquire_succeeds_and_second_is_refused() {
        let dir = temp_dir("lock");
        assert!(acquire(&dir));
        assert!(!acquire(&dir));
        assert!(dir.join(LOCK_FILE_NAME).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn different_dirs_do_not_block_each_other() {
        let first = temp_dir("first");
        let second = temp_dir("second");
        assert!(acquire(&first));
        assert!(acquire(&second));
        let _ = std::fs::remove_dir_all(&first);
        let _ = std::fs::remove_dir_all(&second);
    }

    #[test]
    fn present_message_shape() {
        assert!(is_present_message(PRESENT_MESSAGE.as_bytes()));
        assert!(!is_present_message(b"present"));
        assert!(!is_present_message(b"quit\n"));
        assert!(!is_present_message(b""));
    }
}
