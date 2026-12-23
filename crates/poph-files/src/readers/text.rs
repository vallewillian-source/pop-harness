use super::{Loaded, finish};

pub fn extract_plain(bytes: &[u8], character_limit: usize) -> Result<Loaded, super::Failure> {
    let text = decode_text(bytes);
    Ok(finish(text, character_limit))
}

pub fn extract_html(bytes: &[u8], character_limit: usize) -> Result<Loaded, super::Failure> {
    let source = decode_text(bytes);
    let text = html_text(&source);
    Ok(finish(text, character_limit))
}

pub(crate) fn decode_text(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return decode_utf16(rest, u16::from_le_bytes);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return decode_utf16(rest, u16::from_be_bytes);
    }
    if let Some(text) = decode_utf16_without_bom(bytes) {
        return text;
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_owned();
    }
    bytes.iter().map(|&byte| cp1252_char(byte)).collect()
}

fn decode_utf16(bytes: &[u8], convert: fn([u8; 2]) -> u16) -> String {
    let units = bytes.as_chunks::<2>().0.iter().map(|chunk| convert(*chunk));
    char::decode_utf16(units)
        .map(|item| item.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

fn decode_utf16_without_bom(bytes: &[u8]) -> Option<String> {
    if bytes.len() < 4 || !bytes.len().is_multiple_of(2) {
        return None;
    }
    let pairs = bytes.len() / 2;
    let even_zero = bytes.iter().step_by(2).filter(|&&byte| byte == 0).count();
    let odd_zero = bytes
        .iter()
        .skip(1)
        .step_by(2)
        .filter(|&&byte| byte == 0)
        .count();
    if odd_zero * 2 >= pairs && even_zero * 8 < pairs {
        Some(decode_utf16(bytes, u16::from_le_bytes))
    } else if even_zero * 2 >= pairs && odd_zero * 8 < pairs {
        Some(decode_utf16(bytes, u16::from_be_bytes))
    } else {
        None
    }
}

pub(crate) fn cp1252_char(byte: u8) -> char {
    const HIGH: [char; 32] = [
        '\u{20AC}', '\u{0081}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}',
        '\u{2021}', '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{008D}',
        '\u{017D}', '\u{008F}', '\u{0090}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}',
        '\u{2022}', '\u{2013}', '\u{2014}', '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}',
        '\u{0153}', '\u{009D}', '\u{017E}', '\u{0178}',
    ];
    if (0x80..=0x9F).contains(&byte) {
        HIGH[(byte - 0x80) as usize]
    } else {
        char::from(byte)
    }
}

fn html_text(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut output = String::new();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'<' {
            if input[index..].starts_with("<!--") {
                match input[index + 4..].find("-->") {
                    Some(offset) => index = index + 4 + offset + 3,
                    None => break,
                }
                continue;
            }
            let tag = parse_tag(input, index);
            if !tag.closing && !tag.self_closing && (tag.name == "script" || tag.name == "style") {
                let marker = format!("</{}", tag.name);
                match find_ignore_case(input, tag.end, &marker) {
                    Some(found) => {
                        index = input[found..]
                            .find('>')
                            .map(|offset| found + offset + 1)
                            .unwrap_or(bytes.len());
                    }
                    None => break,
                }
                continue;
            }
            if is_block_tag(&tag.name) {
                output.push('\n');
            } else if tag.closing && (tag.name == "td" || tag.name == "th") {
                push_separator(&mut output, '\t');
            }
            index = tag.end;
            continue;
        }
        if bytes[index] == b'&' {
            if let Some((decoded, consumed)) = decode_entity(&input[index..]) {
                output.push_str(&decoded);
                index += consumed;
            } else {
                output.push('&');
                index += 1;
            }
            continue;
        }
        let start = index;
        while index < bytes.len() && bytes[index] != b'<' && bytes[index] != b'&' {
            index += 1;
        }
        let chunk = &input[start..index];
        if !chunk.is_empty() {
            output.push_str(chunk);
        }
    }
    output
}

struct Tag {
    name: String,
    closing: bool,
    self_closing: bool,
    end: usize,
}

fn parse_tag(input: &str, start: usize) -> Tag {
    let bytes = input.as_bytes();
    let mut index = start + 1;
    let closing = bytes.get(index) == Some(&b'/');
    if closing {
        index += 1;
    }
    while index < bytes.len() && bytes[index].is_ascii_whitespace() {
        index += 1;
    }
    let name_start = index;
    while index < bytes.len()
        && (bytes[index].is_ascii_alphanumeric() || matches!(bytes[index], b'-' | b':' | b'_'))
    {
        index += 1;
    }
    let name = input[name_start..index].to_ascii_lowercase();
    let mut quote: Option<u8> = None;
    while index < bytes.len() {
        let byte = bytes[index];
        match quote {
            Some(delimiter) => {
                if byte == delimiter {
                    quote = None;
                }
            }
            None => match byte {
                b'"' | b'\'' => quote = Some(byte),
                b'>' => {
                    let self_closing = index > start + 1 && bytes[index - 1] == b'/';
                    return Tag {
                        name,
                        closing,
                        self_closing,
                        end: index + 1,
                    };
                }
                _ => {}
            },
        }
        index += 1;
    }
    Tag {
        name,
        closing,
        self_closing: false,
        end: bytes.len(),
    }
}

fn find_ignore_case(input: &str, from: usize, needle: &str) -> Option<usize> {
    let haystack = input.as_bytes();
    let needle = needle.as_bytes();
    if needle.is_empty() || from + needle.len() > haystack.len() {
        return None;
    }
    (from..=haystack.len() - needle.len())
        .find(|&index| haystack[index..index + needle.len()].eq_ignore_ascii_case(needle))
}

fn is_block_tag(name: &str) -> bool {
    matches!(
        name,
        "p" | "div"
            | "br"
            | "hr"
            | "li"
            | "ul"
            | "ol"
            | "tr"
            | "table"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "section"
            | "article"
            | "header"
            | "footer"
            | "main"
            | "nav"
            | "aside"
            | "blockquote"
            | "pre"
            | "title"
            | "body"
            | "html"
            | "head"
            | "dd"
            | "dt"
            | "figure"
            | "figcaption"
            | "form"
            | "fieldset"
            | "option"
    )
}

fn push_separator(output: &mut String, separator: char) {
    if !output.is_empty() && !output.ends_with(separator) && !output.ends_with('\n') {
        output.push(separator);
    }
}

fn decode_entity(input: &str) -> Option<(String, usize)> {
    let semicolon = input.find(';')?;
    if semicolon > 16 {
        return None;
    }
    let body = &input[1..semicolon];
    let decoded = match body {
        "amp" => "&".to_owned(),
        "lt" => "<".to_owned(),
        "gt" => ">".to_owned(),
        "quot" => "\"".to_owned(),
        "apos" => "'".to_owned(),
        "nbsp" => "\u{00A0}".to_owned(),
        other if other.starts_with("#x") || other.starts_with("#X") => {
            let code = u32::from_str_radix(&other[2..], 16).ok()?;
            char::from_u32(code)?.to_string()
        }
        other if other.starts_with('#') => {
            let code = other[1..].parse::<u32>().ok()?;
            char::from_u32(code)?.to_string()
        }
        _ => return None,
    };
    Some((decoded, semicolon + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoder_handles_bom_and_windows_1252() {
        let utf16le = [0xFF, 0xFE, b'A', 0x00, b'\xE7', 0x00];
        assert_eq!(decode_text(&utf16le), "A\u{00E7}");
        let utf16be = [0xFE, 0xFF, 0x00, b'B', 0x00, 0xE9];
        assert_eq!(decode_text(&utf16be), "B\u{00E9}");
        let cp1252 = [0x41, 0xE7, 0xE3, 0x20, 0x93, 0x6F, 0x94];
        assert_eq!(decode_text(&cp1252), "A\u{00E7}\u{00E3} \u{201C}o\u{201D}");
    }

    #[test]
    fn html_keeps_text_only() {
        let html = b"<html><head><style>p{color:red}</style><script>alert(1)</script></head><body><p>Hello &amp; <b>world</b></p><p>Caf&eacute; &#233; bom</p></body></html>";
        let text = html_text(&decode_text(html));
        assert!(text.contains("Hello & world"), "{text:?}");
        assert!(text.contains("Caf"), "{text:?}");
        assert!(text.contains("bom"), "{text:?}");
        assert!(!text.contains("color"), "{text:?}");
        assert!(!text.contains("alert"), "{text:?}");
        assert!(!text.contains("<b>"), "{text:?}");
    }
}
