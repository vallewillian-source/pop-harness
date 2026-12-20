use std::fmt::Write as _;

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use axum::Json;
use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use poph_store::{Audience, Level, Page, TokenAdmin};
use poph_types::config::AuthLevel;
use poph_types::{AdminTokenId, OrgId};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::pagination::{ListJson, PageQuery, next_cursor};
use crate::auth::Identity;
use crate::auth::ORG_PREFIX;
use crate::error::{ApiError, id_from_url as parse_path_id};
use crate::state::ServerState;

#[doc = " Token in the API response (it never brings the secret)."]
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct TokenJson {
    #[doc = " Id (UUID v7)."]
    pub id: String,
    #[doc = " Owning org (`null` for a global token)."]
    pub org_id: Option<String>,
    #[doc = " Label."]
    pub label: String,
    #[doc = " `active` or `revoked`."]
    pub status: String,
    #[doc = " Creation (ms)."]
    pub created_at: i64,
    #[doc = " Revocation (ms), when there was one."]
    pub revoked_at: Option<i64>,
    #[doc = " Access level (`read`, `write` or `admin`); `null` means `admin`."]
    pub access_level: Option<String>,
    #[doc = " `api` or `mcp`."]
    pub audience: String,
}

impl TokenJson {
    fn of(token: &TokenAdmin) -> Self {
        Self {
            id: token.id.to_string(),
            org_id: token.org_id.map(|org| org.to_string()),
            label: token.label.clone(),
            status: if token.revoked_at.is_some() {
                "revoked".to_owned()
            } else {
                "active".to_owned()
            },
            created_at: token.created_at,
            revoked_at: token.revoked_at,
            access_level: token.access_level.map(|level| level.as_text().to_owned()),
            audience: token.audience.as_text().to_owned(),
        }
    }
}

#[doc = " Token creation body."]
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[schema(as = CreateToken)]
pub struct CreateToken {
    #[doc = " Label to recognize the token (1 to 80 characters)."]
    pub label: String,
    #[doc = " Access level (`read`, `write` or `admin`); absent means `admin`."]
    #[serde(default)]
    pub access_level: Option<String>,
    #[doc = " Audience (`api` or `mcp`); absent means `api`. `mcp` requires an org token."]
    #[serde(default)]
    pub audience: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct TokensQuery {
    limit: Option<u32>,
    cursor: Option<String>,
    audience: Option<String>,
}

#[doc = " Creation response: the token and the clear value (it only appears here)."]
#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = TokenCreatedJson)]
pub struct TokenCreatedJson {
    #[doc = " The created record (without the secret)."]
    pub token: TokenJson,
    #[doc = " Token value, in the `poph_<uuid>_<secret>` format. **It only appears in this response.**"]
    pub value: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TokenPath {
    pub org_id: String,
    pub token_id: String,
}

#[doc = " `GET /admin/v1/orgs/{org_id}/tokens`."]
#[utoipa::path(
    get,
    path = "/admin/v1/orgs/{org_id}/tokens",
    tag = "tokens",
    operation_id = "tokens_list",
    security(("bearer" = [])),
    params(
        ("org_id" = String, Path, description = "Org id"),
        ("limit" = Option<u32>, Query, description = "Records per page (1 to 200)"),
        ("cursor" = Option<String>, Query, description = "Last id of the previous page"),
        ("audience" = Option<String>, Query, description = "Filter by audience: `api` or `mcp`")
    ),
    responses(
        (status = 200, description = "Page of tokens", body = ListJson<TokenJson>),
        (status = 400, description = "Invalid audience or pagination parameters", body = crate::error::ErrorResponse),
        (status = 403, description = "Org of another token", body = crate::error::ErrorResponse)
    )
)]
pub async fn list(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<super::orgs::OrgPath>,
    query: Result<Query<TokensQuery>, QueryRejection>,
) -> Result<Json<ListJson<TokenJson>>, ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    identity.require_org(org)?;
    let Query(query) = query.map_err(|_| ApiError::invalid("invalid pagination parameters"))?;
    let page = PageQuery {
        limit: query.limit,
        cursor: query.cursor,
    }
    .page()?;
    let audience = audience_filter(query.audience.as_deref())?;
    let tokens = state.store.tokens().list_by_audience(org, page, audience)?;
    let items: Vec<TokenJson> = tokens.iter().map(TokenJson::of).collect();
    let next_cursor = next_cursor(&items, page.limit, |item| item.id.clone());
    Ok(Json(ListJson { items, next_cursor }))
}

#[doc = " `POST /admin/v1/orgs/{org_id}/tokens` (global token; an org Admin creates own-org `mcp` tokens)."]
#[utoipa::path(
    post,
    path = "/admin/v1/orgs/{org_id}/tokens",
    tag = "tokens",
    operation_id = "tokens_create",
    security(("bearer" = [])),
    params(("org_id" = String, Path, description = "Org id")),
    request_body = CreateToken,
    responses(
        (status = 201, description = "Token created (the value appears only here)", body = TokenCreatedJson),
        (status = 400, description = "Invalid JSON body, label, access level or audience", body = crate::error::ErrorResponse),
        (status = 403, description = "Only a global token creates an api token; only an org Admin creates an mcp token for its own org", body = crate::error::ErrorResponse),
        (status = 404, description = "Org not found", body = crate::error::ErrorResponse)
    )
)]
pub async fn create(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<super::orgs::OrgPath>,
    body: Result<Json<CreateToken>, JsonRejection>,
) -> Result<(StatusCode, Json<TokenCreatedJson>), ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    let Json(body) = body.map_err(invalid_token_body)?;
    if !identity.has_platform_authority() {
        if body.audience.as_deref() == Some("mcp") {
            identity.require_org(org)?;
            ensure_org_admin(&state, &identity)?;
        } else {
            identity.require_global()?;
        }
    }
    let label = body.label.trim();
    if label.is_empty() || label.chars().count() > 80 {
        return Err(ApiError::validation("label", "must be 1 to 80 characters"));
    }
    let audience = parse_audience(body.audience.as_deref())?;
    let access_level = parse_access_level(body.access_level.as_deref())?;
    let org_id = Some(org);
    if org_id.is_none() && audience == Audience::Mcp {
        return Err(ApiError::validation(
            "audience",
            "the mcp audience requires an org token",
        ));
    }
    if org_id.is_none() && access_level.is_some() {
        return Err(ApiError::validation(
            "access_level",
            "only an org token carries an access level",
        ));
    }
    state.store.orgs().get(org)?;
    let secret = generate_secret();
    let hash = generate_hash(&secret)?;
    let token =
        state
            .store
            .tokens()
            .create_with_access(org_id, label, &hash, access_level, audience)?;
    super::audit::register(
        &state,
        &identity,
        Some(org),
        "create",
        "token",
        token.id.to_string(),
    )?;
    let value = format!("{ORG_PREFIX}{}_{secret}", token.id);
    Ok((
        StatusCode::CREATED,
        Json(TokenCreatedJson {
            token: TokenJson::of(&token),
            value,
        }),
    ))
}

#[doc = " `GET /admin/v1/orgs/{org_id}/tokens/{token_id}`."]
#[utoipa::path(
    get,
    path = "/admin/v1/orgs/{org_id}/tokens/{token_id}",
    tag = "tokens",
    operation_id = "tokens_show",
    security(("bearer" = [])),
    params(
        ("org_id" = String, Path, description = "Org id"),
        ("token_id" = String, Path, description = "Id do token")
    ),
    responses(
        (status = 200, description = "Token", body = TokenJson),
        (status = 404, description = "Token not found", body = crate::error::ErrorResponse)
    )
)]
pub async fn show(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<TokenPath>,
) -> Result<Json<TokenJson>, ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    let token = parse_path_id::<AdminTokenId>(&path.token_id)?;
    identity.require_org(org)?;
    let record = state.store.tokens().get(org, token)?;
    Ok(Json(TokenJson::of(&record)))
}

#[doc = " `DELETE /admin/v1/orgs/{org_id}/tokens/{token_id}` — revokes (global token; an org Admin revokes own-org `mcp` tokens)."]
#[utoipa::path(
    delete,
    path = "/admin/v1/orgs/{org_id}/tokens/{token_id}",
    tag = "tokens",
    operation_id = "tokens_revoke",
    security(("bearer" = [])),
    params(
        ("org_id" = String, Path, description = "Org id"),
        ("token_id" = String, Path, description = "Id do token")
    ),
    responses(
        (status = 204, description = "Token revoked"),
        (status = 403, description = "Only a global token revokes an api token; only an org Admin revokes an own-org mcp token", body = crate::error::ErrorResponse)
    )
)]
pub async fn revoke(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<TokenPath>,
) -> Result<StatusCode, ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    let token = parse_path_id::<AdminTokenId>(&path.token_id)?;
    if identity.has_platform_authority() {
        state.store.tokens().get(org, token)?;
    } else {
        identity.require_org(org)?;
        ensure_org_admin(&state, &identity)?;
        let record = state.store.tokens().get(org, token)?;
        if record.audience != Audience::Mcp {
            return Err(ApiError::forbidden(
                "only a global token revokes an api token; an org Admin revokes mcp tokens of its \
                 own org",
            ));
        }
    }
    state.store.tokens().revoke(org, token)?;
    super::audit::register(
        &state,
        &identity,
        Some(org),
        "revoke",
        "token",
        token.to_string(),
    )?;
    Ok(StatusCode::NO_CONTENT)
}

fn ensure_org_admin(state: &ServerState, identity: &Identity) -> Result<(), ApiError> {
    match super::authz::level_of(state, identity) {
        Some(AuthLevel::Admin | AuthLevel::Platform) => Ok(()),
        _ => Err(ApiError::forbidden(
            "only an Admin of the org creates or revokes mcp tokens",
        )),
    }
}

fn invalid_token_body(rejection: JsonRejection) -> ApiError {
    ApiError::invalid(format!(
        "invalid token JSON body: {}; use {{\"label\": \"...\", \"access_level\": \"read|write|admin\", \"audience\": \"api|mcp\"}}",
        rejection.body_text()
    ))
}

fn parse_audience(raw: Option<&str>) -> Result<Audience, ApiError> {
    match raw {
        None => Ok(Audience::Api),
        Some("api") => Ok(Audience::Api),
        Some("mcp") => Ok(Audience::Mcp),
        Some(other) => Err(ApiError::validation(
            "audience",
            format!("`{other}` is not valid; use api or mcp"),
        )),
    }
}

fn parse_access_level(raw: Option<&str>) -> Result<Option<Level>, ApiError> {
    match raw {
        None => Ok(None),
        Some("read") => Ok(Some(Level::Read)),
        Some("write") => Ok(Some(Level::Write)),
        Some("admin") => Ok(Some(Level::Admin)),
        Some(other) => Err(ApiError::validation(
            "access_level",
            format!("`{other}` is not valid; use read, write or admin"),
        )),
    }
}

fn audience_filter(raw: Option<&str>) -> Result<Option<Audience>, ApiError> {
    match raw {
        None => Ok(None),
        Some("api") => Ok(Some(Audience::Api)),
        Some("mcp") => Ok(Some(Audience::Mcp)),
        Some(other) => Err(ApiError::validation(
            "audience",
            format!("`{other}` is not valid; use api or mcp"),
        )),
    }
}

fn generate_secret() -> String {
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    let mut secret = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(secret, "{byte:02x}");
    }
    secret
}

fn generate_hash(value: &str) -> Result<String, ApiError> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(value.as_bytes(), &salt)
        .map(|hash| hash.to_string())
        .map_err(|error| {
            tracing::error!(error = %error, "failed to generate the token hash");
            ApiError::internal()
        })
}

#[allow(dead_code)]
pub(crate) fn default_page() -> Page {
    Page::default()
}
