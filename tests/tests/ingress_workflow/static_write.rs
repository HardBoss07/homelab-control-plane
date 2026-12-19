use std::time::Duration;

use anyhow::Result;
use hl_ingress::{finalize_core_ingress, write_core_ingress};
use hl_secrets::VaultData;
use homelab_tests::TestEnv;

use super::common::make_manifest;

#[test]
fn unchanged_static_ingress_files_are_not_rewritten() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let manifest = make_manifest();

    write_core_ingress(layout, &manifest, Some("tunnel-123"))?;
    let static_path = layout.traefik_static_path();
    let cloudflared_path = layout.cloudflared_config_path();
    let static_before = std::fs::metadata(&static_path)?.modified()?;
    let cloudflared_before = std::fs::metadata(&cloudflared_path)?.modified()?;

    // A rewrite after this pause lands on a different mtime on coarse filesystems.
    std::thread::sleep(Duration::from_millis(20));
    write_core_ingress(layout, &manifest, Some("tunnel-123"))?;

    assert_eq!(
        std::fs::metadata(&static_path)?.modified()?,
        static_before,
        "unchanged traefik.yml must not be rewritten"
    );
    assert_eq!(
        std::fs::metadata(&cloudflared_path)?.modified()?,
        cloudflared_before,
        "unchanged config.yml must not be rewritten"
    );
    Ok(())
}

#[test]
fn changed_static_ingress_files_are_updated() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let mut manifest = make_manifest();

    write_core_ingress(layout, &manifest, Some("tunnel-123"))?;
    let static_path = layout.traefik_static_path();
    let before = std::fs::metadata(&static_path)?.modified()?;

    std::thread::sleep(Duration::from_millis(20));
    manifest.node.domain = "changed.example.com".to_owned();
    write_core_ingress(layout, &manifest, Some("tunnel-456"))?;

    let static_yaml = std::fs::read_to_string(&static_path)?;
    assert!(static_yaml.contains("admin@changed.example.com"));
    assert_ne!(
        std::fs::metadata(&static_path)?.modified()?,
        before,
        "changed traefik.yml must be rewritten"
    );
    let cloudflared = std::fs::read_to_string(layout.cloudflared_config_path())?;
    assert!(cloudflared.contains("tunnel: tunnel-456"));
    Ok(())
}

#[test]
fn finalize_core_ingress_uses_manifest_cloudflare_key_names() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let mut manifest = make_manifest();
    manifest.ingress.cf_api_token_key = "CUSTOM_CF_TOKEN".to_owned();
    manifest.ingress.cf_tunnel_id_key = "CUSTOM_TUNNEL".to_owned();

    let mut vault = VaultData::new();
    vault.set_admin("custom_cf_token", "manifest-token");
    vault.set_admin("custom_tunnel", "manifest-tunnel");
    finalize_core_ingress(layout, &manifest, &vault)?;

    let cloudflared = std::fs::read_to_string(layout.cloudflared_config_path())?;
    assert!(cloudflared.contains("tunnel: manifest-tunnel"));
    assert_eq!(
        std::fs::read_to_string(layout.cf_dns_token_path())?,
        "manifest-token"
    );
    Ok(())
}
