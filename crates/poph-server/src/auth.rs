use argon2::Argon2;
use argon2::password_hash::{PasswordHash, PasswordVerifier};
use axum::extract::FromRequestParts;
use axum::http::header;
use axum::http::request::Parts;
use poph_store::{Audience, Level};
use poph_types::{AdminTokenId, OrgId};

use crate::error::ApiError;
use crate::state::ServerState;

pub const ORG_PREFIX: &str = "poph_";
pub const GLOBAL_PREFIX: &str = "pophg_";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Identity {
    Token {
        token_id: Option<AdminTokenId>,
        label: String,
        org: Option<OrgId>,
        access_level: Option<Level>,
        audience: Audience,
    },
    External {
        issuer: String,
        subject: String,
        name: Option<String>,
        org: Option<OrgId>,
        roles: Vec<String>,
        scopes: Vec<String>,
        sid: Option<String>,
        auth_time: Option<i64>,
        issued_at: i64,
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

    pub fn has_scope(&self, scope: &str) -> bool {
        match self {
            Self::External { scopes, .. } => scopes.iter().any(|granted| granted == scope),
            Self::Token { .. } => false,
        }
    }

    pub fn require_org(&self, org: OrgId) -> Result<(), ApiError> {
        match self {
            Self::Token { org: Some(own), .. } | Self::External { org: Some(own), .. }
                if *own != org =>
            {
                Err(ApiError::forbidden(
                    "this identity belongs to another org: it only sees its own org",
                ))
            }
            Self::External {
                org: None,
                platform: false,
                ..
            } => Err(ApiError::forbidden(
                "this identity has no org: it cannot act on an org",
            )),
            _ => Ok(()),
        }
    }

    pub fn require_global(&self) -> Result<(), ApiError> {
        match self {
            Self::Token { org: None, .. } => Ok(()),
            Self::External { platform: true, .. } => Ok(()),
            _ => Err(ApiError::forbidden(
                "this action requires a platform identity (an org identity neither creates nor \
                 removes orgs and tokens, nor reloads the cluster)",
            )),
        }
    }

    pub fn has_platform_authority(&self) -> bool {
        match self {
            Self::Token { org: None, .. } => true,
            Self::External { platform: true, .. } => true,
            Self::Token { .. } | Self::External { .. } => false,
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

    pub fn auth_time(&self) -> Option<i64> {
        match self {
            Self::External { auth_time, .. } => *auth_time,
            Self::Token { .. } => None,
        }
    }

    pub fn issued_at(&self) -> Option<i64> {
        match self {
            Self::External { issued_at, .. } => Some(*issued_at),
            Self::Token { .. } => None,
        }
    }
}

impl FromRequestParts<ServerState> for Identity {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &ServerState,
    ) -> Result<Self, Self::Rejection> {
        if let Some(identity) = parts.extensions.get::<Identity>() {
            return Ok(identity.clone());
        }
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
        authenticate(value, state).await
    }
}

pub async fn authenticate(value: &str, state: &ServerState) -> Result<Identity, ApiError> {
    if value.starts_with(GLOBAL_PREFIX) || value.starts_with(ORG_PREFIX) {
        if !state.auth.accepts_tokens() {
            return Err(ApiError::unauthorized());
        }
        return if value.starts_with(GLOBAL_PREFIX) {
            authenticate_global(value, state).await
        } else {
            authenticate_org(value, state).await
        };
    }
    if !state.auth.accepts_external() {
        return Err(ApiError::unauthorized());
    }
    authenticate_external(value, state).await
}

async fn authenticate_org(value: &str, state: &ServerState) -> Result<Identity, ApiError> {
    let rest = value
        .strip_prefix(ORG_PREFIX)
        .ok_or_else(ApiError::unauthorized)?;
    let (text_id, secret) = rest.split_once('_').ok_or_else(ApiError::unauthorized)?;
    let id: AdminTokenId = text_id.parse().map_err(|_| ApiError::unauthorized())?;
    let registration = state
        .store
        .tokens()
        .by_id(id)
        .map_err(ApiError::from)?
        .ok_or_else(ApiError::unauthorized)?;
    if registration.revoked_at.is_some() {
        return Err(ApiError::unauthorized());
    }
    let hash = registration.hash.clone();
    let secret = secret.to_owned();
    if !check_in_thread(secret, hash).await {
        return Err(ApiError::unauthorized());
    }
    Ok(Identity::Token {
        token_id: Some(id),
        label: registration.label,
        org: registration.org_id,
        access_level: registration.access_level,
        audience: registration.audience,
    })
}

async fn authenticate_global(value: &str, state: &ServerState) -> Result<Identity, ApiError> {
    if state.global_tokens.is_empty() {
        return Err(ApiError::unauthorized());
    }
    let hashes: Vec<String> = state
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
    let token = &state.global_tokens[position];
    Ok(Identity::Token {
        token_id: None,
        label: token.label.clone(),
        org: None,
        access_level: None,
        audience: Audience::Api,
    })
}

async fn authenticate_external(value: &str, state: &ServerState) -> Result<Identity, ApiError> {
    let verifier = state
        .external_verifier
        .as_ref()
        .ok_or_else(ApiError::unauthorized)?;
    let claims = verifier
        .verify(value)
        .await
        .map_err(|_| ApiError::unauthorized())?;
    let org = match claims.org_id.as_deref() {
        Some(tenant) => {
            let org = state
                .store
                .orgs()
                .by_external_tenant(tenant)
                .map_err(ApiError::from)?
                .ok_or_else(|| {
                    ApiError::forbidden("the token org is not mapped to any org on this server")
                })?;
            Some(org.id)
        }
        None => None,
    };
    if let Some(org) = org {
        let actor_id = format!("user:{}", claims.sub);
        if let Some(offboarding) = state
            .store
            .actor_offboarding()
            .state(org, &actor_id)
            .map_err(ApiError::from)?
        {
            if claims.iat < offboarding.cutoff_at {
                return Err(ApiError::unauthorized());
            }
            if offboarding.inactive_at.is_some() {
                state
                    .store
                    .actor_offboarding()
                    .reactivate(org, &actor_id, claims.iat)
                    .map_err(ApiError::from)?;
            }
        }
    }
    let platform_scopes = &state.config.auth.external.platform_scopes;
    let platform = claims
        .scope
        .iter()
        .any(|scope| platform_scopes.contains(scope));
    let name = if state.config.auth.external.name_claim.is_empty() {
        None
    } else {
        claims.name
    };
    Ok(Identity::External {
        issuer: claims.iss,
        subject: claims.sub,
        name,
        org,
        roles: claims.roles,
        scopes: claims.scope,
        sid: claims.sid,
        auth_time: claims.auth_time,
        issued_at: claims.iat,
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
