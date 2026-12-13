use anyhow::Result;
use hl_backup::{BackupCredentials, bootstrap_restore, run_backup};
use hl_cli::commands::backup::restore_core_ingress;
use hl_core::{Manifest, atomic_write, atomic_write_secret, atomic_write_str};
use hl_ingress::check_local_drift;
use hl_secrets::{
    TotpSeed, VaultData, export_recovery_bundle, import_recovery_bundle, save_vault, store_totp,
    vault_identity,
};
use homelab_tests::TestEnv;
use zeroize::Zeroizing;

use super::support::{LocalRestic, RecordingBootstrapper, sample_manifest};

#[test]
fn wipe_and_restore_preserves_data_config_and_routes() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let manifest = sample_manifest();
    let manifest_text = manifest.to_toml_string()?;
    atomic_write_str(&layout.manifest_path(), &manifest_text)?;

    let identity = vault_identity();
    let seed = TotpSeed::generate();
    store_totp(layout, &identity, &seed)?;
    let mut vault = VaultData::new();
    vault.set_stack_secret("db", "POSTGRES_PASSWORD", "db-secret");
    vault.set_stack_secret("app", "DATABASE_URL", "postgres://db/app");
    vault.set_admin("RESTIC_REPOSITORY", "local:/repo");
    vault.set_admin("RESTIC_PASSWORD", "restic-secret");
    save_vault(layout, &identity, &vault)?;

    atomic_write(
        &layout.stack_data_dir("db").join("postgres.bin"),
        b"\x00db-bytes",
    )?;
    atomic_write(
        &layout.stack_data_dir("app").join("uploads/a.txt"),
        b"hello",
    )?;
    atomic_write(
        &layout.stack_data_dir("app").join("uploads/b.txt"),
        b"world",
    )?;

    let workspace = tempfile::TempDir::new()?;
    let runner = LocalRestic::new(workspace.path().join("repo"));
    let credentials = BackupCredentials::new("local:/repo", "restic-secret")?;

    let report = run_backup(layout, &manifest, &credentials, &runner)?;
    assert_eq!(report.stacks_hooked, vec!["db".to_owned()]);
    assert!(report.staging_purged);
    assert!(report.pruned);
    assert!(!layout.stack_staging_dir("db").exists());
    assert!(runner.calls().iter().any(|call| {
        call.program == "restic" && call.args.first().map(String::as_str) == Some("backup")
    }));
    assert!(
        runner.calls().iter().any(|call| {
            call.program == "restic" && call.args.first().map(String::as_str) == Some("snapshots")
        }),
        "backup must verify a snapshot before purging staging"
    );

    let hook = runner
        .calls()
        .into_iter()
        .find(|call| call.program == "sh")
        .ok_or_else(|| anyhow::anyhow!("pre-hook command missing"))?;
    assert!(
        hook.env.iter().any(|(key, _)| key == "STAGING_DIR"),
        "pre-hooks must receive STAGING_DIR"
    );
    assert!(
        hook.env
            .iter()
            .any(|(key, value)| key == "COMPOSE_PROJECT_NAME" && value == "db"),
        "pre-hooks must receive the stack compose project name"
    );

    let passphrase = Zeroizing::new("bundle-passphrase".to_owned());
    let now = 1_700_000_000_u64;
    let code = seed.generate_code("Homelab Control Plane", "admin", now)?;
    let bundle = workspace.path().join("recovery.age");
    export_recovery_bundle(layout, &identity, &passphrase, &code, now, &bundle)?;
    assert!(bundle.is_file());

    std::fs::remove_dir_all(layout.data_dir())?;
    std::fs::remove_dir_all(layout.runtime_dir())?;
    std::fs::remove_dir_all(layout.config_dir())?;
    std::fs::remove_dir_all(layout.secrets_dir())?;
    layout.ensure_base_dirs()?;

    import_recovery_bundle(layout, &identity, &bundle, &passphrase, &code, now)?;
    let restored_text = std::fs::read_to_string(layout.manifest_path())?;
    let restored_manifest = Manifest::from_toml_str(&restored_text)?;
    assert_eq!(
        restored_manifest.fingerprint()?,
        manifest.fingerprint()?,
        "manifest fingerprint must survive the bundle round-trip"
    );

    let restored_vault = hl_secrets::load_vault(layout, &identity)?;
    let bootstrapper = RecordingBootstrapper::new();
    let report = bootstrap_restore(
        layout,
        &restored_manifest,
        &restored_vault,
        &credentials,
        &runner,
        &bootstrapper,
        Some("latest"),
    )?;

    assert_eq!(report.snapshot, "latest");
    assert_eq!(report.boot_order, vec!["db".to_owned(), "app".to_owned()]);
    assert_eq!(report.env_files, 2);
    assert_eq!(
        bootstrapper.calls(),
        vec!["db".to_owned(), "app".to_owned()]
    );

    assert_eq!(
        std::fs::read(layout.stack_data_dir("db").join("postgres.bin"))?,
        b"\x00db-bytes"
    );
    assert_eq!(
        std::fs::read(layout.stack_data_dir("app").join("uploads/a.txt"))?,
        b"hello"
    );
    assert_eq!(
        std::fs::read(layout.stack_data_dir("app").join("uploads/b.txt"))?,
        b"world"
    );
    assert_eq!(
        std::fs::read(layout.stack_staging_dir("db").join("pre_hook.sql"))?,
        b"dump-test-data"
    );

    assert!(layout.runtime_env_dir().join("db.env").is_file());
    assert!(layout.runtime_env_dir().join("app.env").is_file());
    assert!(matches!(
        check_local_drift(layout, &restored_manifest)?,
        hl_ingress::DriftStatus::InSync { .. }
    ));

    let content = std::fs::read_to_string(layout.runtime_env_dir().join("app.env"))?;
    assert!(content.contains("DATABASE_URL="));
    assert!(!content.contains("POSTGRES_PASSWORD"));
    Ok(())
}

#[test]
fn recovery_bundle_preserves_cloudflared_credentials_with_secret_mode() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let identity = vault_identity();
    let seed = TotpSeed::generate();
    store_totp(layout, &identity, &seed)?;

    let credentials =
        br#"{"AccountTag":"account","TunnelSecret":"secret","TunnelID":"tunnel-abc"}"#;
    atomic_write_secret(&layout.cloudflared_credentials_path(), credentials)?;

    let workspace = tempfile::TempDir::new()?;
    let passphrase = Zeroizing::new("bundle-passphrase".to_owned());
    let now = 1_700_000_100_u64;
    let code = seed.generate_code("Homelab Control Plane", "admin", now)?;
    let bundle = workspace.path().join("recovery.age");
    export_recovery_bundle(layout, &identity, &passphrase, &code, now, &bundle)?;

    std::fs::remove_file(layout.cloudflared_credentials_path())?;
    import_recovery_bundle(layout, &identity, &bundle, &passphrase, &code, now)?;

    let restored = layout.cloudflared_credentials_path();
    assert_eq!(std::fs::read(&restored)?, credentials.to_vec());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&restored)?.permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "restored credentials must stay private");
    }
    Ok(())
}

#[test]
fn bootstrap_restore_rerenders_core_ingress_and_cf_token() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let manifest = sample_manifest();
    let mut vault = VaultData::new();
    vault.set_admin("CF_API_TOKEN", "cf-token-value");
    vault.set_admin("CF_TUNNEL_ID", "tunnel-abc");

    restore_core_ingress(layout, &manifest, &vault)?;

    assert!(layout.traefik_static_path().is_file());
    assert!(layout.traefik_dynamic_path().is_file());
    assert!(layout.cloudflared_config_path().is_file());
    let cloudflared = std::fs::read_to_string(layout.cloudflared_config_path())?;
    assert!(cloudflared.contains("tunnel: tunnel-abc"));
    assert_eq!(
        std::fs::read_to_string(layout.cf_dns_token_path())?,
        "cf-token-value"
    );
    Ok(())
}
