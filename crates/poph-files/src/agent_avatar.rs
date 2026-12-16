use thiserror::Error;

use crate::blob::sha256_hex;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SanitizedAvatar {
    pub bytes: Vec<u8>,
    pub mime: &'static str,
    pub width: u32,
    pub height: u32,
    pub sha256: String,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum AvatarImageError {
    #[error("the image is empty")]
    Empty,
    #[error("the image exceeds the limit of {limit_bytes} bytes")]
    TooLarge { limit_bytes: usize },
    #[error("the content is not a PNG, JPEG or WebP image")]
    UnsupportedType,
    #[error("the image is truncated or malformed")]
    Truncated,
    #[error("the image dimensions could not be read")]
    InvalidDimensions,
    #[error("the image is {width}x{height} and the limit is {limit}x{limit}")]
    DimensionsTooLarge { width: u32, height: u32, limit: u32 },
}

pub fn validate_and_sanitize(
    bytes: &[u8],
    max_bytes: usize,
    max_dim: u32,
) -> Result<SanitizedAvatar, AvatarImageError> {
    if bytes.is_empty() {
        return Err(AvatarImageError::Empty);
    }
    if bytes.len() > max_bytes {
        return Err(AvatarImageError::TooLarge {
            limit_bytes: max_bytes,
        });
    }
    let mime = match infer::get(bytes).map(|kind| kind.mime_type()) {
        Some("image/png") => "image/png",
        Some("image/jpeg") => "image/jpeg",
        Some("image/webp") => "image/webp",
        _ => return Err(AvatarImageError::UnsupportedType),
    };
    let (width, height) = image_size(mime, bytes)?;
    if width > max_dim || height > max_dim {
        return Err(AvatarImageError::DimensionsTooLarge {
            width,
            height,
            limit: max_dim,
        });
    }
    let sanitized = match mime {
        "image/png" => sanitize_png(bytes)?,
        "image/jpeg" => sanitize_jpeg(bytes)?,
        _ => sanitize_webp(bytes)?,
    };
    let (checked_width, checked_height) = image_size(mime, &sanitized)?;
    if (checked_width, checked_height) != (width, height) {
        return Err(AvatarImageError::InvalidDimensions);
    }
    let sha256 = sha256_hex(&sanitized);
    let version = sha256[..16].to_owned();
    Ok(SanitizedAvatar {
        bytes: sanitized,
        mime,
        width,
        height,
        sha256,
        version,
    })
}

fn image_size(mime: &str, bytes: &[u8]) -> Result<(u32, u32), AvatarImageError> {
    if !complete(mime, bytes) {
        return Err(AvatarImageError::Truncated);
    }
    let size = imagesize::blob_size(bytes).map_err(|_| AvatarImageError::InvalidDimensions)?;
    let width = u32::try_from(size.width).map_err(|_| AvatarImageError::InvalidDimensions)?;
    let height = u32::try_from(size.height).map_err(|_| AvatarImageError::InvalidDimensions)?;
    if width == 0 || height == 0 {
        return Err(AvatarImageError::InvalidDimensions);
    }
    Ok((width, height))
}

fn complete(mime: &str, bytes: &[u8]) -> bool {
    match mime {
        "image/png" => bytes.len() >= 45 && &bytes[12..16] == b"IHDR" && bytes.ends_with(&PNG_END),
        "image/jpeg" => bytes.len() >= 4 && bytes.ends_with(&[0xFF, 0xD9]),
        "image/webp" => {
            bytes.len() >= 20
                && &bytes[8..12] == b"WEBP"
                && le32(&bytes[4..8]) as usize + 8 == bytes.len()
        }
        _ => false,
    }
}

const PNG_END: [u8; 12] = [0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xAE, 0x42, 0x60, 0x82];

fn be16(bytes: &[u8]) -> u16 {
    u16::from_be_bytes([bytes[0], bytes[1]])
}

fn be32(bytes: &[u8]) -> u32 {
    u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

fn le32(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

fn sanitize_png(bytes: &[u8]) -> Result<Vec<u8>, AvatarImageError> {
    if bytes.len() < 8 || bytes[..8] != PNG_SIGNATURE {
        return Err(AvatarImageError::Truncated);
    }
    let mut sanitized = Vec::with_capacity(bytes.len());
    sanitized.extend_from_slice(&PNG_SIGNATURE);
    let mut pos = 8usize;
    let mut first = true;
    let mut seen_iend = false;
    while pos < bytes.len() {
        if seen_iend {
            return Err(AvatarImageError::Truncated);
        }
        if pos + 8 > bytes.len() {
            return Err(AvatarImageError::Truncated);
        }
        let length = be32(&bytes[pos..pos + 4]) as usize;
        let chunk_type: [u8; 4] = [
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ];
        let end = pos
            .checked_add(8)
            .and_then(|index| index.checked_add(length))
            .and_then(|index| index.checked_add(4))
            .ok_or(AvatarImageError::Truncated)?;
        if end > bytes.len() {
            return Err(AvatarImageError::Truncated);
        }
        if first && chunk_type != *b"IHDR" {
            return Err(AvatarImageError::Truncated);
        }
        first = false;
        let stripped = chunk_type == *b"eXIf"
            || chunk_type == *b"tEXt"
            || chunk_type == *b"zTXt"
            || chunk_type == *b"iTXt";
        if !stripped {
            sanitized.extend_from_slice(&bytes[pos..end]);
        }
        pos = end;
        if chunk_type == *b"IEND" {
            seen_iend = true;
        }
    }
    if first || !seen_iend {
        return Err(AvatarImageError::Truncated);
    }
    Ok(sanitized)
}

const SOS_MARKER: u8 = 0xD_A;

fn sanitize_jpeg(bytes: &[u8]) -> Result<Vec<u8>, AvatarImageError> {
    if bytes.len() < 4 || !bytes.starts_with(&[0xFF, 0xD8]) {
        return Err(AvatarImageError::Truncated);
    }
    let mut sanitized = Vec::with_capacity(bytes.len());
    sanitized.extend_from_slice(&bytes[..2]);
    let mut pos = 2usize;
    loop {
        if pos + 1 >= bytes.len() || bytes[pos] != 0xFF {
            return Err(AvatarImageError::Truncated);
        }
        let mut marker_at = pos + 1;
        while marker_at < bytes.len() && bytes[marker_at] == 0xFF {
            marker_at += 1;
        }
        if marker_at >= bytes.len() {
            return Err(AvatarImageError::Truncated);
        }
        let marker = bytes[marker_at];
        if marker == 0x00 {
            return Err(AvatarImageError::Truncated);
        }
        let segment_start = pos;
        pos = marker_at + 1;
        match marker {
            0xD9 => {
                sanitized.extend_from_slice(&bytes[segment_start..pos]);
                if pos != bytes.len() {
                    return Err(AvatarImageError::Truncated);
                }
                return Ok(sanitized);
            }
            0xD8 | 0x01 | 0xD0..=0xD7 => {
                sanitized.extend_from_slice(&bytes[segment_start..pos]);
            }
            _ => {
                if pos + 2 > bytes.len() {
                    return Err(AvatarImageError::Truncated);
                }
                let length = be16(&bytes[pos..pos + 2]) as usize;
                if length < 2 {
                    return Err(AvatarImageError::Truncated);
                }
                let end = pos.checked_add(length).ok_or(AvatarImageError::Truncated)?;
                if end > bytes.len() {
                    return Err(AvatarImageError::Truncated);
                }
                if !matches!(marker, 0xE1 | 0xED | 0xFE) {
                    sanitized.extend_from_slice(&bytes[segment_start..end]);
                }
                pos = end;
                if marker == SOS_MARKER {
                    pos = copy_scan_data(bytes, &mut sanitized, pos)?;
                }
            }
        }
    }
}

fn copy_scan_data(
    bytes: &[u8],
    sanitized: &mut Vec<u8>,
    mut pos: usize,
) -> Result<usize, AvatarImageError> {
    loop {
        if pos >= bytes.len() {
            return Err(AvatarImageError::Truncated);
        }
        if bytes[pos] != 0xFF {
            sanitized.push(bytes[pos]);
            pos += 1;
            continue;
        }
        if pos + 1 >= bytes.len() {
            return Err(AvatarImageError::Truncated);
        }
        match bytes[pos + 1] {
            0x00 | 0xD0..=0xD7 => {
                sanitized.extend_from_slice(&bytes[pos..pos + 2]);
                pos += 2;
            }
            0xFF => {
                sanitized.push(0xFF);
                pos += 1;
            }
            _ => return Ok(pos),
        }
    }
}

const WEBP_EXIF_FLAG: u8 = 0x08;
const WEBP_XMP_FLAG: u8 = 0x04;

fn sanitize_webp(bytes: &[u8]) -> Result<Vec<u8>, AvatarImageError> {
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
        return Err(AvatarImageError::Truncated);
    }
    if le32(&bytes[4..8]) as usize + 8 != bytes.len() {
        return Err(AvatarImageError::Truncated);
    }
    let mut sanitized = Vec::with_capacity(bytes.len());
    sanitized.extend_from_slice(&bytes[..12]);
    let mut pos = 12usize;
    let mut flags_at: Option<usize> = None;
    while pos < bytes.len() {
        if pos + 8 > bytes.len() {
            return Err(AvatarImageError::Truncated);
        }
        let chunk_type: [u8; 4] = [bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]];
        let size = le32(&bytes[pos + 4..pos + 8]) as usize;
        let data_end = pos
            .checked_add(8)
            .and_then(|index| index.checked_add(size))
            .ok_or(AvatarImageError::Truncated)?;
        let end = data_end
            .checked_add(size & 1)
            .ok_or(AvatarImageError::Truncated)?;
        if end > bytes.len() {
            return Err(AvatarImageError::Truncated);
        }
        let stripped = chunk_type == *b"EXIF" || chunk_type == *b"XMP ";
        if !stripped {
            if chunk_type == *b"VP8X" && flags_at.is_none() {
                if size < 1 {
                    return Err(AvatarImageError::Truncated);
                }
                flags_at = Some(sanitized.len() + 8);
            }
            sanitized.extend_from_slice(&bytes[pos..end]);
        }
        pos = end;
    }
    if let Some(at) = flags_at {
        sanitized[at] &= !(WEBP_EXIF_FLAG | WEBP_XMP_FLAG);
    }
    let riff_size = u32::try_from(sanitized.len() - 8).map_err(|_| AvatarImageError::Truncated)?;
    sanitized[4..8].copy_from_slice(&riff_size.to_le_bytes());
    Ok(sanitized)
}
