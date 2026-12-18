use axum::Json;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use poph_store::StoreError;
use poph_types::DomainError;
use serde::Serialize;
use serde_json::{Value, json};
use utoipa::ToSchema;

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = ErrorResponse)]
#[doc = "Error body of any route."]
pub struct ErrorResponse {
    #[doc = "Stable code (`unauthorized`, `not_found`, `version_conflict`, ...)."]
    pub code: &'static str,
    #[doc = "Readable message, in English."]
    pub message: String,
    #[doc = "Additional context (field, expected and current version, org). It may be `null`."]
    pub details: Value,
}

#[derive(Debug)]
pub struct ApiError {
    status: StatusCode,
    code: &'static str,
    message: String,
    details: Value,
}

impl ApiError {
    pub fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
            details: Value::Null,
        }
    }

    pub fn with_details(mut self, details: Value) -> Self {
        self.details = details;
        self
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "invalid_request", message)
    }

    pub fn invalid_id(field: &'static str, value: &str, reason: impl Into<String>) -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            "invalid_id",
            format!("`{value}` is not a valid {field} id"),
        )
        .with_details(json!({ "field": field, "reason": reason.into() }))
    }

    pub fn validation(field: impl Into<String>, reason: impl Into<String>) -> Self {
        let field = field.into();
        Self::new(
            StatusCode::BAD_REQUEST,
            "validation_error",
            format!("field `{field}` is invalid"),
        )
        .with_details(json!({ "field": field, "reason": reason.into() }))
    }

    pub fn unauthorized() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "provide a valid token in `Authorization: Bearer <token>`",
        )
    }

    pub fn forbidden(detail: &str) -> Self {
        Self::new(StatusCode::FORBIDDEN, "forbidden", detail)
    }

    pub fn not_found(entity: &str, id: &str) -> Self {
        Self::new(
            StatusCode::NOT_FOUND,
            "not_found",
            format!("{entity} `{id}` not found"),
        )
    }

    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, "conflict", message)
    }

    pub fn version_conflict(entity: &str, id: &str, expected: u64, current: u64) -> Self {
        Self::new(
            StatusCode::PRECONDITION_FAILED,
            "version_conflict",
            format!("{entity} `{id}` changed since the read"),
        )
        .with_details(json!({ "expected_version": expected, "current_version": current }))
    }

    pub fn if_match_required(description: &str) -> Self {
        Self::new(
            StatusCode::PRECONDITION_REQUIRED,
            "precondition_required",
            format!("send the `If-Match` header with the version of {description}"),
        )
    }

    pub fn internal() -> Self {
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "server internal error",
        )
    }

    pub fn status(&self) -> StatusCode {
        self.status
    }

    pub fn code(&self) -> &'static str {
        self.code
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let body = ErrorResponse {
            code: self.code,
            message: self.message,
            details: self.details,
        };
        let mut response = (self.status, Json(body)).into_response();
        if self.status == StatusCode::UNAUTHORIZED {
            response.headers_mut().insert(
                header::WWW_AUTHENTICATE,
                header::HeaderValue::from_static("Bearer"),
            );
        }
        response
    }
}

impl From<StoreError> for ApiError {
    fn from(error: StoreError) -> Self {
        match &error {
            StoreError::Domain(domain) => Self::from_domain(domain),
            other => {
                tracing::error!("error" = %other, "storage failure while serving the API");
                Self::internal()
            }
        }
    }
}

impl ApiError {
    fn from_domain(error: &DomainError) -> Self {
        match error {
            DomainError::InvalidId {
                entity,
                value,
                reason,
            } => Self::invalid_id(entity, value, reason.clone()),
            DomainError::NotFound { entity, id } => Self::not_found(entity, id),
            DomainError::VersionConflict {
                entity,
                id,
                expected,
                current,
            } => Self::version_conflict(entity, id, *expected, *current),
            DomainError::Validation { field, reason } => Self::validation(*field, reason.clone()),
            DomainError::Conflict { reason, .. } => Self::conflict(reason.clone()),
            DomainError::ReservedSlugTaken { .. } => Self::new(
                StatusCode::CONFLICT,
                "reserved_slug_taken",
                error.to_string(),
            ),
            DomainError::AgentInactive { id, status } => Self::conflict(format!(
                "agent `{id}` is {status}: it does not open a new turn"
            )),
            DomainError::DepartmentRequired => Self::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "department_required",
                error.to_string(),
            )
            .with_details(json!({ "field": "department_id" })),
            DomainError::ConversationWithoutAssistant { .. } => Self::new(
                StatusCode::CONFLICT,
                "conversation_without_assistant",
                error.to_string(),
            ),
            other => Self::from_domain_code(other),
        }
    }

    fn from_domain_code(error: &DomainError) -> Self {
        let status = StatusCode::from_u16(error.http_status()).unwrap_or(StatusCode::BAD_REQUEST);
        Self::new(status, error.api_code(), error.to_string())
    }
}

pub fn id_from_url<T>(text: &str) -> Result<T, ApiError>
where
    T: std::str::FromStr<Err = DomainError>,
    T: NamedId,
{
    text.parse::<T>()
        .map_err(|error| ApiError::invalid_id(T::ENTITY, text, error.to_string()))
}

pub trait NamedId {
    const ENTITY: &'static str;
}

macro_rules! named_id {
    ($ty:ty, $name:literal) => {
        impl NamedId for $ty {
            const ENTITY: &'static str = $name;
        }
    };
}

named_id!(poph_types::OrgId, "org");
named_id!(poph_types::AdminTokenId, "token");
named_id!(poph_types::ProductCategoryId, "product category");
named_id!(poph_types::DepartmentId, "department");
named_id!(poph_types::DepartmentInviteId, "department invite");
named_id!(poph_types::AgentId, "agent");
named_id!(poph_types::FlowId, "flow");
named_id!(poph_types::FileId, "file");

named_id!(poph_types::ConversationId, "conversation");
named_id!(poph_types::RecordId, "case");
named_id!(poph_types::MessageId, "message");
named_id!(poph_types::AssistantThreadId, "assistant thread");
named_id!(poph_types::AssistantTrayItemId, "assistant tray item");
named_id!(poph_types::AttachmentId, "attachment");
named_id!(poph_types::ProductId, "product");

named_id!(poph_types::IntegrationId, "integration");
named_id!(poph_types::PushSubscriptionId, "push subscription");
