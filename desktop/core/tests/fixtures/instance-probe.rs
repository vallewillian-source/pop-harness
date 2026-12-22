use poph_desktop_tauri_core::single_instance::{AcquireOutcome, acquire};
use std::io::Write;
use std::path::Path;
use std::time::Duration;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mode = args.get(1).map(String::as_str).unwrap_or("");
    match mode {
        "primary" => {
            let dir = args.get(2).map(String::as_str).unwrap_or("");
            let marker = args.get(3).cloned().unwrap_or_default();
            let outcome = acquire(Path::new(dir), move || {
                if let Ok(mut file) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&marker)
                {
                    let _ = writeln!(file, "present");
                }
            });
            match outcome {
                AcquireOutcome::Primary(_guard) => {
                    println!("PRIMARY");
                    let _ = std::io::stdout().flush();
                    loop {
                        std::thread::sleep(Duration::from_secs(60));
                    }
                }
                AcquireOutcome::Secondary => {
                    println!("SECONDARY");
                    let _ = std::io::stdout().flush();
                    std::process::exit(3);
                }
            }
        }
        "secondary" => {
            let dir = args.get(2).map(String::as_str).unwrap_or("");
            match acquire(Path::new(dir), || {}) {
                AcquireOutcome::Secondary => {
                    println!("FORWARDED");
                    let _ = std::io::stdout().flush();
                }
                AcquireOutcome::Primary(_guard) => {
                    println!("PRIMARY");
                    let _ = std::io::stdout().flush();
                    std::process::exit(4);
                }
            }
        }
        _ => {
            eprintln!("usage: instance-probe primary <dir> <marker> | secondary <dir>");
            std::process::exit(2);
        }
    }
}
