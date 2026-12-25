//! `hl-cli doctor` host checks and signed webhook self-test.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::Command;

use anyhow::Result;
use hl_cli::commands::doctor::checks::{
    CheckStatus, DEFAULT_INTERNAL_ADDR, check_daemon_binary, check_health, check_identity,
    check_internal_health, check_root, check_vault, check_webhook_reachable, default_internal_addr,
};
use hl_cli::commands::doctor::webhook_test;
use hl_secrets::VaultIdentity;
use homelab_tests::TestEnv;

use crate::common::initialized;

fn serve_once(status: &'static str) -> Result<String> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let address = listener.local_addr()?.to_string();
    std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buffer = [0_u8; 2_048];
            let _ = stream.read(&mut buffer);
            let _ = stream.write_all(status.as_bytes());
        }
    });
    Ok(address)
}

/// Accepts one request and answers 200 only for a valid GitHub ping signature.
fn serve_signed_endpoint(secret: &'static [u8]) -> Result<String> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let address = listener.local_addr()?.to_string();
    std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buffer = [0_u8; 8_192];
            let read = stream.read(&mut buffer).unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..read]).to_string();
            let (head, body) = request
                .split_once("\r\n\r\n")
                .unwrap_or((request.as_str(), ""));
            let signature = head
                .lines()
                .find_map(|line| line.strip_prefix("X-Hub-Signature-256: "))
                .unwrap_or_default();
            let is_ping = head.lines().any(|line| line == "X-GitHub-Event: ping");
            let accepted =
                is_ping && homelab_d::webhook::verify_signature(secret, body.as_bytes(), signature);
            let response = if accepted {
                "HTTP/1.1 200 OK\r\ncontent-length: 12\r\nconnection: close\r\n\r\n{\"pong\":true}"
            } else {
                "HTTP/1.1 401 Unauthorized\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
            };
            let _ = stream.write_all(response.as_bytes());
        }
    });
    Ok(address)
}

#[test]
fn default_internal_addr_falls_back_for_blank_override() -> Result<()> {
    match std::env::var("HL_TEST_INTERNAL_ADDR_MODE").as_deref() {
        Ok("blank") => {
            assert_eq!(default_internal_addr(), DEFAULT_INTERNAL_ADDR);
            return Ok(());
        }
        Ok("trimmed") => {
            assert_eq!(default_internal_addr(), "10.0.0.2:8443");
            return Ok(());
        }
        _ => {}
    }
    let executable = std::env::current_exe()?;
    for (mode, value) in [("blank", "   "), ("trimmed", " 10.0.0.2:8443 ")] {
        let output = Command::new(&executable)
            .args([
                "--exact",
                "doctor::default_internal_addr_falls_back_for_blank_override",
            ])
            .env("HL_TEST_INTERNAL_ADDR_MODE", mode)
            .env("HOMELAB_WEB_INTERNAL_ADDR", value)
            .output()?;
        assert!(
            output.status.success(),
            "child mode {mode} failed: stdout={} stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    Ok(())
}

#[test]
fn root_layout_requires_every_directory() -> Result<()> {
    let env = TestEnv::new()?;
    assert_eq!(check_root(env.layout()).status, CheckStatus::Pass);

    std::fs::remove_dir_all(env.layout().staging_dir())?;
    let failed = check_root(env.layout());
    assert_eq!(failed.status, CheckStatus::Fail);
    assert!(failed.detail.contains("staging"));
    Ok(())
}

#[test]
fn root_layout_rejects_a_symlinked_secrets_dir() -> Result<()> {
    let env = TestEnv::new()?;
    // Replace the real secrets directory with a symlink so the shared mode
    // probe must reject the link itself instead of following it to the
    // target permissions.
    let outside = env.layout().root().join("outside-secrets");
    std::fs::rename(env.layout().secrets_dir(), &outside)?;
    std::os::unix::fs::symlink(&outside, env.layout().secrets_dir())?;
    let failed = check_root(env.layout());
    assert_eq!(failed.status, CheckStatus::Fail);
    assert!(
        failed.detail.contains("symlink"),
        "the symlinked secrets directory must be rejected: {}",
        failed.detail
    );
    Ok(())
}

#[test]
fn identity_check_requires_readable_0600_key() -> Result<()> {
    let env = TestEnv::new()?;
    let identity = VaultIdentity::generate();
    hl_cli::identity::save_identity(env.layout(), &identity)?;
    assert_eq!(check_identity(env.layout()).status, CheckStatus::Pass);

    use std::os::unix::fs::PermissionsExt;
    let path = hl_cli::identity::identity_path(env.layout());
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644))?;
    let failed = check_identity(env.layout());
    assert_eq!(failed.status, CheckStatus::Fail);
    assert!(failed.detail.contains("0600"));
    Ok(())
}

#[test]
fn vault_check_detects_a_corrupt_vault() -> Result<()> {
    let (env, _identity) = initialized()?;
    assert_eq!(check_vault(env.layout()).status, CheckStatus::Pass);

    std::fs::write(env.layout().vault_path(), b"not an age document")?;
    assert_eq!(check_vault(env.layout()).status, CheckStatus::Fail);
    Ok(())
}

#[test]
fn daemon_binary_check_reports_presence() -> Result<()> {
    let dir = tempfile::TempDir::new()?;
    let binary = dir.path().join("homelab-d");
    assert_eq!(
        check_daemon_binary(&binary).status,
        CheckStatus::Fail,
        "missing binary fails"
    );
    std::fs::write(&binary, b"#!/bin/sh\n")?;
    assert_eq!(check_daemon_binary(&binary).status, CheckStatus::Pass);
    Ok(())
}

#[test]
fn health_check_accepts_only_a_200_response() -> Result<()> {
    let ok = serve_once("HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok")?;
    assert_eq!(check_health(&ok).status, CheckStatus::Pass);

    let failing = serve_once(
        "HTTP/1.1 503 Service Unavailable\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
    )?;
    let failed = check_health(&failing);
    assert_eq!(failed.status, CheckStatus::Fail);
    assert!(failed.detail.contains("503"));
    Ok(())
}

#[test]
fn internal_console_check_passes_only_when_healthz_is_guarded() -> Result<()> {
    // Doctor dials the internal console address from the host, so the daemon
    // must answer 403. A 403 proves the listener is up and the loopback-only
    // guard is enforced; a 200 would mean /healthz leaked past the guard.
    let guarded =
        serve_once("HTTP/1.1 403 Forbidden\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")?;
    let check = check_internal_health(&guarded);
    assert_eq!(check.status, CheckStatus::Pass);
    assert!(check.detail.contains("403"));

    let leaked = serve_once("HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok")?;
    let failed = check_internal_health(&leaked);
    assert_eq!(failed.status, CheckStatus::Fail);
    assert!(failed.detail.contains("200"));

    assert_eq!(
        check_internal_health("127.0.0.1:1").status,
        CheckStatus::Fail
    );
    Ok(())
}

#[test]
fn webhook_reachability_requires_a_listening_socket() -> Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let address = listener.local_addr()?.to_string();
    assert_eq!(check_webhook_reachable(&address).status, CheckStatus::Pass);
    drop(listener);
    assert_eq!(
        check_webhook_reachable("127.0.0.1:1").status,
        CheckStatus::Fail
    );
    Ok(())
}

#[test]
fn signed_webhook_self_test_passes_and_rejects_a_wrong_secret() -> Result<()> {
    let accepted = serve_signed_endpoint(b"super-secret")?;
    let detail =
        webhook_test::send(&accepted, b"super-secret").map_err(|error| anyhow::anyhow!(error))?;
    assert!(detail.contains("accepted"));

    let rejected = serve_signed_endpoint(b"super-secret")?;
    let error = webhook_test::send(&rejected, b"wrong-secret")
        .expect_err("wrong secret must not be accepted");
    assert!(error.contains("401"));

    assert!(webhook_test::send(&accepted, b"").is_err());
    Ok(())
}

#[test]
fn signed_request_matches_the_daemon_verifier() -> Result<()> {
    let request = webhook_test::signed_request(
        "127.0.0.1:8787",
        b"super-secret",
        "delivery-1",
        br#"{"zen":"test"}"#,
    )
    .map_err(|error| anyhow::anyhow!(error))?;
    let text = String::from_utf8(request)?;
    let (head, body) = text
        .split_once("\r\n\r\n")
        .ok_or_else(|| anyhow::anyhow!("request has no header terminator"))?;
    let signature = head
        .split("\r\n")
        .find_map(|line| line.strip_prefix("X-Hub-Signature-256: "))
        .ok_or_else(|| anyhow::anyhow!("missing signature header"))?;
    assert!(head.contains("X-GitHub-Event: ping"));
    assert!(head.contains("X-GitHub-Delivery: delivery-1"));
    assert!(homelab_d::webhook::verify_signature(
        b"super-secret",
        body.as_bytes(),
        signature
    ));
    assert!(!homelab_d::webhook::verify_signature(
        b"other",
        body.as_bytes(),
        signature
    ));
    Ok(())
}
