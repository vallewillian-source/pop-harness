use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jsonwebtoken::errors::{Error as JwtError, ErrorKind};
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header};
use serde::{Deserialize, Deserializer, Serialize};
use thiserror::Error;

pub const DEFAULT_CLOCK_SKEW_SECONDS: u64 = 60;
pub const DEFAULT_JWKS_MIN_REFRESH_INTERVAL_SECONDS: u64 = 30;
pub const FLOW_SCOPE: &str = "popflow:editor";
pub const FLOW_AUDIENCE: &str = "pop-flow";
pub const FLOW_HARNESS_AUDIENCE: &str = "pop-harness";

const ED25519_KEY_LENGTH: usize = 32;
const JWKS_TIMEOUT_SECONDS: u64 = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalAuthConfig {
    pub issuer: String,
    pub audience: String,
    pub clock_skew_seconds: u64,
    pub jwks_min_refresh_interval_seconds: u64,
}

impl ExternalAuthConfig {
    pub fn new(issuer: impl Into<String>, audience: impl Into<String>) -> Self {
        Self {
            issuer: issuer.into(),
            audience: audience.into(),
            clock_skew_seconds: DEFAULT_CLOCK_SKEW_SECONDS,
            jwks_min_refresh_interval_seconds: DEFAULT_JWKS_MIN_REFRESH_INTERVAL_SECONDS,
        }
    }

    pub fn with_clock_skew_seconds(mut self, seconds: u64) -> Self {
        self.clock_skew_seconds = seconds;
        self
    }

    pub fn with_jwks_min_refresh_interval_seconds(mut self, seconds: u64) -> Self {
        self.jwks_min_refresh_interval_seconds = seconds;
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalClaims {
    pub iss: String,
    #[serde(deserialize_with = "deserialize_audience")]
    pub aud: Vec<String>,
    pub sub: String,
    #[serde(default)]
    pub org_id: Option<String>,
    #[serde(default)]
    pub roles: Vec<String>,
    #[serde(default)]
    pub scope: Vec<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub sid: Option<String>,
    #[serde(default)]
    pub amr: Vec<String>,
    #[serde(default)]
    pub jti: Option<String>,
    pub iat: i64,
    #[serde(default)]
    pub auth_time: Option<i64>,
    #[serde(default)]
    pub nbf: Option<i64>,
    pub exp: i64,
}

fn deserialize_audience<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Audience {
        One(String),
        Many(Vec<String>),
    }

    Ok(match Audience::deserialize(deserializer)? {
        Audience::One(value) => vec![value],
        Audience::Many(values) => values,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ExternalAuthError {
    #[error("malformed token")]
    MalformedToken,
    #[error("unsupported signing algorithm")]
    UnsupportedAlgorithm,
    #[error("token header has no key id")]
    MissingKeyId,
    #[error("unknown signing key")]
    UnknownSigningKey,
    #[error("invalid signature")]
    InvalidSignature,
    #[error("issuer mismatch")]
    IssuerMismatch,
    #[error("audience mismatch")]
    AudienceMismatch,
    #[error("token expired")]
    Expired,
    #[error("token not yet valid")]
    NotYetValid,
    #[error("missing {0} claim")]
    MissingClaim(String),
    #[error("jwks unavailable: {0}")]
    JwksUnavailable(String),
    #[error("jwks invalid: {0}")]
    JwksInvalid(String),
    #[error("flow credential audience is incomplete")]
    FlowAudienceMismatch,
    #[error("flow credential carries scopes beyond the flow scope")]
    FlowScopeMismatch,
    #[error("flow credential principal is not a person")]
    FlowPrincipalNotHuman,
    #[error("flow credential has no session")]
    FlowSessionMissing,
    #[error("flow credential has no mapped tenant")]
    FlowTenantMissing,
}

impl ExternalClaims {
    pub fn carries_flow_scope(&self) -> bool {
        self.scope.iter().any(|scope| scope == FLOW_SCOPE)
    }

    pub fn validate_flow_profile(&self, now: i64) -> Result<(), ExternalAuthError> {
        let claims_audience = |wanted: &str| self.aud.iter().any(|value| value == wanted);
        if self.aud.len() != 2
            || !claims_audience(FLOW_AUDIENCE)
            || !claims_audience(FLOW_HARNESS_AUDIENCE)
        {
            return Err(ExternalAuthError::FlowAudienceMismatch);
        }
        if self.scope.len() != 1 || self.scope[0] != FLOW_SCOPE {
            return Err(ExternalAuthError::FlowScopeMismatch);
        }
        if !is_human_subject(&self.sub) {
            return Err(ExternalAuthError::FlowPrincipalNotHuman);
        }
        match self.sid.as_deref() {
            Some(session) if !session.trim().is_empty() => {}
            _ => return Err(ExternalAuthError::FlowSessionMissing),
        }
        match self.org_id.as_deref() {
            Some(tenant) if !tenant.trim().is_empty() => {}
            _ => return Err(ExternalAuthError::FlowTenantMissing),
        }
        if self.exp <= now {
            return Err(ExternalAuthError::Expired);
        }
        Ok(())
    }
}

fn is_human_subject(subject: &str) -> bool {
    subject
        .strip_prefix("usr_")
        .is_some_and(|id| !id.is_empty() && !id.chars().any(char::is_whitespace))
}

fn now_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or(0)
}

#[derive(Clone, Default)]
pub struct PublicJwks {
    keys: HashMap<String, DecodingKey>,
}

impl PublicJwks {
    pub fn parse_json(document: &[u8]) -> Result<Self, ExternalAuthError> {
        let document: JwksDocument = serde_json::from_slice(document)
            .map_err(|error| ExternalAuthError::JwksInvalid(error.to_string()))?;
        let mut keys = HashMap::new();
        for jwk in document.keys {
            let Some(kid) = jwk.kid.as_deref() else {
                continue;
            };
            if !jwk.is_supported() {
                continue;
            }
            let Some(encoded) = jwk.x else {
                continue;
            };
            let raw = URL_SAFE_NO_PAD
                .decode(encoded.as_bytes())
                .map_err(|error| ExternalAuthError::JwksInvalid(error.to_string()))?;
            if raw.len() != ED25519_KEY_LENGTH {
                return Err(ExternalAuthError::JwksInvalid(format!(
                    "key {kid} has {} bytes instead of {ED25519_KEY_LENGTH}",
                    raw.len()
                )));
            }
            keys.insert(kid.to_owned(), DecodingKey::from_ed_der(&raw));
        }
        if keys.is_empty() {
            return Err(ExternalAuthError::JwksInvalid(
                "no Ed25519 signing key".to_owned(),
            ));
        }
        Ok(Self { keys })
    }

    pub fn key(&self, kid: &str) -> Option<DecodingKey> {
        self.keys.get(kid).cloned()
    }
}

#[derive(Deserialize)]
struct JwksDocument {
    keys: Vec<JsonWebKey>,
}

#[derive(Deserialize)]
struct JsonWebKey {
    kty: String,
    #[serde(default)]
    crv: Option<String>,
    #[serde(default)]
    alg: Option<String>,
    #[serde(default)]
    kid: Option<String>,
    #[serde(default)]
    x: Option<String>,
}

impl JsonWebKey {
    fn is_supported(&self) -> bool {
        self.kty == "OKP"
            && self.crv.as_deref() == Some("Ed25519")
            && self
                .alg
                .as_deref()
                .is_none_or(|algorithm| algorithm == "EdDSA")
    }
}

pub type JwksFuture =
    Pin<Box<dyn Future<Output = Result<PublicJwks, ExternalAuthError>> + Send + 'static>>;

pub trait JwksProvider: Send + Sync {
    fn fetch(&self) -> JwksFuture;
}

pub struct HttpJwksProvider {
    url: String,
    client: reqwest::Client,
}

impl HttpJwksProvider {
    pub fn new(url: impl Into<String>) -> Self {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(JWKS_TIMEOUT_SECONDS))
            .build()
            .unwrap_or_default();
        Self {
            url: url.into(),
            client,
        }
    }
}

impl JwksProvider for HttpJwksProvider {
    fn fetch(&self) -> JwksFuture {
        let url = self.url.clone();
        let client = self.client.clone();
        Box::pin(async move {
            let response = client
                .get(url)
                .send()
                .await
                .map_err(|error| ExternalAuthError::JwksUnavailable(error.to_string()))?;
            if !response.status().is_success() {
                return Err(ExternalAuthError::JwksUnavailable(format!(
                    "status {}",
                    response.status()
                )));
            }
            let document = response
                .bytes()
                .await
                .map_err(|error| ExternalAuthError::JwksUnavailable(error.to_string()))?;
            PublicJwks::parse_json(&document)
        })
    }
}

pub struct FileJwksProvider {
    path: PathBuf,
}

impl FileJwksProvider {
    pub fn new(path: impl AsRef<Path>) -> Self {
        Self {
            path: path.as_ref().to_path_buf(),
        }
    }
}

impl JwksProvider for FileJwksProvider {
    fn fetch(&self) -> JwksFuture {
        let path = self.path.clone();
        Box::pin(async move {
            let document = tokio::task::spawn_blocking(move || std::fs::read(path))
                .await
                .map_err(|error| ExternalAuthError::JwksUnavailable(error.to_string()))?
                .map_err(|error| ExternalAuthError::JwksUnavailable(error.to_string()))?;
            PublicJwks::parse_json(&document)
        })
    }
}

pub struct ExternalJwtVerifier {
    config: ExternalAuthConfig,
    provider: Arc<dyn JwksProvider>,
    cache: RwLock<PublicJwks>,
    refresh: tokio::sync::Mutex<()>,
    last_fetch: Mutex<Option<Instant>>,
}

impl ExternalJwtVerifier {
    pub fn new(config: ExternalAuthConfig, provider: Arc<dyn JwksProvider>) -> Self {
        Self {
            config,
            provider,
            cache: RwLock::new(PublicJwks::default()),
            refresh: tokio::sync::Mutex::new(()),
            last_fetch: Mutex::new(None),
        }
    }

    pub fn from_url(config: ExternalAuthConfig, url: impl Into<String>) -> Self {
        Self::new(config, Arc::new(HttpJwksProvider::new(url)))
    }

    pub fn from_file(config: ExternalAuthConfig, path: impl AsRef<Path>) -> Self {
        Self::new(config, Arc::new(FileJwksProvider::new(path)))
    }

    pub async fn verify(&self, token: &str) -> Result<ExternalClaims, ExternalAuthError> {
        let header = decode_header(token).map_err(map_header_error)?;
        if header.alg != Algorithm::EdDSA {
            return Err(ExternalAuthError::UnsupportedAlgorithm);
        }
        let kid = header.kid.ok_or(ExternalAuthError::MissingKeyId)?;
        let key = self.resolve_key(&kid).await?;
        let validation = self.validation();
        let claims = decode::<ExternalClaims>(token, &key, &validation)
            .map(|data| data.claims)
            .map_err(map_decode_error)?;
        if claims.carries_flow_scope() {
            claims.validate_flow_profile(now_seconds())?;
        }
        Ok(claims)
    }

    fn validation(&self) -> Validation {
        let mut validation = Validation::new(Algorithm::EdDSA);
        validation.leeway = self.config.clock_skew_seconds;
        validation.validate_exp = true;
        validation.validate_nbf = true;
        validation.set_issuer(&[self.config.issuer.as_str()]);
        validation.set_audience(&[self.config.audience.as_str()]);
        validation.required_spec_claims =
            HashSet::from(["aud".to_owned(), "exp".to_owned(), "iss".to_owned()]);
        validation
    }

    async fn resolve_key(&self, kid: &str) -> Result<DecodingKey, ExternalAuthError> {
        if let Some(key) = self.cached_key(kid) {
            return Ok(key);
        }
        let _guard = self.refresh.lock().await;
        if let Some(key) = self.cached_key(kid) {
            return Ok(key);
        }
        if self.refresh_throttled() {
            return Err(ExternalAuthError::UnknownSigningKey);
        }
        let jwks = self.fetch_jwks().await?;
        let key = jwks.key(kid);
        *self.cache.write().unwrap_or_else(PoisonError::into_inner) = jwks;
        key.ok_or(ExternalAuthError::UnknownSigningKey)
    }

    async fn fetch_jwks(&self) -> Result<PublicJwks, ExternalAuthError> {
        *self
            .last_fetch
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
        self.provider.fetch().await
    }

    fn refresh_throttled(&self) -> bool {
        let interval = self.config.jwks_min_refresh_interval_seconds;
        if interval == 0 {
            return false;
        }
        let last_fetch = self
            .last_fetch
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        last_fetch.is_some_and(|instant| instant.elapsed() < Duration::from_secs(interval))
    }

    fn cached_key(&self, kid: &str) -> Option<DecodingKey> {
        self.cache
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .key(kid)
    }
}

fn map_header_error(error: JwtError) -> ExternalAuthError {
    match error.kind() {
        ErrorKind::InvalidAlgorithm | ErrorKind::InvalidAlgorithmName => {
            ExternalAuthError::UnsupportedAlgorithm
        }
        _ => ExternalAuthError::MalformedToken,
    }
}

fn map_decode_error(error: JwtError) -> ExternalAuthError {
    match error.kind() {
        ErrorKind::InvalidSignature => ExternalAuthError::InvalidSignature,
        ErrorKind::ExpiredSignature => ExternalAuthError::Expired,
        ErrorKind::ImmatureSignature => ExternalAuthError::NotYetValid,
        ErrorKind::InvalidIssuer => ExternalAuthError::IssuerMismatch,
        ErrorKind::InvalidAudience => ExternalAuthError::AudienceMismatch,
        ErrorKind::InvalidAlgorithm | ErrorKind::InvalidAlgorithmName => {
            ExternalAuthError::UnsupportedAlgorithm
        }
        ErrorKind::MissingRequiredClaim(claim) => ExternalAuthError::MissingClaim(claim.clone()),
        _ => ExternalAuthError::MalformedToken,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    use jsonwebtoken::{EncodingKey, Header, encode};
    use ring::signature::KeyPair as _;
    use serde_json::{Value, json};

    use super::*;

    const ISSUER: &str = "https://auth.example.test";
    const AUDIENCE: &str = "test-harness";

    struct TestJwksProvider {
        keys: RwLock<PublicJwks>,
        calls: AtomicUsize,
        yield_on_fetch: bool,
    }

    impl TestJwksProvider {
        fn new(keys: PublicJwks) -> Self {
            Self {
                keys: RwLock::new(keys),
                calls: AtomicUsize::new(0),
                yield_on_fetch: false,
            }
        }

        fn yielding(keys: PublicJwks) -> Self {
            Self {
                yield_on_fetch: true,
                ..Self::new(keys)
            }
        }

        fn replace(&self, keys: PublicJwks) {
            *self.keys.write().unwrap() = keys;
        }

        fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }
    }

    impl JwksProvider for TestJwksProvider {
        fn fetch(&self) -> JwksFuture {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let keys = self.keys.read().unwrap().clone();
            let yielding = self.yield_on_fetch;
            Box::pin(async move {
                if yielding {
                    tokio::task::yield_now().await;
                }
                Ok(keys)
            })
        }
    }

    fn config() -> ExternalAuthConfig {
        ExternalAuthConfig::new(ISSUER, AUDIENCE)
    }

    fn now() -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64
    }

    fn signing_key() -> (EncodingKey, String) {
        let random = ring::rand::SystemRandom::new();
        let document = ring::signature::Ed25519KeyPair::generate_pkcs8(&random).unwrap();
        let pair = ring::signature::Ed25519KeyPair::from_pkcs8(document.as_ref()).unwrap();
        let public = URL_SAFE_NO_PAD.encode(pair.public_key().as_ref());
        (EncodingKey::from_ed_der(document.as_ref()), public)
    }

    fn jwks_document(entries: &[(&str, &str)]) -> Vec<u8> {
        let keys: Vec<Value> = entries
            .iter()
            .map(|(kid, x)| {
                json!({
                    "kty": "OKP",
                    "crv": "Ed25519",
                    "alg": "EdDSA",
                    "kid": kid,
                    "x": x,
                })
            })
            .collect();
        serde_json::to_vec(&json!({ "keys": keys })).unwrap()
    }

    fn jwks(entries: &[(&str, &str)]) -> PublicJwks {
        PublicJwks::parse_json(&jwks_document(entries)).unwrap()
    }

    fn claims() -> Value {
        let issued_at = now();
        json!({
            "iss": ISSUER,
            "aud": [AUDIENCE, "another-service"],
            "sub": "usr_0123456789abcdef",
            "org_id": "org_00ff",
            "roles": ["admin"],
            "scope": ["poph:platform"],
            "sid": "sid_01",
            "amr": ["pwd", "mfa"],
            "jti": "jti_01",
            "iat": issued_at,
            "nbf": issued_at - 30,
            "exp": issued_at + 300
        })
    }

    fn sign(kid: &str, key: &EncodingKey, claims: &Value) -> String {
        let mut header = Header::new(Algorithm::EdDSA);
        header.kid = Some(kid.to_owned());
        encode(&header, claims, key).unwrap()
    }

    fn verifier(provider: &Arc<TestJwksProvider>) -> ExternalJwtVerifier {
        ExternalJwtVerifier::new(config(), provider.clone())
    }

    #[tokio::test]
    async fn verifies_valid_token_and_extracts_claims() {
        let (key, public) = signing_key();
        let provider = Arc::new(TestJwksProvider::new(jwks(&[("key-1", &public)])));
        let verifier = verifier(&provider);

        let verified = verifier
            .verify(&sign("key-1", &key, &claims()))
            .await
            .unwrap();

        assert_eq!(verified.iss, ISSUER);
        assert_eq!(
            verified.aud,
            vec![AUDIENCE.to_owned(), "another-service".to_owned()]
        );
        assert_eq!(verified.sub, "usr_0123456789abcdef");
        assert_eq!(verified.org_id.as_deref(), Some("org_00ff"));
        assert_eq!(verified.roles, vec!["admin".to_owned()]);
        assert_eq!(verified.scope, vec!["poph:platform".to_owned()]);
        assert_eq!(verified.sid.as_deref(), Some("sid_01"));
        assert_eq!(verified.amr, vec!["pwd".to_owned(), "mfa".to_owned()]);
        assert_eq!(verified.jti.as_deref(), Some("jti_01"));
        assert_eq!(provider.calls(), 1);
    }

    #[tokio::test]
    async fn accepts_a_token_without_the_name_claim() {
        let (key, public) = signing_key();
        let provider = Arc::new(TestJwksProvider::new(jwks(&[("key-1", &public)])));
        let verifier = verifier(&provider);

        let verified = verifier
            .verify(&sign("key-1", &key, &claims()))
            .await
            .unwrap();

        assert_eq!(verified.name, None);
    }

    #[tokio::test]
    async fn reads_the_name_claim_when_present() {
        let (key, public) = signing_key();
        let provider = Arc::new(TestJwksProvider::new(jwks(&[("key-1", &public)])));
        let verifier = verifier(&provider);
        let mut claims = claims();
        claims["name"] = json!("Ana Souza");

        let verified = verifier
            .verify(&sign("key-1", &key, &claims))
            .await
            .unwrap();

        assert_eq!(verified.name.as_deref(), Some("Ana Souza"));
    }

    #[tokio::test]
    async fn rejects_wrong_issuer() {
        let (key, public) = signing_key();
        let provider = Arc::new(TestJwksProvider::new(jwks(&[("key-1", &public)])));
        let mut claims = claims();
        claims["iss"] = json!("https://other.example.test");

        assert_eq!(
            verifier(&provider)
                .verify(&sign("key-1", &key, &claims))
                .await
                .unwrap_err(),
            ExternalAuthError::IssuerMismatch
        );
    }

    #[tokio::test]
    async fn rejects_wrong_audience() {
        let (key, public) = signing_key();
        let provider = Arc::new(TestJwksProvider::new(jwks(&[("key-1", &public)])));
        let mut claims = claims();
        claims["aud"] = json!(["another-service"]);

        assert_eq!(
            verifier(&provider)
                .verify(&sign("key-1", &key, &claims))
                .await
                .unwrap_err(),
            ExternalAuthError::AudienceMismatch
        );
    }

    #[tokio::test]
    async fn accepts_expiration_inside_clock_skew() {
        let (key, public) = signing_key();
        let provider = Arc::new(TestJwksProvider::new(jwks(&[("key-1", &public)])));
        let mut claims = claims();
        claims["exp"] = json!(now() - 30);
        claims["nbf"] = json!(now() - 120);

        verifier(&provider)
            .verify(&sign("key-1", &key, &claims))
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn rejects_expired_token() {
        let (key, public) = signing_key();
        let provider = Arc::new(TestJwksProvider::new(jwks(&[("key-1", &public)])));
        let mut claims = claims();
        claims["exp"] = json!(now() - 120);
        claims["nbf"] = json!(now() - 600);

        assert_eq!(
            verifier(&provider)
                .verify(&sign("key-1", &key, &claims))
                .await
                .unwrap_err(),
            ExternalAuthError::Expired
        );
    }

    #[tokio::test]
    async fn accepts_start_time_inside_clock_skew() {
        let (key, public) = signing_key();
        let provider = Arc::new(TestJwksProvider::new(jwks(&[("key-1", &public)])));
        let mut claims = claims();
        claims["nbf"] = json!(now() + 30);
        claims["iat"] = json!(now() + 30);

        verifier(&provider)
            .verify(&sign("key-1", &key, &claims))
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn rejects_token_not_yet_valid() {
        let (key, public) = signing_key();
        let provider = Arc::new(TestJwksProvider::new(jwks(&[("key-1", &public)])));
        let mut claims = claims();
        claims["nbf"] = json!(now() + 120);
        claims["iat"] = json!(now() + 120);

        assert_eq!(
            verifier(&provider)
                .verify(&sign("key-1", &key, &claims))
                .await
                .unwrap_err(),
            ExternalAuthError::NotYetValid
        );
    }

    #[tokio::test]
    async fn concurrent_cold_cache_verifications_share_one_jwks_fetch() {
        let (key, public) = signing_key();
        let provider = Arc::new(TestJwksProvider::yielding(jwks(&[("key-1", &public)])));
        let verifier = verifier(&provider);
        let token = sign("key-1", &key, &claims());

        let (first, second) = tokio::join!(verifier.verify(&token), verifier.verify(&token));

        assert_eq!(first.unwrap().sub, "usr_0123456789abcdef");
        assert_eq!(second.unwrap().sub, "usr_0123456789abcdef");
        assert_eq!(provider.calls(), 1);
    }

    #[tokio::test]
    async fn concurrent_cold_cache_unknown_key_still_fails_once() {
        let (key, public) = signing_key();
        let provider = Arc::new(TestJwksProvider::yielding(jwks(&[("key-1", &public)])));
        let verifier = verifier(&provider);
        let token = sign("key-9", &key, &claims());

        let (first, second) = tokio::join!(verifier.verify(&token), verifier.verify(&token));

        assert_eq!(first.unwrap_err(), ExternalAuthError::UnknownSigningKey);
        assert_eq!(second.unwrap_err(), ExternalAuthError::UnknownSigningKey);
        assert_eq!(provider.calls(), 1);
    }

    #[tokio::test]
    async fn refetches_jwks_once_for_unknown_key_id() {
        let (first_key, first_public) = signing_key();
        let (second_key, second_public) = signing_key();
        let provider = Arc::new(TestJwksProvider::new(jwks(&[("key-1", &first_public)])));
        let verifier = ExternalJwtVerifier::new(
            config().with_jwks_min_refresh_interval_seconds(0),
            provider.clone(),
        );

        verifier
            .verify(&sign("key-1", &first_key, &claims()))
            .await
            .unwrap();
        assert_eq!(provider.calls(), 1);

        provider.replace(jwks(&[("key-2", &second_public)]));
        verifier
            .verify(&sign("key-2", &second_key, &claims()))
            .await
            .unwrap();
        assert_eq!(provider.calls(), 2);

        verifier
            .verify(&sign("key-2", &second_key, &claims()))
            .await
            .unwrap();
        assert_eq!(provider.calls(), 2);

        assert_eq!(
            verifier
                .verify(&sign("key-9", &second_key, &claims()))
                .await
                .unwrap_err(),
            ExternalAuthError::UnknownSigningKey
        );
        assert_eq!(provider.calls(), 3);
    }

    #[tokio::test]
    async fn skips_jwks_refresh_for_unknown_key_inside_minimum_interval() {
        let (key, public) = signing_key();
        let provider = Arc::new(TestJwksProvider::new(jwks(&[("key-1", &public)])));
        let verifier = verifier(&provider);
        let token = sign("key-9", &key, &claims());

        assert_eq!(
            verifier.verify(&token).await.unwrap_err(),
            ExternalAuthError::UnknownSigningKey
        );
        assert_eq!(
            verifier.verify(&token).await.unwrap_err(),
            ExternalAuthError::UnknownSigningKey
        );
        assert_eq!(provider.calls(), 1);
    }

    #[tokio::test]
    async fn refreshes_jwks_for_each_unknown_key_without_minimum_interval() {
        let (key, public) = signing_key();
        let provider = Arc::new(TestJwksProvider::new(jwks(&[("key-1", &public)])));
        let verifier = ExternalJwtVerifier::new(
            config().with_jwks_min_refresh_interval_seconds(0),
            provider.clone(),
        );
        let token = sign("key-9", &key, &claims());

        assert_eq!(
            verifier.verify(&token).await.unwrap_err(),
            ExternalAuthError::UnknownSigningKey
        );
        assert_eq!(
            verifier.verify(&token).await.unwrap_err(),
            ExternalAuthError::UnknownSigningKey
        );
        assert_eq!(provider.calls(), 2);
    }

    #[test]
    fn defaults_jwks_min_refresh_interval_to_thirty_seconds() {
        assert_eq!(config().jwks_min_refresh_interval_seconds, 30);
        assert_eq!(DEFAULT_JWKS_MIN_REFRESH_INTERVAL_SECONDS, 30);
    }

    #[tokio::test]
    async fn verifies_rotated_key_after_minimum_interval() {
        let (first_key, first_public) = signing_key();
        let (second_key, second_public) = signing_key();
        let provider = Arc::new(TestJwksProvider::new(jwks(&[("key-1", &first_public)])));
        let verifier = ExternalJwtVerifier::new(
            config().with_jwks_min_refresh_interval_seconds(1),
            provider.clone(),
        );

        verifier
            .verify(&sign("key-1", &first_key, &claims()))
            .await
            .unwrap();
        assert_eq!(provider.calls(), 1);

        provider.replace(jwks(&[("key-2", &second_public)]));
        tokio::time::sleep(Duration::from_millis(1_100)).await;

        let verified = verifier
            .verify(&sign("key-2", &second_key, &claims()))
            .await
            .unwrap();

        assert_eq!(provider.calls(), 2);
        assert_eq!(verified.sub, "usr_0123456789abcdef");
    }

    #[tokio::test]
    async fn rejects_malformed_token() {
        let (_, public) = signing_key();
        let provider = Arc::new(TestJwksProvider::new(jwks(&[("key-1", &public)])));

        assert_eq!(
            verifier(&provider).verify("not-a-token").await.unwrap_err(),
            ExternalAuthError::MalformedToken
        );
        assert_eq!(
            verifier(&provider).verify("a.b.c").await.unwrap_err(),
            ExternalAuthError::MalformedToken
        );
    }

    #[tokio::test]
    async fn rejects_token_without_key_id() {
        let (key, public) = signing_key();
        let provider = Arc::new(TestJwksProvider::new(jwks(&[("key-1", &public)])));
        let token = encode(&Header::new(Algorithm::EdDSA), &claims(), &key).unwrap();

        assert_eq!(
            verifier(&provider).verify(&token).await.unwrap_err(),
            ExternalAuthError::MissingKeyId
        );
    }

    #[tokio::test]
    async fn rejects_invalid_signature() {
        let (_, trusted_public) = signing_key();
        let (other_key, _) = signing_key();
        let provider = Arc::new(TestJwksProvider::new(jwks(&[("key-1", &trusted_public)])));
        let token = sign("key-1", &other_key, &claims());

        assert_eq!(
            verifier(&provider).verify(&token).await.unwrap_err(),
            ExternalAuthError::InvalidSignature
        );
    }

    #[tokio::test]
    async fn rejects_unsupported_algorithm() {
        let (_, public) = signing_key();
        let provider = Arc::new(TestJwksProvider::new(jwks(&[("key-1", &public)])));
        let token = encode(
            &Header::new(Algorithm::HS256),
            &claims(),
            &EncodingKey::from_secret(b"shared-secret"),
        )
        .unwrap();

        assert_eq!(
            verifier(&provider).verify(&token).await.unwrap_err(),
            ExternalAuthError::UnsupportedAlgorithm
        );
    }

    fn flow_config() -> ExternalAuthConfig {
        ExternalAuthConfig::new(ISSUER, FLOW_HARNESS_AUDIENCE)
    }

    fn flow_claims() -> Value {
        let issued_at = now();
        json!({
            "iss": ISSUER,
            "aud": [FLOW_HARNESS_AUDIENCE, FLOW_AUDIENCE],
            "sub": "usr_0123456789abcdef",
            "org_id": "org_00ff",
            "roles": ["admin"],
            "scope": [FLOW_SCOPE],
            "sid": "sid_01",
            "amr": ["pwd"],
            "jti": "jti_01",
            "iat": issued_at,
            "nbf": issued_at - 30,
            "exp": issued_at + 300
        })
    }

    fn flow_verifier(provider: &Arc<TestJwksProvider>) -> ExternalJwtVerifier {
        ExternalJwtVerifier::new(flow_config(), provider.clone())
    }

    #[tokio::test]
    async fn accepts_a_complete_flow_credential() {
        let (key, public) = signing_key();
        let provider = Arc::new(TestJwksProvider::new(jwks(&[("key-1", &public)])));

        let verified = flow_verifier(&provider)
            .verify(&sign("key-1", &key, &flow_claims()))
            .await
            .unwrap();

        assert_eq!(verified.scope, vec![FLOW_SCOPE.to_owned()]);
        assert_eq!(verified.sid.as_deref(), Some("sid_01"));
        assert_eq!(verified.org_id.as_deref(), Some("org_00ff"));
    }

    #[tokio::test]
    async fn rejects_a_flow_credential_without_both_audiences() {
        let (key, public) = signing_key();
        let provider = Arc::new(TestJwksProvider::new(jwks(&[("key-1", &public)])));
        let mut claims = flow_claims();
        claims["aud"] = json!([FLOW_HARNESS_AUDIENCE]);

        assert_eq!(
            flow_verifier(&provider)
                .verify(&sign("key-1", &key, &claims))
                .await
                .unwrap_err(),
            ExternalAuthError::FlowAudienceMismatch
        );

        claims["aud"] = json!([FLOW_AUDIENCE]);
        assert_eq!(
            flow_verifier(&provider)
                .verify(&sign("key-1", &key, &claims))
                .await
                .unwrap_err(),
            ExternalAuthError::AudienceMismatch
        );

        claims["aud"] = json!([FLOW_HARNESS_AUDIENCE, FLOW_AUDIENCE, "another-service"]);
        assert_eq!(
            flow_verifier(&provider)
                .verify(&sign("key-1", &key, &claims))
                .await
                .unwrap_err(),
            ExternalAuthError::FlowAudienceMismatch
        );
    }

    #[tokio::test]
    async fn rejects_a_flow_credential_with_other_scopes() {
        let (key, public) = signing_key();
        let provider = Arc::new(TestJwksProvider::new(jwks(&[("key-1", &public)])));
        let mut claims = flow_claims();
        claims["scope"] = json!([FLOW_SCOPE, "poph:platform"]);

        assert_eq!(
            flow_verifier(&provider)
                .verify(&sign("key-1", &key, &claims))
                .await
                .unwrap_err(),
            ExternalAuthError::FlowScopeMismatch
        );
    }

    #[tokio::test]
    async fn rejects_a_flow_credential_without_a_live_session() {
        let (key, public) = signing_key();
        let provider = Arc::new(TestJwksProvider::new(jwks(&[("key-1", &public)])));
        let mut claims = flow_claims();
        claims.as_object_mut().unwrap().remove("sid");

        assert_eq!(
            flow_verifier(&provider)
                .verify(&sign("key-1", &key, &claims))
                .await
                .unwrap_err(),
            ExternalAuthError::FlowSessionMissing
        );

        claims["sid"] = json!("  ");
        assert_eq!(
            flow_verifier(&provider)
                .verify(&sign("key-1", &key, &claims))
                .await
                .unwrap_err(),
            ExternalAuthError::FlowSessionMissing
        );
    }

    #[tokio::test]
    async fn rejects_a_service_principal_with_the_flow_scope() {
        let (key, public) = signing_key();
        let provider = Arc::new(TestJwksProvider::new(jwks(&[("key-1", &public)])));
        let mut claims = flow_claims();
        claims["sub"] = json!("client:abc123");
        claims["amr"] = json!(["client_secret"]);

        assert_eq!(
            flow_verifier(&provider)
                .verify(&sign("key-1", &key, &claims))
                .await
                .unwrap_err(),
            ExternalAuthError::FlowPrincipalNotHuman
        );

        claims["sub"] = json!("usr_");
        assert_eq!(
            flow_verifier(&provider)
                .verify(&sign("key-1", &key, &claims))
                .await
                .unwrap_err(),
            ExternalAuthError::FlowPrincipalNotHuman
        );
    }

    #[tokio::test]
    async fn rejects_a_flow_credential_without_a_tenant() {
        let (key, public) = signing_key();
        let provider = Arc::new(TestJwksProvider::new(jwks(&[("key-1", &public)])));
        let mut claims = flow_claims();
        claims.as_object_mut().unwrap().remove("org_id");

        assert_eq!(
            flow_verifier(&provider)
                .verify(&sign("key-1", &key, &claims))
                .await
                .unwrap_err(),
            ExternalAuthError::FlowTenantMissing
        );
    }

    #[tokio::test]
    async fn rejects_a_flow_credential_expired_inside_the_clock_skew() {
        let (key, public) = signing_key();
        let provider = Arc::new(TestJwksProvider::new(jwks(&[("key-1", &public)])));
        let mut claims = flow_claims();
        claims["exp"] = json!(now() - 10);
        claims["nbf"] = json!(now() - 120);

        assert_eq!(
            flow_verifier(&provider)
                .verify(&sign("key-1", &key, &claims))
                .await
                .unwrap_err(),
            ExternalAuthError::Expired
        );
    }

    #[tokio::test]
    async fn verifies_jwks_from_file() {
        let (key, public) = signing_key();
        let path = std::env::temp_dir().join(format!(
            "external-jwks-{}-{}.json",
            std::process::id(),
            now()
        ));
        std::fs::write(&path, jwks_document(&[("key-1", &public)])).unwrap();
        let verifier = ExternalJwtVerifier::from_file(config(), &path);

        let verified = verifier
            .verify(&sign("key-1", &key, &claims()))
            .await
            .unwrap();

        std::fs::remove_file(&path).unwrap();
        assert_eq!(verified.iss, ISSUER);
        assert_eq!(verified.sub, "usr_0123456789abcdef");
    }
}
