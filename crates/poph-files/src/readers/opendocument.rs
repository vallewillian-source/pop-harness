use std::io::{Cursor, Read};

use quick_xml::escape::resolve_predefined_entity;
use quick_xml::events::{BytesStart, Event};
use zip::ZipArchive;

use super::{Failure, Loaded, Reason, XML_BLOCK_LIMIT, XML_TOTAL_LIMIT, finish};

pub fn docx(bytes: &[u8], character_limit: usize) -> Result<Loaded, Failure> {
    let mut file = open_zip(bytes)?;
    let mut total = 0;
    match read_block(&mut file, "word/document.xml", &mut total)? {
        Some(xml) => Ok(finish(xml_text(&xml), character_limit)),
        None => Err(Failure::new(
            Reason::Damaged,
            "the Word document has no text content",
        )),
    }
}

pub fn pptx(bytes: &[u8], character_limit: usize) -> Result<Loaded, Failure> {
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
    Ok(finish(parts.join("\n\n"), character_limit))
}

pub fn spreadsheet(bytes: &[u8], character_limit: usize) -> Result<Loaded, Failure> {
    let text = planilha(bytes)?;
    Ok(finish(text, character_limit))
}

pub fn opendocument(bytes: &[u8], character_limit: usize) -> Result<Loaded, Failure> {
    let mut file = open_zip(bytes)?;
    let mut total = 0;
    match read_block(&mut file, "content.xml", &mut total)? {
        Some(xml) => Ok(finish(odf_text(&xml), character_limit)),
        None => Err(Failure::new(
            Reason::Damaged,
            "the OpenDocument has no text content",
        )),
    }
}

fn open_zip(bytes: &[u8]) -> Result<ZipArchive<Cursor<&[u8]>>, Failure> {
    ZipArchive::new(Cursor::new(bytes))
        .map_err(|_| Failure::new(Reason::Damaged, "the file is not a valid Office document"))
}

fn read_block(
    file: &mut ZipArchive<Cursor<&[u8]>>,
    name: &str,
    total: &mut u64,
) -> Result<Option<String>, Failure> {
    let mut input = match file.by_name(name) {
        Ok(input) => input,
        Err(zip::result::ZipError::FileNotFound) => return Ok(None),
        Err(_) => {
            return Err(Failure::new(
                Reason::Damaged,
                "the Office document is damaged",
            ));
        }
    };
    if input.size() > XML_BLOCK_LIMIT {
        return Err(Failure::new(
            Reason::TooLarge,
            "the content, uncompressed, exceeds the 32 MB limit; file refused",
        ));
    }
    let mut buffer = Vec::new();
    (&mut input)
        .take(XML_BLOCK_LIMIT + 1)
        .read_to_end(&mut buffer)
        .map_err(|_| Failure::new(Reason::Damaged, "the Office document is damaged"))?;
    if buffer.len() as u64 > XML_BLOCK_LIMIT {
        return Err(Failure::new(
            Reason::TooLarge,
            "the content, uncompressed, exceeds the 32 MB limit; file refused",
        ));
    }
    *total += buffer.len() as u64;
    if *total > XML_TOTAL_LIMIT {
        return Err(Failure::new(
            Reason::TooLarge,
            "the content, uncompressed, exceeds the 64 MB limit; file refused",
        ));
    }
    Ok(Some(String::from_utf8_lossy(&buffer).into_owned()))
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

fn odf_text(xml: &str) -> String {
    let mut reader = quick_xml::Reader::from_str(xml);
    let mut output = String::new();
    let mut text_depth = 0usize;
    let mut cell_depth = 0usize;
    while let Ok(event) = reader.read_event() {
        match event {
            Event::Eof => break,
            Event::Start(e) => match e.local_name().as_ref() {
                "p" | "h" => text_depth += 1,
                "table-cell" => cell_depth += 1,
                "tab" if text_depth > 0 => output.push('\t'),
                "line-break" if text_depth > 0 => output.push('\n'),
                _ => {}
            },
            Event::Empty(e) => match e.local_name().as_ref() {
                "s" if text_depth > 0 => {
                    let count = space_count(&e).clamp(1, 4096);
                    for _ in 0..count {
                        output.push(' ');
                    }
                }
                "tab" if text_depth > 0 => output.push('\t'),
                "line-break" if text_depth > 0 => output.push('\n'),
                _ => {}
            },
            Event::End(e) => match e.local_name().as_ref() {
                "p" | "h" => {
                    text_depth = text_depth.saturating_sub(1);
                    if cell_depth > 0 {
                        output.push(' ');
                    } else {
                        output.push('\n');
                    }
                }
                "table-cell" => {
                    cell_depth = cell_depth.saturating_sub(1);
                    trim_trailing_spaces(&mut output);
                    output.push('\t');
                }
                "table-row" => {
                    while output.ends_with('\t') || output.ends_with(' ') {
                        output.pop();
                    }
                    output.push('\n');
                }
                _ => {}
            },
            Event::Text(e) if text_depth > 0 => output.push_str(&e.xml10_content()),
            Event::GeneralRef(e) if text_depth > 0 => {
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

fn space_count(element: &BytesStart<'_>) -> usize {
    for attribute in element.attributes().with_checks(false).flatten() {
        if attribute.key.local_name().as_ref() == "c" {
            return attribute.value.parse::<usize>().unwrap_or(1);
        }
    }
    1
}

fn trim_trailing_spaces(output: &mut String) {
    while output.ends_with(' ') {
        output.pop();
    }
}

fn planilha(bytes: &[u8]) -> Result<String, Failure> {
    use calamine::{Data, Reader, open_workbook_auto_from_rs};

    let mut workbook = open_workbook_auto_from_rs(Cursor::new(bytes)).map_err(|_| {
        Failure::new(
            Reason::Damaged,
            "the spreadsheet could not be opened (it may be corrupted or in another format)",
        )
    })?;
    let names = workbook.sheet_names();
    let mut output = String::new();
    for name in names {
        let interval = workbook.worksheet_range(&name).map_err(|_| {
            Failure::new(
                Reason::Damaged,
                "one of the spreadsheet sheets could not be read",
            )
        })?;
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
    fn odf_paragraphs_cells_and_spaces() {
        let xml = r#"<office:document-content xmlns:office="o" xmlns:text="t" xmlns:table="tb"><office:body><office:text><text:h>Title</text:h><text:p>Hello<text:s text:c="2"/>world</text:p><table:table><table:table-row><table:table-cell><text:p>One</text:p></table:table-cell><table:table-cell><text:p>Two</text:p></table:table-cell></table:table-row></table:table></office:text></office:body></office:document-content>"#;
        let text = odf_text(xml);
        assert!(text.contains("Title\n"), "{text:?}");
        assert!(text.contains("Hello  world\n"), "{text:?}");
        assert!(text.contains("One\tTwo\n"), "{text:?}");
    }
}
