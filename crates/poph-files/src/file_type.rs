use crate::error::FileError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Jpeg,
    Png,
    Webp,
    Gif,
    Pdf,
    Docx,
    Xlsx,
    Pptx,
    Xls,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Family {
    Image,
    Pdf,
    Docx,
    Planilha,
    Pptx,
}

impl Kind {
    pub fn mime(self) -> &'static str {
        match self {
            Kind::Jpeg => "image/jpeg",
            Kind::Png => "image/png",
            Kind::Webp => "image/webp",
            Kind::Gif => "image/gif",
            Kind::Pdf => "application/pdf",
            Kind::Docx => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            Kind::Xlsx => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            Kind::Pptx => {
                "application/vnd.openxmlformats-officedocument.presentationml.presentation"
            }
            Kind::Xls => "application/vnd.ms-excel",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Jpeg => "a JPEG image",
            Kind::Png => "a PNG image",
            Kind::Webp => "a WebP image",
            Kind::Gif => "a GIF image",
            Kind::Pdf => "a PDF",
            Kind::Docx => "a Word document (.docx)",
            Kind::Xlsx => "an Excel spreadsheet (.xlsx)",
            Kind::Pptx => "a PowerPoint presentation (.pptx)",
            Kind::Xls => "a legacy Excel spreadsheet (.xls)",
        }
    }

    pub fn is_image(self) -> bool {
        self.family() == Family::Image
    }

    pub fn reader_format(self) -> Option<&'static str> {
        match self {
            Kind::Pdf => Some("pdf"),
            Kind::Docx => Some("docx"),
            Kind::Xlsx => Some("xlsx"),
            Kind::Pptx => Some("pptx"),
            Kind::Xls => Some("xls"),
            Kind::Jpeg | Kind::Png | Kind::Webp | Kind::Gif => None,
        }
    }

    fn family(self) -> Family {
        match self {
            Kind::Jpeg | Kind::Png | Kind::Webp | Kind::Gif => Family::Image,
            Kind::Pdf => Family::Pdf,
            Kind::Docx => Family::Docx,
            Kind::Xlsx | Kind::Xls => Family::Planilha,
            Kind::Pptx => Family::Pptx,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Refusal {
    Executavel,
    Script,
    Audio,
    Video,
    LegacyOffice,
    Compactado,
    PlainText,
    Unknown,
    Other,
}

impl Refusal {
    fn description(&self) -> String {
        match self {
            Refusal::Executavel => "an executable program".to_owned(),
            Refusal::Script => "a script".to_owned(),
            Refusal::Audio => "an audio file".to_owned(),
            Refusal::Video => "a video".to_owned(),
            Refusal::LegacyOffice => "a legacy Word or PowerPoint file (.doc or .ppt)".to_owned(),
            Refusal::Compactado => "a compressed file (zip, rar or similar)".to_owned(),
            Refusal::PlainText => "a plain text".to_owned(),
            Refusal::Unknown => "a format I do not recognize".to_owned(),
            Refusal::Other => "a file of another format".to_owned(),
        }
    }

    fn message(&self) -> String {
        let accepted_list = "PDF, Word (.docx), Excel (.xlsx or .xls), PowerPoint (.pptx) or an image (JPEG, PNG, WebP or GIF)";
        match self {
            Refusal::LegacyOffice => {
                "Legacy Word and PowerPoint (.doc and .ppt) are not accepted. Save it as .docx or .pptx, or send it as PDF.".to_owned()
            }
            Refusal::Audio | Refusal::Video => format!(
                "{} is not accepted in this version. Send {accepted_list}.",
                capitalizar(&self.description())
            ),
            _ => format!(
                "{} is not accepted. Send {accepted_list}.",
                capitalizar(&self.description())
            ),
        }
    }
}

pub(crate) const BLOCKED_EXTENSIONS: &[&str] = &[
    "exe", "dll", "so", "com", "scr", "msi", "bat", "cmd", "ps1", "vbs", "vbe", "js", "jse", "wsf",
    "sh", "bash", "py", "pl", "rb", "php", "jar", "apk", "app", "deb", "rpm", "dmg", "elf",
];

pub fn classify(bytes: &[u8], name: &str) -> Result<Kind, FileError> {
    let extension = lowercase_extension(name);
    let real = detectar(bytes);

    if let Some(ext) = extension.as_deref()
        && BLOCKED_EXTENSIONS.contains(&ext)
    {
        let description = match &real {
            Ok(kind) => kind.name().to_owned(),
            Err(refusal) => refusal.description(),
        };
        return Err(FileError::UnsupportedType(format!(
            "the name ends in .{ext}, which is a program or script extension, and the content is {description}"
        )));
    }

    match real {
        Err(refusal) => {
            if let Some(ext) = extension.as_deref()
                && family_of_extension(ext).is_some()
            {
                return Err(FileError::MisleadingExtension {
                    declared: ext.to_owned(),
                    real: refusal.description(),
                });
            }
            Err(FileError::UnsupportedType(refusal.message()))
        }
        Ok(kind) => {
            if let Some(ext) = extension.as_deref()
                && let Some(family) = family_of_extension(ext)
                && family != kind.family()
            {
                return Err(FileError::MisleadingExtension {
                    declared: ext.to_owned(),
                    real: kind.name().to_owned(),
                });
            }
            Ok(kind)
        }
    }
}

fn detectar(bytes: &[u8]) -> Result<Kind, Refusal> {
    if let Some(kind) = infer::get(bytes) {
        let mime = kind.mime_type();
        if mime == "application/zip"
            && let Some(office) = office_by_package(bytes)
        {
            return Ok(office);
        }
        return match mime {
            "image/jpeg" => Ok(Kind::Jpeg),
            "image/png" => Ok(Kind::Png),
            "image/webp" => Ok(Kind::Webp),
            "image/gif" => Ok(Kind::Gif),
            "application/pdf" => Ok(Kind::Pdf),
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document" => {
                Ok(Kind::Docx)
            }
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" => Ok(Kind::Xlsx),
            "application/vnd.openxmlformats-officedocument.presentationml.presentation" => {
                Ok(Kind::Pptx)
            }
            "application/vnd.ms-excel" => Ok(Kind::Xls),
            "application/msword" | "application/vnd.ms-powerpoint" => Err(Refusal::LegacyOffice),
            m if m.starts_with("audio/") => Err(Refusal::Audio),
            m if m.starts_with("video/") => Err(Refusal::Video),
            "application/x-executable"
            | "application/x-elf"
            | "application/x-sharedlib"
            | "application/x-mach-binary"
            | "application/vnd.microsoft.portable-executable"
            | "application/x-msdownload"
            | "application/x-dosexec"
            | "application/x-msi"
            | "application/java-archive" => Err(Refusal::Executavel),
            "application/zip"
            | "application/x-rar-compressed"
            | "application/vnd.rar"
            | "application/gzip"
            | "application/x-bzip2"
            | "application/x-xz"
            | "application/zstd"
            | "application/x-7z-compressed"
            | "application/x-tar" => Err(Refusal::Compactado),
            _ if std::str::from_utf8(bytes).is_ok() && looks_like_script(bytes) => {
                Err(Refusal::Script)
            }
            _ => Err(Refusal::Other),
        };
    }

    if std::str::from_utf8(bytes).is_ok() {
        if looks_like_script(bytes) {
            Err(Refusal::Script)
        } else {
            Err(Refusal::PlainText)
        }
    } else {
        Err(Refusal::Unknown)
    }
}

pub(crate) fn office_by_package(bytes: &[u8]) -> Option<Kind> {
    let contains = |name: &[u8]| bytes.windows(name.len()).any(|window| window == name);
    if contains(b"word/document.xml") {
        Some(Kind::Docx)
    } else if contains(b"xl/workbook.xml") || contains(b"xl/worksheets/") {
        Some(Kind::Xlsx)
    } else if contains(b"ppt/presentation.xml") || contains(b"ppt/slides/") {
        Some(Kind::Pptx)
    } else {
        None
    }
}

fn looks_like_script(bytes: &[u8]) -> bool {
    let start = &bytes[..bytes.len().min(256)];
    let text = String::from_utf8_lossy(start).trim_start().to_lowercase();
    text.starts_with("#!")
        || text.starts_with("<?php")
        || text.starts_with("<script")
        || text.starts_with("@echo")
        || text.starts_with("set-executionpolicy")
        || text.starts_with("powershell")
}

fn family_of_extension(ext: &str) -> Option<Family> {
    match ext {
        "jpg" | "jpeg" | "png" | "webp" | "gif" => Some(Family::Image),
        "pdf" => Some(Family::Pdf),
        "docx" => Some(Family::Docx),
        "xlsx" | "xls" => Some(Family::Planilha),
        "pptx" => Some(Family::Pptx),
        _ => None,
    }
}

pub(crate) fn lowercase_extension(name: &str) -> Option<String> {
    let clean_name = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let (_, ext) = clean_name.rsplit_once('.')?;
    if ext.is_empty() || ext.len() > 16 {
        return None;
    }
    Some(ext.to_lowercase())
}

fn capitalizar(text: &str) -> String {
    let mut characters = text.chars();
    match characters.next() {
        Some(first) => first.to_uppercase().collect::<String>() + characters.as_str(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_from_path_lowercased() {
        assert_eq!(
            lowercase_extension("folder/Contract.PDF").as_deref(),
            Some("pdf")
        );
        assert_eq!(
            lowercase_extension("..\\x\\photo.JPeG").as_deref(),
            Some("jpeg")
        );
        assert_eq!(lowercase_extension("no_extension"), None);
        assert_eq!(lowercase_extension("ends_with_dot."), None);
    }

    #[test]
    fn script_with_shebang_recognized() {
        assert!(looks_like_script(b"#!/bin/sh\necho hi\n"));
        assert!(looks_like_script(b"  @echo off\r\n"));
        assert!(!looks_like_script(b"November monthly report"));
    }

    #[test]
    fn plain_text_without_signature_refused() {
        let error = classify("hi, how are you?".as_bytes(), "note.txt").unwrap_err();
        assert!(matches!(error, FileError::UnsupportedType(ref m) if m.contains("plain text")));
    }

    #[test]
    fn pdf_signature_with_pdf_name_accepted() {
        let pdf = b"%PDF-1.4\n%fake\n";
        assert_eq!(classify(pdf, "contract.pdf").unwrap(), Kind::Pdf);
    }

    #[test]
    fn zip_with_word_document_xml_is_docx() {
        let mut zip = b"PK\x03\x04".to_vec();
        zip.extend_from_slice(&[0u8; 26]);
        zip.extend_from_slice(b"word/document.xml");
        zip.extend_from_slice(&[0u8; 32]);
        assert_eq!(classify(&zip, "a.docx").unwrap(), Kind::Docx);
    }

    #[test]
    fn pdf_named_docx_misleading_extension() {
        let pdf = b"%PDF-1.4\n%fake\n";
        let error = classify(pdf, "contract.docx").unwrap_err();
        assert!(matches!(error, FileError::MisleadingExtension { .. }));
    }
}
