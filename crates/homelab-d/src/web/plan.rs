//! Read-only apply plan: ingress diff, DNS plan, and per-stack runtime drift.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use hl_docker::StackPlan;
use hl_ingress::DnsPlanSource;
use serde_json::{Value, json};

use super::{ApiError, WebState};
use crate::error::{DaemonError, DaemonResult};

pub(super) async fn build(State(state): State<Arc<WebState>>) -> Result<Json<Value>, ApiError> {
    let manifest = state.context.manifest_snapshot().await;
    let context = Arc::clone(&state.context);
    let layout = state.layout().clone();
    let ingress = hl_ingress::plan_ingress_diff(&layout, &manifest)?;
    let plan_manifest = Arc::clone(&manifest);
    let (plans, dns_source) = tokio::task::spawn_blocking(move || {
        context.with_vault_value(|vault| -> DaemonResult<(Vec<StackPlan>, DnsPlanSource)> {
            let plans = hl_docker::plan_stacks(
                &layout,
                plan_manifest
                    .stacks
                    .iter()
                    .map(|(name, stack)| (name.as_str(), stack)),
                vault,
            )?;
            let source = hl_ingress::prepare_dns_plan(&plan_manifest, vault);
            Ok((plans, source))
        })?
    })
    .await
    .map_err(|error| ApiError::from(DaemonError::Task(error.to_string())))?
    .map_err(ApiError::from)?;
    let dns = hl_ingress::plan_dns_with_source(&manifest, dns_source).await;
    let changed =
        !ingress.is_empty() || !dns.changes.is_empty() || plans.iter().any(|plan| plan.recreate);
    Ok(Json(json!({
        "changed": changed,
        "ingress": ingress,
        "dns": dns,
        "stacks": plans,
    })))
}
