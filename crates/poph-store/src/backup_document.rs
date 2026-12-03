use std::collections::BTreeMap;
use std::fmt;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::backup::{BACKUP_FORMAT, OrgSnapshot, VERSAO_FORMATO};

#[derive(Debug)]
pub struct BackupDocument {
    pub snapshot: OrgSnapshot,
    pub blobs: BTreeMap<String, Vec<u8>>,
    pub com_conversas: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocumentError {
    Json(String),
    Formato(String),
    Versao { read: u64, entendida: u32 },
}

impl fmt::Display for DocumentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DocumentError::Json(reason) => write!(f, "invalid JSON: {reason}"),
            DocumentError::Formato(reason) => write!(f, "{reason}"),
            DocumentError::Versao { read, entendida } => write!(
                f,
                "unknown format version: {read}; this installation understands {entendida}"
            ),
        }
    }
}

impl std::error::Error for DocumentError {}

pub fn document(
    snapshot: &OrgSnapshot,
    com_conversas: bool,
    exportado_em: i64,
    blobs: &BTreeMap<String, Vec<u8>>,
    secret_names: &dyn Fn(&[u8]) -> Option<Vec<String>>,
) -> Value {
    let mut tables = snapshot.tables.clone();
    mark_secrets(&mut tables, &snapshot.encrypted_secrets, secret_names);
    json!({
        "format": BACKUP_FORMAT,
        "format_version": VERSAO_FORMATO,
        "exported_at": exportado_em,
        "source_org": {
            "id": snapshot.org.get("id").cloned().unwrap_or(Value::Null),
            "slug": snapshot.org.get("slug").cloned().unwrap_or(Value::Null),
            "name": snapshot.org.get("name").cloned().unwrap_or(Value::Null),
        },
        "with_conversations": com_conversas,
        "org": snapshot.org,
        "tables": tables,
        "blobs": blobs
            .iter()
            .map(|(sha, bytes)| json!({"sha256": sha, "content_base64": encode(bytes)}))
            .collect::<Vec<_>>(),
    })
}

pub fn read_document(bytes: &[u8]) -> Result<BackupDocument, DocumentError> {
    let document: Value =
        serde_json::from_slice(bytes).map_err(|error| DocumentError::Json(error.to_string()))?;
    let snapshot = document_snapshot(&document)?;
    let blobs = document_blobs(&document)?;
    let com_conversas = document
        .get("with_conversations")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    Ok(BackupDocument {
        snapshot,
        blobs,
        com_conversas,
    })
}

pub fn document_snapshot(document: &Value) -> Result<OrgSnapshot, DocumentError> {
    let formato = document.get("format").and_then(Value::as_str).unwrap_or("");
    if formato != BACKUP_FORMAT {
        return Err(DocumentError::Formato(format!(
            "this file is not a POP Harness backup (format `{formato}`)"
        )));
    }
    let version = document
        .get("format_version")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    if !(1..=u64::from(VERSAO_FORMATO)).contains(&version) {
        return Err(DocumentError::Versao {
            read: version,
            entendida: VERSAO_FORMATO,
        });
    }
    let org = document
        .get("org")
        .cloned()
        .filter(Value::is_object)
        .ok_or_else(|| DocumentError::Formato("the file does not carry the org row".to_owned()))?;
    let tables = document
        .get("tables")
        .and_then(Value::as_object)
        .ok_or_else(|| {
            DocumentError::Formato("the file does not carry the org tables".to_owned())
        })?;
    let mut snapshot = BTreeMap::new();
    for (name, rows) in tables {
        let rows = rows.as_array().ok_or_else(|| {
            DocumentError::Formato(format!("table `{name}` in the file is not a list"))
        })?;
        snapshot.insert(name.clone(), rows.clone());
    }
    Ok(OrgSnapshot {
        org,
        tables: snapshot,
        encrypted_secrets: BTreeMap::new(),
    })
}

pub fn document_blobs(document: &Value) -> Result<BTreeMap<String, Vec<u8>>, DocumentError> {
    let list = document
        .get("blobs")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            DocumentError::Formato("the file does not carry the blob list".to_owned())
        })?;
    let mut blobs = BTreeMap::new();
    for item in list {
        let sha = item
            .get("sha256")
            .and_then(Value::as_str)
            .ok_or_else(|| DocumentError::Formato("file blob without sha256".to_owned()))?;
        if sha.len() != 64
            || !sha
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return Err(DocumentError::Formato(format!(
                "the sha256 `{sha}` in the file is not valid"
            )));
        }
        let texto = item
            .get("content_base64")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                DocumentError::Formato(format!("blob {sha} in the file has no content"))
            })?;
        let bytes = descodificar(texto).map_err(|error| {
            DocumentError::Formato(format!(
                "the content of blob {sha} in the file does not open: {error}"
            ))
        })?;
        if sha256_hex(&bytes) != sha {
            return Err(DocumentError::Formato(format!(
                "the content of a backup file does not match the recorded sha256 ({sha}); \
                 the file is corrupt or was changed"
            )));
        }
        blobs.insert(sha.to_owned(), bytes);
    }
    Ok(blobs)
}

pub fn mark_secrets(
    tables: &mut BTreeMap<String, Vec<Value>>,
    encrypted: &BTreeMap<String, Vec<u8>>,
    secret_names: &dyn Fn(&[u8]) -> Option<Vec<String>>,
) {
    let Some(rows) = tables.get_mut("integrations") else {
        return;
    };
    for row in rows {
        let Some(id) = row.get("id").and_then(Value::as_str).map(str::to_owned) else {
            continue;
        };
        let campos = encrypted
            .get(&id)
            .and_then(|blob| secret_names(blob))
            .map(|names| names.into_iter().map(Value::String).collect::<Vec<_>>());
        if let Some(object) = row.as_object_mut() {
            object.insert(
                "secret_fields".to_owned(),
                campos.map(Value::Array).unwrap_or(Value::Null),
            );
        }
    }
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn encode(bytes: &[u8]) -> String {
    const ALFABETO: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut saida = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for block in bytes.chunks(3) {
        let b0 = u32::from(block[0]);
        let b1 = block.get(1).map_or(0, |b| u32::from(*b));
        let b2 = block.get(2).map_or(0, |b| u32::from(*b));
        let numero = (b0 << 16) | (b1 << 8) | b2;
        saida.push(char::from(ALFABETO[((numero >> 18) & 63) as usize]));
        saida.push(char::from(ALFABETO[((numero >> 12) & 63) as usize]));
        if block.len() > 1 {
            saida.push(char::from(ALFABETO[((numero >> 6) & 63) as usize]));
        } else {
            saida.push('=');
        }
        if block.len() > 2 {
            saida.push(char::from(ALFABETO[(numero & 63) as usize]));
        } else {
            saida.push('=');
        }
    }
    saida
}

pub fn descodificar(texto: &str) -> Result<Vec<u8>, String> {
    let clean = texto.trim().as_bytes();
    if !clean.len().is_multiple_of(4) {
        return Err("invalid base64 length".to_owned());
    }
    let blocks = clean.len() / 4;
    let mut saida = Vec::with_capacity(blocks * 3);
    for (index, block) in clean.chunks(4).enumerate() {
        let last = index + 1 == blocks;
        let mut values = [0u8; 4];
        let mut preenchimento = 0usize;
        for (position, byte) in block.iter().enumerate() {
            if *byte == b'=' {
                if !last || position < 2 {
                    return Err("base64 padding outside the end".to_owned());
                }
                preenchimento += 1;
                continue;
            }
            if preenchimento > 0 {
                return Err("base64 with a character after the padding".to_owned());
            }
            values[position] = base64_value(*byte)?;
        }
        let numero = (u32::from(values[0]) << 18)
            | (u32::from(values[1]) << 12)
            | (u32::from(values[2]) << 6)
            | u32::from(values[3]);
        saida.push((numero >> 16) as u8);
        if preenchimento < 2 {
            saida.push((numero >> 8) as u8);
        }
        if preenchimento < 1 {
            saida.push(numero as u8);
        }
    }
    Ok(saida)
}

fn base64_value(byte: u8) -> Result<u8, String> {
    Ok(match byte {
        b'A'..=b'Z' => byte - b'A',
        b'a'..=b'z' => byte - b'a' + 26,
        b'0'..=b'9' => byte - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => return Err("invalid character in base64".to_owned()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_snapshot() -> OrgSnapshot {
        let mut tables: BTreeMap<String, Vec<Value>> = BTreeMap::new();
        tables.insert(
            "agents".to_owned(),
            vec![json!({"id": "0192f4b0-0000-7000-8000-000000000001", "slug": "bia"})],
        );
        tables.insert(
            "integrations".to_owned(),
            vec![json!({"id": "integ-1", "has_secret": true})],
        );
        OrgSnapshot {
            org: json!({
                "id": "0192f4b0-0000-7000-8000-0000000000aa",
                "slug": "test-org",
                "name": "Test org",
            }),
            tables,
            encrypted_secrets: BTreeMap::from([("integ-1".to_owned(), b"cifrado".to_vec())]),
        }
    }

    #[test]
    fn document_carries_format_version_org_and_secret_names() {
        let snapshot = test_snapshot();
        let blobs = BTreeMap::from([("a".repeat(64), b"content".to_vec())]);
        let names = |_blob: &[u8]| Some(vec!["token".to_owned()]);
        let doc = document(&snapshot, true, 1_700_000_000_000, &blobs, &names);
        assert_eq!(doc["format"], BACKUP_FORMAT);
        assert_eq!(doc["format_version"], VERSAO_FORMATO);
        assert_eq!(doc["source_org"]["slug"], "test-org");
        assert_eq!(doc["with_conversations"], true);
        assert_eq!(
            doc["tables"]["integrations"][0]["secret_fields"],
            json!(["token"])
        );
        assert!(!doc.to_string().contains("cifrado"));
    }

    #[test]
    fn read_document_rejects_json_version_and_tampered_content() {
        let error = read_document(b"not json").expect_err("invalid json");
        assert!(matches!(error, DocumentError::Json(_)), "{error}");

        let doc = json!({"format": "other-thing", "format_version": 1});
        let error = read_document(doc.to_string().as_bytes()).expect_err("format");
        assert!(matches!(error, DocumentError::Formato(_)), "{error}");

        let doc = json!({"format": BACKUP_FORMAT, "format_version": 99, "org": {}});
        let error = read_document(doc.to_string().as_bytes()).expect_err("version");
        assert!(error.to_string().contains("format version"), "{error}");

        let doc = json!({
            "format": BACKUP_FORMAT,
            "format_version": VERSAO_FORMATO,
            "org": {"id": "0192f4b0-0000-7000-8000-0000000000aa"},
            "tables": {},
            "blobs": [{"sha256": "0".repeat(64), "content_base64": encode(b"content")}],
        });
        let error = read_document(doc.to_string().as_bytes()).expect_err("blob adulterado");
        assert!(error.to_string().contains("does not match"), "{error}");
    }

    #[test]
    fn document_round_trip() {
        let snapshot = test_snapshot();
        let blobs = BTreeMap::from([
            (
                "a".repeat(64),
                "content with accents: action".as_bytes().to_vec(),
            ),
            ("b".repeat(64), Vec::new()),
        ]);
        let names = |_blob: &[u8]| None;
        let real_blobs = blobs
            .values()
            .map(|bytes| (sha256_hex(bytes), bytes.clone()))
            .collect::<BTreeMap<_, _>>();
        let doc = document(&snapshot, false, 1_700_000_000_000, &real_blobs, &names);
        let read = read_document(doc.to_string().as_bytes()).expect("read what was just assembled");
        assert_eq!(read.blobs, real_blobs);
        assert!(!read.com_conversas);
        assert_eq!(read.snapshot.tables["agents"], snapshot.tables["agents"]);
        let integration = &read.snapshot.tables["integrations"][0];
        assert_eq!(integration["has_secret"], true);
        assert!(integration["secret_fields"].is_null());
        assert!(read.snapshot.encrypted_secrets.is_empty());
    }

    #[test]
    fn base64_round_trip() {
        let cases: &[&[u8]] = &[
            b"",
            b"f",
            b"fo",
            b"foo",
            b"longer content, with accents: action",
        ];
        for case in cases {
            let texto = encode(case);
            let returned = descodificar(&texto).expect("decodes");
            assert_eq!(&returned, case, "base64 of {:?}", case);
        }
    }

    #[test]
    fn base64_rejects_invalid_input() {
        for texto in ["Zm9vYg", "Zm9v-YI==", "Zg==Zg==", "Zm9=v"] {
            assert!(descodificar(texto).is_err(), "{texto} should be refused");
        }
    }
}
