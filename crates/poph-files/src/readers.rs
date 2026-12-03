use std::io::{Cursor, Read};

use quick_xml::escape::resolve_predefined_entity;
use quick_xml::events::Event;
use zip::ZipArchive;

pub const XML_BLOCK_LIMIT: u64 = 32 * 1024 * 1024;
pub const XML_TOTAL_LIMIT: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loaded {
    pub text: String,
    pub characters: usize,
}

pub fn read(format: &str, bytes: &[u8], character_limit: usize) -> Result<Loaded, String> {
    let text = match format {
        "pdf" => pdf_extract::extract_text_from_mem(bytes)
            .map_err(|_| "the PDF could not be read (it may be corrupted)".to_owned())?,
        "docx" => docx(bytes)?,
        "pptx" => pptx(bytes)?,
        "xlsx" | "xls" => planilha(bytes)?,
        other => return Err(format!("unknown reading format: {other}")),
    };
    let text = text.trim().to_owned();
    let characters = text.chars().count();
    let text: String = text.chars().take(character_limit).collect();
    Ok(Loaded { text, characters })
}

fn open_zip(bytes: &[u8]) -> Result<ZipArchive<Cursor<&[u8]>>, String> {
    ZipArchive::new(Cursor::new(bytes))
        .map_err(|_| "the file is not a valid Office document".to_owned())
}

fn read_block(
    file: &mut ZipArchive<Cursor<&[u8]>>,
    name: &str,
    total: &mut u64,
) -> Result<Option<String>, String> {
    let mut input = match file.by_name(name) {
        Ok(input) => input,
        Err(zip::result::ZipError::FileNotFound) => return Ok(None),
        Err(_) => return Err("the Office document is damaged".to_owned()),
    };
    if input.size() > XML_BLOCK_LIMIT {
        return Err("the content, uncompressed, exceeds the 32 MB limit; file refused".to_owned());
    }
    let mut buffer = Vec::new();
    (&mut input)
        .take(XML_BLOCK_LIMIT + 1)
        .read_to_end(&mut buffer)
        .map_err(|_| "the Office document is damaged".to_owned())?;
    if buffer.len() as u64 > XML_BLOCK_LIMIT {
        return Err("the content, uncompressed, exceeds the 32 MB limit; file refused".to_owned());
    }
    *total += buffer.len() as u64;
    if *total > XML_TOTAL_LIMIT {
        return Err("the content, uncompressed, exceeds the 64 MB limit; file refused".to_owned());
    }
    Ok(Some(String::from_utf8_lossy(&buffer).into_owned()))
}

fn docx(bytes: &[u8]) -> Result<String, String> {
    let mut file = open_zip(bytes)?;
    let mut total = 0;
    match read_block(&mut file, "word/document.xml", &mut total)? {
        Some(xml) => Ok(xml_text(&xml)),
        None => Err("the Word document has no text content".to_owned()),
    }
}

fn pptx(bytes: &[u8]) -> Result<String, String> {
    let mut file = open_zip(bytes)?;
    let mut slides: Vec<(u32, String)> = file
        .file_names()
        .filter_map(|name| {
            let name = name.ok()?;
            let number = name
                .strip_prefix("ppt/slides/slide")?
                .strip_suffix(".xml")?
                .parse::<u32>()
                .ok()?;
            Some((number, name.into_owned()))
        })
        .collect();
    slides.sort_by_key(|(number, _)| *number);

    let mut total = 0;
    let mut parts = Vec::new();
    for (number, name) in slides {
        if let Some(xml) = read_block(&mut file, &name, &mut total)? {
            let text = xml_text(&xml);
            if !text.trim().is_empty() {
                parts.push(format!("Slide {number}:\n{}", text.trim()));
            }
        }
    }
    Ok(parts.join("\n\n"))
}

fn xml_text(xml: &str) -> String {
    let mut reader = quick_xml::Reader::from_str(xml);
    let mut output = String::new();
    let mut inside_text = false;
    let mut in_cell = false;
    while let Ok(event) = reader.read_event() {
        match event {
            Event::Eof => break,
            Event::Start(e) => match e.local_name().as_ref() {
                "t" => inside_text = true,
                "tc" => in_cell = true,
                "tab" => output.push('\t'),
                "br" => output.push('\n'),
                _ => {}
            },
            Event::Empty(e) => match e.local_name().as_ref() {
                "tab" => output.push('\t'),
                "br" => output.push('\n'),
                _ => {}
            },
            Event::End(e) => match e.local_name().as_ref() {
                "t" => inside_text = false,
                "p" if in_cell => output.push(' '),
                "p" => output.push('\n'),
                "tc" => {
                    in_cell = false;
                    trim_trailing_spaces(&mut output);
                    output.push('\t');
                }
                "tr" => {
                    while output.ends_with('\t') {
                        output.pop();
                    }
                    output.push('\n');
                }
                _ => {}
            },
            Event::Text(e) if inside_text => output.push_str(&e.xml10_content()),
            Event::GeneralRef(e) if inside_text => {
                if let Ok(Some(character)) = e.resolve_char_ref() {
                    output.push(character);
                } else if let Some(value) = resolve_predefined_entity(&e.xml10_content()) {
                    output.push_str(value);
                }
            }
            _ => {}
        }
    }
    output
}

fn trim_trailing_spaces(output: &mut String) {
    while output.ends_with(' ') {
        output.pop();
    }
}

fn planilha(bytes: &[u8]) -> Result<String, String> {
    use calamine::{Data, Reader, open_workbook_auto_from_rs};

    let mut planilha = open_workbook_auto_from_rs(Cursor::new(bytes)).map_err(|_| {
        "the spreadsheet could not be opened (it may be corrupted or in another format)".to_owned()
    })?;
    let names = planilha.sheet_names();
    let mut output = String::new();
    for name in names {
        let interval = planilha
            .worksheet_range(&name)
            .map_err(|_| "one of the spreadsheet sheets could not be read".to_owned())?;
        output.push_str(&format!("Sheet: {name}\n"));
        for line in interval.rows() {
            let cells: Vec<String> = line
                .iter()
                .map(|cell| match cell {
                    Data::Empty => String::new(),
                    other_value => other_value.to_string(),
                })
                .collect();
            if cells.iter().all(String::is_empty) {
                continue;
            }
            output.push_str(&cells.join("\t"));
            output.push('\n');
        }
        output.push('\n');
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_paragraphs_tables_entities() {
        let xml = r#"<w:document xmlns:w="x"><w:body>
            <w:p><w:r><w:t>Intake &amp; care</w:t></w:r></w:p>
            <w:tbl><w:tr><w:tc><w:p><w:r><w:t>Symptom</w:t></w:r></w:p></w:tc>
            <w:tc><w:p><w:r><w:t>Treatment</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
            <w:p><w:r><w:t>a</w:t><w:tab/><w:t>b</w:t></w:r></w:p>
        </w:body></w:document>"#;
        let text = xml_text(xml);
        assert!(text.contains("Intake & care"), "{text:?}");
        assert!(text.contains("Symptom\tTreatment\n"), "{text:?}");
        assert!(text.contains("a\tb"), "{text:?}");
    }

    #[test]
    fn non_xml_text_keeps_reading_alive() {
        assert_eq!(xml_text("<w:p><w:t>ok"), "ok");
    }

    #[test]
    fn cut_respects_character_limit() {
        let loaded = read("pdf", b"not a pdf", 10);
        assert!(loaded.is_err());
    }
}
