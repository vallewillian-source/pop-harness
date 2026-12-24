use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use poph_files::FileConfig;
use poph_files::extraction::{
    DEFAULT_CHARACTER_LIMIT, MAX_EXTRACTION_INPUT_BYTES, extract_with_reason,
};
use poph_files::readers::{Reason, XML_BLOCK_LIMIT, extract};
use tempfile::TempDir;

struct Environment {
    _folder: TempDir,
    config: FileConfig,
}

fn environment() -> Environment {
    let folder = tempfile::tempdir().expect("temporary folder");
    let mut config = FileConfig::default(folder.path().join("blobs"));
    config.extractor_path = Some(PathBuf::from(env!("CARGO_BIN_EXE_poph-extractor")));
    config.character_limit = DEFAULT_CHARACTER_LIMIT;
    Environment {
        _folder: folder,
        config,
    }
}

fn fixture(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|error| panic!("fixture {name}: {error}"))
}

fn assemble_pdf(objects: &[Vec<u8>]) -> Vec<u8> {
    let mut output = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (index, object) in objects.iter().enumerate() {
        offsets.push(output.len());
        output.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        output.extend_from_slice(object);
        output.extend_from_slice(b"\nendobj\n");
    }
    let xref = output.len();
    output.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for offset in offsets {
        output.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    output.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    output
}

fn pdf_with_operators() -> Vec<u8> {
    let content =
        b"BT /F1 12 Tf 72 720 Td 14 TL (First line) Tj (Second line) ' 0 0 (Third line) \" ET";
    assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>".to_vec(),
        [
            format!("<< /Length {} >>\nstream\n", content.len()).as_bytes(),
            content,
            b"\nendstream",
        ]
        .concat(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
    ])
}

fn pdf_with_form() -> Vec<u8> {
    let form = b"BT /F1 12 Tf 1 0 0 1 72 700 Tm 14 TL (Form line one) Tj (Form line two) ' ET";
    let page = b"/Fm0 Do";
    assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 5 0 R >> /XObject << /Fm0 6 0 R >> >> /Contents 4 0 R >>".to_vec(),
        [
            format!("<< /Length {} >>\nstream\n", page.len()).as_bytes(),
            page,
            b"\nendstream",
        ]
        .concat(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        [
            format!(
                "<< /Type /XObject /Subtype /Form /BBox [0 0 595 842] /Resources << /Font << /F1 5 0 R >> >> /Length {} >>\nstream\n",
                form.len()
            )
            .as_bytes(),
            form,
            b"\nendstream",
        ]
        .concat(),
    ])
}

fn zip_with(name: &str, data: &[u8]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .start_file(name, zip::write::SimpleFileOptions::default())
        .unwrap();
    writer.write_all(data).unwrap();
    writer.finish().unwrap().into_inner()
}

#[test]
fn ghostscript_pdfs_return_all_four_lines() {
    let restrito = extract(
        "pdf",
        &fixture("teste-AB-restrito.pdf"),
        DEFAULT_CHARACTER_LIMIT,
    )
    .expect("restricted PDF");
    assert_eq!(
        restrito.text,
        "Pedido de teste AB\nProduto: caneca azul\nQuantidade: 37\nCodigo: ZEBRA-4821"
    );
    let empresa = extract(
        "pdf",
        &fixture("teste-BA-empresa2.pdf"),
        DEFAULT_CHARACTER_LIMIT,
    )
    .expect("company PDF");
    assert_eq!(
        empresa.text,
        "Floricultura Lirio\nRamo: venda de rosas\nVendedores: 14\nCidade: Petropolis"
    );
    let order = extract(
        "pdf",
        &fixture("teste-AB-pedido.pdf"),
        DEFAULT_CHARACTER_LIMIT,
    )
    .expect("order PDF");
    assert_eq!(
        order.text,
        "Pedido de teste AB\nProduto: caneca azul\nQuantidade: 37\nCodigo: ZEBRA-4821"
    );
}

#[test]
fn pdf_quote_operators_and_form_xobjects_are_rewritten() {
    let operators =
        extract("pdf", &pdf_with_operators(), DEFAULT_CHARACTER_LIMIT).expect("operators PDF");
    assert!(
        operators.text.contains("First line"),
        "{:?}",
        operators.text
    );
    assert!(
        operators.text.contains("Second line"),
        "{:?}",
        operators.text
    );
    assert!(
        operators.text.contains("Third line"),
        "{:?}",
        operators.text
    );
    let form = extract("pdf", &pdf_with_form(), DEFAULT_CHARACTER_LIMIT).expect("form PDF");
    assert!(form.text.contains("Form line one"), "{:?}", form.text);
    assert!(form.text.contains("Form line two"), "{:?}", form.text);
}

#[test]
fn pdf_password_damaged_and_scanned_reasons() {
    let password = extract(
        "pdf",
        &fixture("teste-AB-comsenha.pdf"),
        DEFAULT_CHARACTER_LIMIT,
    )
    .unwrap_err();
    assert_eq!(password.reason, Reason::Password);
    assert_eq!(password.reason_code(), "password");

    let damaged = extract("pdf", &fixture("broken.pdf"), DEFAULT_CHARACTER_LIMIT).unwrap_err();
    assert_eq!(damaged.reason, Reason::Damaged);
    assert!(damaged.message.contains("corrupted"), "{}", damaged.message);

    let damaged_bytes = extract("pdf", b"%PDF-1.7\ngarbage", DEFAULT_CHARACTER_LIMIT).unwrap_err();
    assert_eq!(damaged_bytes.reason, Reason::Damaged);

    let scanned =
        extract("pdf", &fixture("scan.pdf"), DEFAULT_CHARACTER_LIMIT).expect("scanned PDF");
    assert_eq!(scanned.characters, 0);
    assert_eq!(scanned.text, "");
    assert_eq!(scanned.extraction_reason, Some(Reason::NoText));
    assert!(!scanned.truncated);
}

#[test]
fn isolation_envelope_reports_contract_reasons_and_truncation() {
    let amb = environment();

    let password =
        extract_with_reason(&amb.config, "pdf", &fixture("teste-AB-comsenha.pdf")).unwrap_err();
    assert_eq!(password.reason_code(), "password");

    let damaged = extract_with_reason(&amb.config, "pdf", &fixture("broken.pdf")).unwrap_err();
    assert_eq!(damaged.reason_code(), "damaged");

    let scanned = extract_with_reason(&amb.config, "pdf", &fixture("scan.pdf")).unwrap();
    assert_eq!(scanned.characters, 0);
    assert_eq!(scanned.text, "");
    assert_eq!(scanned.extraction_reason.as_deref(), Some("no_text"));
    assert!(!scanned.extraction_truncated);

    let empty = extract_with_reason(&amb.config, "txt", b"").unwrap();
    assert_eq!(empty.characters, 0);
    assert_eq!(empty.extraction_reason.as_deref(), Some("no_text"));

    let unsupported = extract_with_reason(&amb.config, "doc", b"legacy data").unwrap_err();
    assert_eq!(unsupported.reason_code(), "unsupported");
    let unsupported_ppt =
        extract("ppt", b"legacy presentation", DEFAULT_CHARACTER_LIMIT).unwrap_err();
    assert_eq!(unsupported_ppt.reason, Reason::Unsupported);

    let dangerous = extract("exe", b"\x7fELF\x02\x01", DEFAULT_CHARACTER_LIMIT).unwrap_err();
    assert_eq!(dangerous.reason, Reason::Dangerous);
    let script = extract("txt", b"#!/bin/sh\necho hi\n", DEFAULT_CHARACTER_LIMIT).unwrap_err();
    assert_eq!(script.reason, Reason::Dangerous);
    let dangerous_envelope = extract_with_reason(&amb.config, "txt", b"#!/bin/sh\n").unwrap_err();
    assert_eq!(dangerous_envelope.reason_code(), "dangerous");

    let long = "a".repeat(70_000);
    let cut = extract_with_reason(&amb.config, "txt", long.as_bytes()).unwrap();
    assert_eq!(cut.characters, 70_000);
    assert_eq!(cut.text.chars().count(), DEFAULT_CHARACTER_LIMIT);
    assert!(cut.extraction_truncated);
    assert_eq!(cut.extraction_reason, None);

    let too_large = vec![b'a'; MAX_EXTRACTION_INPUT_BYTES as usize + 1];
    let too_large_failure = extract_with_reason(&amb.config, "txt", &too_large).unwrap_err();
    assert_eq!(too_large_failure.reason_code(), "too_large");
}

#[test]
fn deadline_returns_timeout_reason() {
    let mut amb = environment();
    amb.config.extraction_time = Duration::from_millis(300);
    let started = Instant::now();
    let failure = extract_with_reason(&amb.config, "pdf", &fixture("pump.pdf")).unwrap_err();
    assert_eq!(failure.reason_code(), "timeout");
    assert!(started.elapsed() < Duration::from_secs(4));
}

#[test]
fn odt_ods_and_odp_read_content_xml() {
    let odt = zip_with(
        "content.xml",
        br#"<?xml version="1.0" encoding="UTF-8"?><office:document-content xmlns:office="o" xmlns:text="t"><office:body><office:text><text:h>Contrato</text:h><text:p>Primeira <text:span>linha</text:span></text:p><text:p>Segunda linha</text:p></office:text></office:body></office:document-content>"#,
    );
    let loaded = extract("odt", &odt, DEFAULT_CHARACTER_LIMIT).expect("odt");
    assert!(loaded.text.contains("Contrato"), "{:?}", loaded.text);
    assert!(loaded.text.contains("Primeira linha"), "{:?}", loaded.text);
    assert!(loaded.text.contains("Segunda linha"), "{:?}", loaded.text);

    let ods = zip_with(
        "content.xml",
        br#"<?xml version="1.0" encoding="UTF-8"?><office:document-content xmlns:office="o" xmlns:text="t" xmlns:table="tb"><office:body><office:spreadsheet><table:table><table:table-row><table:table-cell><text:p>Product</text:p></table:table-cell><table:table-cell><text:p>Quantity</text:p></table:table-cell></table:table-row><table:table-row><table:table-cell><text:p>Pen</text:p></table:table-cell><table:table-cell><text:p>7</text:p></table:table-cell></table:table-row></table:table></office:spreadsheet></office:body></office:document-content>"#,
    );
    let loaded = extract("ods", &ods, DEFAULT_CHARACTER_LIMIT).expect("ods");
    assert!(
        loaded.text.contains("Product\tQuantity"),
        "{:?}",
        loaded.text
    );
    assert!(loaded.text.contains("Pen\t7"), "{:?}", loaded.text);

    let odp = zip_with(
        "content.xml",
        br#"<?xml version="1.0" encoding="UTF-8"?><office:document-content xmlns:office="o" xmlns:text="t" xmlns:draw="d"><office:body><office:presentation><draw:page draw:name="Slide 1"><text:p>Welcome to the training</text:p></draw:page></office:presentation></office:body></office:document-content>"#,
    );
    let loaded = extract("odp", &odp, DEFAULT_CHARACTER_LIMIT).expect("odp");
    assert!(
        loaded.text.contains("Welcome to the training"),
        "{:?}",
        loaded.text
    );
}

#[test]
fn odt_compression_bomb_stops_at_the_block_limit() {
    let mut xml = vec![b' '; XML_BLOCK_LIMIT as usize + 1024];
    xml[..21].copy_from_slice(b"<text:p>Bomb</text:p>");
    let bomb = zip_with("content.xml", &xml);
    assert!(bomb.len() < 1024 * 1024, "bomb should be compressed small");
    let started = Instant::now();
    let failure = extract("odt", &bomb, DEFAULT_CHARACTER_LIMIT).unwrap_err();
    assert_eq!(failure.reason, Reason::TooLarge);
    assert!(failure.message.contains("32 MB"), "{}", failure.message);
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn html_is_text_only_and_giant_html_stops_at_the_character_limit() {
    let html = br#"<!doctype html><html><head><title>Page</title><style>body{color:red}</style><script>alert("x")</script></head><body><!-- hidden --><p>Hello &amp; <b>world</b></p><p>Second &#233; line</p></body></html>"#;
    let loaded = extract("html", html, DEFAULT_CHARACTER_LIMIT).expect("html");
    assert!(loaded.text.contains("Hello & world"), "{:?}", loaded.text);
    assert!(
        loaded.text.contains("Second \u{00E9} line"),
        "{:?}",
        loaded.text
    );
    assert!(!loaded.text.contains("color"), "{:?}", loaded.text);
    assert!(!loaded.text.contains("alert"), "{:?}", loaded.text);
    assert!(!loaded.text.contains("hidden"), "{:?}", loaded.text);
    assert!(!loaded.text.contains("<b>"), "{:?}", loaded.text);

    let giant = "<p>hello world</p>".repeat(30_000);
    let started = Instant::now();
    let loaded = extract("html", giant.as_bytes(), DEFAULT_CHARACTER_LIMIT).expect("giant html");
    assert!(loaded.truncated);
    assert!(loaded.characters > DEFAULT_CHARACTER_LIMIT);
    assert_eq!(loaded.text.chars().count(), DEFAULT_CHARACTER_LIMIT);
    assert!(started.elapsed() < Duration::from_secs(3));
}

#[test]
fn deeply_nested_json_stops_at_the_character_limit() {
    let mut nested = "[".repeat(200_000);
    nested.push_str(&"]".repeat(200_000));
    let started = Instant::now();
    let loaded = extract("json", nested.as_bytes(), DEFAULT_CHARACTER_LIMIT).expect("nested json");
    assert!(loaded.truncated);
    assert_eq!(loaded.characters, 400_000);
    assert_eq!(loaded.text.chars().count(), DEFAULT_CHARACTER_LIMIT);
    assert!(started.elapsed() < Duration::from_secs(3));
}

#[test]
fn text_formats_and_encodings_are_read() {
    let cases: &[(&str, &str, &str)] = &[
        ("txt", "plain text content", "plain text content"),
        ("md", "# Heading\nbody", "# Heading"),
        ("csv", "name,value\nalpha,1", "alpha,1"),
        ("tsv", "name\tvalue", "name\tvalue"),
        ("json", "{\"name\":\"value\"}", "\"name\":\"value\""),
        ("xml", "<root>inside</root>", "inside"),
        ("yaml", "key: value", "key: value"),
        ("log", "2026-12-23 INFO started", "INFO started"),
        ("ics", "BEGIN:VCALENDAR\nEND:VCALENDAR", "BEGIN:VCALENDAR"),
        (
            "vcf",
            "BEGIN:VCARD\nFN:Test Person\nEND:VCARD",
            "Test Person",
        ),
    ];
    for (format, content, expected) in cases {
        let loaded = extract(format, content.as_bytes(), DEFAULT_CHARACTER_LIMIT)
            .unwrap_or_else(|failure| panic!("{format}: {failure}"));
        assert!(
            loaded.text.contains(expected),
            "{format}: {:?}",
            loaded.text
        );
    }

    let utf8_bom = [&[0xEF, 0xBB, 0xBF][..], b"Ol\xC3\xA1"].concat();
    assert_eq!(
        extract("txt", &utf8_bom, DEFAULT_CHARACTER_LIMIT)
            .unwrap()
            .text,
        "Ol\u{00E1}"
    );
    let utf16le: Vec<u8> = [0xFF, 0xFE]
        .into_iter()
        .chain(
            "Ol\u{00E1} mundo"
                .encode_utf16()
                .flat_map(|unit| unit.to_le_bytes()),
        )
        .collect();
    assert_eq!(
        extract("txt", &utf16le, DEFAULT_CHARACTER_LIMIT)
            .unwrap()
            .text,
        "Ol\u{00E1} mundo"
    );
    let utf16be: Vec<u8> = [0xFE, 0xFF]
        .into_iter()
        .chain(
            "Ol\u{00E1} mundo"
                .encode_utf16()
                .flat_map(|unit| unit.to_be_bytes()),
        )
        .collect();
    assert_eq!(
        extract("txt", &utf16be, DEFAULT_CHARACTER_LIMIT)
            .unwrap()
            .text,
        "Ol\u{00E1} mundo"
    );
    let utf16_without_bom: Vec<u8> = "Hello"
        .encode_utf16()
        .flat_map(|unit| unit.to_le_bytes())
        .collect();
    assert_eq!(
        extract("txt", &utf16_without_bom, DEFAULT_CHARACTER_LIMIT)
            .unwrap()
            .text,
        "Hello"
    );
    let cp1252 = [b'A', 0xE7, 0xE3, b'o', b' ', 0x97, b' ', 0x93, b'a', 0x94];
    assert_eq!(
        extract("txt", &cp1252, DEFAULT_CHARACTER_LIMIT)
            .unwrap()
            .text,
        "A\u{00E7}\u{00E3}o \u{2014} \u{201C}a\u{201D}"
    );
}

#[test]
fn rtf_is_parsed_without_formatting_or_metadata() {
    let source = br"{\rtf1\ansi\deff0{\fonttbl{\f0 Arial;}}{\*\generator Internal;}\f0\fs24 Hello \b world\b0\par Second \'e7\'e3o\u233? \tab end\par}";
    let loaded = extract("rtf", source, DEFAULT_CHARACTER_LIMIT).expect("rtf");
    assert!(loaded.text.contains("Hello world"), "{:?}", loaded.text);
    assert!(
        loaded.text.contains("Second \u{00E7}\u{00E3}o\u{00E9}"),
        "{:?}",
        loaded.text
    );
    assert!(loaded.text.contains("end"), "{:?}", loaded.text);
    assert!(!loaded.text.contains("Arial"), "{:?}", loaded.text);
    assert!(!loaded.text.contains("Internal"), "{:?}", loaded.text);
    assert!(!loaded.text.contains("\\b"), "{:?}", loaded.text);
}

#[test]
fn audio_durations_are_measured_in_the_isolated_process() {
    let amb = environment();
    let cases: &[(&str, &str, f64)] = &[
        ("ogg", "teste-AB-voz.ogg", 4006.5),
        ("mp3", "teste-AB-audio.mp3", 4000.0),
        ("m4a", "teste-AB-audio.m4a", 4000.0),
        ("wav", "teste-AB-audio.wav", 4000.0),
        ("aac", "teste-AB-audio.aac", 3985.6),
        ("flac", "teste-AB-audio.flac", 2500.0),
    ];
    for (format, name, expected_ms) in cases {
        let extracted = extract_with_reason(&amb.config, format, &fixture(name))
            .unwrap_or_else(|failure| panic!("{name}: {failure}"));
        assert_eq!(extracted.text, "", "{name}");
        assert_eq!(extracted.characters, 0, "{name}");
        assert_eq!(extracted.extraction_reason, None, "{name}");
        assert!(!extracted.extraction_truncated, "{name}");
        let duration = extracted
            .duration_ms
            .unwrap_or_else(|| panic!("{name}: duration missing"));
        let difference = (duration as f64 - expected_ms).abs();
        assert!(
            difference <= 500.0,
            "{name}: measured {duration} ms, expected {expected_ms} ms"
        );
    }

    let no_duration = extract_with_reason(&amb.config, "mp3", b"not an audio file").unwrap();
    assert_eq!(no_duration.duration_ms, None);
    assert_eq!(no_duration.text, "");
    assert_eq!(no_duration.extraction_reason, None);

    let unsupported_audio = extract_with_reason(&amb.config, "amr", b"random bytes").unwrap();
    assert_eq!(unsupported_audio.duration_ms, None);
    assert_eq!(unsupported_audio.extraction_reason, None);
}

#[test]
fn malicious_spreadsheets_fail_in_isolation_and_the_caller_survives() {
    let amb = environment();
    let truncated_xls = fixture("products.xls")[..128].to_vec();
    let truncated_xlsx = fixture("products.xlsx")[..128].to_vec();
    let ole_garbage: Vec<u8> = [
        &[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1][..],
        &[0xFF; 504][..],
    ]
    .concat();
    let mut ods_bomb_xml = vec![b' '; XML_BLOCK_LIMIT as usize + 1024];
    ods_bomb_xml[..21].copy_from_slice(b"<text:p>Bomb</text:p>");
    let ods_bomb = zip_with("content.xml", &ods_bomb_xml);
    let ods_without_content = zip_with("META-INF/manifest.xml", b"<manifest/>");
    for payload in [&truncated_xls, &truncated_xlsx, &ole_garbage] {
        assert!(payload.len() <= 512, "malicious payload must stay small");
    }
    assert!(
        ods_bomb.len() < 1024 * 1024,
        "compressed bomb must stay small"
    );
    assert!(ods_without_content.len() < 1024 * 1024);

    let cases: &[(&str, &[u8], &str)] = &[
        ("xls", &truncated_xls, "damaged"),
        ("xls", &ole_garbage, "damaged"),
        ("xlsx", &truncated_xlsx, "damaged"),
        ("ods", &ods_bomb, "too_large"),
        ("ods", &ods_without_content, "damaged"),
    ];
    for (format, payload, expected_reason) in cases {
        let started = Instant::now();
        let failure = match extract_with_reason(&amb.config, format, payload) {
            Ok(_) => panic!("{format}: malicious payload was accepted"),
            Err(failure) => failure,
        };
        assert_eq!(failure.reason_code(), *expected_reason, "{format}");
        assert!(
            started.elapsed() < amb.config.extraction_time,
            "{format}: isolation deadline was not respected"
        );
        let alive = extract_with_reason(&amb.config, "xls", &fixture("products.xls"))
            .expect("the caller survives a malicious spreadsheet");
        assert!(alive.text.contains("Exemplo 200 SC"), "{:?}", alive.text);
        #[cfg(target_os = "linux")]
        {
            let peak_kb = alive
                .peak_memory_kb
                .expect("peak memory reported by the reader");
            assert!(peak_kb > 0, "{format}: peak memory must be measured");
            assert!(
                peak_kb * 1024 <= amb.config.extraction_memory_bytes,
                "{format}: peak {peak_kb} KiB exceeds the reader cap"
            );
        }
    }
}
