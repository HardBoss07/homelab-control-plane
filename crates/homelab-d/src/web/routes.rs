//! Read-only Traefik route inspection for the operator console.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use serde_json::{Value, json};

use super::{ApiError, WebState};

pub(super) async fn list(State(state): State<Arc<WebState>>) -> Result<Json<Value>, ApiError> {
    let manifest = state.context.manifest_snapshot().await;
    let config = hl_ingress::compile_dynamic(&manifest)?;
    // The console summary builds its text with String(value.node), so
    // `node` must stay a plain string. A raw NodeConfig object rendered
    // as "[object Object]". `node` carries the display string and
    // `node_name` the bare name; the compiled Traefik keys are unchanged.
    let name = manifest.node.name.trim();
    let domain = manifest.node.domain.trim();
    Ok(Json(json!({
        "node": format!("{name} ({domain})"),
        "node_name": name,
        "routers": config.http.routers,
        "services": config.http.services,
        "middlewares": config.http.middlewares,
    })))
}
