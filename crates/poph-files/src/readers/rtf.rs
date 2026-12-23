use super::text::cp1252_char;
use super::{Failure, Loaded, finish};

#[derive(Clone, Copy)]
struct Group {
    ignore: bool,
    uc: usize,
    skip: usize,
}

pub fn extract(bytes: &[u8], character_limit: usize) -> Result<Loaded, Failure> {
    Ok(finish(rtf_text(bytes), character_limit))
}

fn rtf_text(bytes: &[u8]) -> String {
    let mut output = String::new();
    let mut groups = vec![Group {
        ignore: false,
        uc: 1,
        skip: 0,
    }];
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'{' => {
                let parent = *groups.last().unwrap_or(&Group {
                    ignore: false,
                    uc: 1,
                    skip: 0,
                });
                groups.push(Group {
                    ignore: parent.ignore,
                    uc: parent.uc,
                    skip: 0,
                });
                index += 1;
            }
            b'}' => {
                if groups.len() > 1 {
                    groups.pop();
                }
                index += 1;
            }
            b'\\' => {
                index += 1;
                if index >= bytes.len() {
                    break;
                }
                let next = bytes[index];
                if next.is_ascii_alphabetic() {
                    let start = index;
                    while index < bytes.len() && bytes[index].is_ascii_alphabetic() {
                        index += 1;
                    }
                    let word = &bytes[start..index];
                    let mut negative = false;
                    if index < bytes.len() && bytes[index] == b'-' {
                        negative = true;
                        index += 1;
                    }
                    let digits_start = index;
                    while index < bytes.len() && bytes[index].is_ascii_digit() {
                        index += 1;
                    }
                    let mut parameter = 0i64;
                    if index > digits_start {
                        parameter = std::str::from_utf8(&bytes[digits_start..index])
                            .ok()
                            .and_then(|text| text.parse::<i64>().ok())
                            .unwrap_or(0);
                    }
                    if negative {
                        parameter = -parameter;
                    }
                    if index < bytes.len() && bytes[index] == b' ' {
                        index += 1;
                    }
                    let top = groups.last_mut().unwrap();
                    match word {
                        b"fonttbl"
                        | b"colortbl"
                        | b"stylesheet"
                        | b"info"
                        | b"pict"
                        | b"object"
                        | b"header"
                        | b"footer"
                        | b"headerl"
                        | b"headerr"
                        | b"footerl"
                        | b"footerr"
                        | b"footnote"
                        | b"fldinst"
                        | b"bkmkstart"
                        | b"bkmkend"
                        | b"listtable"
                        | b"listoverridetable"
                        | b"revtbl"
                        | b"rsidtbl"
                        | b"generator"
                        | b"xmlnstbl"
                        | b"themedata"
                        | b"colorschememapping"
                        | b"datastore"
                        | b"latentstyles" => {
                            top.ignore = true;
                        }
                        b"uc" => {
                            top.uc = parameter.clamp(0, 16) as usize;
                        }
                        b"u" => {
                            let code = if parameter < 0 {
                                parameter + 65_536
                            } else {
                                parameter
                            };
                            let character = u32::try_from(code)
                                .ok()
                                .and_then(char::from_u32)
                                .unwrap_or(char::REPLACEMENT_CHARACTER);
                            emit(&mut groups, &mut output, character);
                            if let Some(current) = groups.last_mut() {
                                current.skip = current.uc;
                            }
                        }
                        b"par" | b"line" | b"page" | b"sect" | b"row" | b"nestrow" => {
                            emit(&mut groups, &mut output, '\n');
                        }
                        b"tab" | b"cell" => emit(&mut groups, &mut output, '\t'),
                        b"emdash" => emit(&mut groups, &mut output, '\u{2014}'),
                        b"endash" => emit(&mut groups, &mut output, '\u{2013}'),
                        b"lquote" => emit(&mut groups, &mut output, '\u{2018}'),
                        b"rquote" => emit(&mut groups, &mut output, '\u{2019}'),
                        b"ldblquote" => emit(&mut groups, &mut output, '\u{201C}'),
                        b"rdblquote" => emit(&mut groups, &mut output, '\u{201D}'),
                        b"bullet" => emit(&mut groups, &mut output, '\u{2022}'),
                        b"enspace" => emit(&mut groups, &mut output, '\u{2002}'),
                        b"emspace" => emit(&mut groups, &mut output, '\u{2003}'),
                        b"qmspace" => emit(&mut groups, &mut output, '\u{2005}'),
                        b"bin" if parameter > 0 => {
                            index = index
                                .saturating_add(usize::try_from(parameter).unwrap_or(0))
                                .min(bytes.len());
                        }
                        _ => {}
                    }
                } else {
                    match next {
                        b'\\' | b'{' | b'}' => emit(&mut groups, &mut output, char::from(next)),
                        b'\'' => {
                            if index + 2 < bytes.len()
                                && let (Some(high), Some(low)) =
                                    (hex_value(bytes[index + 1]), hex_value(bytes[index + 2]))
                            {
                                emit(&mut groups, &mut output, cp1252_char(high * 16 + low));
                                index += 3;
                            } else {
                                index += 1;
                            }
                        }
                        b'*' => {
                            if let Some(top) = groups.last_mut() {
                                top.ignore = true;
                            }
                            index += 1;
                        }
                        b'~' => {
                            emit(&mut groups, &mut output, '\u{00A0}');
                            index += 1;
                        }
                        b'_' => {
                            emit(&mut groups, &mut output, '\u{2011}');
                            index += 1;
                        }
                        b'-' => {
                            emit(&mut groups, &mut output, '\u{00AD}');
                            index += 1;
                        }
                        b'\r' => {
                            if bytes.get(index + 1) == Some(&b'\n') {
                                index += 2;
                            } else {
                                index += 1;
                            }
                        }
                        b'\n' => index += 1,
                        _ => index += 1,
                    }
                }
            }
            b'\r' | b'\n' => {
                index += 1;
            }
            byte => {
                if byte < 0x80 {
                    emit(&mut groups, &mut output, char::from(byte));
                } else {
                    emit(&mut groups, &mut output, cp1252_char(byte));
                }
                index += 1;
            }
        }
    }
    output
}

fn emit(groups: &mut [Group], output: &mut String, character: char) {
    let Some(top) = groups.last_mut() else {
        return;
    };
    if top.skip > 0 {
        top.skip -= 1;
        return;
    }
    if !top.ignore {
        output.push(character);
    }
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rtf_skips_destinations_and_decodes_escapes() {
        let source = br"{\rtf1\ansi\deff0{\fonttbl{\f0 Arial;}}{\*\generator Test;}\f0\fs24 Hello \b world\b0\par Second \'e7\'e3o\u233? \tab end\par}";
        let text = rtf_text(source);
        assert!(text.contains("Hello world"), "{text:?}");
        assert!(
            text.contains("Second \u{00E7}\u{00E3}o\u{00E9}"),
            "{text:?}"
        );
        assert!(text.contains("end"), "{text:?}");
        assert!(!text.contains("Arial"), "{text:?}");
        assert!(!text.contains("generator"), "{text:?}");
    }
}
