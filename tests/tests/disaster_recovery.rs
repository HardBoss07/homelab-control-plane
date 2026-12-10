//! Deterministic backup, bundle export, wipe, and bootstrap restore parity.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::Result;
use hl_backup::{
    BackupCredentials, CommandOutput, CommandRunner, CommandSpec, StackBootstrapper,
    bootstrap_restore, run_backup,
};
use hl_core::{
    BackupConfig, BuildMode, IngressConfig, Manifest, NodeConfig, SourceType, StackBackupConfig,
    StackConfig, atomic_write, atomic_write_str,
};
use hl_ingress::check_local_drift;
use hl_secrets::{
    TotpSeed, VaultData, export_recovery_bundle, import_recovery_bundle, save_vault, store_totp,
    vault_identity,
};
use homelab_tests::TestEnv;
use zeroize::Zeroizing;

struct LocalRestic {
    repo: PathBuf,
    calls: Mutex<Vec<CommandSpec>>,
}

impl LocalRestic {
    fn new(repo: PathBuf) -> Self {
        Self {
            repo,
            calls: Mutex::new(Vec::new()),
        }
    }

    fn calls(&self) -> Vec<CommandSpec> {
        self.calls
            .lock()
            .map(|calls| calls.clone())
            .unwrap_or_default()
    }
}

impl CommandRunner for LocalRestic {
    fn run(&self, command: &CommandSpec) -> hl_backup::BackupResult<CommandOutput> {
        if let Ok(mut calls) = self.calls.lock() {
            calls.push(command.clone());
        }
        match command.program.as_str() {
            "sh" => Ok(CommandOutput::success(b"dump-test-data".to_vec())),
            "restic" => match command.args.first().map(String::as_str) {
                Some("backup") => {
                    copy_dir(Path::new(&command.args[1]), &self.repo.join("data"))?;
                    copy_dir(Path::new(&command.args[2]), &self.repo.join("staging"))?;
                    Ok(CommandOutput::success(Vec::new()))
                }
                Some("restore") => {
                    let target = command
                        .args
                        .iter()
                        .position(|arg| arg == "--target")
                        .and_then(|index| command.args.get(index + 1))
                        .ok_or_else(|| hl_backup::BackupError::CommandFailed {
                            stack: "<restore>".into(),
                            program: "restic".into(),
                            detail: "restore command has no --target".into(),
                        })?;
                    let target = Path::new(target);
                    copy_dir(&self.repo.join("data"), &target.join("data"))?;
                    copy_dir(&self.repo.join("staging"), &target.join("staging"))?;
                    Ok(CommandOutput::success(Vec::new()))
                }
                Some("forget") => Ok(CommandOutput::success(Vec::new())),
                _ => Ok(CommandOutput::success(Vec::new())),
            },
            _ => Ok(CommandOutput::success(Vec::new())),
        }
    }
}

struct RecordingBootstrapper {
    calls: Mutex<Vec<String>>,
}

impl RecordingBootstrapper {
    fn new() -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
        }
    }

    fn calls(&self) -> Vec<String> {
        self.calls
            .lock()
            .map(|calls| calls.clone())
            .unwrap_or_default()
    }
}

impl StackBootstrapper for RecordingBootstrapper {
    fn boot(&self, stack: &str) -> hl_backup::BackupResult<()> {
        if let Ok(mut calls) = self.calls.lock() {
            calls.push(stack.to_owned());
        }
        Ok(())
    }
}

fn sample_manifest() -> Manifest {
    let mut stacks = BTreeMap::new();
    stacks.insert(
        "db".to_owned(),
        StackConfig {
            source_type: SourceType::Image,
            repo: None,
            branch: None,
            preset: None,
            image: Some("postgres:16".to_owned()),
            build_mode: BuildMode::Image,
            auto_deploy: false,
            secrets: vec!["POSTGRES_PASSWORD".to_owned()],
            volumes: Vec::new(),
            routes: Vec::new(),
            backup: Some(StackBackupConfig {
                pre_hook: Some("echo dump-test-data".to_owned()),
            }),
        },
    );
    stacks.insert(
        "app".to_owned(),
        StackConfig {
            source_type: SourceType::Image,
            repo: None,
            branch: None,
            preset: None,
            image: Some("ghcr.io/example/app:1".to_owned()),
            build_mode: BuildMode::Image,
            auto_deploy: false,
            secrets: vec!["DATABASE_URL".to_owned()],
            volumes: Vec::new(),
            routes: Vec::new(),
            backup: None,
        },
    );

    Manifest {
        node: NodeConfig {
            name: "dr-node".into(),
            domain: "example.com".into(),
            tailscale_ip: "100.64.0.9".into(),
            proxy_network: "proxy-net".into(),
        },
        ingress: IngressConfig {
            provider: "cloudflare".into(),
            cf_api_token_key: "CF_API_TOKEN".into(),
            cf_account_id_key: "CF_ACCOUNT_ID".into(),
            cf_zone_id_key: "CF_ZONE_ID".into(),
            cf_tunnel_id_key: "CF_TUNNEL_ID".into(),
            reconcile_interval_secs: 60,
        },
        backup: Some(BackupConfig {
            enabled: true,
            repository_key: "RESTIC_REPOSITORY".into(),
            password_key: "RESTIC_PASSWORD".into(),
            schedule: "0 3 * * *".into(),
            keep_daily: 7,
            keep_weekly: 5,
            keep_monthly: 12,
        }),
        stacks,
    }
}

fn copy_dir(source: &Path, target: &Path) -> hl_backup::BackupResult<()> {
    if !source.is_dir() {
        return Ok(());
    }
    let source_path = source.to_path_buf();
    std::fs::create_dir_all(target).map_err(|source| hl_backup::BackupError::Io {
        path: target.to_path_buf(),
        source,
    })?;
    for entry in std::fs::read_dir(source).map_err(|source| hl_backup::BackupError::Io {
        path: source_path.clone(),
        source,
    })? {
        let entry = entry.map_err(|source| hl_backup::BackupError::Io {
            path: source_path.clone(),
            source,
        })?;
        let path = entry.path();
        let destination = target.join(entry.file_name());
        if path.is_dir() {
            copy_dir(&path, &destination)?;
        } else {
            std::fs::copy(&path, &destination).map_err(|source| hl_backup::BackupError::Io {
                path: destination.clone(),
                source,
            })?;
        }
    }
    Ok(())
}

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

    assert!(layout.runtime_stack_dir("db").join(".env").is_file());
    assert!(layout.runtime_stack_dir("app").join(".env").is_file());
    assert!(matches!(
        check_local_drift(layout, &restored_manifest)?,
        hl_ingress::DriftStatus::InSync { .. }
    ));

    let content = std::fs::read_to_string(layout.runtime_stack_dir("app").join(".env"))?;
    assert!(content.contains("DATABASE_URL="));
    assert!(!content.contains("POSTGRES_PASSWORD"));
    Ok(())
}
