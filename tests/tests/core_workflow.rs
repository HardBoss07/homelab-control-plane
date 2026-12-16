use anyhow::{Context, Result};
use hl_core::{
    BuildMode, Exposure, Manifest, SourceType, VolumeMapping, atomic_write_secret, atomic_write_str,
};
use homelab_tests::TestEnv;

#[test]
fn parses_and_validates_example_manifest() -> Result<()> {
    let raw = include_str!("../../example.homelab.toml");
    let manifest = Manifest::from_toml_str(raw)?;

    assert_eq!(manifest.node.name, "homelab-node-01");
    assert_eq!(manifest.stacks.len(), 3);

    let web_app = manifest
        .stacks
        .get("web_app")
        .context("missing web_app stack in example manifest")?;
    assert_eq!(web_app.source_type, SourceType::Git);
    assert_eq!(web_app.build_mode, BuildMode::Ghcr);
    assert_eq!(web_app.routes.len(), 2);

    let jellyfin = manifest
        .stacks
        .get("jellyfin")
        .context("missing jellyfin stack in example manifest")?;
    assert_eq!(jellyfin.routes[0].exposure, Exposure::Tailscale);

    assert_eq!(web_app.update.mode, hl_core::UpdateMode::PinnedDigest);
    assert!(web_app.update.pre_update_backup);
    assert_eq!(web_app.update.health_timeout_secs, 60);
    assert_eq!(
        jellyfin.update,
        hl_core::UpdatePolicy::default(),
        "stacks without an update block default to manual, no schedule, 60s health window"
    );

    let fp1 = manifest.fingerprint()?;
    let serialized = manifest.to_toml_string()?;
    let reparsed = Manifest::from_toml_str(&serialized)?;
    let fp2 = reparsed.fingerprint()?;
    assert_eq!(fp1, fp2);

    Ok(())
}

#[test]
fn initializes_layout_and_writes_atomically() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();

    assert!(layout.config_dir().is_dir());
    assert!(layout.secrets_dir().is_dir());
    assert!(layout.transactions_dir().is_dir());
    assert!(layout.data_dir().is_dir());

    let target = layout.manifest_path();
    atomic_write_str(&target, "test = true\n")?;
    assert!(target.is_file());
    assert!(!target.with_extension("toml.tmp").exists());

    let secret_target = layout.vault_path();
    atomic_write_secret(&secret_target, b"encrypted-bytes")?;
    assert!(secret_target.is_file());

    Ok(())
}

#[test]
fn ensure_stack_volume_dirs_creates_dirs_for_unprivileged_runs() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let volumes = vec![VolumeMapping {
        container_service: "web".to_owned(),
        container_path: "/var/www/html".to_owned(),
        host_subpath: "data".to_owned(),
        uid: Some(12345),
        gid: Some(12345),
    }];
    layout.ensure_stack_volume_dirs("unprivileged", &volumes)?;
    assert!(layout.stack_data_dir("unprivileged").join("data").is_dir());
    Ok(())
}
