use anyhow::Result;
use hl_core::PathLayout;
use hl_secrets::{VaultIdentity, load_vault, save_vault};
use homelab_tests::TestEnv;

use super::common::sample_vault;

#[test]
fn path_layout_root_is_used_for_all_artifacts() -> Result<()> {
    let env = TestEnv::new()?;
    let root = env.layout().root().join("nested-root");
    let layout = PathLayout::new(&root);
    layout.ensure_base_dirs()?;
    let identity = VaultIdentity::generate();
    let expected_vault = sample_vault();
    save_vault(&layout, &identity, &expected_vault)?;

    let expected_paths = [
        (layout.root().to_path_buf(), root.clone()),
        (layout.manifest_path(), root.join("config/homelab.toml")),
        (layout.vault_path(), root.join("secrets/vault.age")),
        (layout.totp_path(), root.join("secrets/totp.age")),
        (layout.logs_dir(), root.join("logs")),
        (layout.journal_path(), root.join("logs/events.jsonl")),
        (layout.state_path(), root.join("runtime/state.json")),
        (
            layout.traefik_dynamic_path(),
            root.join("runtime/traefik/dynamic.yml"),
        ),
        (
            layout.cloudflared_config_path(),
            root.join("runtime/cloudflared/config.yml"),
        ),
        (
            layout.runtime_stack_dir("web_app"),
            root.join("runtime/stacks/web_app"),
        ),
        (layout.stack_data_dir("web_app"), root.join("data/web_app")),
        (
            layout.stack_staging_dir("web_app"),
            root.join("staging/web_app"),
        ),
        (
            layout.stack_source_dir("web_app"),
            root.join("sources/web_app"),
        ),
        (layout.transactions_dir(), root.join("runtime/transactions")),
        (
            layout.acme_file_path(),
            root.join("data/core-ingress/letsencrypt/acme.json"),
        ),
    ];
    for (actual, expected) in expected_paths {
        assert_eq!(actual, expected);
        assert!(
            actual.starts_with(&root),
            "artifact {} escaped layout root {}",
            actual.display(),
            root.display()
        );
    }
    assert!(
        layout.vault_path().is_file(),
        "vault must be written under the configured root"
    );
    assert!(
        !env.layout().vault_path().exists(),
        "vault must not be written under the default root"
    );

    let loaded = load_vault(&layout, &identity)?;
    assert_eq!(loaded.admin_value("cf_api_token"), Some("admin-token"));
    assert_eq!(
        loaded
            .stack_values("web_app")
            .and_then(|values| values.get("DATABASE_URL"))
            .map(|value| value.as_str()),
        Some("postgres://user:pass@db/app")
    );
    assert_eq!(
        loaded
            .stack_values("other")
            .and_then(|values| values.get("OTHER_SECRET"))
            .map(|value| value.as_str()),
        Some("other-value")
    );
    Ok(())
}
