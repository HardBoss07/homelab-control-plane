//! Daemon status: maintenance timestamps, ingress drift, rollback snapshots,
//! and Docker container health.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use hl_ingress::{DriftStatus, IngressError};
use serde_json::{Value, json};

use super::WebState;
use crate::error::DaemonError;
use crate::health::{collect_health_summary, rollback_snapshot_path};

pub(super) async fn get(State(state): State<Arc<WebState>>) -> Json<Value> {
    let snapshot = state.context.state_snapshot().await;
    let manifest = state.context.manifest_snapshot().await;
    let layout = state.layout().clone();
    let drift_layout = layout.clone();
    let drift_manifest = Arc::clone(&manifest);
    let drift = match tokio::task::spawn_blocking(move || {
        hl_ingress::check_local_drift(&drift_layout, &drift_manifest)
    })
    .await
    {
        Ok(result) => drift_json(result),
        Err(error) => drift_unavailable(DaemonError::Task(error.to_string()).to_string()),
    };

    let rollback: serde_json::Map<String, Value> = manifest
        .stacks
        .keys()
        .map(|name| {
            let path = rollback_snapshot_path(&layout, name);
            (
                name.clone(),
                json!({
                    "available": path.is_some(),
                    "snapshot": path,
                }),
            )
        })
        .collect();
    let names: Vec<String> = manifest.stacks.keys().cloned().collect();
    let health = collect_health_summary(&names).await;

    // The service account resolves through `id`, so resolve it off the async
    // runtime together with the drift check above.
    let account = match tokio::task::spawn_blocking(hl_core::homelab_uid_gid).await {
        Ok(result) => result,
        Err(error) => Err(hl_core::CoreError::Validation(error.to_string())),
    };
    let mut warnings: Vec<String> = Vec::new();
    if let Err(error) = &account {
        tracing::warn!(%error, "homelab service account unresolved; reported without uid/gid mapping");
        warnings.push(error.to_string());
    }

    Json(json!({
        "last_reconcile": snapshot.last_reconcile,
        "last_backup": snapshot.last_backup,
        "last_verify": snapshot.last_verify,
        "verified_snapshots": snapshot.verified_snapshots,
        "backup_interval_secs": state.context.backup_interval().as_secs(),
        "drift": drift,
        "rollback": rollback,
        "health": health,
        "warnings": warnings,
    }))
}

fn drift_json(result: Result<DriftStatus, IngressError>) -> Value {
    match result {
        Ok(DriftStatus::InSync { digest }) => json!({
            "status": "in_sync",
            "needs_repair": false,
            "desired": digest,
            "actual": digest,
            "error": null,
        }),
        Ok(DriftStatus::Missing { desired }) => json!({
            "status": "missing",
            "needs_repair": true,
            "desired": desired,
            "actual": null,
            "error": null,
        }),
        Ok(DriftStatus::Drifted { desired, actual }) => json!({
            "status": "drifted",
            "needs_repair": true,
            "desired": desired,
            "actual": actual,
            "error": null,
        }),
        Err(error) => drift_unavailable(error.to_string()),
    }
}

fn drift_unavailable(message: String) -> Value {
    json!({
        "status": "unavailable",
        "needs_repair": true,
        "desired": null,
        "actual": null,
        "error": message,
    })
}
