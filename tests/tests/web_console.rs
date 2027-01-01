//! Operator console JSON endpoints: wizard sessions, logs, and TOTP rollback.

#[path = "web_console/access_emails.rs"]
mod access_emails;
#[path = "web_console/admin_credentials.rs"]
mod admin_credentials;
#[path = "web_console/admin_credentials_restic.rs"]
mod admin_credentials_restic;
#[path = "web_console/api_error.rs"]
mod api_error;
#[path = "web_console/api_error_logging.rs"]
mod api_error_logging;
#[path = "web_console/apply.rs"]
mod apply;
#[path = "web_console/apply_sse.rs"]
mod apply_sse;
#[path = "web_console/audit_coverage.rs"]
mod audit_coverage;
#[path = "web_console/auth_concurrency.rs"]
mod auth_concurrency;
#[path = "web_console/auth_persistence.rs"]
mod auth_persistence;
#[path = "web_console/auth_persistence_recovery.rs"]
mod auth_persistence_recovery;
#[path = "web_console/auth_state.rs"]
mod auth_state;
#[path = "web_console/backup_policy.rs"]
mod backup_policy;
#[path = "web_console/backup_serialization.rs"]
mod backup_serialization;
#[path = "web_console/common.rs"]
mod common;
#[path = "web_console/doctor.rs"]
mod doctor;
#[path = "web_console/error_codes.rs"]
mod error_codes;
#[path = "web_console/error_mapping.rs"]
mod error_mapping;
#[path = "web_console/journal.rs"]
mod journal;
#[path = "web_console/journal_lifecycle.rs"]
mod journal_lifecycle;
#[path = "web_console/lifecycle.rs"]
mod lifecycle;
#[path = "web_console/lifecycle_stop.rs"]
mod lifecycle_stop;
#[path = "web_console/log_hardening.rs"]
mod log_hardening;
#[path = "web_console/log_query.rs"]
mod log_query;
#[path = "web_console/log_snapshot_perf.rs"]
mod log_snapshot_perf;
#[path = "web_console/log_snapshot_utf8.rs"]
mod log_snapshot_utf8;
#[path = "web_console/log_stream_perf.rs"]
mod log_stream_perf;
#[path = "web_console/logs.rs"]
mod logs;
#[path = "web_console/parity.rs"]
mod parity;
#[path = "web_console/parity_secrets.rs"]
mod parity_secrets;
#[path = "web_console/pending_discard.rs"]
mod pending_discard;
#[path = "web_console/plan.rs"]
mod plan;
#[path = "web_console/refresh_guards.rs"]
mod refresh_guards;
#[path = "web_console/request_log.rs"]
mod request_log;
#[path = "web_console/restore.rs"]
mod restore;
#[path = "web_console/rollback.rs"]
mod rollback;
#[path = "web_console/rollback_actor.rs"]
mod rollback_actor;
#[path = "web_console/routes_shape.rs"]
mod routes_shape;
#[path = "web_console/secret_gating.rs"]
mod secret_gating;
#[path = "web_console/secret_lifecycle.rs"]
mod secret_lifecycle;
#[path = "web_console/security.rs"]
mod security;
#[path = "web_console/security_access.rs"]
mod security_access;
#[path = "web_console/security_auth.rs"]
mod security_auth;
#[path = "web_console/security_ui.rs"]
mod security_ui;
#[path = "web_console/session_auth.rs"]
mod session_auth;
#[path = "web_console/session_auth_revocation.rs"]
mod session_auth_revocation;
#[path = "web_console/session_sliding.rs"]
mod session_sliding;
#[path = "web_console/session_store.rs"]
mod session_store;
#[path = "web_console/sessions.rs"]
mod sessions;
#[path = "web_console/stack_remove_env.rs"]
mod stack_remove_env;
#[path = "web_console/stacks.rs"]
mod stacks;
#[path = "web_console/stacks_shape.rs"]
mod stacks_shape;
#[path = "web_console/stacks_status.rs"]
mod stacks_status;
#[path = "web_console/status.rs"]
mod status;
#[path = "web_console/tunnel_setup.rs"]
mod tunnel_setup;
#[path = "web_console/tunnel_setup_cloudflare.rs"]
mod tunnel_setup_cloudflare;
#[path = "web_console/ui_followups.rs"]
mod ui_followups;
#[path = "web_console/update.rs"]
mod update;
#[path = "web_console/vault_lock_cancel.rs"]
mod vault_lock_cancel;
#[path = "web_console/wizard.rs"]
mod wizard;
#[path = "web_console/wizard_commit.rs"]
mod wizard_commit;
#[path = "web_console/wizard_commit_cleanup.rs"]
mod wizard_commit_cleanup;
#[path = "web_console/wizard_copy.rs"]
mod wizard_copy;
#[path = "web_console/wizard_master_key.rs"]
mod wizard_master_key;
#[path = "web_console/wizard_snapshot.rs"]
mod wizard_snapshot;
#[path = "web_console/wizard_totp.rs"]
mod wizard_totp;
#[path = "web_console/wizard_ux.rs"]
mod wizard_ux;
