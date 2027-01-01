//! Shared root guard for mutating `hl-cli` commands.

use std::path::PathBuf;

use anyhow::Result;
use hl_cli::cli::{CliCommand, SecretCommand};
use hl_cli::root_guard::{
    BACKUP_ROOT_GUIDANCE, check_not_root_uid, ensure_not_root, ensure_not_root_with_guidance,
    guard_spec,
};

use super::common::ScriptedPrompt;

#[test]
fn check_not_root_uid_rejects_zero_and_accepts_nonzero() -> Result<()> {
    let error = check_not_root_uid(0)
        .err()
        .ok_or_else(|| anyhow::anyhow!("uid 0 must be refused"))?;
    let message = error.to_string();
    assert!(message.contains("root"), "{message}");
    assert!(message.contains("homelab user"), "{message}");
    assert!(message.contains("sudo -u homelab hl-cli"), "{message}");
    check_not_root_uid(999)?;
    Ok(())
}

#[test]
fn guarded_command_error_names_homelab_invocation() -> Result<()> {
    let mut prompt = ScriptedPrompt::new(Vec::new());
    let error = ensure_not_root(&mut prompt, "apply", false, || true)
        .err()
        .ok_or_else(|| anyhow::anyhow!("root apply must be refused"))?;
    let message = error.to_string();
    assert!(
        message.contains("do not run this command as root"),
        "{message}"
    );
    assert!(
        message.contains("sudo -u homelab hl-cli apply"),
        "{message}"
    );
    Ok(())
}

#[test]
fn backup_refusal_preserves_daemon_guidance() -> Result<()> {
    let mut prompt = ScriptedPrompt::new(Vec::new());
    let error = ensure_not_root_with_guidance(
        &mut prompt,
        "backup",
        false,
        || true,
        Some(BACKUP_ROOT_GUIDANCE),
    )
    .err()
    .ok_or_else(|| anyhow::anyhow!("root backup must be refused"))?;
    let message = error.to_string();
    assert!(message.contains("POST /api/backup"), "{message}");
    assert!(message.contains("web console"), "{message}");
    Ok(())
}

#[test]
fn guard_spec_covers_mutating_commands_only() {
    let guarded = [
        CliCommand::Add { allow_root: false },
        CliCommand::Resume {
            allow_external_restic: false,
        },
        CliCommand::Discard,
        CliCommand::Apply { no_start: false },
        CliCommand::Rollback {
            stack: "nextcloud".to_owned(),
            no_start: false,
        },
        CliCommand::RestoreBundle {
            bundle: PathBuf::from("bundle.age"),
            passphrase_file: None,
            totp_file: None,
            identity_file: None,
        },
        CliCommand::Secret {
            command: SecretCommand::Set { overwrite: false },
        },
        CliCommand::Secret {
            command: SecretCommand::Rotate,
        },
        CliCommand::Backup,
    ];
    for command in guarded {
        assert!(
            guard_spec(&command).is_some(),
            "mutating command must be guarded: {command:?}"
        );
    }

    let unguarded = [
        CliCommand::Init,
        CliCommand::Status,
        CliCommand::Plan {
            json: false,
            detailed_exitcode: false,
        },
        CliCommand::Doctor {
            webhook_test: false,
            webhook_addr: "127.0.0.1:8787".to_owned(),
            health_addr: "127.0.0.1:1".to_owned(),
            internal_addr: "127.0.0.1:2".to_owned(),
        },
        CliCommand::Secret {
            command: SecretCommand::List,
        },
        CliCommand::ExportBundle {
            output: PathBuf::from("bundle.age"),
        },
        CliCommand::Bootstrap {
            bundle: PathBuf::from("bundle.age"),
            snapshot: None,
        },
        CliCommand::Wipe {
            dry_run: false,
            include_volumes: false,
            delete_cloudflare: false,
            confirm: None,
            i_know_there_is_no_undo: false,
        },
    ];
    for command in unguarded {
        assert!(
            guard_spec(&command).is_none(),
            "read-only or root-run command must stay unguarded: {command:?}"
        );
    }
}

#[test]
fn add_allow_root_is_propagated() {
    let enabled = guard_spec(&CliCommand::Add { allow_root: true }).expect("add is guarded");
    assert!(enabled.allow_root);
    let disabled = guard_spec(&CliCommand::Add { allow_root: false }).expect("add is guarded");
    assert!(!disabled.allow_root);
    let backup = guard_spec(&CliCommand::Backup).expect("backup is guarded");
    assert_eq!(backup.guidance, Some(BACKUP_ROOT_GUIDANCE));
}
