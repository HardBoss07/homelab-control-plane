use anyhow::Result;
use hl_core::{BuildMode, Exposure, SourceType};
use hl_secrets::VaultData;
use hl_wizard::{
    StepOutcome, WizardEngine, WizardEvent, WizardSession, WizardStep, journal_path,
    secrets_contain_cloudflare, vault_has_cloudflare,
};
use homelab_tests::TestEnv;

use super::common::{cloudflare_secrets, sample_inspected};

#[test]
fn cloudflare_gate_interrupts_and_resumes_exposure_step() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout().clone();
    let mut engine = WizardEngine::start_add_stack(layout.clone(), "cf-01", 1_700_000_000)?;

    engine.apply(
        WizardEvent::SourceSelected {
            stack_name: "web_app".to_owned(),
            source_type: SourceType::Git,
            location: "https://example.com/web.git".to_owned(),
            build_mode: BuildMode::Ghcr,
        },
        None,
    )?;
    engine.apply(
        WizardEvent::ServicesSelected {
            inspected: sample_inspected(),
            services: vec!["web".to_owned()],
            published_port: 8080,
        },
        None,
    )?;

    let outcome = engine.apply(
        WizardEvent::ExposureSelected {
            exposure: Exposure::Public,
            subdomain: "app".to_owned(),
        },
        None,
    )?;
    assert_eq!(outcome, StepOutcome::NeedsCloudflareCredentials);
    assert_eq!(
        engine.session().current_step(),
        Some(WizardStep::ExposureTier)
    );
    assert!(journal_path(&layout, engine.session()).is_file());

    let outcome = engine.apply(
        WizardEvent::CloudflareCredentials {
            secrets: cloudflare_secrets(),
            verified: true,
        },
        None,
    )?;
    assert_eq!(
        outcome,
        StepOutcome::Advanced(Some(WizardStep::ScopedSecrets))
    );
    assert!(
        engine
            .session()
            .add_stack_data()
            .is_some_and(|data| secrets_contain_cloudflare(&data.cloudflare_credentials))
    );
    engine.discard()?;
    Ok(())
}

#[test]
fn existing_vault_credentials_satisfy_cloudflare_gate() -> Result<()> {
    let mut vault = VaultData::new();
    for (key, value) in cloudflare_secrets() {
        vault.set_admin(key, value);
    }
    assert!(vault_has_cloudflare(&vault));

    let mut session = WizardSession::start_add_stack("cf-02", 1_700_000_000);
    session.apply_event(
        WizardEvent::SourceSelected {
            stack_name: "web_app".to_owned(),
            source_type: SourceType::Image,
            location: "ghcr.io/example/web:1".to_owned(),
            build_mode: BuildMode::Image,
        },
        None,
    )?;
    session.apply_event(
        WizardEvent::ServicesSelected {
            inspected: sample_inspected(),
            services: vec!["web".to_owned()],
            published_port: 8080,
        },
        None,
    )?;
    let outcome = session.apply_event(
        WizardEvent::ExposureSelected {
            exposure: Exposure::ZeroTrust,
            subdomain: "private".to_owned(),
        },
        Some(&vault),
    )?;
    assert_eq!(
        outcome,
        StepOutcome::Advanced(Some(WizardStep::ScopedSecrets))
    );
    Ok(())
}

#[test]
fn lowercase_vault_cloudflare_keys_satisfy_gate() {
    let mut vault = VaultData::new();
    for (key, value) in cloudflare_secrets() {
        vault.set_admin(key.to_ascii_lowercase(), value);
    }
    assert!(
        vault_has_cloudflare(&vault),
        "lowercase vault Cloudflare keys must satisfy the wizard gate"
    );
}
