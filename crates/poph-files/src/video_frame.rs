use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::vision_image::VisionImageError;

const FRAME_TIMEOUT: Duration = Duration::from_secs(4);
const MAX_FRAME_BYTES: u64 = 64 * 1024 * 1024;
const CHECK_INTERVAL: Duration = Duration::from_millis(5);

pub fn first_frame_png(input: &Path) -> Result<Vec<u8>, VisionImageError> {
    let program = ffmpeg_program().ok_or_else(|| {
        VisionImageError::Unsupported("the video decoding tool is not available".to_owned())
    })?;
    let mut child = Command::new(&program)
        .arg("-hide_banner")
        .arg("-loglevel")
        .arg("error")
        .arg("-nostdin")
        .arg("-threads")
        .arg("1")
        .arg("-filter_threads")
        .arg("1")
        .arg("-filter_complex_threads")
        .arg("1")
        .arg("-protocol_whitelist")
        .arg("file,pipe")
        .arg("-i")
        .arg(input)
        .arg("-map")
        .arg("0:v:0")
        .arg("-frames:v")
        .arg("1")
        .arg("-an")
        .arg("-sn")
        .arg("-dn")
        .arg("-f")
        .arg("image2pipe")
        .arg("-vcodec")
        .arg("png")
        .arg("-threads")
        .arg("1")
        .arg("-")
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| {
            VisionImageError::Unsupported(format!(
                "the video decoding tool could not start ({})",
                error.kind()
            ))
        })?;
    let pipe = child.stdout.take().ok_or_else(|| {
        VisionImageError::Damaged("the video decoder has no output pipe".to_owned())
    })?;
    let reader = std::thread::spawn(move || {
        let mut buffer = Vec::new();
        let _ = pipe.take(MAX_FRAME_BYTES + 1).read_to_end(&mut buffer);
        buffer
    });
    let start = Instant::now();
    let state = loop {
        match child.try_wait() {
            Ok(Some(state)) => break Some(state),
            Ok(None) => {
                if start.elapsed() >= FRAME_TIMEOUT {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                std::thread::sleep(CHECK_INTERVAL);
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = reader.join();
                return Err(VisionImageError::Damaged(error.to_string()));
            }
        }
    };
    let output = reader.join().unwrap_or_default();
    let Some(state) = state else {
        return Err(VisionImageError::Damaged(
            "the video frame extraction took too long and was interrupted".to_owned(),
        ));
    };
    if !state.success() {
        return Err(VisionImageError::Damaged(
            "the video frame could not be extracted".to_owned(),
        ));
    }
    if output.is_empty() {
        return Err(VisionImageError::Damaged(
            "the video has no readable frame".to_owned(),
        ));
    }
    if output.len() as u64 > MAX_FRAME_BYTES {
        return Err(VisionImageError::Unsupported(
            "the video frame exceeds the size limit".to_owned(),
        ));
    }
    Ok(output)
}

fn ffmpeg_program() -> Option<PathBuf> {
    if let Some(paths) = std::env::var_os("PATH") {
        for folder in std::env::split_paths(&paths) {
            for name in ["ffmpeg", "ffmpeg.exe"] {
                let candidate = folder.join(name);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    for candidate in [
        "/usr/bin/ffmpeg",
        "/usr/local/bin/ffmpeg",
        "/opt/homebrew/bin/ffmpeg",
    ] {
        let path = Path::new(candidate);
        if path.is_file() {
            return Some(path.to_path_buf());
        }
    }
    None
}
