//! Error type with the JSON shape from api/openapi.yaml (`{"error": {code, message, details}}`).

use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};

#[derive(Debug)]
pub struct ApiError {
    status: StatusCode,
    code: &'static str,
    message: String,
    details: Value,
}

impl ApiError {
    pub fn code(&self) -> &'static str {
        self.code
    }

    /// The user-safe message (never internals).
    pub fn message(&self) -> &str {
        &self.message
    }

    /// 402: the plan's monthly quota (or a size cap) is used up. `details` says which one and when it resets.
    pub fn quota_exceeded(message: impl Into<String>, details: Value) -> Self {
        Self {
            status: StatusCode::PAYMENT_REQUIRED,
            code: "quota_exceeded",
            message: message.into(),
            details,
        }
    }

    /// An error with a specific machine-readable code (for flows such as `mfa_required` or `email_taken`).
    pub fn coded(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self::new(status, code, message)
    }

    fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
            details: json!({}),
        }
    }
    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "invalid_request", message)
    }
    pub fn unauthenticated() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            "unauthenticated",
            "missing or invalid token",
        )
    }
    pub fn unauthenticated_msg(message: impl Into<String>) -> Self {
        Self::new(StatusCode::UNAUTHORIZED, "unauthenticated", message)
    }
    pub fn rate_limited(message: impl Into<String>) -> Self {
        Self::new(StatusCode::TOO_MANY_REQUESTS, "rate_limited", message)
    }
    pub fn forbidden() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            "forbidden",
            "not a member of this team",
        )
    }
    pub fn forbidden_msg(message: impl Into<String>) -> Self {
        Self::new(StatusCode::FORBIDDEN, "forbidden", message)
    }
    pub fn not_found() -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found", "not found in this team")
    }
    pub fn duplicate(existing_item_id: uuid::Uuid) -> Self {
        let mut e = Self::new(
            StatusCode::CONFLICT,
            "duplicate",
            "this link is already saved in the team",
        );
        e.details = json!({ "existing_item_id": existing_item_id });
        e
    }
    pub fn unsupported(message: impl Into<String>) -> Self {
        Self::new(StatusCode::UNPROCESSABLE_ENTITY, "unsupported", message)
    }
    pub fn owner_only() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            "forbidden",
            "only the team owner can change settings",
        )
    }
    pub fn llm_not_configured() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "llm_not_configured",
            "choose an AI provider and model in Settings first",
        )
    }
    /// `message` must be user-safe (the worker builds it without upstream details).
    pub fn llm_unavailable(message: impl Into<String>) -> Self {
        Self::new(StatusCode::SERVICE_UNAVAILABLE, "llm_unavailable", message)
    }
    pub fn needs_migration() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "needs_migration",
            "this feature needs a newer database migration (run tools/migrate.ts)",
        )
    }
    pub fn too_large(message: impl Into<String>) -> Self {
        Self::new(StatusCode::PAYLOAD_TOO_LARGE, "too_large", message)
    }
    /// Pasted text contains credentials (D37: saving is blocked). Lists the kinds, never values.
    pub fn secret_detected(kinds: Vec<String>) -> Self {
        let mut e = Self::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "secret_detected",
            format!(
                "this text looks like it contains a secret ({}); remove it before saving",
                kinds.join(", ")
            ),
        );
        e.details = json!({ "kinds": kinds });
        e
    }
    /// Logs the real cause; the client only sees a generic message (04 section 1).
    pub fn internal(cause: impl std::fmt::Display) -> Self {
        tracing::error!(error = %cause, "internal error");
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "unexpected error",
        )
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(e: sqlx::Error) -> Self {
        Self::internal(e)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let body = json!({ "error": { "code": self.code, "message": self.message, "details": self.details } });
        (self.status, Json(body)).into_response()
    }
}
