//! Traefik compilation and Cloudflare reconciliation across exposure tiers.

#[path = "ingress_workflow/access.rs"]
mod access;
#[path = "ingress_workflow/access_fail_closed.rs"]
mod access_fail_closed;
#[path = "ingress_workflow/common.rs"]
mod common;
#[path = "ingress_workflow/compile.rs"]
mod compile;
#[path = "ingress_workflow/compile_admin.rs"]
mod compile_admin;
#[path = "ingress_workflow/config_rules.rs"]
mod config_rules;
#[path = "ingress_workflow/config_rules_permissions.rs"]
mod config_rules_permissions;
#[path = "ingress_workflow/config_rules_support.rs"]
mod config_rules_support;
#[path = "ingress_workflow/plan_error.rs"]
mod plan_error;
#[path = "ingress_workflow/reconcile.rs"]
mod reconcile;
#[path = "ingress_workflow/static_write.rs"]
mod static_write;
#[path = "ingress_workflow/sync.rs"]
mod sync;
#[path = "ingress_workflow/timeouts.rs"]
mod timeouts;
#[path = "ingress_workflow/tunnel.rs"]
mod tunnel;
