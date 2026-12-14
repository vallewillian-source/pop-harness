use std::fmt;
use std::net::IpAddr;
use std::time::Duration;

use reqwest::Url;
use thiserror::Error;

pub const MAX_AVATAR_BYTES: u64 = 256 * 1024;

pub const MAX_AVATAR_DIMENSION: u32 = 1024;

pub const AVATAR_DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(10);

const PNG_END: &[u8] = &[
    0x00, 0x00, 0x00, 0x00, b'I', b'E', b'N', b'D', 0xAE, 0x42, 0x60, 0x82,
];

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum AvatarError {
    #[error("avatar_invalid_url")]
    InvalidUrl,

    #[error("avatar_userinfo_not_allowed")]
    UserInfo,

    #[error("avatar_explicit_port_not_allowed")]
    ExplicitPort,

    #[error("avatar_host_not_allowed")]
    HostNotAllowed,

    #[error("avatar_scheme_not_allowed")]
    SchemeNotAllowed,

    #[error("avatar_https_required")]
    HttpsRequired,

    #[error("avatar_http_status_{0}")]
    Status(u16),

    #[error("avatar_expired")]
    Expired,

    #[error("avatar_size_limit_exceeded")]
    TooLarge,

    #[error("avatar_timeout")]
    Timeout,

    #[error("avatar_network_failure")]
    Network,

    #[error("avatar_client_build_failed")]
    Client,

    #[error("avatar_empty")]
    Empty,

    #[error("avatar_unsupported_type")]
    UnsupportedType,

    #[error("avatar_invalid_image")]
    InvalidImage,

    #[error("avatar_dimensions_too_large")]
    DimensionsTooLarge,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CdnPolicy {
    pub hosts: Vec<String>,
    pub require_https: bool,
}

impl Default for CdnPolicy {
    fn default() -> Self {
        Self {
            hosts: vec!["pps.whatsapp.net".to_owned()],
            require_https: true,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct ValidatedImage {
    pub bytes: Vec<u8>,
    pub mime: String,
    pub width: u32,
    pub height: u32,
    pub sha256: String,
}

impl fmt::Debug for ValidatedImage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ValidatedImage")
            .field("mime", &self.mime)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("sha256", &self.sha256)
            .field("len", &self.bytes.len())
            .finish()
    }
}

pub async fn download(url: &str, policy: &CdnPolicy) -> Result<ValidatedImage, AvatarError> {
    let target = checked_url(url, policy)?;
    let client = cdn_client()?;
    fetch(&client, target).await
}

#[doc(hidden)]
pub async fn download_with_base(
    url: &str,
    policy: &CdnPolicy,
    base: &str,
) -> Result<ValidatedImage, AvatarError> {
    let target = checked_url(url, policy)?;
    let rewritten = rewrite_to_base(target, base)?;
    let client = cdn_client()?;
    fetch(&client, rewritten).await
}

fn cdn_client() -> Result<reqwest::Client, AvatarError> {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .no_proxy()
        .timeout(AVATAR_DOWNLOAD_TIMEOUT)
        .build()
        .map_err(|_| AvatarError::Client)
}

fn checked_url(url: &str, policy: &CdnPolicy) -> Result<Url, AvatarError> {
    let parsed = Url::parse(url).map_err(|_| AvatarError::InvalidUrl)?;
    match parsed.scheme() {
        "https" => {}
        "http" if !policy.require_https => {}
        "http" => return Err(AvatarError::HttpsRequired),
        _ => return Err(AvatarError::SchemeNotAllowed),
    }
    let authority = raw_authority(url)?;
    if authority.contains('@') || !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(AvatarError::UserInfo);
    }
    let host = parsed
        .host_str()
        .filter(|host| !host.is_empty())
        .ok_or(AvatarError::InvalidUrl)?;
    let bare = host
        .strip_prefix('[')
        .and_then(|inner| inner.strip_suffix(']'))
        .unwrap_or(host);
    if host.starts_with('[') || bare.parse::<IpAddr>().is_ok() {
        return Err(AvatarError::HostNotAllowed);
    }
    if !policy
        .hosts
        .iter()
        .any(|allowed| allowed.trim().eq_ignore_ascii_case(host))
    {
        return Err(AvatarError::HostNotAllowed);
    }
    if authority.contains(':') {
        return Err(AvatarError::ExplicitPort);
    }
    Ok(parsed)
}

fn raw_authority(url: &str) -> Result<&str, AvatarError> {
    let (_, rest) = url.split_once("://").ok_or(AvatarError::InvalidUrl)?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    Ok(&rest[..end])
}

fn rewrite_to_base(mut target: Url, base: &str) -> Result<Url, AvatarError> {
    let parsed = Url::parse(base).map_err(|_| AvatarError::InvalidUrl)?;
    let host = parsed.host_str().ok_or(AvatarError::InvalidUrl)?;
    let bare = host
        .strip_prefix('[')
        .and_then(|inner| inner.strip_suffix(']'))
        .unwrap_or(host);
    let loopback = bare
        .parse::<IpAddr>()
        .is_ok_and(|address| address.is_loopback());
    if !loopback {
        return Err(AvatarError::HostNotAllowed);
    }
    let port = parsed.port_or_known_default();
    target
        .set_scheme(parsed.scheme())
        .map_err(|_| AvatarError::InvalidUrl)?;
    target
        .set_host(Some(host))
        .map_err(|_| AvatarError::InvalidUrl)?;
    target.set_port(port).map_err(|_| AvatarError::InvalidUrl)?;
    Ok(target)
}

async fn fetch(client: &reqwest::Client, target: Url) -> Result<ValidatedImage, AvatarError> {
    let operation = async {
        let response = client.get(target).send().await.map_err(map_reqwest_error)?;
        let status = response.status().as_u16();
        match status {
            200 => {}
            403 | 404 | 410 => return Err(AvatarError::Expired),
            _ => return Err(AvatarError::Status(status)),
        }
        let mut response = response;
        if response
            .content_length()
            .is_some_and(|length| length > MAX_AVATAR_BYTES)
        {
            return Err(AvatarError::TooLarge);
        }
        let mut bytes = Vec::new();
        loop {
            match response.chunk().await {
                Ok(Some(chunk)) => {
                    if bytes.len() as u64 + chunk.len() as u64 > MAX_AVATAR_BYTES {
                        return Err(AvatarError::TooLarge);
                    }
                    bytes.extend_from_slice(&chunk);
                }
                Ok(None) => break,
                Err(error) => return Err(map_reqwest_error(error)),
            }
        }
        validate(&bytes)
    };
    tokio::time::timeout(AVATAR_DOWNLOAD_TIMEOUT, operation)
        .await
        .map_err(|_| AvatarError::Timeout)?
}

fn map_reqwest_error(error: reqwest::Error) -> AvatarError {
    if error.is_timeout() {
        AvatarError::Timeout
    } else {
        AvatarError::Network
    }
}

pub fn validate(bytes: &[u8]) -> Result<ValidatedImage, AvatarError> {
    if bytes.is_empty() {
        return Err(AvatarError::Empty);
    }
    let kind = infer::get(bytes).ok_or(AvatarError::UnsupportedType)?;
    let mime = match kind.mime_type() {
        "image/jpeg" => "image/jpeg",
        "image/png" => "image/png",
        "image/webp" => "image/webp",
        _ => return Err(AvatarError::UnsupportedType),
    };
    let (width, height) = image_dimensions(mime, bytes).ok_or(AvatarError::InvalidImage)?;
    if width == 0 || height == 0 {
        return Err(AvatarError::InvalidImage);
    }
    if width > MAX_AVATAR_DIMENSION || height > MAX_AVATAR_DIMENSION {
        return Err(AvatarError::DimensionsTooLarge);
    }
    Ok(ValidatedImage {
        bytes: bytes.to_vec(),
        mime: mime.to_owned(),
        width,
        height,
        sha256: sha256_hex(bytes),
    })
}

pub fn oe_expired(url: &str, now: u64) -> bool {
    let Ok(parsed) = Url::parse(url) else {
        return true;
    };
    parsed
        .query_pairs()
        .find(|(key, _)| key == "oe")
        .and_then(|(_, value)| {
            if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return None;
            }
            u64::from_str_radix(value.as_ref(), 16).ok()
        })
        .is_none_or(|expiry| expiry <= now)
}

fn image_dimensions(mime: &str, bytes: &[u8]) -> Option<(u32, u32)> {
    let complete = match mime {
        "image/png" => bytes.len() >= 45 && &bytes[12..16] == b"IHDR" && bytes.ends_with(PNG_END),
        "image/jpeg" => bytes.len() >= 4 && bytes.ends_with(&[0xFF, 0xD9]),
        "image/webp" => {
            bytes.len() >= 20
                && &bytes[8..12] == b"WEBP"
                && u32::from_le_bytes(bytes.get(4..8)?.try_into().ok()?) as usize + 8 == bytes.len()
        }
        _ => return None,
    };
    if !complete {
        return None;
    }
    let size = imagesize::blob_size(bytes).ok()?;
    Some((
        u32::try_from(size.width).ok()?,
        u32::try_from(size.height).ok()?,
    ))
}

const SHA256_INIT: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];

const SHA256_ROUND: [u32; 64] = [
    0x428a2f98,
    0x71374491,
    0xb5c0fbcf,
    0xe9b5dba5,
    0x3956c25b,
    0x59f111f1,
    0x923f82a4,
    0xab1c5ed5,
    0xd807aa98,
    0x12835b01,
    0x243185be,
    0x550c7dc3,
    0x72be5d74,
    0x80deb1fe,
    0x9bdc06a7,
    0xc19bf174,
    0xe49b69c1,
    0xefbe4786,
    0x0fc19dc6,
    0x240ca1cc,
    0x2de92c6f,
    0x4a7484aa,
    0x5cb0a9dc,
    1_996_064_986,
    0x983e5152,
    0xa831c66d,
    0xb00327c8,
    0xbf597fc7,
    0xc6e00bf3,
    0xd5a79147,
    0x06ca6351,
    0x14292967,
    0x27b70a85,
    0x2e1b2138,
    0x4d2c6dfc,
    0x53380d13,
    0x650a7354,
    0x766a0abb,
    0x81c2c92e,
    0x92722c85,
    0xa2bfe8a1,
    0xa81a664b,
    0xc24b8b70,
    0xc76c51a3,
    0xd192e819,
    0xd6990624,
    0xf40e3585,
    0x106aa070,
    0x19a4c116,
    0x1e376c08,
    0x2748774c,
    0x34b0bcb5,
    0x391c0cb3,
    0x4ed8aa4a,
    0x5b9cca4f,
    0x682e6ff3,
    0x748f82ee,
    0x78a5636f,
    0x84c87814,
    0x8cc70208,
    0x90befffa,
    0xa4506ceb,
    0xbef9a3f7,
    0xc67178f2,
];

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hash = SHA256_INIT;
    let bit_length = (bytes.len() as u64).wrapping_mul(8);
    let mut padded = bytes.to_vec();
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_length.to_be_bytes());
    for block in padded.as_chunks::<64>().0 {
        let mut schedule = [0u32; 64];
        for (index, word) in block.as_chunks::<4>().0.iter().enumerate() {
            schedule[index] = u32::from_be_bytes(*word);
        }
        for index in 16..64 {
            let w15 = schedule[index - 15];
            let w2 = schedule[index - 2];
            let s0 = w15.rotate_right(7) ^ w15.rotate_right(18) ^ (w15 >> 3);
            let s1 = w2.rotate_right(17) ^ w2.rotate_right(19) ^ (w2 >> 10);
            schedule[index] = schedule[index - 16]
                .wrapping_add(s0)
                .wrapping_add(schedule[index - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = hash;
        for (index, &constant) in SHA256_ROUND.iter().enumerate() {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(constant)
                .wrapping_add(schedule[index]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        hash[0] = hash[0].wrapping_add(a);
        hash[1] = hash[1].wrapping_add(b);
        hash[2] = hash[2].wrapping_add(c);
        hash[3] = hash[3].wrapping_add(d);
        hash[4] = hash[4].wrapping_add(e);
        hash[5] = hash[5].wrapping_add(f);
        hash[6] = hash[6].wrapping_add(g);
        hash[7] = hash[7].wrapping_add(h);
    }
    hash.iter().map(|word| format!("{word:08x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_known_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(&[b'a'; 1000]),
            "41edece42d63e8d9bf515a9ba6932e1c20cbc9f5a5d134645adb5db1b9737ea3"
        );
    }
}
