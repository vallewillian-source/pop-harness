use argon2::Argon2;
use argon2::password_hash::{PasswordHash, PasswordVerifier};
use axum::extract::FromRequestParts;
use axum::http::header;
use axum::http::request::Parts;
use poph_types::{AdminTokenId, OrgId};

use crate::error::ApiError;
use crate::state::ServerState;

pub const ORG_PREFIX: &str = "poph_";
pub const GLOBAL_PREFIX: &str = "pophg_";
pub const PLATFORM_SCOPE: &str = "poph:platform";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Identity {
    Token {
        token_id: Option<AdminTokenId>,
        label: String,
        org: Option<OrgId>,
    },
    External {
        issuer: String,
        subject: String,
        org: Option<OrgId>,
        roles: Vec<String>,
        sid: Option<String>,
        platform: bool,
    },
}

impl Identity {
    pub fn org(&self) -> Option<OrgId> {
        match self {
            Self::Token { org, .. } | Self::External { org, .. } => *org,
        }
    }

    pub fn is_external(&self) -> bool {
        matches!(self, Self::External { .. })
    }

    pub fn is_global(&self) -> bool {
        self.org().is_none()
    }

    pub fn require_org(&self, org: OrgId) -> Result<(), ApiError> {
        match self {
            Self::Token { org: Some(own), .. } | Self::External { org: Some(own), .. }
                if *own != org =>
            {
                Err(ApiError::forbidden(
                    "esta identidade é de outra org: ela só enxerga a própria org",
                ))
            }
            Self::External {
                org: None,
                platform: false,
                ..
            } => Err(ApiError::forbidden(
                "esta identidade não tem org: ela não pode agir sobre uma org",
            )),
            _ => Ok(()),
        }
    }

    pub fn require_global(&self) -> Result<(), ApiError> {
        match self {
            Self::Token { org: None, .. } => Ok(()),
            Self::External { platform: true, .. } => Ok(()),
            _ => Err(ApiError::forbidden(
                "esta ação exige uma identidade de plataforma (a identidade de org não cria nem \
                 remove orgs e tokens, nem recarrega o cluster)",
            )),
        }
    }

    pub fn actor_id(&self) -> String {
        match self {
            Self::Token {
                token_id: Some(id), ..
            } => id.to_string(),
            Self::Token {
                token_id: None,
                label,
                ..
            } => format!("global:{label}"),
            Self::External { subject, .. } => format!("user:{subject}"),
        }
    }
}

impl FromRequestParts<ServerState> for Identity {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        estado: &ServerState,
    ) -> Result<Self, Self::Rejection> {
        let header = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .ok_or_else(ApiError::unauthorized)?;
        let (scheme, value) = header.split_once(' ').ok_or_else(ApiError::unauthorized)?;
        if !scheme.eq_ignore_ascii_case("bearer") {
            return Err(ApiError::unauthorized());
        }
        let value = value.trim();
        if value.is_empty() {
            return Err(ApiError::unauthorized());
        }
        autenticar(value, estado).await
    }
}

pub async fn autenticar(value: &str, estado: &ServerState) -> Result<Identity, ApiError> {
    if value.starts_with(GLOBAL_PREFIX) || value.starts_with(ORG_PREFIX) {
        if !estado.auth.accepts_tokens() {
            return Err(ApiError::unauthorized());
        }
        return if value.starts_with(GLOBAL_PREFIX) {
            autenticar_global(value, estado).await
        } else {
            autenticar_org(value, estado).await
        };
    }
    if !estado.auth.accepts_external() {
        return Err(ApiError::unauthorized());
    }
    autenticar_external(value, estado).await
}

async fn autenticar_org(value: &str, estado: &ServerState) -> Result<Identity, ApiError> {
    let rest = value
        .strip_prefix(ORG_PREFIX)
        .ok_or_else(ApiError::unauthorized)?;
    let (text_id, secret) = rest.split_once('_').ok_or_else(ApiError::unauthorized)?;
    let id: AdminTokenId = text_id.parse().map_err(|_| ApiError::unauthorized())?;
    let registro = estado
        .store
        .tokens()
        .by_id(id)
        .map_err(ApiError::from)?
        .ok_or_else(ApiError::unauthorized)?;
    if registro.revoked_at.is_some() {
        return Err(ApiError::unauthorized());
    }
    let hash = registro.hash.clone();
    let secret = secret.to_owned();
    if !check_in_thread(secret, hash).await {
        return Err(ApiError::unauthorized());
    }
    Ok(Identity::Token {
        token_id: Some(id),
        label: registro.label,
        org: registro.org_id,
    })
}

async fn autenticar_global(value: &str, estado: &ServerState) -> Result<Identity, ApiError> {
    if estado.global_tokens.is_empty() {
        return Err(ApiError::unauthorized());
    }
    let hashes: Vec<String> = estado
        .global_tokens
        .iter()
        .map(|token| token.hash.clone())
        .collect();
    let value = value.to_owned();
    let checked = tokio::task::spawn_blocking(move || {
        let mut found = None;
        for (position, hash) in hashes.iter().enumerate() {
            if check(&value, hash) {
                found = Some(position);
                break;
            }
        }
        found
    })
    .await
    .ok()
    .flatten();
    let Some(position) = checked else {
        return Err(ApiError::unauthorized());
    };
    let token = &estado.global_tokens[position];
    Ok(Identity::Token {
        token_id: None,
        label: token.label.clone(),
        org: None,
    })
}

async fn autenticar_external(value: &str, estado: &ServerState) -> Result<Identity, ApiError> {
    let verifier = estado
        .external_verifier
        .as_ref()
        .ok_or_else(ApiError::unauthorized)?;
    let claims = verifier
        .verify(value)
        .await
        .map_err(|_| ApiError::unauthorized())?;
    let org = match claims.org_id.as_deref() {
        Some(tenant) => {
            let org = estado
                .store
                .orgs()
                .by_external_tenant(tenant)
                .map_err(ApiError::from)?
                .ok_or_else(|| {
                    ApiError::forbidden(
                        "a org do token não está mapeada para nenhuma org deste servidor",
                    )
                })?;
            Some(org.id)
        }
        None => None,
    };
    let platform_scopes = &estado.config.auth.external.platform_scopes;
    let platform = claims
        .scope
        .iter()
        .any(|scope| scope == PLATFORM_SCOPE || platform_scopes.contains(scope));
    Ok(Identity::External {
        issuer: claims.iss,
        subject: claims.sub,
        org,
        roles: claims.roles,
        sid: claims.sid,
        platform,
    })
}

async fn check_in_thread(secret: String, hash: String) -> bool {
    tokio::task::spawn_blocking(move || check(&secret, &hash))
        .await
        .unwrap_or(false)
}

fn check(value: &str, hash: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(hash) else {
        return false;
    };
    Argon2::default()
        .verify_password(value.as_bytes(), &parsed)
        .is_ok()
}
