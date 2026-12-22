use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

pub const LOCK_FILE_NAME: &str = "instance.lock";
pub const SOCKET_FILE_NAME: &str = "instance.sock";
pub const PORT_FILE_NAME: &str = "instance.port";
pub const PRESENT_MESSAGE: &str = "present\n";

pub struct SingleInstanceGuard {
    _lock: Option<File>,
}

pub enum AcquireOutcome {
    Primary(SingleInstanceGuard),
    Secondary,
}

impl AcquireOutcome {
    pub fn is_primary(&self) -> bool {
        matches!(self, AcquireOutcome::Primary(_))
    }
}

pub fn acquire<F>(user_data_dir: &Path, on_present: F) -> AcquireOutcome
where
    F: Fn() + Send + 'static,
{
    if std::fs::create_dir_all(user_data_dir).is_err() {
        return AcquireOutcome::Primary(SingleInstanceGuard { _lock: None });
    }
    let lock_path = user_data_dir.join(LOCK_FILE_NAME);
    if let Some(lock) = try_lock(&lock_path) {
        start_listener(user_data_dir, on_present);
        return AcquireOutcome::Primary(SingleInstanceGuard { _lock: Some(lock) });
    }
    for _ in 0..5 {
        if forward_present(user_data_dir) {
            return AcquireOutcome::Secondary;
        }
        std::thread::sleep(Duration::from_millis(100));
        if let Some(lock) = try_lock(&lock_path) {
            start_listener(user_data_dir, on_present);
            return AcquireOutcome::Primary(SingleInstanceGuard { _lock: Some(lock) });
        }
    }
    AcquireOutcome::Secondary
}

fn try_lock(lock_path: &Path) -> Option<File> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock_path)
        .ok()?;
    match file.try_lock() {
        Ok(()) => Some(file),
        Err(_) => None,
    }
}

pub fn is_present_message(bytes: &[u8]) -> bool {
    bytes == PRESENT_MESSAGE.as_bytes()
}

#[cfg(target_os = "linux")]
fn start_listener<F>(user_data_dir: &Path, on_present: F)
where
    F: Fn() + Send + 'static,
{
    use std::os::unix::net::UnixListener;
    let socket_path = user_data_dir.join(SOCKET_FILE_NAME);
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
                on_present();
            }
        }
    });
}

#[cfg(target_os = "linux")]
pub fn forward_present(user_data_dir: &Path) -> bool {
    use std::os::unix::net::UnixStream;
    let socket_path = user_data_dir.join(SOCKET_FILE_NAME);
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

#[cfg(not(target_os = "linux"))]
fn start_listener<F>(user_data_dir: &Path, on_present: F)
where
    F: Fn() + Send + 'static,
{
    use std::net::TcpListener;
    let Ok(listener) = TcpListener::bind(("127.0.0.1", 0)) else {
        return;
    };
    let Ok(address) = listener.local_addr() else {
        return;
    };
    let port_path = user_data_dir.join(PORT_FILE_NAME);
    let _ = std::fs::remove_file(&port_path);
    if std::fs::write(&port_path, address.port().to_string()).is_err() {
        return;
    }
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else {
                continue;
            };
            let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
            let mut buffer = [0_u8; 64];
            let Ok(read) = stream.read(&mut buffer) else {
                continue;
            };
            if is_present_message(&buffer[..read]) {
                on_present();
            }
        }
    });
}

#[cfg(not(target_os = "linux"))]
pub fn forward_present(user_data_dir: &Path) -> bool {
    use std::net::{SocketAddr, TcpStream};
    let port_path = user_data_dir.join(PORT_FILE_NAME);
    let Ok(text) = std::fs::read_to_string(port_path) else {
        return false;
    };
    let Ok(port) = text.trim().parse::<u16>() else {
        return false;
    };
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(mut stream) = TcpStream::connect_timeout(&address, Duration::from_millis(500)) else {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(tag: &str) -> PathBuf {
        let unique = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("poph-single-{tag}-{}-{unique}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn present_message_shape() {
        assert!(is_present_message(PRESENT_MESSAGE.as_bytes()));
        assert!(!is_present_message(b"present"));
        assert!(!is_present_message(b"quit\n"));
        assert!(!is_present_message(b""));
    }

    #[test]
    fn first_acquire_is_primary_and_second_forwards_present() {
        let dir = temp_dir("acquire");
        let flag = Arc::new(AtomicBool::new(false));
        let flag_primary = flag.clone();
        let primary = acquire(&dir, move || {
            flag_primary.store(true, Ordering::SeqCst);
        });
        assert!(primary.is_primary());
        let second = acquire(&dir, || {});
        assert!(!second.is_primary());
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !flag.load(Ordering::SeqCst) && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(flag.load(Ordering::SeqCst));
        drop(primary);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn different_dirs_do_not_block_each_other() {
        let first = temp_dir("first");
        let second = temp_dir("second");
        assert!(acquire(&first, || {}).is_primary());
        assert!(acquire(&second, || {}).is_primary());
        let _ = std::fs::remove_dir_all(&first);
        let _ = std::fs::remove_dir_all(&second);
    }

    #[cfg(unix)]
    #[test]
    fn forward_reaches_listener_without_app_callback_state() {
        let dir = temp_dir("forward");
        let flag = Arc::new(AtomicBool::new(false));
        let flag_listener = flag.clone();
        let primary = acquire(&dir, move || {
            flag_listener.store(true, Ordering::SeqCst);
        });
        assert!(primary.is_primary());
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let mut sent = false;
        while std::time::Instant::now() < deadline {
            if forward_present(&dir) {
                sent = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(sent);
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !flag.load(Ordering::SeqCst) && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(flag.load(Ordering::SeqCst));
        drop(primary);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
