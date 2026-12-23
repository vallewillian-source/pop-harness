use std::io::Cursor;

use lofty::file::AudioFile;
use lofty::probe::Probe;

use super::Loaded;

pub fn is_audio_format(format: &str) -> bool {
    matches!(
        format,
        "ogg"
            | "oga"
            | "opus"
            | "mp3"
            | "m4a"
            | "m4b"
            | "mp4"
            | "aac"
            | "wav"
            | "wave"
            | "flac"
            | "aiff"
            | "aif"
            | "wma"
            | "amr"
            | "webm"
            | "mka"
    )
}

pub fn duration_ms(bytes: &[u8]) -> Option<u64> {
    let probe = Probe::new(Cursor::new(bytes)).guess_file_type().ok()?;
    let file = probe.read().ok()?;
    let millis = file.properties().duration().as_millis();
    if millis == 0 {
        return None;
    }
    u64::try_from(millis).ok()
}

pub fn extract(bytes: &[u8]) -> Loaded {
    Loaded {
        text: String::new(),
        characters: 0,
        truncated: false,
        duration_ms: duration_ms(bytes),
        extraction_reason: None,
    }
}
