use super::font::FontFace;
use super::{MAX_FONT_SIZE, MIN_FONT_SIZE};

const LINE_HEIGHT_FACTOR: f32 = 1.2;
const HORIZONTAL_PADDING: f32 = 2.0;
const SIZE_STEPS: usize = 12;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TextLayout {
    pub(crate) size: f32,
    pub(crate) lines: Vec<String>,
    pub(crate) padding: f32,
    pub(crate) ascent: f32,
    pub(crate) line_height: f32,
}

impl TextLayout {
    pub(crate) fn height(&self) -> f32 {
        self.lines.len() as f32 * self.line_height
    }
}

pub(crate) fn layout_text(
    font: &FontFace,
    text: &str,
    width: f32,
    height: f32,
) -> Option<TextLayout> {
    if width <= 0.0 || height <= 0.0 {
        return None;
    }
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    if normalized.trim().is_empty() {
        return Some(TextLayout {
            size: MAX_FONT_SIZE,
            lines: Vec::new(),
            padding: 0.0,
            ascent: 0.0,
            line_height: 0.0,
        });
    }
    let padding = HORIZONTAL_PADDING.min(width * 0.1);
    let available = width - padding * 2.0;
    if available <= 0.0 {
        return None;
    }
    for step in 0..=SIZE_STEPS {
        let size = MAX_FONT_SIZE - 0.5 * step as f32;
        if size < MIN_FONT_SIZE {
            break;
        }
        let Some(lines) = wrap_at_size(font, &normalized, size, available) else {
            continue;
        };
        let line_height = size * LINE_HEIGHT_FACTOR;
        if lines.is_empty() {
            return Some(TextLayout {
                size: MAX_FONT_SIZE,
                lines: Vec::new(),
                padding,
                ascent: 0.0,
                line_height: 0.0,
            });
        }
        if lines.len() as f32 * line_height <= height + 0.001 {
            return Some(TextLayout {
                size,
                lines,
                padding,
                ascent: font.ascender(size),
                line_height,
            });
        }
    }
    None
}

fn wrap_at_size(font: &FontFace, text: &str, size: f32, available: f32) -> Option<Vec<String>> {
    let space_width = font.measure(" ", size);
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        let mut current = String::new();
        let mut current_width = 0.0;
        for word in paragraph.split_whitespace() {
            let resolved = font.resolve_text(word);
            if resolved.is_empty() {
                continue;
            }
            let word_width = font.measure(&resolved, size);
            if word_width > available {
                return None;
            }
            if current.is_empty() {
                current = resolved;
                current_width = word_width;
            } else if current_width + space_width + word_width <= available {
                current.push(' ');
                current.push_str(&resolved);
                current_width += space_width + word_width;
            } else {
                lines.push(std::mem::take(&mut current));
                current = resolved;
                current_width = word_width;
            }
        }
        lines.push(current);
    }
    if lines.iter().all(String::is_empty) {
        return Some(Vec::new());
    }
    Some(lines)
}
