use poph_files::agent_avatar::{AvatarImageError, SanitizedAvatar, validate_and_sanitize};
use poph_files::blob::sha256_hex;

const PNG_CLEAN: &[u8] = include_bytes!("fixtures/avatar-clean.png");
const PNG_WIDE: &[u8] = include_bytes!("fixtures/avatar-wide.png");
const JPEG_CLEAN: &[u8] = include_bytes!("fixtures/avatar-clean.jpg");
const WEBP_CLEAN: &[u8] = include_bytes!("fixtures/avatar-clean.webp");
const WEBP_LOSSY: &[u8] = include_bytes!("fixtures/avatar-lossy.webp");
const SECRET: &[u8] = b"AAVA03SECRET";
const MAX_BYTES: usize = 2_097_152;
const MAX_DIM: u32 = 2048;

fn accepted(bytes: &[u8]) -> SanitizedAvatar {
    validate_and_sanitize(bytes, MAX_BYTES, MAX_DIM).expect("image accepted")
}

fn assert_stable(avatar: &SanitizedAvatar) {
    let again = accepted(&avatar.bytes);
    assert_eq!(again.bytes, avatar.bytes);
    assert_eq!(again.sha256, avatar.sha256);
    assert_eq!(again.version, avatar.version);
    assert_eq!(again.mime, avatar.mime);
    assert_eq!((again.width, again.height), (avatar.width, avatar.height));
}

fn contains(bytes: &[u8], needle: &[u8]) -> bool {
    bytes.windows(needle.len()).any(|window| window == needle)
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
    }
    !crc
}

fn png_chunk(chunk_type: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut chunk = Vec::with_capacity(payload.len() + 12);
    chunk.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    chunk.extend_from_slice(chunk_type);
    chunk.extend_from_slice(payload);
    let mut crc_data = Vec::with_capacity(payload.len() + 4);
    crc_data.extend_from_slice(chunk_type);
    crc_data.extend_from_slice(payload);
    chunk.extend_from_slice(&crc32(&crc_data).to_be_bytes());
    chunk
}

fn png_chunk_types(bytes: &[u8]) -> Vec<[u8; 4]> {
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    let mut types = Vec::new();
    let mut pos = 8usize;
    while pos < bytes.len() {
        let length =
            u32::from_be_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]])
                as usize;
        types.push([
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]);
        pos += 12 + length;
    }
    assert_eq!(pos, bytes.len());
    types
}

fn png_with_metadata() -> Vec<u8> {
    let text = [SECRET, b"-TEXT"].concat();
    let extras = [
        png_chunk(
            b"tEXt",
            &[b"Comment\x00".as_slice(), text.as_slice()].concat(),
        ),
        png_chunk(
            b"zTXt",
            &[b"Comment\x00\x00".as_slice(), text.as_slice()].concat(),
        ),
        png_chunk(
            b"iTXt",
            &[b"Comment\x00\x00\x00\x00\x00".as_slice(), text.as_slice()].concat(),
        ),
        png_chunk(b"eXIf", &[b"II*\x00".as_slice(), SECRET, b"-EXIF"].concat()),
    ]
    .concat();
    let mut bytes = Vec::with_capacity(PNG_CLEAN.len() + extras.len());
    bytes.extend_from_slice(&PNG_CLEAN[..PNG_CLEAN.len() - 12]);
    bytes.extend_from_slice(&extras);
    bytes.extend_from_slice(&PNG_CLEAN[PNG_CLEAN.len() - 12..]);
    bytes
}

fn png_with_zero_width() -> Vec<u8> {
    let mut bytes = PNG_CLEAN.to_vec();
    bytes[16..20].copy_from_slice(&0u32.to_be_bytes());
    let mut crc_data = Vec::with_capacity(17);
    crc_data.extend_from_slice(b"IHDR");
    crc_data.extend_from_slice(&bytes[16..29]);
    let crc = crc32(&crc_data);
    bytes[29..33].copy_from_slice(&crc.to_be_bytes());
    bytes
}

fn jpeg_segment(marker: u8, payload: &[u8]) -> Vec<u8> {
    let mut segment = vec![0xFF, marker];
    segment.extend_from_slice(&((payload.len() + 2) as u16).to_be_bytes());
    segment.extend_from_slice(payload);
    segment
}

fn jpeg_with_metadata() -> Vec<u8> {
    let extras = [
        jpeg_segment(
            0xE1,
            &[b"Exif\x00\x00".as_slice(), SECRET, b"-GPS"].concat(),
        ),
        jpeg_segment(
            0xE1,
            &[
                b"http://ns.adobe.com/xap/1.0/\x00".as_slice(),
                SECRET,
                b"-XMP",
            ]
            .concat(),
        ),
        jpeg_segment(
            0xED,
            &[b"Photoshop 3.0\x00".as_slice(), SECRET, b"-APP13"].concat(),
        ),
        jpeg_segment(0xFE, &[SECRET, b"-COMMENT"].concat()),
    ]
    .concat();
    let mut bytes = Vec::with_capacity(JPEG_CLEAN.len() + extras.len());
    bytes.extend_from_slice(&JPEG_CLEAN[..2]);
    bytes.extend_from_slice(&extras);
    bytes.extend_from_slice(&JPEG_CLEAN[2..]);
    bytes
}

fn webp_chunk(chunk_type: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut chunk = Vec::with_capacity(payload.len() + 9);
    chunk.extend_from_slice(chunk_type);
    chunk.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    chunk.extend_from_slice(payload);
    if payload.len() % 2 == 1 {
        chunk.push(0);
    }
    chunk
}

fn webp_chunks(bytes: &[u8]) -> Vec<([u8; 4], Vec<u8>)> {
    assert_eq!(&bytes[..4], b"RIFF");
    assert_eq!(&bytes[8..12], b"WEBP");
    let mut chunks = Vec::new();
    let mut pos = 12usize;
    while pos < bytes.len() {
        let chunk_type = [bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]];
        let size = u32::from_le_bytes([
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]) as usize;
        chunks.push((chunk_type, bytes[pos + 8..pos + 8 + size].to_vec()));
        pos += 8 + size + (size & 1);
    }
    assert_eq!(pos, bytes.len());
    chunks
}

fn webp_riff(chunks: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(chunks.len() + 12);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&((chunks.len() + 4) as u32).to_le_bytes());
    bytes.extend_from_slice(b"WEBP");
    bytes.extend_from_slice(chunks);
    bytes
}

fn webp_with_metadata() -> Vec<u8> {
    let clean = webp_chunks(WEBP_CLEAN);
    assert_eq!(clean.len(), 1);
    assert_eq!(clean[0].0, *b"VP8L");
    let mut vp8x = vec![0x2C, 0, 0, 0];
    vp8x.extend_from_slice(&5u32.to_le_bytes()[..3]);
    vp8x.extend_from_slice(&3u32.to_le_bytes()[..3]);
    let chunks = [
        webp_chunk(b"VP8X", &vp8x),
        webp_chunk(b"ICCP", b"fake-icc-profile"),
        webp_chunk(b"VP8L", &clean[0].1),
        webp_chunk(b"EXIF", &[b"II*\x00".as_slice(), SECRET, b"-EXIF"].concat()),
        webp_chunk(
            b"XMP ",
            &[b"<x:xmpmeta>".as_slice(), SECRET, b"</x:xmpmeta>"].concat(),
        ),
    ]
    .concat();
    webp_riff(&chunks)
}

#[test]
fn clean_png_jpeg_and_webp_pass_with_verified_hash_and_version() {
    let png = accepted(PNG_CLEAN);
    assert_eq!(png.mime, "image/png");
    assert_eq!((png.width, png.height), (3, 2));
    assert_eq!(png.bytes, PNG_CLEAN);
    assert_eq!(png.sha256.len(), 64);
    assert_eq!(png.sha256, sha256_hex(&png.bytes));
    assert_eq!(png.version, png.sha256[..16]);
    assert_eq!(png.version.len(), 16);
    assert_stable(&png);

    let jpeg = accepted(JPEG_CLEAN);
    assert_eq!(jpeg.mime, "image/jpeg");
    assert_eq!((jpeg.width, jpeg.height), (5, 4));
    assert_eq!(jpeg.bytes, JPEG_CLEAN);
    assert_eq!(jpeg.sha256, sha256_hex(&jpeg.bytes));
    assert_stable(&jpeg);

    let webp = accepted(WEBP_CLEAN);
    assert_eq!(webp.mime, "image/webp");
    assert_eq!((webp.width, webp.height), (6, 4));
    assert_eq!(webp.bytes, WEBP_CLEAN);
    assert_stable(&webp);

    let lossy = accepted(WEBP_LOSSY);
    assert_eq!(lossy.mime, "image/webp");
    assert_eq!((lossy.width, lossy.height), (7, 5));
    assert_eq!(lossy.bytes, WEBP_LOSSY);
    assert_stable(&lossy);
}

#[test]
fn jpeg_metadata_segments_are_stripped_and_scan_data_is_preserved() {
    let dirty = jpeg_with_metadata();
    assert!(contains(&dirty, SECRET));
    let cleaned = accepted(&dirty);
    assert_eq!((cleaned.width, cleaned.height), (5, 4));
    assert_eq!(cleaned.bytes, JPEG_CLEAN);
    assert!(!contains(&cleaned.bytes, SECRET));
    assert!(cleaned.bytes.starts_with(&[0xFF, 0xD8]));
    assert!(cleaned.bytes.ends_with(&[0xFF, 0xD9]));
    assert!(contains(&cleaned.bytes, b"JFIF\x00"));
    assert_stable(&cleaned);
}

#[test]
fn png_text_and_exif_chunks_are_stripped_and_image_chunks_are_preserved() {
    let dirty = png_with_metadata();
    assert!(contains(&dirty, SECRET));
    let cleaned = accepted(&dirty);
    assert_eq!((cleaned.width, cleaned.height), (3, 2));
    assert_eq!(cleaned.bytes, PNG_CLEAN);
    assert!(!contains(&cleaned.bytes, SECRET));
    let types = png_chunk_types(&cleaned.bytes);
    assert_eq!(types, png_chunk_types(PNG_CLEAN));
    for stripped in [*b"tEXt", *b"zTXt", *b"iTXt", *b"eXIf"] {
        assert!(!types.contains(&stripped), "{stripped:?}");
    }
    assert_stable(&cleaned);
}

#[test]
fn webp_exif_and_xmp_chunks_are_stripped_flags_fixed_and_icc_kept() {
    let dirty = webp_with_metadata();
    assert!(contains(&dirty, SECRET));
    let cleaned = accepted(&dirty);
    assert_eq!((cleaned.width, cleaned.height), (6, 4));
    assert!(!contains(&cleaned.bytes, SECRET));
    let chunks = webp_chunks(&cleaned.bytes);
    let types: Vec<[u8; 4]> = chunks.iter().map(|(chunk_type, _)| *chunk_type).collect();
    assert_eq!(types, [*b"VP8X", *b"ICCP", *b"VP8L"]);
    assert_eq!(chunks[0].1[0], 0x20);
    assert_eq!(chunks[1].1, b"fake-icc-profile");
    assert_eq!(chunks[2].1, webp_chunks(WEBP_CLEAN)[0].1);
    let riff_size = u32::from_le_bytes([
        cleaned.bytes[4],
        cleaned.bytes[5],
        cleaned.bytes[6],
        cleaned.bytes[7],
    ]) as usize;
    assert_eq!(riff_size + 8, cleaned.bytes.len());
    let mut expected_vp8x = vec![0x20, 0, 0, 0];
    expected_vp8x.extend_from_slice(&5u32.to_le_bytes()[..3]);
    expected_vp8x.extend_from_slice(&3u32.to_le_bytes()[..3]);
    let expected = webp_riff(
        &[
            webp_chunk(b"VP8X", &expected_vp8x),
            webp_chunk(b"ICCP", b"fake-icc-profile"),
            webp_chunk(b"VP8L", &webp_chunks(WEBP_CLEAN)[0].1),
        ]
        .concat(),
    );
    assert_eq!(cleaned.bytes, expected);
    assert_stable(&cleaned);
}

#[test]
fn svg_html_gif_pdf_executable_and_text_bytes_are_refused() {
    let cases: [&[u8]; 8] = [
        b"<?xml version=\"1.0\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\"><script>alert(1)</script></svg>",
        b"<!DOCTYPE html><html><body><script>alert(1)</script></body></html>",
        b"GIF89a\x01\x00\x01\x00\x00\x00\x00;",
        b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n",
        b"\x7fELF\x02\x01\x01\x00",
        b"MZ\x90\x00\x03\x00\x00\x00",
        b"just some text, not an image",
        b"\x00\x01\x02\x03\x04\x05\x06\x07",
    ];
    for bytes in cases {
        assert_eq!(
            validate_and_sanitize(bytes, MAX_BYTES, MAX_DIM),
            Err(AvatarImageError::UnsupportedType),
            "{bytes:?}"
        );
    }
}

#[test]
fn empty_and_oversized_inputs_are_refused_with_the_limit() {
    assert_eq!(
        validate_and_sanitize(b"", MAX_BYTES, MAX_DIM),
        Err(AvatarImageError::Empty)
    );
    let exact = PNG_CLEAN.len();
    assert!(validate_and_sanitize(PNG_CLEAN, exact, MAX_DIM).is_ok());
    assert_eq!(
        validate_and_sanitize(PNG_CLEAN, exact - 1, MAX_DIM),
        Err(AvatarImageError::TooLarge {
            limit_bytes: exact - 1
        })
    );
    assert_eq!(
        validate_and_sanitize(JPEG_CLEAN, 16, MAX_DIM),
        Err(AvatarImageError::TooLarge { limit_bytes: 16 })
    );
}

#[test]
fn truncated_and_reordered_images_are_refused() {
    let png_cut = &PNG_CLEAN[..PNG_CLEAN.len() - 1];
    let jpeg_cut = &JPEG_CLEAN[..JPEG_CLEAN.len() - 2];
    let jpeg_half = &JPEG_CLEAN[..JPEG_CLEAN.len() / 2];
    let webp_cut = &WEBP_CLEAN[..WEBP_CLEAN.len() - 3];
    for bytes in [png_cut, jpeg_cut, jpeg_half, webp_cut] {
        assert_eq!(
            validate_and_sanitize(bytes, MAX_BYTES, MAX_DIM),
            Err(AvatarImageError::Truncated)
        );
    }
    let mut riff_inflated = WEBP_CLEAN.to_vec();
    let size = u32::from_le_bytes([
        riff_inflated[4],
        riff_inflated[5],
        riff_inflated[6],
        riff_inflated[7],
    ]) + 1;
    riff_inflated[4..8].copy_from_slice(&size.to_le_bytes());
    assert_eq!(
        validate_and_sanitize(&riff_inflated, MAX_BYTES, MAX_DIM),
        Err(AvatarImageError::Truncated)
    );
    let mut reordered = Vec::with_capacity(PNG_CLEAN.len() + 12);
    reordered.extend_from_slice(&PNG_CLEAN[..8]);
    reordered.extend_from_slice(&png_chunk(b"tEXt", b"Comment\x00moved"));
    reordered.extend_from_slice(&PNG_CLEAN[8..]);
    assert_eq!(
        validate_and_sanitize(&reordered, MAX_BYTES, MAX_DIM),
        Err(AvatarImageError::Truncated)
    );
}

#[test]
fn trailing_data_after_image_end_markers_is_refused() {
    let png_appended = [PNG_CLEAN, b"<script>alert(1)</script>"].concat();
    let png_double_iend = [PNG_CLEAN, &PNG_CLEAN[PNG_CLEAN.len() - 12..]].concat();
    let jpeg_appended = [JPEG_CLEAN, b"trailing"].concat();
    let jpeg_double_eoi = [JPEG_CLEAN, b"\xFF\xD9"].concat();
    let webp_appended = [WEBP_CLEAN, b"x"].concat();
    for bytes in [
        png_appended,
        png_double_iend,
        jpeg_appended,
        jpeg_double_eoi,
        webp_appended,
    ] {
        assert_eq!(
            validate_and_sanitize(&bytes, MAX_BYTES, MAX_DIM),
            Err(AvatarImageError::Truncated)
        );
    }
}

#[test]
fn dimension_limits_are_enforced_on_both_axes() {
    assert_eq!(
        validate_and_sanitize(PNG_WIDE, MAX_BYTES, 2048),
        Err(AvatarImageError::DimensionsTooLarge {
            width: 2049,
            height: 2,
            limit: 2048
        })
    );
    let wide = validate_and_sanitize(PNG_WIDE, MAX_BYTES, 4096).expect("wide accepted");
    assert_eq!((wide.width, wide.height), (2049, 2));
    assert_eq!(
        validate_and_sanitize(PNG_CLEAN, MAX_BYTES, 2),
        Err(AvatarImageError::DimensionsTooLarge {
            width: 3,
            height: 2,
            limit: 2
        })
    );
    assert_eq!(
        validate_and_sanitize(&png_with_zero_width(), MAX_BYTES, MAX_DIM),
        Err(AvatarImageError::InvalidDimensions)
    );
}
