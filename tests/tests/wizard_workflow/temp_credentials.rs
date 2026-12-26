//! Temporary init credentials are encrypted at rest and restored on resume.

use std::collections::BTreeMap;

use anyhow::Result;
use hl_secrets::VaultIdentity;
use hl_wizard::{WizardEngine, WizardEvent, list_pending_transactions};
use homelab_tests::TestEnv;

fn apply_until_cloudflare(engine: &mut WizardEngine) -> Result<()> {
    for event in [
        WizardEvent::HostPrerequisitesVerified { verified: true },
        WizardEvent::MasterKeyConfirmed { confirmed: true },
        WizardEvent::NodeIdentity {
            name: "node-temp".to_owned(),
        },
        WizardEvent::RootDomain {
            domain: "example.com".to_owned(),
        },
        WizardEvent::TailscaleIp {
            ip: "100.64.0.10".to_owned(),
        },
    ] {
        engine.apply(event, None)?;
    }
    engine.apply(
        WizardEvent::CloudflareCredentials {
            secrets: BTreeMap::from([
                ("CF_API_TOKEN".to_owned(), "token-secret".to_owned()),
                ("CF_ACCOUNT_ID".to_owned(), "account-secret".to_owned()),
                ("CF_ZONE_ID".to_owned(), "zone-secret".to_owned()),
            ]),
            verified: true,
        },
        None,
    )?;
    Ok(())
}

#[test]
fn init_journal_encrypts_cloudflare_credentials_and_resumes_them() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let identity = VaultIdentity::generate();
    hl_cli::identity::save_identity(layout, &identity)?;

    let mut engine = WizardEngine::start_init(layout.clone(), "temp-01", 1_700_000_000)?;
    apply_until_cloudflare(&mut engine)?;
    drop(engine);

    let pending = list_pending_transactions(layout)?;
    assert_eq!(pending.len(), 1);
    let journal = pending
        .first()
        .ok_or_else(|| anyhow::anyhow!("missing journal"))?
        .path
        .clone();
    let raw = std::fs::read_to_string(&journal)?;
    for secret in [
        "token-secret",
        "account-secret",
        "zone-secret",
        "CF_API_TOKEN",
    ] {
        assert!(
            !raw.contains(secret),
            "plaintext secret leaked into journal: {secret}"
        );
    }
    assert!(raw.contains("cloudflare_credentials_ciphertext"));

    let resumed = WizardEngine::resume(layout.clone(), &journal)?;
    let data = resumed
        .session()
        .node_data()
        .ok_or_else(|| anyhow::anyhow!("expected init node data"))?;
    assert_eq!(
        data.cloudflare_credentials
            .get("CF_API_TOKEN")
            .map(|value| value.as_str()),
        Some("token-secret")
    );
    assert_eq!(
        data.cloudflare_credentials
            .get("CF_ACCOUNT_ID")
            .map(|value| value.as_str()),
        Some("account-secret")
    );
    assert_eq!(
        data.cloudflare_credentials
            .get("CF_ZONE_ID")
            .map(|value| value.as_str()),
        Some("zone-secret")
    );
    Ok(())
}

#[test]
fn commit_clears_the_encrypted_temp_state() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let identity = VaultIdentity::generate();
    hl_cli::identity::save_identity(layout, &identity)?;
    let mut engine = WizardEngine::start_init(layout.clone(), "temp-02", 1_700_000_000)?;
    apply_until_cloudflare(&mut engine)?;
    engine.apply(
        WizardEvent::TunnelConfigured {
            tunnel_id: "tunnel-123".to_owned(),
            credentials_json: zeroize::Zeroizing::new(
                r#"{"AccountTag":"account","TunnelSecret":"secret","TunnelID":"tunnel-123"}"#
                    .to_owned(),
            ),
        },
        None,
    )?;
    let seed = vec![7_u8; 20];
    let code = hl_secrets::TotpSeed::from_slice(&seed)?.generate_code(
        hl_wizard::TOTP_ISSUER,
        hl_wizard::TOTP_ACCOUNT,
        1_700_000_000,
    )?;
    engine.apply(
        WizardEvent::TotpEnrollment {
            seed,
            verification_code: code,
            unix_time: 1_700_000_000,
        },
        None,
    )?;
    engine.apply(
        WizardEvent::AdminCredentials {
            secrets: BTreeMap::new(),
            restic_repository: None,
        },
        None,
    )?;
    engine.apply(
        WizardEvent::AccessEmails {
            emails: vec!["ops@example.com".to_owned()],
        },
        None,
    )?;
    assert!(engine.session().is_complete());
    engine.commit(&identity)?;
    assert!(list_pending_transactions(layout)?.is_empty());
    let leftovers = std::fs::read_dir(layout.transactions_dir())?
        .filter_map(Result::ok)
        .count();
    assert_eq!(leftovers, 0, "no temporary credential state may remain");
    Ok(())
}

#[test]
fn corrupted_tunnel_ciphertext_clears_field_instead_of_panicking() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let identity = VaultIdentity::generate();
    hl_cli::identity::save_identity(layout, &identity)?;
    let mut engine = WizardEngine::start_init(layout.clone(), "temp-corrupt", 1_700_000_000)?;
    apply_until_cloudflare(&mut engine)?;
    engine.apply(
        WizardEvent::TunnelConfigured {
            tunnel_id: "tunnel-123".to_owned(),
            credentials_json: zeroize::Zeroizing::new(
                r#"{"AccountTag":"account","TunnelSecret":"secret","TunnelID":"tunnel-123"}"#
                    .to_owned(),
            ),
        },
        None,
    )?;
    drop(engine);

    let journal = list_pending_transactions(layout)?
        .first()
        .ok_or_else(|| anyhow::anyhow!("missing journal"))?
        .path
        .clone();
    let mut session: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&journal)?)?;
    session["data"]["tunnel_credentials_ciphertext"] =
        serde_json::Value::String("not-valid-age-ciphertext".to_owned());
    std::fs::write(&journal, serde_json::to_string_pretty(&session)?)?;

    let resumed = WizardEngine::resume(layout.clone(), &journal)?;
    let data = resumed
        .session()
        .node_data()
        .ok_or_else(|| anyhow::anyhow!("expected init node data"))?;
    assert!(data.tunnel_credentials.is_none());
    assert!(data.tunnel_credentials_ciphertext.is_none());
    Ok(())
}

#[test]
fn missing_identity_clears_stale_ciphertext_on_credential_update() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let identity = VaultIdentity::generate();
    hl_cli::identity::save_identity(layout, &identity)?;
    let mut engine = WizardEngine::start_init(layout.clone(), "temp-stale", 1_700_000_000)?;
    apply_until_cloudflare(&mut engine)?;
    engine.apply(
        WizardEvent::TunnelConfigured {
            tunnel_id: "tunnel-old".to_owned(),
            credentials_json: zeroize::Zeroizing::new(
                r#"{"AccountTag":"account","TunnelSecret":"old","TunnelID":"tunnel-old"}"#
                    .to_owned(),
            ),
        },
        None,
    )?;

    // Remove the age identity before updating credentials so persist cannot re-encrypt.
    std::fs::remove_file(layout.secrets_dir().join("identity.key"))?;
    engine.set_cloudflare_credentials(BTreeMap::from([
        ("CF_API_TOKEN".to_owned(), "new-token".to_owned()),
        ("CF_ACCOUNT_ID".to_owned(), "new-account".to_owned()),
        ("CF_ZONE_ID".to_owned(), "new-zone".to_owned()),
    ]))?;
    engine.set_tunnel_credentials(zeroize::Zeroizing::new(
        r#"{"AccountTag":"account","TunnelSecret":"new","TunnelID":"tunnel-old"}"#.to_owned(),
    ))?;
    drop(engine);

    // Restore the identity and verify stale ciphertext was cleared instead of resurrecting.
    hl_cli::identity::save_identity(layout, &identity)?;
    let journal = list_pending_transactions(layout)?
        .first()
        .ok_or_else(|| anyhow::anyhow!("missing journal"))?
        .path
        .clone();
    let resumed = WizardEngine::resume(layout.clone(), &journal)?;
    let data = resumed
        .session()
        .node_data()
        .ok_or_else(|| anyhow::anyhow!("expected init node data"))?;
    assert!(data.cloudflare_credentials.is_empty());
    assert!(data.cloudflare_credentials_ciphertext.is_none());
    assert!(data.tunnel_credentials.is_none());
    assert!(data.tunnel_credentials_ciphertext.is_none());
    Ok(())
}
