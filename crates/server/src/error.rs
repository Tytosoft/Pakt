//! API errors: status code, machine-readable code and a human-readable sentence.
//! Internal errors are logged but never exposed with details.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use model::dto::ApiProblem;

#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: String,
}

pub type ApiResult<T> = Result<T, ApiError>;

impl ApiError {
    pub fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self { status, code, message: message.into() }
    }

    pub fn unauthorized() -> Self {
        Self::new(StatusCode::UNAUTHORIZED, "unauthorized", "Bitte melde dich an.")
    }

    pub fn forbidden(message: impl Into<String>) -> Self {
        Self::new(StatusCode::FORBIDDEN, "forbidden", message)
    }

    /// Unknown or not visible: both look the same from outside.
    pub fn not_found() -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found", "Der Eintrag wurde nicht gefunden.")
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid", message)
    }

    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, "conflict", message)
    }

    pub fn too_many() -> Self {
        Self::new(
            StatusCode::TOO_MANY_REQUESTS,
            "too_many",
            "Zu viele Fehlversuche. Bitte in 15 Minuten erneut versuchen.",
        )
    }

    pub fn mfa_setup_required() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            "mfa_setup_required",
            "Für dein Konto ist die Zwei-Faktor-Anmeldung Pflicht. Bitte richte sie zuerst ein.",
        )
    }

    pub fn internal() -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", "Ein interner Fehler ist aufgetreten.")
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(ApiProblem { code: self.code.into(), message: self.message })).into_response()
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(err: sqlx::Error) -> Self {
        tracing::error!("Database error: {err}");
        Self::internal()
    }
}

impl From<tokio::task::JoinError> for ApiError {
    fn from(err: tokio::task::JoinError) -> Self {
        tracing::error!("Background task failed: {err}");
        Self::internal()
    }
}
