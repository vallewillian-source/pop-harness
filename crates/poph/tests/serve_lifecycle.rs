use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("binds an ephemeral port");
    listener.local_addr().expect("reads the port").port()
}

fn test_dir(label: &str, port: u16) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "poph-serve-lifecycle-{label}-{port}-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("data")).expect("creates the test folder");
    dir
}

fn write_config(dir: &Path, port: u16) {
    let text = format!(
        "[data]\ndirectory = \"{}\"\n\n[server]\nport = {port}\n",
        dir.join("data").display()
    );
    fs::write(dir.join("poph.toml"), text).expect("writes the configuration");
}

fn poph_command(dir: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_poph"));
    command.current_dir(dir).env_clear();
    command
}

fn migrate(dir: &Path) {
    let output = poph_command(dir)
        .args(["migrate", "--config", "poph.toml"])
        .output()
        .expect("runs migrate");
    assert!(output.status.success(), "migrate: {output:?}");
}

fn spawn_serve(dir: &Path, extra: &[&str]) -> Child {
    let mut command = poph_command(dir);
    command
        .args(["serve", "--config", "poph.toml"])
        .args(extra)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command.spawn().expect("starts the server")
}

fn wait_healthy(port: u16, child: &mut Child) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline {
        if let Some(status) = child.try_wait().expect("checks the server") {
            panic!("the server exited early with {status}");
        }
        if let Ok(mut stream) = TcpStream::connect(("127.0.0.1", port)) {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            if stream
                .write_all(b"GET /healthz HTTP/1.0\r\nHost: 127.0.0.1\r\n\r\n")
                .is_ok()
            {
                let mut response = String::new();
                let _ = stream.read_to_string(&mut response);
                if response.contains("200") {
                    return;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("the server did not become healthy on port {port}");
}

fn wait_exit(child: &mut Child, seconds: u64) -> std::process::ExitStatus {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    while Instant::now() < deadline {
        if let Some(status) = child.try_wait().expect("checks the server") {
            return status;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = child.kill();
    let _ = child.wait();
    panic!("the server did not exit within {seconds} seconds");
}

fn assert_still_running(child: &mut Child, millis: u64) {
    std::thread::sleep(Duration::from_millis(millis));
    match child.try_wait().expect("checks the server") {
        Some(status) => panic!("the server exited unexpectedly with {status}"),
        None => {}
    }
}

#[test]
fn serve_stops_on_stdin_eof_when_flag_is_set() {
    let port = free_port();
    let dir = test_dir("stdin-eof", port);
    write_config(&dir, port);
    migrate(&dir);
    let mut child = spawn_serve(&dir, &["--stop-on-stdin-eof"]);
    wait_healthy(port, &mut child);
    drop(child.stdin.take());
    let status = wait_exit(&mut child, 10);
    assert!(status.success(), "stdin EOF exit: {status}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn serve_keeps_running_on_stdin_eof_by_default() {
    let port = free_port();
    let dir = test_dir("default", port);
    write_config(&dir, port);
    migrate(&dir);
    let mut child = spawn_serve(&dir, &[]);
    wait_healthy(port, &mut child);
    drop(child.stdin.take());
    assert_still_running(&mut child, 750);
    #[cfg(unix)]
    {
        let killed = Command::new("kill")
            .args(["-TERM", &child.id().to_string()])
            .status()
            .expect("sends SIGTERM");
        assert!(killed.success());
        let status = wait_exit(&mut child, 10);
        assert!(status.success(), "SIGTERM exit: {status}");
    }
    #[cfg(not(unix))]
    {
        let _ = child.kill();
        let _ = child.wait();
    }
    let _ = fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn serve_stops_on_sigterm() {
    let port = free_port();
    let dir = test_dir("sigterm", port);
    write_config(&dir, port);
    migrate(&dir);
    let mut child = spawn_serve(&dir, &["--stop-on-stdin-eof"]);
    wait_healthy(port, &mut child);
    let killed = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .expect("sends SIGTERM");
    assert!(killed.success());
    let status = wait_exit(&mut child, 10);
    assert!(status.success(), "SIGTERM exit: {status}");
    let _ = fs::remove_dir_all(&dir);
}
