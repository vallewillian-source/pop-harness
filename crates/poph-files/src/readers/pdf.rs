use std::collections::BTreeSet;

use lopdf::content::{Content, Operation};
use lopdf::encryption::DecryptionError;
use lopdf::{Document, Error as LopdfError, Object, Stream};

use super::{Failure, Loaded, Reason, finish};

pub fn extract(bytes: &[u8], character_limit: usize) -> Result<Loaded, Failure> {
    let mut document = match Document::load_mem(bytes) {
        Ok(document) => document,
        Err(error) => {
            if is_password_error(&error) || contains_encrypt_marker(bytes) {
                return Err(password_failure());
            }
            return Err(damaged_failure());
        }
    };
    if document.is_encrypted() && document.decrypt("").is_err() {
        return Err(password_failure());
    }
    let rewritten = rewrite_streams(&mut document);
    let saved;
    let input: &[u8] = if rewritten {
        let mut output = Vec::new();
        if document.save_to(&mut output).is_err() {
            return Err(damaged_failure());
        }
        saved = output;
        &saved
    } else {
        bytes
    };
    drop(document);
    let text = pdf_extract::extract_text_from_mem(input).map_err(|error| {
        if matches!(
            error,
            pdf_extract::OutputError::PdfError(LopdfError::Decryption(_))
                | pdf_extract::OutputError::PdfError(LopdfError::InvalidPassword)
        ) {
            password_failure()
        } else {
            damaged_failure()
        }
    })?;
    Ok(finish(text, character_limit))
}

fn is_password_error(error: &LopdfError) -> bool {
    match error {
        LopdfError::Decryption(decryption) => matches!(
            decryption,
            DecryptionError::IncorrectPassword
                | DecryptionError::Padding
                | DecryptionError::UnsupportedEncryption
                | DecryptionError::UnsupportedVersion
                | DecryptionError::UnsupportedRevision
        ),
        LopdfError::InvalidPassword => true,
        _ => false,
    }
}

fn contains_encrypt_marker(bytes: &[u8]) -> bool {
    bytes
        .windows(b"/Encrypt".len())
        .any(|window| window == b"/Encrypt")
}

fn password_failure() -> Failure {
    Failure::new(
        Reason::Password,
        "the PDF requires a password and cannot be read",
    )
}

fn damaged_failure() -> Failure {
    Failure::new(
        Reason::Damaged,
        "the PDF could not be read (it may be corrupted)",
    )
}

fn rewrite_streams(document: &mut Document) -> bool {
    let mut targets = BTreeSet::new();
    for page_id in document.get_pages().values() {
        for stream_id in document.get_page_contents(*page_id) {
            targets.insert(stream_id);
        }
    }
    for (&object_id, object) in &document.objects {
        if let Object::Stream(stream) = object
            && stream
                .dict
                .get(b"Subtype")
                .ok()
                .and_then(|value| value.as_name().ok())
                == Some(b"Form".as_slice())
        {
            targets.insert(object_id);
        }
    }
    let mut changed_any = false;
    for object_id in targets {
        let encoded = match document.objects.get(&object_id) {
            Some(Object::Stream(stream)) => rewrite_stream(stream),
            _ => None,
        };
        if let Some(encoded) = encoded
            && let Some(Object::Stream(stream)) = document.objects.get_mut(&object_id)
        {
            stream.set_plain_content(encoded);
            changed_any = true;
        }
    }
    changed_any
}

fn rewrite_stream(stream: &Stream) -> Option<Vec<u8>> {
    let has_filter = matches!(stream.filters(), Ok(filters) if !filters.is_empty());
    let decompressed;
    let raw: &[u8] = if has_filter {
        decompressed = stream.decompressed_content().ok()?;
        &decompressed
    } else {
        &stream.content
    };
    if !raw.contains(&b'\'') && !raw.contains(&b'"') {
        return None;
    }
    let content = Content::decode(raw).ok()?;
    rewrite_content(content)?.encode().ok()
}

fn rewrite_content(content: Content) -> Option<Content> {
    let mut operations = Vec::with_capacity(content.operations.len());
    let mut changed = false;
    for operation in content.operations {
        match operation.operator.as_str() {
            "'" if operation.operands.len() == 1 => {
                changed = true;
                operations.push(Operation::new("T*", Vec::new()));
                operations.push(Operation::new("Tj", operation.operands));
            }
            "\"" if operation.operands.len() >= 3 => {
                let mut operands = operation.operands;
                let string = operands.pop()?;
                let character_spacing = operands.pop()?;
                let word_spacing = operands.pop()?;
                changed = true;
                operations.push(Operation::new("Tw", vec![word_spacing]));
                operations.push(Operation::new("Tc", vec![character_spacing]));
                operations.push(Operation::new("T*", Vec::new()));
                operations.push(Operation::new("Tj", vec![string]));
            }
            _ => operations.push(operation),
        }
    }
    changed.then_some(Content { operations })
}
