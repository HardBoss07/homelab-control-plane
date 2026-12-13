//! Read-only Traefik route inspection for the operator console.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use serde_json::{Value, json};

use super::{ApiError, WebState};

pub(super) async fn list(State(state): State<Arc<WebState>>) -> Result<Json<Value>, ApiError> {
    let manifest = state.context.manifest_snapshot().await;
    let config = hl_ingress::compile_dynamic(&manifest)?;
    Ok(Json(json!({
        "node": manifest.node.clone(),
        "routers": config.http.routers,
        "services": config.http.services,
        "middlewares": config.http.middlewares,
    })))
}
