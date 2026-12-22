//! Vendored preset catalog listing and strong password generation.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::header;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, WebState};

pub(super) async fn list(State(state): State<Arc<WebState>>) -> Result<Json<Value>, ApiError> {
    let dir = state.layout().presets_dir();
    let entries = hl_inspect::preset_catalog(&dir)
        .map_err(|error| ApiError::bad_request(error.to_string()))?;
    Ok(Json(json!({ "presets": entries })))
}

/// Body of `POST /api/presets/password`. Length is optional and validated server-side.
#[derive(Debug, Deserialize, Default)]
pub(super) struct PasswordRequest {
    #[serde(default)]
    length: Option<usize>,
}

/// Bounds accepted for generated password length.
const MIN_LENGTH: usize = hl_inspect::MIN_RECOMMENDED_SECRET_LENGTH;
const MAX_LENGTH: usize = 128;
const DEFAULT_LENGTH: usize = hl_inspect::GENERATED_PASSWORD_LENGTH;

pub(super) async fn generate(
    State(_state): State<Arc<WebState>>,
    Json(body): Json<PasswordRequest>,
) -> Response {
    let requested = body.length.unwrap_or(DEFAULT_LENGTH);
    if !(MIN_LENGTH..=MAX_LENGTH).contains(&requested) {
        return ApiError::validation(
            "length",
            format!("length must be between {MIN_LENGTH} and {MAX_LENGTH}"),
        )
        .into_response();
    }
    // Generation is CPU-bound but fast; the value stays zeroizing until the
    // response body is built, and the response is never cached or logged.
    let password = hl_inspect::generate_safe_password(requested);
    let mut response = Json(json!({
        "length": requested,
        "alphabet": "URL, shell, and .env safe characters",
        "password": password.as_str(),
    }))
    .into_response();
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    response
}
