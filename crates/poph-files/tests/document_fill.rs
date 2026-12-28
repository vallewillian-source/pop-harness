use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use poph_files::document::{
    DocumentReason, FieldType, FieldValue, FillField, FillRequest, Status, fill_document,
    fill_document_from_json, inspect_document, parse_fill_request,
};
use poph_files::readers::{DEFAULT_CHARACTER_LIMIT, extract};
use serde_json::Value;
use tempfile::TempDir;

const MEMORY_CAP: &str = "536870912";

fn fixture_path(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(relative)
}

fn fixture(relative: &str) -> Vec<u8> {
    std::fs::read(fixture_path(relative))
        .unwrap_or_else(|error| panic!("fixture {relative}: {error}"))
}

fn extractor() -> Command {
    Command::new(env!("CARGO_BIN_EXE_poph-extractor"))
}

fn parse_json(bytes: &[u8]) -> Value {
    serde_json::from_slice(bytes).unwrap_or_else(|error| {
        panic!(
            "invalid JSON response ({error}): {}",
            String::from_utf8_lossy(bytes)
        )
    })
}

fn inspect_cli(relative: &str) -> Value {
    let output = extractor()
        .args(["document-inspect", MEMORY_CAP])
        .arg(fixture_path(relative))
        .output()
        .expect("inspect command");
    assert!(output.status.success(), "{:?}", output);
    parse_json(&output.stdout)
}

fn fill_cli(input: &Path, request: &str, folder: &TempDir) -> (Value, PathBuf) {
    let request_path = folder.path().join("request.json");
    let output_path = folder.path().join("filled.pdf");
    std::fs::write(&request_path, request).expect("write request");
    let output = extractor()
        .args(["document-fill", MEMORY_CAP])
        .arg(input)
        .arg(&output_path)
        .arg(&request_path)
        .output()
        .expect("fill command");
    assert!(output.status.success(), "{:?}", output);
    (parse_json(&output.stdout), output_path)
}

fn overlay_stream(document: &lopdf::Document, page: u32) -> String {
    let page_id = document.get_pages()[&page];
    let page_dictionary = document.get_dictionary(page_id).expect("page dictionary");
    let resources_value = page_dictionary.get(b"Resources").expect("page resources");
    let (_, resources) = document
        .dereference(resources_value)
        .expect("resource reference");
    let resources = resources.as_dict().expect("resource dictionary");
    let xobjects_value = resources.get(b"XObject").expect("page xobjects");
    let (_, xobjects) = document
        .dereference(xobjects_value)
        .expect("xobject reference");
    let xobjects = xobjects.as_dict().expect("xobject dictionary");
    for (name, value) in xobjects.iter() {
        if name.starts_with(b"PopOverlay") {
            let (_, object) = document.dereference(value).expect("overlay reference");
            let stream = object.as_stream().expect("overlay stream");
            let bytes = stream.decompressed_content().expect("overlay content");
            return String::from_utf8(bytes).expect("overlay utf8");
        }
    }
    panic!("page {page} has no overlay stream");
}

fn overlay_matrix(content: &str) -> [f32; 6] {
    for line in content.lines() {
        if let Some(prefix) = line.strip_suffix(" cm") {
            let numbers: Vec<f32> = prefix
                .split_whitespace()
                .map(|token| token.parse::<f32>().expect("matrix number"))
                .collect();
            assert_eq!(numbers.len(), 6, "{line}");
            return [
                numbers[0], numbers[1], numbers[2], numbers[3], numbers[4], numbers[5],
            ];
        }
    }
    panic!("overlay has no cm matrix");
}

struct TextRun {
    size: f32,
    x: f32,
    y: f32,
}

fn text_runs(content: &str) -> Vec<TextRun> {
    let mut runs = Vec::new();
    for line in content.lines() {
        if !line.contains(" Tf ") || !line.contains(" Tm ") {
            continue;
        }
        let tokens: Vec<&str> = line.split_whitespace().collect();
        assert_eq!(tokens[0], "BT", "{line}");
        assert_eq!(tokens[3], "Tf", "{line}");
        assert_eq!(tokens[10], "Tm", "{line}");
        runs.push(TextRun {
            size: tokens[2].parse().expect("font size"),
            x: tokens[8].parse().expect("text x"),
            y: tokens[9].parse().expect("text y"),
        });
    }
    runs
}

fn mark_strokes(content: &str) -> Vec<[f32; 8]> {
    let mut strokes = Vec::new();
    for line in content.lines() {
        if !line.contains(" l S ") || !line.starts_with("q 0 G ") {
            continue;
        }
        let tokens: Vec<&str> = line.split_whitespace().collect();
        assert_eq!(tokens[9], "m", "{line}");
        assert_eq!(tokens[12], "l", "{line}");
        assert_eq!(tokens[13], "S", "{line}");
        assert_eq!(tokens[16], "m", "{line}");
        assert_eq!(tokens[19], "l", "{line}");
        strokes.push([
            tokens[7].parse().expect("x1"),
            tokens[8].parse().expect("y1"),
            tokens[10].parse().expect("x2"),
            tokens[11].parse().expect("y2"),
            tokens[14].parse().expect("x3"),
            tokens[15].parse().expect("y3"),
            tokens[17].parse().expect("x4"),
            tokens[18].parse().expect("y4"),
        ]);
    }
    strokes
}

fn assert_close(actual: f32, expected: f32, tolerance: f32, label: &str) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{label}: {actual} vs {expected}"
    );
}

fn mixed_fill_request() -> String {
    serde_json::json!({
        "fields": [
            {"key": "name", "type": "text", "page": 1, "x": 0.1, "y": 0.1, "w": 0.5, "h": 0.08},
            {"key": "landscape", "type": "text", "page": 2, "x": 0.1, "y": 0.1, "w": 0.5, "h": 0.08},
            {"key": "turn90", "type": "text", "page": 3, "x": 0.1, "y": 0.1, "w": 0.5, "h": 0.08},
            {"key": "turn180", "type": "text", "page": 4, "x": 0.1, "y": 0.1, "w": 0.5, "h": 0.08},
            {"key": "turn270", "type": "text", "page": 5, "x": 0.1, "y": 0.1, "w": 0.5, "h": 0.08},
            {"key": "cropped", "type": "text", "page": 6, "x": 0.1, "y": 0.1, "w": 0.5, "h": 0.08},
            {"key": "marked", "type": "boolean", "page": 6, "x": 0.1, "y": 0.7, "w": 0.05, "h": 0.05},
            {"key": "unmarked", "type": "boolean", "page": 6, "x": 0.25, "y": 0.7, "w": 0.05, "h": 0.05}
        ],
        "values": {
            "name": {"kind": "text", "value": "A4 field"},
            "landscape": {"kind": "text", "value": "Landscape field"},
            "turn90": {"kind": "text", "value": "Turn 90 field"},
            "turn180": {"kind": "text", "value": "Turn 180 field"},
            "turn270": {"kind": "text", "value": "Turn 270 field"},
            "cropped": {"kind": "text", "value": "Crop field"},
            "marked": {"kind": "boolean", "value": true},
            "unmarked": {"kind": "mark", "value": false}
        }
    })
    .to_string()
}

#[test]
fn inspect_reports_contract_pages() {
    let bytes = fixture("documents/mixed.pdf");
    let inspection = inspect_document(&bytes);
    assert_eq!(inspection.status, Status::Ready);
    assert_eq!(inspection.reason, None);
    assert!(!inspection.signed);
    let sizes: Vec<(u32, f32, f32)> = inspection
        .pages
        .iter()
        .map(|page| (page.number, page.width, page.height))
        .collect();
    let expected = [
        (1, 595.0, 842.0),
        (2, 842.0, 595.0),
        (3, 842.0, 595.0),
        (4, 595.0, 842.0),
        (5, 842.0, 595.0),
        (6, 450.0, 600.0),
    ];
    assert_eq!(sizes.len(), expected.len());
    for ((number, width, height), (expected_number, expected_width, expected_height)) in
        sizes.into_iter().zip(expected)
    {
        assert_eq!(number, expected_number);
        assert_close(width, expected_width, 0.01, "width");
        assert_close(height, expected_height, 0.01, "height");
    }

    let response = inspect_cli("documents/mixed.pdf");
    assert_eq!(response["ok"], true);
    assert_eq!(response["status"], "ready");
    assert!(response["reason"].is_null());
    assert_eq!(response["signed"], false);
    let pages = response["pages"].as_array().expect("pages array");
    assert_eq!(pages.len(), 6);
    assert_eq!(pages[2]["number"], 3);
    assert_close(
        pages[2]["width"].as_f64().expect("width") as f32,
        842.0,
        0.01,
        "cli width",
    );
    assert_close(
        pages[2]["height"].as_f64().expect("height") as f32,
        595.0,
        0.01,
        "cli height",
    );
    assert_close(
        pages[5]["width"].as_f64().expect("width") as f32,
        450.0,
        0.01,
        "crop width",
    );
    assert_close(
        pages[5]["height"].as_f64().expect("height") as f32,
        600.0,
        0.01,
        "crop height",
    );
    assert!(response["elapsed_ms"].is_u64());
    #[cfg(target_os = "linux")]
    {
        let peak = response["peak_memory_kb"].as_u64().expect("peak memory");
        let cap_kb: u64 = MEMORY_CAP.parse::<u64>().expect("cap") / 1024;
        assert!(peak > 0 && peak <= cap_kb, "peak {peak} vs {cap_kb}");
    }
}

#[test]
fn fill_places_fields_on_displayed_pages_and_keeps_the_original() {
    let input_path = fixture_path("documents/mixed.pdf");
    let original = std::fs::read(&input_path).expect("read input");
    let folder = tempfile::tempdir().expect("temporary folder");
    let (response, output_path) = fill_cli(&input_path, &mixed_fill_request(), &folder);
    assert_eq!(response["ok"], true, "{response}");
    assert_eq!(response["fields"], 8);
    let output_bytes = std::fs::read(&output_path).expect("read output");
    assert_eq!(
        response["bytes"].as_u64().expect("bytes") as usize,
        output_bytes.len()
    );
    assert_ne!(original, output_bytes);
    assert_eq!(
        std::fs::read(&input_path).expect("read input after"),
        original
    );

    let inspection = inspect_document(&output_bytes);
    assert_eq!(inspection.status, Status::Ready);
    assert_eq!(inspection.pages.len(), 6);
    let document = lopdf::Document::load_mem(&output_bytes).expect("output PDF loads");
    let matrices = [
        [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        [0.0, 1.0, -1.0, 0.0, 595.0, 0.0],
        [-1.0, 0.0, 0.0, -1.0, 595.0, 842.0],
        [0.0, -1.0, 1.0, 0.0, 0.0, 842.0],
        [1.0, 0.0, 0.0, 1.0, 50.0, 100.0],
    ];
    for page in 1..=6_u32 {
        let content = overlay_stream(&document, page);
        let matrix = overlay_matrix(&content);
        for (index, expected) in matrices[(page - 1) as usize].iter().enumerate() {
            assert_close(
                matrix[index],
                *expected,
                0.01,
                &format!("page {page} matrix"),
            );
        }
        let runs = text_runs(&content);
        assert_eq!(runs.len(), 1, "page {page}: {content}");
        let run = &runs[0];
        assert_close(run.size, 12.0, 0.01, "font size");
        let (display_width, display_height) = match page {
            1 => (595.0, 842.0),
            2 | 3 | 5 => (842.0, 595.0),
            4 => (595.0, 842.0),
            _ => (450.0, 600.0),
        };
        let expected_x = 0.1 * display_width + 2.0;
        assert_close(run.x, expected_x, 0.02, "text x");
        let box_bottom = display_height * (1.0 - 0.18);
        let box_top = display_height * (1.0 - 0.10);
        assert!(
            run.y > box_bottom && run.y < box_top,
            "page {page}: baseline {} outside {box_bottom}..{box_top}",
            run.y
        );
    }
    let page_six = overlay_stream(&document, 6);
    assert_eq!(page_six.matches(" l S ").count(), 2);
    let strokes = mark_strokes(&page_six);
    assert_eq!(strokes.len(), 1, "page six should mark one box only");
    for stroke in &strokes {
        for (x, y) in [
            (stroke[0], stroke[1]),
            (stroke[2], stroke[3]),
            (stroke[4], stroke[5]),
            (stroke[6], stroke[7]),
        ] {
            assert!((44.0..=69.0).contains(&x), "mark x {x}");
            assert!((149.0..=181.0).contains(&y), "mark y {y}");
        }
    }
    let text = extract("pdf", &output_bytes, DEFAULT_CHARACTER_LIMIT).expect("extract output");
    for value in [
        "A4 field",
        "Landscape field",
        "Turn 90 field",
        "Turn 180 field",
        "Turn 270 field",
        "Crop field",
    ] {
        assert!(text.text.contains(value), "{value}: {:?}", text.text);
    }
}

#[test]
fn accents_are_extracted_and_missing_glyphs_do_not_fail() {
    let bytes = fixture("documents/mixed.pdf");
    let accent =
        "Jos\u{00e9} Ant\u{00f4}nio Gon\u{00e7}alves da Concei\u{00e7}\u{00e3}o \u{00dc}nl\u{00fc}";
    let request = serde_json::json!({
        "fields": [
            {"key": "name", "type": "text", "page": 1, "x": 0.1, "y": 0.1, "w": 0.8, "h": 0.08}
        ],
        "values": {"name": {"kind": "text", "value": accent}}
    })
    .to_string();
    let output = fill_document_from_json(&bytes, request.as_bytes()).expect("accent fill");
    let extracted = extract("pdf", &output, DEFAULT_CHARACTER_LIMIT).expect("extract accents");
    assert!(extracted.text.contains(accent), "{:?}", extracted.text);

    let missing = "Ana \u{1F600} \u{4E2D} Silva";
    let request = serde_json::json!({
        "fields": [
            {"key": "name", "type": "text", "page": 1, "x": 0.1, "y": 0.1, "w": 0.8, "h": 0.08}
        ],
        "values": {"name": {"kind": "text", "value": missing}}
    })
    .to_string();
    let output = fill_document_from_json(&bytes, request.as_bytes()).expect("missing glyph fill");
    let extracted = extract("pdf", &output, DEFAULT_CHARACTER_LIMIT).expect("extract missing");
    assert!(extracted.text.contains("Ana"), "{:?}", extracted.text);
    assert!(extracted.text.contains("Silva"), "{:?}", extracted.text);
}

#[test]
fn scanned_pdf_accepts_fill_over_the_image() {
    let bytes = fixture("scan.pdf");
    let inspection = inspect_document(&bytes);
    assert_eq!(inspection.status, Status::Ready);
    assert_eq!(inspection.pages.len(), 1);
    let page = &inspection.pages[0];
    assert_close(page.width, 595.28, 0.05, "scan width");
    assert_close(page.height, 841.89, 0.05, "scan height");
    let request = serde_json::json!({
        "fields": [
            {"key": "name", "type": "text", "page": 1, "x": 0.15, "y": 0.2, "w": 0.6, "h": 0.06},
            {"key": "marked", "type": "boolean", "page": 1, "x": 0.15, "y": 0.3, "w": 0.04, "h": 0.04}
        ],
        "values": {
            "name": {"kind": "text", "value": "Scanned field"},
            "marked": {"kind": "mark", "value": true}
        }
    })
    .to_string();
    let output = fill_document_from_json(&bytes, request.as_bytes()).expect("scanned fill");
    let document = lopdf::Document::load_mem(&output).expect("output PDF loads");
    let content = overlay_stream(&document, 1);
    let matrix = overlay_matrix(&content);
    for (index, expected) in [1.0, 0.0, 0.0, 1.0, 0.0, 0.0].iter().enumerate() {
        assert_close(matrix[index], *expected, 0.01, "scan matrix");
    }
    let runs = text_runs(&content);
    assert_eq!(runs.len(), 1);
    assert_close(runs[0].x, 0.15 * page.width + 2.0, 0.05, "scan text x");
    let extracted = extract("pdf", &output, DEFAULT_CHARACTER_LIMIT).expect("extract scan");
    assert!(
        extracted.text.contains("Scanned field"),
        "{}",
        extracted.text
    );
    assert_eq!(mark_strokes(&content).len(), 1);
}

#[test]
fn blank_and_false_values_draw_nothing_and_yes_no_fills_booleans() {
    let bytes = fixture("documents/mixed.pdf");
    let request = serde_json::json!({
        "fields": [
            {"key": "blank_text", "type": "text", "page": 1, "x": 0.1, "y": 0.5, "w": 0.3, "h": 0.05},
            {"key": "null_text", "type": "text", "page": 1, "x": 0.1, "y": 0.6, "w": 0.3, "h": 0.05},
            {"key": "marked", "type": "boolean", "page": 1, "x": 0.1, "y": 0.7, "w": 0.05, "h": 0.05},
            {"key": "yes", "type": "boolean", "page": 1, "x": 0.25, "y": 0.7, "w": 0.05, "h": 0.05},
            {"key": "no", "type": "boolean", "page": 1, "x": 0.4, "y": 0.7, "w": 0.05, "h": 0.05}
        ],
        "values": {
            "blank_text": {"kind": "blank"},
            "null_text": null,
            "marked": {"kind": "mark", "value": true},
            "yes": {"kind": "yes_no", "value": true},
            "no": {"kind": "mark", "value": false}
        }
    })
    .to_string();
    let output = fill_document_from_json(&bytes, request.as_bytes()).expect("blank fill");
    let document = lopdf::Document::load_mem(&output).expect("output PDF");
    let content = overlay_stream(&document, 1);
    assert!(text_runs(&content).is_empty(), "{content}");
    assert_eq!(mark_strokes(&content).len(), 2, "{content}");
}

#[test]
fn wrapping_and_shrinking_fit_small_areas() {
    let bytes = fixture("documents/mixed.pdf");
    let long = "The quick brown fox jumps over the lazy dog and keeps running through the field";
    let request = serde_json::json!({
        "fields": [
            {"key": "wrapped", "type": "text", "page": 1, "x": 0.1, "y": 0.1, "w": 0.25, "h": 0.15},
            {"key": "small", "type": "text", "page": 1, "x": 0.5, "y": 0.1, "w": 0.04, "h": 0.02}
        ],
        "values": {
            "wrapped": {"kind": "text", "value": long},
            "small": {"kind": "text", "value": "Ana"}
        }
    })
    .to_string();
    let output = fill_document_from_json(&bytes, request.as_bytes()).expect("wrap fill");
    let document = lopdf::Document::load_mem(&output).expect("output PDF");
    let content = overlay_stream(&document, 1);
    let runs = text_runs(&content);
    assert!(runs.len() >= 3, "{content}");
    let wrapped_runs: Vec<&TextRun> = runs.iter().filter(|run| run.x < 0.4 * 595.0).collect();
    assert!(wrapped_runs.len() >= 2, "{content}");
    for run in &wrapped_runs {
        assert_close(run.size, 12.0, 0.01, "wrapped size");
    }
    let small = runs
        .iter()
        .find(|run| run.x >= 0.4 * 595.0)
        .expect("small area run");
    assert!(
        small.size < 12.0 && small.size >= 6.0,
        "size {}",
        small.size
    );
}

#[test]
fn text_that_does_not_fit_reports_all_field_keys() {
    let bytes = fixture("documents/mixed.pdf");
    let request = serde_json::json!({
        "fields": [
            {"key": "ok", "type": "text", "page": 1, "x": 0.1, "y": 0.1, "w": 0.8, "h": 0.08},
            {"key": "big", "type": "text", "page": 1, "x": 0.1, "y": 0.2, "w": 0.02, "h": 0.01},
            {"key": "other", "type": "text", "page": 1, "x": 0.1, "y": 0.3, "w": 0.02, "h": 0.01}
        ],
        "values": {
            "ok": {"kind": "text", "value": "fine"},
            "big": {"kind": "text", "value": "This text is far too large for such a tiny field area"},
            "other": {"kind": "text", "value": "Another impossible value for the second tiny field"}
        }
    })
    .to_string();
    let error = fill_document_from_json(&bytes, request.as_bytes()).unwrap_err();
    assert_eq!(error.reason, DocumentReason::TextDoesNotFit);
    assert_eq!(error.fields, vec!["big".to_owned(), "other".to_owned()]);

    let input_path = fixture_path("documents/mixed.pdf");
    let folder = tempfile::tempdir().expect("temporary folder");
    let (response, output_path) = fill_cli(&input_path, &request, &folder);
    assert_eq!(response["ok"], false);
    assert_eq!(response["reason"], "text_does_not_fit");
    assert_eq!(response["fields"], serde_json::json!(["big", "other"]));
    assert!(!output_path.exists());
}

#[test]
fn encrypted_damaged_fake_and_too_many_pages_are_refused() {
    let cases = [
        ("teste-AB-comsenha.pdf", DocumentReason::Encrypted),
        ("teste-AB-restrito.pdf", DocumentReason::Encrypted),
        ("broken.pdf", DocumentReason::Damaged),
        ("documents/fake.pdf", DocumentReason::NotPdf),
        ("documents/over_200_pages.pdf", DocumentReason::TooManyPages),
    ];
    for (name, reason) in cases {
        let inspection = inspect_document(&fixture(name));
        assert_eq!(inspection.status, Status::Unsupported, "{name}");
        assert_eq!(inspection.reason, Some(reason), "{name}");
        assert!(!inspection.signed, "{name}");
        assert!(inspection.pages.is_empty(), "{name}");
        let response = inspect_cli(name);
        assert_eq!(response["ok"], true, "{name}");
        assert_eq!(response["status"], "unsupported", "{name}");
        assert_eq!(response["reason"], reason.as_str(), "{name}");
        let request = serde_json::json!({
            "fields": [{"key": "name", "type": "text", "page": 1, "x": 0.1, "y": 0.1, "w": 0.4, "h": 0.05}],
            "values": {"name": {"kind": "text", "value": "x"}}
        })
        .to_string();
        let failure = fill_document_from_json(&fixture(name), request.as_bytes()).unwrap_err();
        assert_eq!(failure.reason, reason, "{name}");
    }

    let boundary = inspect_document(&fixture("documents/two_hundred_pages.pdf"));
    assert_eq!(boundary.status, Status::Ready);
    assert_eq!(boundary.pages.len(), 200);
}

#[test]
fn signed_documents_are_flagged_and_remain_fillable() {
    let signed = fixture("documents/signed.pdf");
    let inspection = inspect_document(&signed);
    assert_eq!(inspection.status, Status::Ready);
    assert!(inspection.signed);
    assert_eq!(inspection.pages.len(), 1);
    assert!(!inspect_document(&fixture("documents/mixed.pdf")).signed);
    assert!(!inspect_document(&fixture("documents/signature_field.pdf")).signed);
    let response = inspect_cli("documents/signed.pdf");
    assert_eq!(response["status"], "ready");
    assert_eq!(response["signed"], true);

    let request = serde_json::json!({
        "fields": [{"key": "name", "type": "text", "page": 1, "x": 0.2, "y": 0.2, "w": 0.5, "h": 0.08}],
        "values": {"name": {"kind": "text", "value": "Signed value"}}
    })
    .to_string();
    let output = fill_document_from_json(&signed, request.as_bytes()).expect("signed fill");
    let after = inspect_document(&output);
    assert_eq!(after.status, Status::Ready);
    assert!(after.signed);
    let extracted = extract("pdf", &output, DEFAULT_CHARACTER_LIMIT).expect("extract signed");
    assert!(
        extracted.text.contains("Signed value"),
        "{}",
        extracted.text
    );
}

#[test]
fn isolated_process_is_bounded_and_rejects_the_same_path() {
    let input_path = fixture_path("documents/mixed.pdf");
    let original = std::fs::read(&input_path).expect("read input");
    let folder = tempfile::tempdir().expect("temporary folder");
    let request_path = folder.path().join("request.json");
    let output_path = folder.path().join("filled.pdf");
    std::fs::write(
        &request_path,
        serde_json::json!({
            "fields": [{"key": "name", "type": "text", "page": 1, "x": 0.1, "y": 0.1, "w": 0.5, "h": 0.08}],
            "values": {"name": {"kind": "text", "value": "bounded"}}
        })
        .to_string(),
    )
    .expect("write request");
    let start = Instant::now();
    let output = extractor()
        .args(["document-fill", MEMORY_CAP])
        .arg(&input_path)
        .arg(&output_path)
        .arg(&request_path)
        .output()
        .expect("fill command");
    let elapsed = start.elapsed();
    assert!(output.status.success());
    assert!(elapsed < Duration::from_secs(5), "took {elapsed:?}");
    let response = parse_json(&output.stdout);
    assert_eq!(response["ok"], true);
    #[cfg(target_os = "linux")]
    {
        let peak = response["peak_memory_kb"].as_u64().expect("peak memory");
        let cap_kb: u64 = MEMORY_CAP.parse::<u64>().expect("cap") / 1024;
        assert!(peak > 0 && peak <= cap_kb, "peak {peak} vs {cap_kb}");
    }

    let same = extractor()
        .args(["document-fill", MEMORY_CAP])
        .arg(&input_path)
        .arg(&input_path)
        .arg(&request_path)
        .output()
        .expect("same path command");
    assert!(same.status.success());
    let response = parse_json(&same.stdout);
    assert_eq!(response["ok"], false);
    assert_eq!(response["reason"], "damaged");
    assert_eq!(
        std::fs::read(&input_path).expect("read input after"),
        original
    );
}

#[test]
fn rust_api_builds_and_parses_requests() {
    let request = FillRequest::new(
        vec![FillField::new(
            "name",
            FieldType::Text,
            1,
            0.1,
            0.1,
            0.5,
            0.08,
        )],
        BTreeMap::from([("name".to_owned(), FieldValue::text("Ana"))]),
    );
    let output = fill_document(&fixture("documents/mixed.pdf"), &request).expect("api fill");
    let extracted = extract("pdf", &output, DEFAULT_CHARACTER_LIMIT).expect("extract api");
    assert!(extracted.text.contains("Ana"), "{}", extracted.text);

    let bad = parse_fill_request(br#"{"fields": "wrong"}"#).unwrap_err();
    assert_eq!(bad.reason, DocumentReason::Damaged);
    assert_eq!(Status::parse("ready"), Some(Status::Ready));
    assert_eq!(Status::parse("other"), None);
    assert_eq!(
        DocumentReason::parse("text_does_not_fit"),
        Some(DocumentReason::TextDoesNotFit)
    );
    let parsed = parse_fill_request(
        br#"{"fields":[{"key":"done","type":"boolean","page":1,"x":0.1,"y":0.1,"w":0.1,"h":0.1}],"values":{"done":{"kind":"boolean","value":true}}}"#,
    )
    .expect("parse boolean request");
    assert_eq!(parsed.values["done"], FieldValue::Mark(true));
}
