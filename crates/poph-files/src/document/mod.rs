pub mod fill;
pub mod font;
pub mod geometry;
pub mod text;

pub use fill::{FieldType, FieldValue, FillField, FillRequest, fill_document, parse_fill_request};

use lopdf::encryption::DecryptionError;
use lopdf::{Dictionary, Document, Object};

use geometry::PageGeometry;

pub const MAX_PAGES: usize = 200;
pub const MAX_FONT_SIZE: f32 = 12.0;
pub const MIN_FONT_SIZE: f32 = 6.0;
pub const INSPECT_SUBCOMMAND: &str = "document-inspect";
pub const FILL_SUBCOMMAND: &str = "document-fill";
pub const INSPECT_USAGE: &str = "poph-extractor document-inspect <memory_cap> <input_path>";
pub const FILL_USAGE: &str =
    "poph-extractor document-fill <memory_cap> <input_path> <output_path> <request_path>";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Ready,
    Unsupported,
}

impl Status {
    pub const ALL: [Status; 2] = [Status::Ready, Status::Unsupported];

    pub fn as_str(self) -> &'static str {
        match self {
            Status::Ready => "ready",
            Status::Unsupported => "unsupported",
        }
    }

    pub fn parse(code: &str) -> Option<Status> {
        Status::ALL
            .into_iter()
            .find(|status| status.as_str() == code)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentReason {
    Encrypted,
    Damaged,
    NotPdf,
    TooManyPages,
    TextDoesNotFit,
}

impl DocumentReason {
    pub const ALL: [DocumentReason; 5] = [
        DocumentReason::Encrypted,
        DocumentReason::Damaged,
        DocumentReason::NotPdf,
        DocumentReason::TooManyPages,
        DocumentReason::TextDoesNotFit,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            DocumentReason::Encrypted => "encrypted",
            DocumentReason::Damaged => "damaged",
            DocumentReason::NotPdf => "not_pdf",
            DocumentReason::TooManyPages => "too_many_pages",
            DocumentReason::TextDoesNotFit => "text_does_not_fit",
        }
    }

    pub fn parse(code: &str) -> Option<DocumentReason> {
        DocumentReason::ALL
            .into_iter()
            .find(|reason| reason.as_str() == code)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PageSize {
    pub number: u32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Inspection {
    pub status: Status,
    pub reason: Option<DocumentReason>,
    pub signed: bool,
    pub pages: Vec<PageSize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentError {
    pub reason: DocumentReason,
    pub message: String,
    pub fields: Vec<String>,
}

impl DocumentError {
    pub fn new(reason: DocumentReason, message: impl Into<String>) -> Self {
        Self {
            reason,
            message: message.into(),
            fields: Vec::new(),
        }
    }

    pub fn text_does_not_fit(fields: Vec<String>) -> Self {
        Self {
            reason: DocumentReason::TextDoesNotFit,
            message: "the text does not fit in the field at the minimum font size".to_owned(),
            fields,
        }
    }
}

impl std::fmt::Display for DocumentError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for DocumentError {}

pub(crate) struct LoadedDocument {
    pub(crate) document: Document,
    pub(crate) pages: Vec<PageGeometry>,
    pub(crate) signed: bool,
}

pub fn inspect_document(bytes: &[u8]) -> Inspection {
    match analyze(bytes) {
        Ok(loaded) => Inspection {
            status: Status::Ready,
            reason: None,
            signed: loaded.signed,
            pages: loaded
                .pages
                .iter()
                .map(|page| PageSize {
                    number: page.number,
                    width: page.display_width,
                    height: page.display_height,
                })
                .collect(),
        },
        Err(error) => Inspection {
            status: Status::Unsupported,
            reason: Some(error.reason),
            signed: false,
            pages: Vec::new(),
        },
    }
}

pub fn fill_document_from_json(pdf: &[u8], request: &[u8]) -> Result<Vec<u8>, DocumentError> {
    let request = parse_fill_request(request)?;
    fill_document(pdf, &request)
}

pub(crate) fn analyze(bytes: &[u8]) -> Result<LoadedDocument, DocumentError> {
    if !looks_like_pdf(bytes) {
        return Err(DocumentError::new(
            DocumentReason::NotPdf,
            "the file is not a PDF document",
        ));
    }
    let document = match Document::load_mem(bytes) {
        Ok(document) => document,
        Err(error) => {
            if is_password_error(&error) || contains_encrypt_marker(bytes) {
                return Err(encrypted_error());
            }
            return Err(DocumentError::new(
                DocumentReason::Damaged,
                "the PDF could not be read (it may be corrupted)",
            ));
        }
    };
    if document.is_encrypted()
        || document.was_encrypted()
        || document.trailer.has(b"Encrypt")
        || contains_encrypt_marker(bytes)
    {
        return Err(encrypted_error());
    }
    let page_map = document.get_pages();
    if page_map.is_empty() {
        return Err(DocumentError::new(
            DocumentReason::Damaged,
            "the PDF has no pages",
        ));
    }
    let signed = detect_signature(&document);
    if page_map.len() > MAX_PAGES {
        return Err(DocumentError::new(
            DocumentReason::TooManyPages,
            format!("the PDF has more than {MAX_PAGES} pages"),
        ));
    }
    let mut pages = Vec::with_capacity(page_map.len());
    for (number, page_id) in &page_map {
        let Some(page) = PageGeometry::for_page(&document, *number, *page_id) else {
            return Err(DocumentError::new(
                DocumentReason::Damaged,
                "a page could not be read",
            ));
        };
        pages.push(page);
    }
    Ok(LoadedDocument {
        document,
        pages,
        signed,
    })
}

fn encrypted_error() -> DocumentError {
    DocumentError::new(
        DocumentReason::Encrypted,
        "the PDF is encrypted and cannot be read",
    )
}

fn looks_like_pdf(bytes: &[u8]) -> bool {
    let window = &bytes[..bytes.len().min(1024)];
    window.windows(5).any(|chunk| chunk == b"%PDF-")
}

fn contains_encrypt_marker(bytes: &[u8]) -> bool {
    bytes
        .windows(b"/Encrypt".len())
        .any(|window| window == b"/Encrypt")
}

fn is_password_error(error: &lopdf::Error) -> bool {
    match error {
        lopdf::Error::Decryption(decryption) => matches!(
            decryption,
            DecryptionError::IncorrectPassword
                | DecryptionError::Padding
                | DecryptionError::UnsupportedEncryption
                | DecryptionError::UnsupportedVersion
                | DecryptionError::UnsupportedRevision
        ),
        lopdf::Error::InvalidPassword => true,
        _ => false,
    }
}

fn detect_signature(document: &Document) -> bool {
    if let Ok(catalog) = document.catalog()
        && let Ok(perms) = catalog
            .get_deref(b"Perms", document)
            .and_then(Object::as_dict)
    {
        for key in [
            b"DocMDP".as_slice(),
            b"UR3".as_slice(),
            b"UR".as_slice(),
            b"UR2".as_slice(),
        ] {
            if let Ok(value) = perms.get(key)
                && let Ok((_, object)) = document.dereference(value)
                && !matches!(object, Object::Null)
            {
                return true;
            }
        }
    }
    document.objects.values().any(|object| match object {
        Object::Dictionary(dictionary) => is_signature_dict(document, dictionary),
        Object::Stream(stream) => is_signature_dict(document, &stream.dict),
        _ => false,
    })
}

fn is_signature_dict(document: &Document, dictionary: &Dictionary) -> bool {
    if name_of(document, dictionary, b"Type").as_deref() == Some(b"Sig".as_slice()) {
        return true;
    }
    if name_of(document, dictionary, b"FT").as_deref() == Some(b"Sig".as_slice()) {
        return dictionary
            .get(b"V")
            .ok()
            .and_then(|value| document.dereference(value).ok())
            .is_some_and(|(_, object)| !matches!(object, Object::Null));
    }
    dictionary.has(b"ByteRange")
        && dictionary.has(b"Contents")
        && (dictionary.has(b"Filter") || dictionary.has(b"SubFilter"))
}

fn name_of(document: &Document, dictionary: &Dictionary, key: &[u8]) -> Option<Vec<u8>> {
    let value = dictionary.get(key).ok()?;
    let (_, object) = document.dereference(value).ok()?;
    object.as_name().ok().map(|name| name.to_vec())
}
