//! Offline seam coverage for the CLI remote ingress sync helper.
//!
//! Every command flow funnels through `ingress_sync::sync`, so these tests
//! prove the process-wide offline flag short-circuits the remote stages even
//! when the vault holds complete Cloudflare credentials. No test here may
//! issue a live Cloudflare API request.

use std::collections::BTreeMap;

use anyhow::Result;
use hl_cli::commands::ingress_sync;
use hl_core::{IngressConfig, Manifest, NodeConfig};
use hl_secrets::VaultData;
use homelab_tests::TestEnv;

use super::common::ScriptedPrompt;

fn manifest() -> Manifest {
    Manifest {
        node: NodeConfig {
            name: "node-01".into(),
            domain: "example.com".into(),
            tailscale_ip: "100.64.0.1".into(),
            proxy_network: "proxy-net".into(),
            proxy_cidr: None,
        },
        ingress: IngressConfig {
            provider: "cloudflare".into(),
            cf_api_token_key: "CF_API_TOKEN".into(),
            cf_account_id_key: "CF_ACCOUNT_ID".into(),
            cf_zone_id_key: "CF_ZONE_ID".into(),
            cf_tunnel_id_key: "CF_TUNNEL_ID".into(),
            admin_subdomain: "control".into(),
            reconcile_interval_secs: 60,
            access_emails: Vec::new(),
        },
        backup: None,
        stacks: BTreeMap::new(),
    }
}

fn full_credentials() -> VaultData {
    let mut vault = VaultData::new();
    vault.set_admin("CF_API_TOKEN", "token");
    vault.set_admin("CF_ACCOUNT_ID", "account");
    vault.set_admin("CF_ZONE_ID", "zone");
    vault.set_admin("CF_TUNNEL_ID", "tunnel-123");
    vault
}

#[tokio::test]
async fn remote_sync_skips_while_the_offline_flag_is_set() -> Result<()> {
    // The flag is one-way and monotonic, so this is safe under parallel tests.
    ingress_sync::disable_remote_sync();
    let env = TestEnv::new()?;
    let manifest = manifest();
    let mut prompt = ScriptedPrompt::default();

    let summary = ingress_sync::sync(
        env.layout(),
        &manifest,
        &full_credentials(),
        &mut prompt,
        true,
    )
    .await?;
    assert!(
        summary.is_none(),
        "the offline flag must short-circuit even with complete credentials"
    );
    assert!(
        prompt.messages().is_empty(),
        "a skipped sync must not print a summary: {}",
        prompt.messages()
    );
    Ok(())
}

#[tokio::test]
async fn remote_sync_skips_when_the_vault_has_no_tunnel_id() -> Result<()> {
    const CHILD_ENV: &str = "HL_TUNNEL_ID_GUARD_CHILD";
    if std::env::var_os(CHILD_ENV).is_none() {
        // The offline flag is one-way and lives in this test process, so run
        // the missing-tunnel-id path in a fresh process where it starts unset.
        let exe = std::env::current_exe()?;
        let status = std::process::Command::new(exe)
            .args([
                "--exact",
                "ingress_sync::remote_sync_skips_when_the_vault_has_no_tunnel_id",
                "--nocapture",
            ])
            .env(CHILD_ENV, "1")
            .status()?;
        assert!(
            status.success(),
            "isolated missing-tunnel-id test failed with {status}"
        );
        return Ok(());
    }

    assert!(
        !ingress_sync::remote_sync_disabled(),
        "isolated process must start with remote sync enabled"
    );
    let env = TestEnv::new()?;
    let manifest = manifest();
    let mut prompt = ScriptedPrompt::default();
    let mut vault = VaultData::new();
    vault.set_admin("CF_API_TOKEN", "token");
    vault.set_admin("CF_ACCOUNT_ID", "account");
    vault.set_admin("CF_ZONE_ID", "zone");

    let summary = ingress_sync::sync(env.layout(), &manifest, &vault, &mut prompt, false).await?;
    assert!(
        summary.is_none(),
        "a vault without a tunnel id skips the remote stages"
    );
    assert!(
        prompt.messages().is_empty(),
        "a skipped sync must not print a summary: {}",
        prompt.messages()
    );
    Ok(())
}
