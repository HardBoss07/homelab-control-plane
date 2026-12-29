use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use hl_backup::{CommandOutput, CommandRunner, CommandSpec, StackBootstrapper};
use hl_core::{
    BackupConfig, BuildMode, IngressConfig, Manifest, NodeConfig, SourceType, StackBackupConfig,
    StackConfig,
};

pub struct LocalRestic {
    repo: PathBuf,
    calls: Mutex<Vec<CommandSpec>>,
}

impl LocalRestic {
    pub fn new(repo: PathBuf) -> Self {
        Self {
            repo,
            calls: Mutex::new(Vec::new()),
        }
    }

    pub fn calls(&self) -> Vec<CommandSpec> {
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
                Some("snapshots") => Ok(CommandOutput::success(
                    br#"[{"id":"latest-snapshot"}]"#.to_vec(),
                )),
                _ => Ok(CommandOutput::success(Vec::new())),
            },
            _ => Ok(CommandOutput::success(Vec::new())),
        }
    }
}

pub struct RecordingBootstrapper {
    calls: Mutex<Vec<String>>,
}

impl RecordingBootstrapper {
    pub fn new() -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
        }
    }

    pub fn calls(&self) -> Vec<String> {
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

pub fn sample_manifest() -> Manifest {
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
            bypass_under_attack: false,
            secrets: vec!["POSTGRES_PASSWORD".to_owned()],
            volumes: Vec::new(),
            routes: Vec::new(),
            backup: Some(StackBackupConfig {
                pre_hook: Some("echo dump-test-data".to_owned()),
            }),
            update: Default::default(),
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
            bypass_under_attack: false,
            secrets: vec!["DATABASE_URL".to_owned()],
            volumes: Vec::new(),
            routes: Vec::new(),
            backup: None,
            update: Default::default(),
        },
    );

    Manifest {
        node: NodeConfig {
            name: "dr-node".into(),
            domain: "example.com".into(),
            tailscale_ip: "100.64.0.9".into(),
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
