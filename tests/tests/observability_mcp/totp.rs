use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::Result;
use hl_core::PathLayout;
use hl_mcp::{ActionExecutor, McpResult, McpServer, TOTP_ACCOUNT, totp_issuer};
use hl_secrets::TOTP_MAX_ATTEMPTS;
use homelab_d::{AuditKind, AuditLogger, clock::now_unix};
use homelab_tests::TestEnv;
use serde_json::json;

use crate::common::{call_tool, manifest, setup_environment, tool_is_error, tool_text};

#[derive(Debug, Default)]
pub(super) struct RecordingActions {
    pub(super) reconciles: AtomicUsize,
    pub(super) backups: AtomicUsize,
}

impl ActionExecutor for RecordingActions {
    fn reconcile(&self, _layout: &PathLayout, stack: &str) -> McpResult<String> {
        self.reconciles.fetch_add(1, Ordering::SeqCst);
        Ok(format!("reconciled {stack}"))
    }

    fn backup(&self, _layout: &PathLayout) -> McpResult<String> {
        self.backups.fetch_add(1, Ordering::SeqCst);
        Ok("backed up".to_owned())
    }
}

pub(super) fn server(env: &TestEnv, actions: Arc<RecordingActions>) -> Result<McpServer> {
    Ok(McpServer::new(env.layout().clone(), manifest())?.with_actions(actions))
}

fn alter(code: &str) -> String {
    let mut characters: Vec<char> = code.chars().collect();
    if let Some(first) = characters.first_mut() {
        *first = if *first == '0' { '1' } else { '0' };
    }
    characters.into_iter().collect()
}

#[test]
fn invalid_missing_and_unconfigured_codes_never_run_actions() -> Result<()> {
    let env = TestEnv::new()?;
    let (_identity, seed) = setup_environment(&env)?;
    let actions = Arc::new(RecordingActions::default());
    let server = server(&env, Arc::clone(&actions))?;

    let missing = call_tool(&server, "reconcile_stack", json!({"stack": "web_app"}));
    assert!(tool_is_error(&missing));

    let manifest = manifest();
    let valid = seed.generate_code(&totp_issuer(&manifest), TOTP_ACCOUNT, now_unix())?;
    let invalid = alter(&valid);
    let rejected = call_tool(
        &server,
        "reconcile_stack",
        json!({"stack": "web_app", "totp_code": invalid}),
    );
    assert!(tool_is_error(&rejected));

    let backup = call_tool(&server, "trigger_backup", json!({"totp_code": "12345"}));
    assert!(tool_is_error(&backup));

    assert_eq!(actions.reconciles.load(Ordering::SeqCst), 0);
    assert_eq!(actions.backups.load(Ordering::SeqCst), 0);
    let audit = AuditLogger::for_layout(env.layout()).read_all()?;
    assert!(audit.is_empty());
    Ok(())
}

#[test]
fn unconfigured_totp_seed_is_rejected_without_side_effects() -> Result<()> {
    let env = TestEnv::new()?;
    let (_identity, seed) = setup_environment(&env)?;
    std::fs::remove_file(env.layout().totp_path())?;

    let actions = Arc::new(RecordingActions::default());
    let server = server(&env, Arc::clone(&actions))?;
    let manifest = manifest();
    let code = seed.generate_code(&totp_issuer(&manifest), TOTP_ACCOUNT, now_unix())?;
    let response = call_tool(
        &server,
        "reconcile_stack",
        json!({"stack": "web_app", "totp_code": code}),
    );
    assert!(tool_is_error(&response));
    assert_eq!(actions.reconciles.load(Ordering::SeqCst), 0);
    assert!(AuditLogger::for_layout(env.layout()).read_all()?.is_empty());
    Ok(())
}

#[test]
fn valid_codes_execute_actions_and_append_totp_audit_events() -> Result<()> {
    let env = TestEnv::new()?;
    let (_identity, seed) = setup_environment(&env)?;
    let actions = Arc::new(RecordingActions::default());
    let server = server(&env, Arc::clone(&actions))?;
    let manifest = manifest();

    let code = seed.generate_code(&totp_issuer(&manifest), TOTP_ACCOUNT, now_unix())?;
    let reconciled = call_tool(
        &server,
        "reconcile_stack",
        json!({"stack": "web_app", "totp_code": code}),
    );
    assert!(!tool_is_error(&reconciled));
    assert_eq!(actions.reconciles.load(Ordering::SeqCst), 1);

    let code = seed.generate_code(&totp_issuer(&manifest), TOTP_ACCOUNT, now_unix() + 30)?;
    let backed_up = call_tool(&server, "trigger_backup", json!({"totp_code": code}));
    assert!(!tool_is_error(&backed_up));
    assert_eq!(actions.backups.load(Ordering::SeqCst), 1);

    let audit = AuditLogger::for_layout(env.layout()).read_all()?;
    assert_eq!(audit.len(), 2);
    assert!(
        audit
            .iter()
            .all(|event| event.kind == AuditKind::TotpAction)
    );
    assert_eq!(audit[0].stack.as_deref(), Some("web_app"));
    assert!(audit[0].detail.contains("reconcile"));
    assert!(audit[1].detail.contains("backup"));
    Ok(())
}

#[test]
fn failed_attempts_persist_lockout_across_servers() -> Result<()> {
    let env = TestEnv::new()?;
    let (_identity, seed) = setup_environment(&env)?;
    let actions = Arc::new(RecordingActions::default());
    let initial = server(&env, Arc::clone(&actions))?;

    for _ in 0..TOTP_MAX_ATTEMPTS {
        let rejected = call_tool(
            &initial,
            "reconcile_stack",
            json!({"stack": "web_app", "totp_code": "not-a-code"}),
        );
        assert!(tool_is_error(&rejected));
    }
    drop(initial);

    let restarted = server(&env, Arc::clone(&actions))?;
    let manifest = manifest();
    let valid = seed.generate_code(&totp_issuer(&manifest), TOTP_ACCOUNT, now_unix())?;
    let locked = call_tool(
        &restarted,
        "reconcile_stack",
        json!({"stack": "web_app", "totp_code": valid}),
    );
    assert!(tool_is_error(&locked));
    assert!(
        tool_text(&locked).contains("too many failed attempts"),
        "a restarted MCP server must honor the persisted lockout"
    );
    assert_eq!(actions.reconciles.load(Ordering::SeqCst), 0);
    Ok(())
}

#[test]
fn default_executor_does_not_fake_success_without_daemon() -> Result<()> {
    let env = TestEnv::new()?;
    let (_identity, seed) = setup_environment(&env)?;
    let server = McpServer::new(env.layout().clone(), manifest())?;
    let manifest = manifest();
    let code = seed.generate_code(&totp_issuer(&manifest), TOTP_ACCOUNT, now_unix())?;

    let response = call_tool(&server, "trigger_backup", json!({"totp_code": code}));
    assert!(
        tool_is_error(&response),
        "the default executor must report an IPC failure instead of faking success"
    );
    Ok(())
}

#[test]
fn valid_code_still_requires_known_stack() -> Result<()> {
    let env = TestEnv::new()?;
    let (_identity, seed) = setup_environment(&env)?;
    let actions = Arc::new(RecordingActions::default());
    let server = server(&env, Arc::clone(&actions))?;
    let manifest = manifest();
    let code = seed.generate_code(&totp_issuer(&manifest), TOTP_ACCOUNT, now_unix())?;
    let response = call_tool(
        &server,
        "reconcile_stack",
        json!({"stack": "missing", "totp_code": code}),
    );
    assert!(tool_is_error(&response));
    assert_eq!(actions.reconciles.load(Ordering::SeqCst), 0);
    Ok(())
}
