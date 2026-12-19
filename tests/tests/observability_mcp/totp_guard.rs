//! TOTP guard persistence edge cases: cross-restart failure accumulation and
//! recovery from a corrupted state file.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use anyhow::Result;
use hl_mcp::{TOTP_ACCOUNT, totp_issuer};
use hl_secrets::TOTP_MAX_ATTEMPTS;
use homelab_d::clock::now_unix;
use homelab_tests::TestEnv;
use serde_json::json;

use super::common::{call_tool, manifest, setup_environment, tool_is_error, tool_text};
use super::totp::{RecordingActions, server};

#[test]
fn failures_accumulate_across_servers_until_lockout_triggers() -> Result<()> {
    let env = TestEnv::new()?;
    let (_identity, seed) = setup_environment(&env)?;
    let actions = Arc::new(RecordingActions::default());
    let first = server(&env, Arc::clone(&actions))?;

    for _ in 0..(TOTP_MAX_ATTEMPTS - 2) {
        let rejected = call_tool(
            &first,
            "reconcile_stack",
            json!({"stack": "web_app", "totp_code": "not-a-code"}),
        );
        assert!(tool_is_error(&rejected));
    }
    drop(first);

    let second = server(&env, Arc::clone(&actions))?;
    for _ in 0..2 {
        let rejected = call_tool(
            &second,
            "reconcile_stack",
            json!({"stack": "web_app", "totp_code": "not-a-code"}),
        );
        assert!(tool_is_error(&rejected));
    }

    let manifest = manifest();
    let valid = seed.generate_code(&totp_issuer(&manifest), TOTP_ACCOUNT, now_unix())?;
    let locked = call_tool(
        &second,
        "reconcile_stack",
        json!({"stack": "web_app", "totp_code": valid}),
    );
    assert!(tool_is_error(&locked));
    assert!(
        tool_text(&locked).contains("too many failed attempts"),
        "failures split across server restarts must still trigger the lockout"
    );
    assert_eq!(actions.reconciles.load(Ordering::SeqCst), 0);
    Ok(())
}

#[test]
fn corrupted_totp_guard_state_falls_back_to_defaults() -> Result<()> {
    let env = TestEnv::new()?;
    let (_identity, seed) = setup_environment(&env)?;
    std::fs::write(
        env.layout().runtime_dir().join("totp_guard.toml"),
        "this is not a valid toml document [[[",
    )?;

    let actions = Arc::new(RecordingActions::default());
    let server = server(&env, Arc::clone(&actions))?;
    let manifest = manifest();
    let code = seed.generate_code(&totp_issuer(&manifest), TOTP_ACCOUNT, now_unix())?;
    let reconciled = call_tool(
        &server,
        "reconcile_stack",
        json!({"stack": "web_app", "totp_code": code}),
    );
    assert!(
        !tool_is_error(&reconciled),
        "an unreadable guard file must not block a valid code: {}",
        tool_text(&reconciled)
    );
    assert_eq!(actions.reconciles.load(Ordering::SeqCst), 1);
    Ok(())
}
