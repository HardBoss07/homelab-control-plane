//! Restic root preflight, resume override, and init identity checks.

use std::collections::BTreeMap;

use anyhow::{Context, Result};
use hl_cli::cli::CliCommand;
use hl_secrets::VaultIdentity;
use hl_wizard::{WizardEvent, WizardSession, WizardStep, save_session};
use homelab_tests::TestEnv;

use super::common::{Reply, ScriptedPrompt};

fn completed_init_session(repository: &str) -> Result<WizardSession> {
    let mut session = WizardSession::start_init("restic-resume-01", 1_700_000_000);
    let seed = [7_u8; 20];
    let totp = hl_secrets::TotpSeed::from_slice(&seed)?;
    let events = [
        WizardEvent::HostPrerequisitesVerified { verified: true },
        WizardEvent::MasterKeyConfirmed { confirmed: true },
        WizardEvent::NodeIdentity {
            name: "node-01".into(),
        },
        WizardEvent::RootDomain {
            domain: "example.com".into(),
        },
        WizardEvent::TailscaleIp {
            ip: "100.64.0.10".into(),
        },
        WizardEvent::CloudflareCredentials {
            secrets: BTreeMap::from([
                ("CF_API_TOKEN".to_owned(), "token".to_owned()),
                ("CF_ACCOUNT_ID".to_owned(), "account".to_owned()),
                ("CF_ZONE_ID".to_owned(), "zone".to_owned()),
            ]),
            verified: true,
        },
        WizardEvent::TunnelConfigured {
            tunnel_id: "tunnel-123".to_owned(),
            credentials_json: zeroize::Zeroizing::new(
                r#"{"AccountTag":"account","TunnelSecret":"secret","TunnelID":"tunnel-123"}"#
                    .to_owned(),
            ),
        },
        WizardEvent::TotpEnrollment {
            seed: seed.to_vec(),
            verification_code: totp.generate_code(
                hl_wizard::TOTP_ISSUER,
                hl_wizard::TOTP_ACCOUNT,
                1_700_000_000,
            )?,
            unix_time: 1_700_000_000,
        },
        WizardEvent::AdminCredentials {
            secrets: BTreeMap::from([("RESTIC_PASSWORD".to_owned(), "restic-pass".to_owned())]),
            restic_repository: Some(repository.to_owned()),
        },
        WizardEvent::AccessEmails {
            emails: vec!["ops@example.com".to_owned()],
        },
    ];
    for event in events {
        session.apply_event(event, None)?;
    }
    Ok(session)
}

#[test]
fn resume_flag_is_exposed_only_on_resume_variant() {
    let resume = CliCommand::Resume {
        allow_external_restic: true,
    };
    assert!(!resume.requires_system_root());
    let init = CliCommand::Init;
    assert!(init.requires_system_root());
}

#[test]
fn ensure_identity_reuses_only_when_resumed() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let first = VaultIdentity::generate();
    hl_cli::identity::save_identity(layout, &first)?;

    let mut resumed_prompt = ScriptedPrompt::new(Vec::new());
    let resumed = hl_cli::commands::init::ensure_identity(layout, &mut resumed_prompt, true)?;
    assert_eq!(resumed.secret_key().as_str(), first.secret_key().as_str());
    assert!(resumed_prompt.messages().contains("previous attempt"));

    let mut fresh_prompt = ScriptedPrompt::new(Vec::new());
    let fresh = hl_cli::commands::init::ensure_identity(layout, &mut fresh_prompt, false)?;
    assert_ne!(fresh.secret_key().as_str(), first.secret_key().as_str());
    assert!(!fresh_prompt.messages().contains("previous attempt"));
    let stored = hl_cli::identity::load_identity(layout)?;
    assert_eq!(stored.secret_key().as_str(), fresh.secret_key().as_str());
    Ok(())
}

#[test]
fn preflight_restic_root_warns_and_allows_explicit_choices() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let expected = layout.root().join("backups");

    let mut typo_prompt = ScriptedPrompt::new(vec![Reply::Select(0)]);
    let chosen = hl_cli::commands::init::preflight_restic_root(
        layout,
        &mut typo_prompt,
        "/svr/homelab/backups/",
        false,
    )?
    .context("typo prompt must return a choice")?;
    assert_eq!(chosen, expected.to_string_lossy());
    let message = typo_prompt.messages();
    assert!(message.contains("/svr/homelab/backups/"));
    assert!(message.contains(&expected.to_string_lossy().to_string()));

    let mut outside_prompt = ScriptedPrompt::new(vec![Reply::Select(1)]);
    let reenter = hl_cli::commands::init::preflight_restic_root(
        layout,
        &mut outside_prompt,
        "/srv/homelab/data",
        false,
    )?;
    assert!(reenter.is_none());

    let mut allowed_prompt = ScriptedPrompt::new(Vec::new());
    let allowed = hl_cli::commands::init::preflight_restic_root(
        layout,
        &mut allowed_prompt,
        "/mnt/usb/backups",
        true,
    )?;
    assert_eq!(allowed.as_deref(), Some("/mnt/usb/backups"));

    let mut noninteractive = ScriptedPrompt::new_non_interactive(Vec::new());
    let error = hl_cli::commands::init::preflight_restic_root(
        layout,
        &mut noninteractive,
        "/mnt/usb/backups",
        false,
    )
    .expect_err("non-interactive external path needs override");
    assert!(error.to_string().contains("--allow-external-restic"));
    Ok(())
}

#[test]
fn preflight_restic_root_accepts_valid_remote_and_rejects_relative() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();

    let mut prompt = ScriptedPrompt::new(Vec::new());
    assert_eq!(
        hl_cli::commands::init::preflight_restic_root(
            layout,
            &mut prompt,
            "s3:bucket/restic",
            false
        )?,
        Some("s3:bucket/restic".to_owned())
    );
    let valid = layout.root().join("backups").join("restic");
    let valid_text = valid.to_string_lossy().into_owned();
    assert_eq!(
        hl_cli::commands::init::preflight_restic_root(layout, &mut prompt, &valid_text, false)?,
        Some(valid_text)
    );

    let mut relative = ScriptedPrompt::new(Vec::new());
    assert_eq!(
        hl_cli::commands::init::preflight_restic_root(layout, &mut relative, "./backups", false)?,
        None
    );
    assert!(
        relative.messages().contains(
            &layout
                .root()
                .join("backups")
                .join("restic")
                .to_string_lossy()
                .to_string()
        )
    );
    Ok(())
}

#[tokio::test]
async fn init_admin_credentials_honors_external_restic_override() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let data = hl_wizard::NodeInitData::default();
    let mut prompt = ScriptedPrompt::new(vec![
        Reply::Confirm(true),
        Reply::Confirm(true),
        Reply::Text("/mnt/usb/backups".into()),
        Reply::Password("restic-pass".into()),
        Reply::Password("restic-pass".into()),
    ]);
    let event = hl_cli::wizard::init::next_event(
        WizardStep::AdminCredentials,
        &mut prompt,
        layout,
        &data,
        true,
    )
    .await?;
    match event {
        WizardEvent::AdminCredentials {
            restic_repository, ..
        } => assert_eq!(restic_repository.as_deref(), Some("/mnt/usb/backups")),
        other => anyhow::bail!("unexpected event: {other:?}"),
    }
    Ok(())
}

#[test]
fn confirm_restic_password_rejects_mismatched_pairs() -> Result<()> {
    let mut prompt = ScriptedPrompt::new(vec![
        Reply::Password("first".into()),
        Reply::Password("second".into()),
        Reply::Password("third".into()),
        Reply::Password("fourth".into()),
        Reply::Password("fifth".into()),
        Reply::Password("sixth".into()),
    ]);
    let error = hl_cli::commands::init::confirm_restic_password(&mut prompt)
        .expect_err("three mismatched pairs must fail");
    assert!(error.to_string().contains("three times"));
    assert!(prompt.messages().contains("do not match"));
    Ok(())
}

#[test]
fn confirm_restic_password_rejects_empty_then_accepts_match() -> Result<()> {
    let mut prompt = ScriptedPrompt::new(vec![
        Reply::Password(String::new()),
        Reply::Password("ignored".into()),
        Reply::Password("good-pass".into()),
        Reply::Password("good-pass".into()),
    ]);
    let password = hl_cli::commands::init::confirm_restic_password(&mut prompt)?;
    assert_eq!(password.as_str(), "good-pass");
    assert!(prompt.messages().contains("empty"));
    Ok(())
}

#[test]
fn restic_repo_command_passes_password_via_environment() -> Result<()> {
    let command = hl_cli::commands::init::restic_repo_command(
        "/srv/homelab/backups/restic",
        "top-secret",
        false,
    )?;
    assert_eq!(command.program, "restic");
    assert_eq!(command.args, vec!["init".to_owned()]);
    assert_eq!(
        command.env_value("RESTIC_REPOSITORY"),
        Some("/srv/homelab/backups/restic")
    );
    assert_eq!(command.env_value("RESTIC_PASSWORD"), Some("top-secret"));
    assert!(
        !command.args.iter().any(|arg| arg.contains("top-secret")),
        "the password must never appear in arguments"
    );
    let verify = hl_cli::commands::init::restic_repo_command("/repo", "pw", true)?;
    assert_eq!(verify.args, vec!["snapshots".to_owned()]);
    Ok(())
}

#[tokio::test]
async fn resume_requires_flag_for_external_restic_repository() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    hl_cli::identity::save_identity(layout, &VaultIdentity::generate())?;
    let session = completed_init_session("/mnt/usb/backups")?;
    save_session(layout, &session)?;

    let mut denied_prompt = ScriptedPrompt::new(vec![Reply::Select(0)]);
    let error = hl_cli::commands::session::resume(layout, &mut denied_prompt, false)
        .await
        .expect_err("external Restic path needs explicit override");
    assert!(error.to_string().contains("--allow-external-restic"));
    assert!(!layout.manifest_path().exists());
    assert!(
        hl_cli::commands::init::preflight_saved_restic(layout, "/mnt/usb/backups", true).is_ok()
    );

    let mut allowed_prompt = ScriptedPrompt::new(vec![Reply::Select(0)]);
    let later = hl_cli::commands::session::resume(layout, &mut allowed_prompt, true)
        .await
        .expect_err("journaling drops the in-memory TOTP seed before commit");
    assert!(
        !later.to_string().contains("--allow-external-restic"),
        "the override must pass the Restic preflight: {later}"
    );
    Ok(())
}
