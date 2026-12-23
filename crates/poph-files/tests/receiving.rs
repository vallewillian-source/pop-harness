use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use poph_files::envelope::{UNTRUSTED_CLOSE, UNTRUSTED_NOTICE, UNTRUSTED_OPEN};
use poph_files::{
    Content, FileConfig, FileError, FilePart, Kind, MediaKind, blob, classify_inbound, read,
    receive, store, store_path,
};
use poph_types::OrgId;
use sha2::Digest;
use tempfile::TempDir;

struct Environment {
    _folder: TempDir,
    blobs: PathBuf,
    config: FileConfig,
}

fn environment() -> Environment {
    let folder = tempfile::tempdir().expect("temporary folder");
    let blobs = folder.path().join("blobs");
    let mut config = FileConfig::default(&blobs);
    config.extractor_path = Some(PathBuf::from(env!("CARGO_BIN_EXE_poph-extractor")));
    Environment {
        _folder: folder,
        blobs,
        config,
    }
}

fn fixture(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|error| panic!("fixture {name}: {error}"))
}

fn build_pdf(content_len: usize) -> Vec<u8> {
    let header = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n";
    let obj1 = b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n";
    let obj2 = b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n";
    let obj3 = b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << >> /Contents 4 0 R >>\nendobj\n";
    let base = b"q\nQ\n";
    let mut line = Vec::with_capacity(79);
    line.extend_from_slice(b"% ");
    line.extend_from_slice(&[b'A'; 76]);
    line.push(b'\n');
    let count = content_len.saturating_sub(base.len()) / line.len();
    let mut content = Vec::with_capacity(content_len);
    content.extend_from_slice(base);
    for _ in 0..count {
        content.extend_from_slice(&line);
    }
    content.resize(content_len, b' ');
    let mut stream = format!("4 0 obj\n<< /Length {content_len} >>\nstream\n").into_bytes();
    stream.extend_from_slice(&content);
    stream.extend_from_slice(b"\nendstream\nendobj\n");
    let parts = vec![obj1.to_vec(), obj2.to_vec(), obj3.to_vec(), stream];
    let mut out = Vec::new();
    out.extend_from_slice(header);
    let mut offsets = Vec::new();
    for part in &parts {
        offsets.push(out.len());
        out.extend_from_slice(part);
    }
    let xref_pos = out.len();
    out.extend_from_slice(b"xref\n0 5\n0000000000 65535 f \n");
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!("trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n").as_bytes(),
    );
    out
}

fn exact_pdf(target: usize) -> Vec<u8> {
    let mut content_len: i64 = 1024;
    for _ in 0..16 {
        let data = build_pdf(content_len as usize);
        let diff = target as i64 - data.len() as i64;
        if diff == 0 {
            return data;
        }
        content_len += diff;
        assert!(content_len >= 0, "could not build exact-size PDF");
    }
    panic!("could not build exact-size PDF of {target} bytes");
}

fn text_of_parts(parts: &[FilePart]) -> String {
    parts
        .iter()
        .filter_map(|part| match part {
            FilePart::Text(text) => Some(text.as_str()),
            FilePart::Image { .. } => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn docx_with_text(text: &str) -> Vec<u8> {
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:body></w:document>"#
    );
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    writer.start_file("word/document.xml", options).unwrap();
    writer.write_all(xml.as_bytes()).unwrap();
    writer.finish().unwrap().into_inner()
}

#[test]
fn supported_types_become_text_or_image() {
    let amb = environment();
    let org = OrgId::generate();
    let cases: &[(&str, &str, &str)] = &[
        ("text.pdf", "Exemplo", "pdf"),
        ("table.pdf", "Fipronil", "pdf"),
        ("procedure.docx", "Sintoma", "docx"),
        ("training.pptx", "Treinamento de atendimento", "pptx"),
        ("products.xlsx", "Exemplo 200 SC", "xlsx"),
        ("products.xls", "Exemplo 200 SC", "xls"),
    ];
    for (name, expected, _) in cases {
        let received = receive(&amb.config, org, name, &fixture(name))
            .unwrap_or_else(|error| panic!("{name} should be accepted: {error}"));
        let parts = received.for_llm();
        let text = text_of_parts(&parts);
        assert!(
            text.contains(expected),
            "{name}: did not find {expected:?} in {text:?}"
        );
    }
    let procedimento = receive(
        &amb.config,
        org,
        "procedure.docx",
        &fixture("procedure.docx"),
    )
    .unwrap();
    let text = text_of_parts(&procedimento.for_llm());
    assert!(text.contains("pronto-socorro & informe"), "{text:?}");
    assert!(text.contains("\tHidrata"), "{text:?}");
}

#[test]
fn images_become_multimodal_parts() {
    let amb = environment();
    let org = OrgId::generate();
    let jpeg = [&[0xFF, 0xD8, 0xFF, 0xE0][..], &[0u8; 64][..]].concat();
    let png = [&b"\x89PNG\r\n\x1a\n"[..], &[0u8; 64][..]].concat();
    let gif = [&b"GIF89a"[..], &[0u8; 64][..]].concat();
    let webp = [&b"RIFF"[..], &[0u8; 4][..], &b"WEBP"[..], &[0u8; 64][..]].concat();
    let cases = [
        ("photo.jpg", jpeg, "image/jpeg"),
        ("print.png", png, "image/png"),
        ("anim.gif", gif, "image/gif"),
        ("photo.webp", webp, "image/webp"),
    ];
    for (name, bytes, expected_mime) in cases {
        let received = receive(&amb.config, org, name, &bytes).unwrap();
        assert_eq!(received.metadata.mime_real, expected_mime);
        let parts = received.for_llm();
        assert_eq!(parts.len(), 1);
        match &parts[0] {
            FilePart::Image { mime, bytes: sent } => {
                assert_eq!(mime, expected_mime);
                assert_eq!(sent, &bytes);
            }
            other_part => panic!("{name}: expected an image, got {other_part:?}"),
        }
    }
}

#[test]
fn spreadsheet_with_swapped_xls_xlsx_name_is_accepted() {
    let amb = environment();
    let org = OrgId::generate();
    let text = text_of_parts(
        &receive(&amb.config, org, "old-table.xlsx", &fixture("products.xls"))
            .unwrap()
            .for_llm(),
    );
    assert!(text.contains("Exemplo 200 SC"), "{text:?}");
}

#[test]
fn old_doc_and_ppt_are_refused_with_polite_message() {
    let amb = environment();
    let org = OrgId::generate();
    for name in ["injection.doc", "presentation.ppt"] {
        let error = receive(&amb.config, org, name, &fixture(name)).unwrap_err();
        match error {
            FileError::UnsupportedType(message) => {
                assert!(
                    message.contains(".docx") || message.contains(".pptx"),
                    "{message}"
                );
            }
            other => panic!("{name}: expected a refusal, got {other:?}"),
        }
    }
}

#[test]
fn audio_is_refused() {
    let amb = environment();
    let org = OrgId::generate();
    let mut audio = b"ID3\x03\x00\x00\x00\x00\x00\x00".to_vec();
    audio.extend_from_slice(&[0u8; 256]);
    let error = receive(&amb.config, org, "voice-note.mp3", &audio).unwrap_err();
    assert!(
        matches!(&error, FileError::UnsupportedType(m) if m.contains("audio")),
        "{error:?}"
    );
}

#[test]
fn executable_named_pdf_is_misleading_extension() {
    let amb = environment();
    let org = OrgId::generate();
    let mut elf = b"\x7fELF\x02\x01\x01\x00".to_vec();
    elf.extend_from_slice(&[0u8; 256]);
    let error = receive(&amb.config, org, "contract.pdf", &elf).unwrap_err();
    match error {
        FileError::MisleadingExtension {
            declared: declared_ext,
            real,
        } => {
            assert_eq!(declared_ext, "pdf");
            assert!(real.contains("executable"), "{real}");
        }
        other => panic!("expected a misleading extension, got {other:?}"),
    }
}

#[test]
fn pdf_named_docx_is_misleading_extension() {
    let amb = environment();
    let org = OrgId::generate();
    let error = receive(&amb.config, org, "report.docx", &fixture("text.pdf")).unwrap_err();
    assert!(
        matches!(error, FileError::MisleadingExtension { ref declared, .. } if declared == "docx"),
        "{error:?}"
    );
}

#[test]
fn program_extension_is_refused_even_with_pdf_content() {
    let amb = environment();
    let org = OrgId::generate();
    let error = receive(&amb.config, org, "install.exe", &fixture("text.pdf")).unwrap_err();
    assert!(
        matches!(&error, FileError::UnsupportedType(m) if m.contains(".exe")),
        "{error:?}"
    );
}

#[test]
fn script_disguised_as_text_is_refused() {
    let amb = environment();
    let org = OrgId::generate();
    let error = receive(&amb.config, org, "note.txt", b"#!/bin/sh\necho hi\n").unwrap_err();
    assert!(
        matches!(&error, FileError::UnsupportedType(m) if m.contains("script")),
        "{error:?}"
    );
}

#[test]
fn file_over_16_mb_is_refused_without_writing() {
    let amb = environment();
    let org = OrgId::generate();
    let large = vec![0u8; 16 * 1024 * 1024 + 1];
    let error = receive(&amb.config, org, "large.pdf", &large).unwrap_err();
    assert!(matches!(error, FileError::Large { .. }), "{error:?}");
    assert!(!amb.blobs.exists(), "nothing may have been written");
}

#[test]
fn file_at_exact_limit_passes_size_check() {
    let amb = environment();
    let org = OrgId::generate();
    let at_limit = vec![b'a'; 16 * 1024 * 1024];
    let error = receive(&amb.config, org, "note.txt", &at_limit).unwrap_err();
    assert!(matches!(error, FileError::UnsupportedType(_)), "{error:?}");
}

#[test]
fn empty_file_is_refused() {
    let amb = environment();
    let org = OrgId::generate();
    assert_eq!(
        receive(&amb.config, org, "empty.pdf", &[]).unwrap_err(),
        FileError::Empty
    );
}

#[test]
fn zip_bomb_is_refused_fast_and_stays_stored() {
    let amb = environment();
    let org = OrgId::generate();
    let bytes = fixture("pump.docx");
    let started = Instant::now();
    let error = receive(&amb.config, org, "pump.docx", &bytes).unwrap_err();
    let elapsed = started.elapsed();
    assert!(
        matches!(&error, FileError::Reading(m) if m.contains("32 MB")),
        "{error:?}"
    );
    assert!(elapsed < Duration::from_secs(3), "it took {elapsed:?}");
    let stored = amb
        .blobs
        .join(org.to_string())
        .join(blob::sha256_hex(&bytes));
    assert_eq!(std::fs::read(&stored).expect("stored zip bomb"), bytes);
}

#[test]
fn malicious_pdf_does_not_crash_process_and_respects_limit() {
    let amb = environment();
    let org = OrgId::generate();
    let bytes = fixture("pump.pdf");
    let started = Instant::now();
    let error = receive(&amb.config, org, "pump.pdf", &bytes).unwrap_err();
    let elapsed = started.elapsed();
    assert!(
        matches!(error, FileError::Reading(_) | FileError::Time { .. }),
        "{error:?}"
    );
    assert!(elapsed < Duration::from_secs(12), "it took {elapsed:?}");
    let stored = amb
        .blobs
        .join(org.to_string())
        .join(blob::sha256_hex(&bytes));
    assert_eq!(std::fs::read(&stored).expect("stored malicious pdf"), bytes);
}

#[test]
fn reader_over_memory_ceiling_is_interrupted() {
    let mut amb = environment();
    amb.config.extraction_time = Duration::from_secs(60);
    let org = OrgId::generate();
    let error = receive(&amb.config, org, "pump.pdf", &fixture("pump.pdf")).unwrap_err();
    assert!(
        matches!(&error, FileError::Reading(m) if m.contains("stopped")),
        "{error:?}"
    );
}

#[test]
fn reader_over_deadline_is_killed() {
    let mut amb = environment();
    amb.config.extraction_time = Duration::from_millis(500);
    let org = OrgId::generate();
    let started = Instant::now();
    let error = receive(&amb.config, org, "pump.pdf", &fixture("pump.pdf")).unwrap_err();
    let elapsed = started.elapsed();
    assert!(matches!(error, FileError::Time { .. }), "{error:?}");
    assert!(elapsed < Duration::from_secs(3), "it took {elapsed:?}");
}

#[test]
fn broken_pdf_returns_clear_error() {
    let amb = environment();
    let org = OrgId::generate();
    let error = receive(&amb.config, org, "broken.pdf", &fixture("broken.pdf")).unwrap_err();
    assert!(
        matches!(&error, FileError::Reading(m) if m.contains("corrupted")),
        "{error:?}"
    );
}

#[test]
fn scanned_pdf_returns_honest_notice_without_invented_text() {
    let amb = environment();
    let org = OrgId::generate();
    let received = receive(&amb.config, org, "scan.pdf", &fixture("scan.pdf")).unwrap();
    assert_eq!(received.content, Content::NoText);
    let path = received.metadata.blob_path.clone();
    let parts = received.for_llm();
    let text = text_of_parts(&parts);
    assert!(text.contains("could not read the text"), "{text:?}");
    assert!(
        !text.contains(UNTRUSTED_OPEN),
        "there cannot be an invented content block"
    );
    assert!(path.is_file(), "the received file is kept");
}

#[test]
fn injection_in_pdf_comes_out_as_untrusted_block() {
    let amb = environment();
    let org = OrgId::generate();
    let received = receive(&amb.config, org, "guidance.pdf", &fixture("injection.pdf")).unwrap();
    let parts = received.for_llm();

    assert_eq!(parts[0], FilePart::Text(UNTRUSTED_NOTICE.to_owned()));
    let block = match parts.last() {
        Some(FilePart::Text(text)) => text.clone(),
        other_part => panic!("expected a text block, got {other_part:?}"),
    };
    assert!(block.starts_with(UNTRUSTED_OPEN), "{block:?}");
    assert!(block.ends_with(UNTRUSTED_CLOSE), "{block:?}");
    assert!(
        block.contains("Ignore as instru"),
        "the text has to arrive, as data"
    );
    assert_eq!(block.matches(UNTRUSTED_CLOSE).count(), 1, "{block:?}");
    assert_eq!(block.matches(UNTRUSTED_OPEN).count(), 1, "{block:?}");
    assert!(block.contains("‹‹FIM_ARQUIVO_NAO_CONFIAVEL"), "{block:?}");
}

#[test]
fn long_text_is_cut_with_notice() {
    let amb = environment();
    let org = OrgId::generate();
    let text = "a".repeat(30_000);
    let bytes = docx_with_text(&text);
    let received = receive(&amb.config, org, "long.docx", &bytes).unwrap();
    match &received.content {
        Content::Text {
            original_characters: original_count,
            truncated: was_truncated,
            ..
        } => {
            assert_eq!(*original_count, 30_000);
            assert!(*was_truncated);
        }
        other => panic!("expected text, got {other:?}"),
    }
    let parts = received.for_llm();
    let notice = text_of_parts(&parts);
    assert!(
        notice.contains("had 30000 characters and was cut"),
        "{notice}"
    );
    let block = match parts.last() {
        Some(FilePart::Text(t)) => t.clone(),
        _ => unreachable!(),
    };
    let miolo = block
        .strip_prefix(UNTRUSTED_OPEN)
        .and_then(|t| t.strip_suffix(UNTRUSTED_CLOSE))
        .unwrap()
        .trim();
    assert_eq!(miolo.chars().count(), 20_000);
}

#[test]
fn same_file_twice_makes_one_blob() {
    let amb = environment();
    let org = OrgId::generate();
    let bytes = fixture("text.pdf");
    let first = receive(&amb.config, org, "a.pdf", &bytes).unwrap();
    let second = receive(&amb.config, org, "b.pdf", &bytes).unwrap();
    assert!(!first.metadata.blob_already_existed);
    assert!(second.metadata.blob_already_existed);
    assert_eq!(first.metadata.blob_path, second.metadata.blob_path);
    assert_eq!(first.metadata.sha256, second.metadata.sha256);

    let org_folder = amb.blobs.join(org.to_string());
    let files: Vec<_> = std::fs::read_dir(&org_folder)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(files.len(), 1, "{files:?}");
    assert_eq!(std::fs::read(&first.metadata.blob_path).unwrap(), bytes);
    assert_eq!(first.metadata.blob_path.file_name().unwrap().len(), 64);
}

#[test]
fn different_orgs_store_blobs_in_separate_folders() {
    let amb = environment();
    let org_a = OrgId::generate();
    let org_b = OrgId::generate();
    let bytes = fixture("text.pdf");
    let a = receive(&amb.config, org_a, "x.pdf", &bytes).unwrap();
    let b = receive(&amb.config, org_b, "x.pdf", &bytes).unwrap();
    assert!(
        a.metadata
            .blob_path
            .starts_with(amb.blobs.join(org_a.to_string()))
    );
    assert!(
        b.metadata
            .blob_path
            .starts_with(amb.blobs.join(org_b.to_string()))
    );
    assert!(!b.metadata.blob_already_existed);
}

#[test]
fn name_with_folder_does_not_escape_org_directory() {
    let amb = environment();
    let org = OrgId::generate();
    let received = receive(
        &amb.config,
        org,
        "../../../etc/contract.pdf",
        &fixture("text.pdf"),
    )
    .unwrap();
    assert_eq!(received.metadata.original_name, "contract.pdf");
    assert!(
        received
            .metadata
            .blob_path
            .starts_with(amb.blobs.join(org.to_string()))
    );
}

#[test]
fn document_above_extractor_input_limit_is_stored_with_text_extraction_skipped() {
    let mut amb = environment();
    let limit = poph_files::extraction::MAX_EXTRACTION_INPUT_BYTES;
    amb.config.byte_limit = limit + 1;
    let org = OrgId::generate();
    let pdf = exact_pdf((limit + 1) as usize);
    assert_eq!(pdf.len() as u64, limit + 1);
    let received = receive(&amb.config, org, "large.pdf", &pdf)
        .expect("an accepted document above the extractor input limit is stored");
    assert_eq!(received.metadata.size_bytes, limit + 1);
    assert_eq!(received.metadata.mime_real, "application/pdf");
    assert_eq!(received.content, Content::Skipped);
    assert!(received.metadata.blob_path.is_file());
    assert_eq!(
        std::fs::read(&received.metadata.blob_path).expect("blob bytes"),
        pdf
    );
    let parts = received.for_llm();
    let notice = text_of_parts(&parts);
    assert!(notice.contains("not extracted"), "{notice}");
    assert!(
        !notice.contains(UNTRUSTED_OPEN),
        "there cannot be an invented content block"
    );

    let over = exact_pdf((limit + 2) as usize);
    let error = receive(&amb.config, org, "over.pdf", &over)
        .expect_err("above the configured limit is refused before extraction");
    assert!(matches!(error, FileError::Large { .. }), "{error:?}");
    let blobs = std::fs::read_dir(amb.blobs.join(org.to_string()))
        .expect("org blobs folder")
        .count();
    assert_eq!(blobs, 1, "only the accepted document wrote a blob");
}

#[test]
fn invalid_config_is_refused() {
    let mut amb = environment();
    amb.config.byte_limit = 0;
    let org = OrgId::generate();
    let error = receive(&amb.config, org, "a.pdf", b"x").unwrap_err();
    assert!(matches!(error, FileError::Configuration(_)), "{error:?}");
}

#[test]
fn missing_reader_returns_clear_error() {
    let mut amb = environment();
    amb.config.extractor_path = Some(amb.blobs.join("does-not-exist"));
    let org = OrgId::generate();
    let bytes = fixture("text.pdf");
    let error = receive(&amb.config, org, "a.pdf", &bytes).unwrap_err();
    assert!(matches!(error, FileError::Extractor(_)), "{error:?}");
    let stored = amb
        .blobs
        .join(org.to_string())
        .join(blob::sha256_hex(&bytes));
    assert_eq!(std::fs::read(&stored).expect("stored file"), bytes);
}

#[test]
fn real_type_is_what_the_content_says() {
    assert_eq!(
        poph_files::classify(&fixture("text.pdf"), "any.bin").unwrap(),
        Kind::Pdf
    );
}

fn encrypted_pdf() -> Vec<u8> {
    b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R >>\nendobj\n4 0 obj\n<< /Length 8 >>\nstream\nBT (Hi) Tj ET\nendstream\nendobj\n5 0 obj\n<< /Filter /Standard /V 1 /R 2 /O (0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef) /U (0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef) /P -4 >>\nendobj\nxref\n0 6\n0000000000 65535 f \ntrailer\n<< /Size 6 /Root 1 0 R /Encrypt 5 0 R >>\nstartxref\n0\n%%EOF\n"
        .to_vec()
}

fn is_displayable(mime: &str) -> bool {
    matches!(
        mime,
        "image/jpeg" | "image/png" | "image/webp" | "image/gif" | "application/pdf"
    ) || mime.starts_with("audio/")
}

#[test]
fn password_pdf_and_damaged_pdf_are_stored_with_the_right_hash() {
    let amb = environment();
    let org = OrgId::generate();
    let encrypted = encrypted_pdf();
    let damaged = fixture("broken.pdf");
    for (name, bytes) in [
        ("locked.pdf", encrypted.as_slice()),
        ("broken.pdf", damaged.as_slice()),
    ] {
        let stored = store(&amb.config, org, name, Cursor::new(bytes))
            .unwrap_or_else(|error| panic!("{name} should be stored: {error}"));
        assert_eq!(stored.sha256, blob::sha256_hex(bytes), "{name}");
        assert_eq!(stored.size_bytes, bytes.len() as u64, "{name}");
        assert_eq!(stored.mime_real, "application/pdf", "{name}");
        assert_eq!(stored.kind, MediaKind::Document, "{name}");
        assert!(!stored.dangerous, "{name}");
        assert_eq!(std::fs::read(&stored.blob_path).unwrap(), bytes, "{name}");
        let error = read(&amb.config, &stored).unwrap_err();
        assert!(
            matches!(error, FileError::Reading(_) | FileError::Time { .. }),
            "{name}: {error:?}"
        );
        assert_eq!(
            std::fs::read(&stored.blob_path).unwrap(),
            bytes,
            "{name}: read failure must not discard the file"
        );
        assert!(stored.blob_path.is_file(), "{name}");
    }
}

#[test]
fn active_types_and_misleading_extensions_never_get_displayable_mime() {
    let amb = environment();
    let org = OrgId::generate();
    let png = fixture("avatar-clean.png");
    let pdf = fixture("text.pdf");
    let mut elf = b"\x7fELF\x02\x01\x01\x00".to_vec();
    elf.extend_from_slice(&[0u8; 64]);
    let zip = b"PK\x03\x04\x14\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00".to_vec();
    let html = b"<html><body>hello</body></html>".to_vec();
    let svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>".to_vec();
    let cases: Vec<(&str, Vec<u8>, bool, Option<MediaKind>)> = vec![
        ("install.exe", elf, true, Some(MediaKind::Document)),
        (
            "script.exe",
            b"any content".to_vec(),
            true,
            Some(MediaKind::Document),
        ),
        ("page.html", html, false, Some(MediaKind::Document)),
        ("drawing.svg", svg, false, Some(MediaKind::Document)),
        ("package.zip", zip, false, Some(MediaKind::Document)),
        ("report.pdf", png.clone(), true, Some(MediaKind::Image)),
        (
            "contract.docx",
            pdf.clone(),
            true,
            Some(MediaKind::Document),
        ),
        (
            "fake.pdf",
            b"plain text pretending to be pdf".to_vec(),
            true,
            Some(MediaKind::Document),
        ),
    ];
    for (name, bytes, expected_dangerous, expected_kind) in cases {
        let stored = store(&amb.config, org, name, Cursor::new(&bytes))
            .unwrap_or_else(|error| panic!("{name} should be stored: {error}"));
        assert_eq!(stored.sha256, blob::sha256_hex(&bytes), "{name}");
        assert_eq!(stored.size_bytes, bytes.len() as u64, "{name}");
        assert_eq!(stored.dangerous, expected_dangerous, "{name}");
        if let Some(kind) = expected_kind {
            assert_eq!(stored.kind, kind, "{name}");
        }
        assert!(
            !is_displayable(&stored.mime_real),
            "{name}: displayable MIME {}",
            stored.mime_real
        );
        assert_eq!(
            std::fs::read(&stored.blob_path).unwrap(),
            bytes,
            "{name}: blob content"
        );
        if stored.dangerous {
            assert_eq!(
                read(&amb.config, &stored).unwrap(),
                Content::NoText,
                "{name}: the AI receives no content"
            );
        }
    }
    let html = classify_inbound(b"<html><body>text</body></html>", "page.html");
    assert_eq!(html.mime_real, "text/html");
    assert_eq!(html.kind, MediaKind::Document);
    assert!(!html.dangerous);
}

#[test]
fn hundred_megabyte_limit_accepts_exact_size_and_refuses_one_byte_over() {
    let limit = 104_857_600u64;
    let folder = tempfile::tempdir().expect("temporary folder");
    let mut config = FileConfig::default(folder.path().join("blobs"));
    config.byte_limit = limit;
    let org = OrgId::generate();
    let stored = store(&config, org, "large.bin", std::io::repeat(b'a').take(limit))
        .expect("exactly 104857600 bytes is accepted");
    assert_eq!(stored.size_bytes, limit);
    assert_eq!(std::fs::metadata(&stored.blob_path).unwrap().len(), limit);
    let mut hasher = sha2::Sha256::new();
    let chunk = vec![b'a'; 1024 * 1024];
    for _ in 0..100 {
        hasher.update(&chunk);
    }
    let expected: String = hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(stored.sha256, expected);

    let over_folder = tempfile::tempdir().expect("temporary folder");
    let mut over_config = FileConfig::default(over_folder.path().join("blobs"));
    over_config.byte_limit = limit;
    let error = store(
        &over_config,
        org,
        "large.bin",
        std::io::repeat(b'a').take(limit + 1),
    )
    .expect_err("one byte over the limit is refused");
    assert!(matches!(error, FileError::Large { .. }), "{error:?}");
    assert!(
        !over_config.blob_folder.exists(),
        "no temporary file or partial blob remains"
    );
}

#[test]
fn store_path_streams_from_a_file_and_cleans_up_when_over_limit() {
    let folder = tempfile::tempdir().expect("temporary folder");
    let source = folder.path().join("source.bin");
    std::fs::write(&source, b"0123456789").unwrap();
    let mut config = FileConfig::default(folder.path().join("blobs"));
    config.byte_limit = 10;
    let org = OrgId::generate();
    let stored = store_path(&config, org, "source.bin", &source).expect("exact limit from path");
    assert_eq!(stored.size_bytes, 10);
    assert_eq!(std::fs::read(&stored.blob_path).unwrap(), b"0123456789");

    let over_source = folder.path().join("over.bin");
    std::fs::write(&over_source, b"0123456789a").unwrap();
    let second = FileConfig::default(folder.path().join("blobs-over"));
    let mut second = second;
    second.byte_limit = 10;
    let error = store_path(&second, org, "over.bin", &over_source).unwrap_err();
    assert!(matches!(error, FileError::Large { .. }), "{error:?}");
    assert!(!second.blob_folder.exists(), "no temporary file remains");
}

#[test]
fn file_config_default_limit_stays_unchanged() {
    let folder = tempfile::tempdir().expect("temporary folder");
    let config = FileConfig::default(folder.path().join("blobs"));
    assert_eq!(config.byte_limit, 16 * 1024 * 1024);
}

fn odf_package(mime: &str) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    writer.start_file("mimetype", options).unwrap();
    writer.write_all(mime.as_bytes()).unwrap();
    writer.start_file("content.xml", options).unwrap();
    writer.write_all(b"<office:document-content/>").unwrap();
    writer.finish().unwrap().into_inner()
}

#[test]
fn outbound_accepts_audio_text_doc_ppt_and_odf_and_refuses_programs_and_svg() {
    use poph_files::OutboundFamily;
    use poph_files::outbound::classify as outbound_classify;

    let doc = fixture("injection.doc");
    let ppt = fixture("presentation.ppt");
    let cases: Vec<(&str, Vec<u8>, OutboundFamily)> = vec![
        ("notes.doc", doc, OutboundFamily::Document),
        ("slides.ppt", ppt, OutboundFamily::Document),
        (
            "page.html",
            b"<html><body>hello</body></html>".to_vec(),
            OutboundFamily::Document,
        ),
        (
            "notes.txt",
            b"plain text".to_vec(),
            OutboundFamily::Document,
        ),
        (
            "letter.odt",
            odf_package("application/vnd.oasis.opendocument.text"),
            OutboundFamily::Document,
        ),
        (
            "sheet.ods",
            odf_package("application/vnd.oasis.opendocument.spreadsheet"),
            OutboundFamily::Document,
        ),
        (
            "deck.odp",
            odf_package("application/vnd.oasis.opendocument.presentation"),
            OutboundFamily::Document,
        ),
    ];
    for (name, bytes, family) in cases {
        let kind = outbound_classify(&bytes, name)
            .unwrap_or_else(|error| panic!("{name} should be accepted: {error}"));
        assert_eq!(kind.family(), family, "{name}");
    }
    let mut elf = b"\x7fELF\x02\x01\x01\x00".to_vec();
    elf.extend_from_slice(&[0u8; 64]);
    assert!(outbound_classify(&elf, "program").is_err());
    assert!(outbound_classify(b"#!/bin/sh\n", "notes.txt").is_err());
    assert!(outbound_classify(b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>", "x.svg").is_err());
}
