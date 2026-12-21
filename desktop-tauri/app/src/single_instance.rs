use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use tauri::AppHandle;

pub const LOCK_FILE_NAME: &str = "instance.lock";
pub const SOCKET_FILE_NAME: &str = "instance.sock";
pub const PRESENT_MESSAGE: &str = "present\n";

static LOCK_FILES: Mutex<Vec<File>> = Mutex::new(Vec::new());
static APP_HANDLE: OnceLock<AppHandle> = OnceLock::new();
static PENDING_PRESENT: AtomicBool = AtomicBool::new(false);

pub fn bind_app_handle(app_handle: AppHandle) {
    let _ = APP_HANDLE.set(app_handle);
}

pub fn take_pending_present() -> bool {
    PENDING_PRESENT.swap(false, Ordering::SeqCst)
}

#[cfg(unix)]
pub fn acquire(user_data_dir: &Path) -> bool {
    if crate::shell_glue::create_private_dir(user_data_dir).is_err() {
        return true;
    }
    let lock_path = user_data_dir.join(LOCK_FILE_NAME);
    let socket_path = user_data_dir.join(SOCKET_FILE_NAME);
    if try_lock(&lock_path) {
        start_listener(socket_path);
        return true;
    }
    for _ in 0..5 {
        if forward_present(&socket_path) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
        if try_lock(&lock_path) {
            start_listener(socket_path);
            return true;
        }
    }
    false
}

#[cfg(not(unix))]
pub fn acquire(_user_data_dir: &Path) -> bool {
    true
}

#[cfg(unix)]
fn try_lock(lock_path: &Path) -> bool {
    let Ok(file) = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock_path)
    else {
        return false;
    };
    match file.try_lock() {
        Ok(()) => {
            LOCK_FILES.lock().unwrap().push(file);
            true
        }
        Err(_) => false,
    }
}

#[cfg(unix)]
fn forward_present(socket_path: &Path) -> bool {
    use std::os::unix::net::UnixStream;
    let Ok(mut stream) = UnixStream::connect(socket_path) else {
        return false;
    };
    stream
        .set_read_timeout(Some(Duration::from_millis(500)))
        .ok();
    stream
        .set_write_timeout(Some(Duration::from_millis(500)))
        .ok();
    stream.write_all(PRESENT_MESSAGE.as_bytes()).is_ok()
}

#[cfg(unix)]
fn start_listener(socket_path: PathBuf) {
    use std::os::unix::net::UnixListener;
    let _ = std::fs::remove_file(&socket_path);
    let Ok(listener) = UnixListener::bind(&socket_path) else {
        return;
    };
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else {
                continue;
            };
            let mut buffer = [0_u8; 64];
            let Ok(read) = stream.read(&mut buffer) else {
                continue;
            };
            if is_present_message(&buffer[..read]) {
                handle_present_request();
            }
        }
    });
}

pub fn is_present_message(bytes: &[u8]) -> bool {
    bytes == PRESENT_MESSAGE.as_bytes()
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
    let _ = window.show();
    let _ = window.unminimize();
    let _ = window.set_focus();
    crate::window_state::focus_webview(&window);
}

#[cfg(test)]
mod tests {
    use super::*;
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

    #[test]
    fn forward_reaches_listener_without_app_handle() {
        #[cfg(unix)]
        {
            let dir = temp_dir("socket");
            std::fs::create_dir_all(&dir).unwrap();
            let socket_path = dir.join(SOCKET_FILE_NAME);
            start_listener(socket_path.clone());
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            let mut sent = false;
            while std::time::Instant::now() < deadline {
                if forward_present(&socket_path) {
                    sent = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            assert!(sent);
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            let mut pending = false;
            while std::time::Instant::now() < deadline {
                if take_pending_present() {
                    pending = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(pending);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
