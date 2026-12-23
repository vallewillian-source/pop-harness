use crate::error::FileError;
use crate::file_type::{
    BLOCKED_EXTENSIONS, SNIFF_BYTES, looks_like_script, looks_like_svg, looks_like_text,
    lowercase_extension, package_mime, text_mime_for_extension,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutboundFamily {
    Image,
    Document,
    Audio,
    Video,
}

impl OutboundFamily {
    pub fn code(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Document => "document",
            Self::Audio => "audio",
            Self::Video => "video",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutboundType {
    mime: &'static str,
    family: OutboundFamily,
}

impl OutboundType {
    pub fn mime(self) -> &'static str {
        self.mime
    }

    pub fn family(self) -> OutboundFamily {
        self.family
    }

    pub fn is_image(self) -> bool {
        self.family == OutboundFamily::Image
    }

    pub fn code(self) -> &'static str {
        self.family.code()
    }

    pub fn default_name(self) -> &'static str {
        match self.family {
            OutboundFamily::Image => "image",
            OutboundFamily::Document => "file",
            OutboundFamily::Audio => "audio",
            OutboundFamily::Video => "video",
        }
    }
}

const ACCEPTED_MIMES: &[(&str, OutboundFamily)] = &[
    ("image/jpeg", OutboundFamily::Image),
    ("image/png", OutboundFamily::Image),
    ("image/webp", OutboundFamily::Image),
    ("image/gif", OutboundFamily::Image),
    ("application/pdf", OutboundFamily::Document),
    (
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        OutboundFamily::Document,
    ),
    (
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        OutboundFamily::Document,
    ),
    (
        "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        OutboundFamily::Document,
    ),
    ("application/vnd.ms-excel", OutboundFamily::Document),
    ("application/msword", OutboundFamily::Document),
    ("application/vnd.ms-powerpoint", OutboundFamily::Document),
    (
        "application/vnd.oasis.opendocument.text",
        OutboundFamily::Document,
    ),
    (
        "application/vnd.oasis.opendocument.spreadsheet",
        OutboundFamily::Document,
    ),
    (
        "application/vnd.oasis.opendocument.presentation",
        OutboundFamily::Document,
    ),
    ("text/plain", OutboundFamily::Document),
    ("text/markdown", OutboundFamily::Document),
    ("text/csv", OutboundFamily::Document),
    ("text/tab-separated-values", OutboundFamily::Document),
    ("application/json", OutboundFamily::Document),
    ("text/xml", OutboundFamily::Document),
    ("application/xml", OutboundFamily::Document),
    ("application/yaml", OutboundFamily::Document),
    ("text/calendar", OutboundFamily::Document),
    ("text/vcard", OutboundFamily::Document),
    ("text/html", OutboundFamily::Document),
    ("application/rtf", OutboundFamily::Document),
    ("audio/mpeg", OutboundFamily::Audio),
    ("audio/m4a", OutboundFamily::Audio),
    ("audio/ogg", OutboundFamily::Audio),
    ("audio/opus", OutboundFamily::Audio),
    ("audio/x-wav", OutboundFamily::Document),
    ("audio/amr", OutboundFamily::Audio),
    ("audio/aac", OutboundFamily::Audio),
    ("audio/x-flac", OutboundFamily::Document),
    ("audio/x-aiff", OutboundFamily::Document),
    ("video/mp4", OutboundFamily::Video),
    ("video/x-m4v", OutboundFamily::Video),
    ("video/quicktime", OutboundFamily::Video),
    ("video/webm", OutboundFamily::Video),
    ("video/x-matroska", OutboundFamily::Video),
    ("video/x-msvideo", OutboundFamily::Video),
    ("video/mpeg", OutboundFamily::Video),
    ("video/x-ms-wmv", OutboundFamily::Video),
    ("video/x-flv", OutboundFamily::Video),
];

pub fn classify(bytes: &[u8], name: &str) -> Result<OutboundType, FileError> {
    let extension = lowercase_extension(name);

    if let Some(ext) = extension.as_deref()
        && BLOCKED_EXTENSIONS.contains(&ext)
    {
        return Err(FileError::UnsupportedType(format!(
            "the name ends in .{ext}, which is a program or script extension"
        )));
    }

    let prefix = &bytes[..bytes.len().min(SNIFF_BYTES)];
    if looks_like_svg(prefix) {
        return Err(FileError::UnsupportedType(
            "the content is an SVG image, which is not accepted for sending".to_owned(),
        ));
    }

    let real = match detectar(bytes)? {
        Some(kind) => kind,
        None => return classify_text(bytes, extension.as_deref()),
    };
    if let Some(ext) = extension.as_deref()
        && let Some(group) = group_of_extension(ext)
        && !same_group(group, group_of_type(real))
    {
        return Err(FileError::MisleadingExtension {
            declared: ext.to_owned(),
            real: real.mime().to_owned(),
        });
    }
    Ok(real)
}

fn detectar(bytes: &[u8]) -> Result<Option<OutboundType>, FileError> {
    let Some(inferido) = infer::get(bytes) else {
        return Ok(None);
    };
    let mime = inferido.mime_type();
    if mime == "text/x-shellscript"
        || (looks_like_script(bytes) && mime.starts_with("text/"))
        || (looks_like_script(bytes) && mime == "application/rtf")
    {
        return Err(FileError::UnsupportedType(
            "the content is a script, which is not accepted for sending".to_owned(),
        ));
    }
    if mime == "application/zip" {
        let Some(package) = package_mime(bytes) else {
            return Err(FileError::UnsupportedType(
                "the content is a compressed file, which does not go to the customer".to_owned(),
            ));
        };
        let Some(kind) = from_mime(package) else {
            return Err(FileError::UnsupportedType(format!(
                "the content is {package}, which is not one of the types the customer receives"
            )));
        };
        return Ok(Some(kind));
    }
    let prefix = &bytes[..bytes.len().min(SNIFF_BYTES)];
    if matches!(mime, "text/html" | "text/xml") && looks_like_svg(prefix) {
        return Err(FileError::UnsupportedType(
            "the content is an SVG image, which is not accepted for sending".to_owned(),
        ));
    }
    match from_mime(mime) {
        Some(kind) => Ok(Some(kind)),
        None => Err(FileError::UnsupportedType(format!(
            "the content is {mime}, which is not one of the types the customer receives"
        ))),
    }
}

fn classify_text(bytes: &[u8], extension: Option<&str>) -> Result<OutboundType, FileError> {
    if looks_like_script(bytes) {
        return Err(FileError::UnsupportedType(
            "the content is a script, which is not accepted for sending".to_owned(),
        ));
    }
    let Some(ext) = extension else {
        return Err(FileError::UnsupportedType(
            "the content is not one of the types the customer receives (image, PDF, Office, audio, video or a supported text format)"
                .to_owned(),
        ));
    };
    let Some(mime) = text_mime_for_extension(ext) else {
        return Err(FileError::UnsupportedType(format!(
            "the content is not one of the types the customer receives (the name ends in .{ext})"
        )));
    };
    if !looks_like_text(bytes) {
        return Err(FileError::UnsupportedType(format!(
            "the content of the .{ext} file is not text"
        )));
    }
    if ext == "rtf" && !bytes.trim_ascii_start().starts_with(b"{\\rtf") {
        return Err(FileError::UnsupportedType(
            "the content of the .rtf file is not RTF".to_owned(),
        ));
    }
    from_mime(mime).ok_or_else(|| {
        FileError::UnsupportedType(format!(
            "the content is {mime}, which is not one of the types the customer receives"
        ))
    })
}

fn from_mime(mime: &str) -> Option<OutboundType> {
    ACCEPTED_MIMES
        .iter()
        .find(|(accepted, _)| *accepted == mime)
        .map(|(accepted, family)| OutboundType {
            mime: accepted,
            family: *family,
        })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Group {
    Image,
    Pdf,
    Docx,
    Doc,
    Planilha,
    Ods,
    Pptx,
    Ppt,
    Odp,
    Odt,
    Audio,
    Video,
    Text,
}

fn group_of_type(kind: OutboundType) -> Group {
    match kind.family() {
        OutboundFamily::Image => Group::Image,
        OutboundFamily::Audio => Group::Audio,
        OutboundFamily::Video => Group::Video,
        OutboundFamily::Document => match kind.mime() {
            "audio/x-wav" | "audio/x-flac" | "audio/x-aiff" => Group::Audio,
            "application/pdf" => Group::Pdf,
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document" => {
                Group::Docx
            }
            "application/msword" => Group::Doc,
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
            | "application/vnd.ms-excel" => Group::Planilha,
            "application/vnd.oasis.opendocument.spreadsheet" => Group::Ods,
            "application/vnd.oasis.opendocument.text" => Group::Odt,
            "application/vnd.ms-powerpoint" => Group::Ppt,
            "application/vnd.oasis.opendocument.presentation" => Group::Odp,
            "application/vnd.openxmlformats-officedocument.presentationml.presentation" => {
                Group::Pptx
            }
            _ => Group::Text,
        },
    }
}

fn group_of_extension(ext: &str) -> Option<Group> {
    match ext {
        "jpg" | "jpeg" | "png" | "webp" | "gif" => Some(Group::Image),
        "pdf" => Some(Group::Pdf),
        "docx" => Some(Group::Docx),
        "doc" => Some(Group::Doc),
        "xlsx" | "xls" => Some(Group::Planilha),
        "ods" => Some(Group::Ods),
        "pptx" => Some(Group::Pptx),
        "ppt" => Some(Group::Ppt),
        "odp" => Some(Group::Odp),
        "odt" => Some(Group::Odt),
        "txt" | "md" | "csv" | "tsv" | "json" | "xml" | "yaml" | "yml" | "log" | "ics" | "vcf"
        | "html" | "htm" | "rtf" => Some(Group::Text),
        "mp3" | "m4a" | "ogg" | "oga" | "opus" | "wav" | "amr" | "aac" | "flac" | "aiff"
        | "aif" => Some(Group::Audio),
        "mp4" | "m4v" | "mov" | "webm" | "mkv" | "avi" | "mpg" | "mpeg" | "wmv" | "flv" | "3gp" => {
            Some(Group::Video)
        }
        _ => None,
    }
}

fn same_group(declared_group: Group, real: Group) -> bool {
    if declared_group == real {
        return true;
    }
    matches!(
        (declared_group, real),
        (Group::Audio, Group::Video) | (Group::Video, Group::Audio)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f,
        0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0a, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x00,
        0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0d, 0x0a, 0x2d, 0xb4, 0x00, 0x00, 0x00, 0x00, 0x49,
        0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];

    const PDF: &[u8] =
        b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog >>\nendobj\ntrailer\n<< /Root 1 0 R >>\n%%EOF\n";

    fn ogg_opus() -> Vec<u8> {
        let mut bytes = b"OggS".to_vec();
        bytes.extend_from_slice(&[0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
        bytes.extend_from_slice(&[0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00]);
        bytes.extend_from_slice(b"OpusHead");
        bytes.extend_from_slice(&[0x01, 0x02, 0x38, 0x01, 0x80, 0xbb, 0x00, 0x00]);
        bytes
    }

    fn mp4() -> Vec<u8> {
        let mut bytes = vec![0x00, 0x00, 0x00, 0x18];
        bytes.extend_from_slice(b"ftypisom");
        bytes.extend_from_slice(&[0x00, 0x00, 0x02, 0x00]);
        bytes.extend_from_slice(b"isomiso2");
        bytes
    }

    #[test]
    fn image_pdf_and_office_unchanged() {
        let png = classify(PNG, "photo.png").expect("PNG is an image");
        assert_eq!(png.mime(), "image/png");
        assert_eq!(png.family(), OutboundFamily::Image);
        assert!(png.is_image());
        assert_eq!(png.default_name(), "image");

        let pdf = classify(PDF, "report.pdf").expect("PDF is a document");
        assert_eq!(pdf.mime(), "application/pdf");
        assert_eq!(pdf.family(), OutboundFamily::Document);
        assert!(!pdf.is_image());
        assert_eq!(pdf.default_name(), "file");
    }

    #[test]
    fn audio_and_video_listed_with_real_mime() {
        let audio = classify(&ogg_opus(), "voice-message.ogg").expect("OGG/Opus is audio");
        assert_eq!(audio.family(), OutboundFamily::Audio);
        assert_eq!(
            audio.mime(),
            "audio/ogg",
            "the Element audio is an OGG container"
        );
        assert_eq!(audio.code(), "audio");
        assert_eq!(audio.default_name(), "audio");

        let video = classify(&mp4(), "video.mp4").expect("MP4 is a video");
        assert_eq!(video.mime(), "video/mp4");
        assert_eq!(video.family(), OutboundFamily::Video);
        assert_eq!(video.code(), "video");
        assert_eq!(video.default_name(), "video");
    }

    #[test]
    fn audio_named_mp4_is_not_misleading() {
        let audio = classify(&ogg_opus(), "recording.mp4")
            .expect("audio and video are the same group for a misleading name");
        assert_eq!(audio.family(), OutboundFamily::Audio);
    }

    #[test]
    fn refused_content_stays_refused() {
        let zip = b"PK\x03\x04\x14\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00";
        assert!(matches!(
            classify(zip, "package.zip"),
            Err(FileError::UnsupportedType(_))
        ));
        assert!(matches!(
            classify(PNG, "open.sh"),
            Err(FileError::UnsupportedType(_))
        ));
        assert!(matches!(
            classify(b"#!/bin/sh\necho hi\n", "notes.txt"),
            Err(FileError::UnsupportedType(_))
        ));
        assert!(matches!(
            classify(b"<?php echo 1; ?>", "page.html"),
            Err(FileError::UnsupportedType(_))
        ));
        assert!(matches!(
            classify(
                b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>",
                "drawing.svg"
            ),
            Err(FileError::UnsupportedType(_))
        ));
        let mut elf = b"\x7fELF\x02\x01\x01\x00".to_vec();
        elf.extend_from_slice(&[0u8; 64]);
        assert!(matches!(
            classify(&elf, "program"),
            Err(FileError::UnsupportedType(_))
        ));
    }

    #[test]
    fn text_formats_are_accepted_as_documents() {
        let cases: &[(&str, &[u8], &str)] = &[
            ("notes.txt", b"hello\n", "text/plain"),
            ("readme.md", b"# Title\n", "text/markdown"),
            ("table.csv", b"a,b\n1,2\n", "text/csv"),
            ("table.tsv", b"a\tb\n1\t2\n", "text/tab-separated-values"),
            ("data.json", b"{\"a\":1}\n", "application/json"),
            ("feed.xml", b"<?xml version=\"1.0\"?><root/>", "text/xml"),
            ("config.yaml", b"key: value\n", "application/yaml"),
            ("app.log", b"line\n", "text/plain"),
            ("event.ics", b"BEGIN:VCALENDAR\n", "text/calendar"),
            ("contact.vcf", b"BEGIN:VCARD\n", "text/vcard"),
            ("page.html", b"<html><body>hi</body></html>", "text/html"),
            ("doc.rtf", b"{\\rtf1 hello}", "application/rtf"),
        ];
        for (name, bytes, expected_mime) in cases {
            let kind = classify(bytes, name).unwrap_or_else(|error| panic!("{name}: {error}"));
            assert_eq!(kind.mime(), *expected_mime, "{name}");
            assert_eq!(kind.family(), OutboundFamily::Document, "{name}");
        }
    }

    #[test]
    fn audio_signatures_are_accepted_as_audio() {
        let cases: Vec<(&str, Vec<u8>, &str)> = vec![
            (
                "a.mp3",
                b"ID3\x04\x00\x00\x00\x00\x00\x00".to_vec(),
                "audio/mpeg",
            ),
            (
                "a.m4a",
                b"\x00\x00\x00\x1cftypM4A \x00\x00\x02\x00".to_vec(),
                "audio/m4a",
            ),
            (
                "a.aac",
                vec![0xFF, 0xF1, 0x50, 0x80, 0x00, 0x00],
                "audio/aac",
            ),
            (
                "a.amr",
                b"#!AMR\n\x00\x00\x00\x00\x00\x00".to_vec(),
                "audio/amr",
            ),
            ("a.ogg", ogg_opus(), "audio/ogg"),
            (
                "a.wav",
                b"RIFF\x24\x00\x00\x00WAVEfmt \x10\x00\x00\x00".to_vec(),
                "audio/x-wav",
            ),
            ("a.flac", b"fLaC\x00\x00\x00\x22".to_vec(), "audio/x-flac"),
            (
                "a.aiff",
                b"FORM\x00\x00\x00\x24AIFFCOMM".to_vec(),
                "audio/x-aiff",
            ),
        ];
        for (name, bytes, expected_mime) in cases {
            let kind = classify(&bytes, name).unwrap_or_else(|error| panic!("{name}: {error}"));
            let expected_family = if matches!(
                expected_mime,
                "audio/x-wav" | "audio/x-flac" | "audio/x-aiff"
            ) {
                OutboundFamily::Document
            } else {
                OutboundFamily::Audio
            };
            assert_eq!(kind.family(), expected_family, "{name}");
            assert_eq!(kind.mime(), expected_mime, "{name}");
        }
    }

    #[test]
    fn misleading_name_refused_for_other_group() {
        let error = classify(PNG, "report.pdf").expect_err("image named as PDF");
        assert!(
            matches!(error, FileError::MisleadingExtension { .. }),
            "{error:?}"
        );
        let error = classify(PDF, "photo.png").expect_err("PDF named as image");
        assert!(
            matches!(error, FileError::MisleadingExtension { .. }),
            "{error:?}"
        );
        let error = classify(&ogg_opus(), "report.pdf").expect_err("audio named as PDF");
        assert!(
            matches!(error, FileError::MisleadingExtension { .. }),
            "{error:?}"
        );
        let error = classify(PDF, "contract.docx").expect_err("PDF named as Word");
        assert!(
            matches!(error, FileError::MisleadingExtension { .. }),
            "{error:?}"
        );
    }

    #[test]
    fn list_is_closed_no_prefix_family() {
        assert!(from_mime("audio/midi").is_none());
        assert!(from_mime("video/x-ms-wmv-extra").is_none());
        assert!(from_mime("application/zip").is_none());
        assert!(from_mime("application/octet-stream").is_none());
        assert!(from_mime("audio/opus").is_some());
    }
}
