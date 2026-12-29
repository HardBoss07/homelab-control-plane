//! F-04: per-service runtime `.env` partitioning, modes, wiring, and cleanup.

use std::os::unix::fs::PermissionsExt;

use anyhow::Result;
use hl_core::{BuildMode, Exposure, RouteConfig, SourceType, StackConfig, VolumeMapping};
use hl_docker::render_compose_yaml;
use hl_inspect::stack_env_plan;
use hl_secrets::{StackEnvGuard, VaultData, materialize_stack_service_envs, remove_stack_env};
use homelab_tests::TestEnv;

fn nextcloud_stack() -> StackConfig {
    StackConfig {
        source_type: SourceType::Preset,
        repo: None,
        branch: None,
        preset: Some("nextcloud".to_owned()),
        image: None,
        build_mode: BuildMode::Image,
        auto_deploy: false,
        bypass_under_attack: false,
        secrets: vec![
            "MYSQL_ROOT_PASSWORD".to_owned(),
            "MYSQL_PASSWORD".to_owned(),
            "NEXTCLOUD_ADMIN_PASSWORD".to_owned(),
            "NEXTCLOUD_ADMIN_USER".to_owned(),
        ],
        volumes: vec![
            VolumeMapping {
                container_service: "nextcloud".to_owned(),
                container_path: "/var/www/html".to_owned(),
                host_subpath: "data".to_owned(),
                uid: Some(33),
                gid: Some(33),
            },
            VolumeMapping {
                container_service: "nextcloud_db".to_owned(),
                container_path: "/var/lib/mysql".to_owned(),
                host_subpath: "db".to_owned(),
                uid: Some(999),
                gid: Some(999),
            },
        ],
        routes: vec![RouteConfig {
            subdomain: "cloud".to_owned(),
            path_prefix: None,
            priority: None,
            exposure: Exposure::Public,
            service: "nextcloud".to_owned(),
            port: 80,
        }],
        backup: None,
        update: Default::default(),
    }
}

fn nextcloud_vault() -> VaultData {
    let mut vault = VaultData::new();
    vault.set_stack_secret("nextcloud", "MYSQL_ROOT_PASSWORD", "root-secret-value");
    vault.set_stack_secret("nextcloud", "MYSQL_PASSWORD", "db-secret-value");
    vault.set_stack_secret(
        "nextcloud",
        "NEXTCLOUD_ADMIN_PASSWORD",
        "admin-secret-value",
    );
    vault.set_stack_secret("nextcloud", "NEXTCLOUD_ADMIN_USER", "admin-user-value");
    vault
}

#[test]
fn nextcloud_env_partitions_database_root_password_and_sets_modes() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let stack = nextcloud_stack();
    let vault = nextcloud_vault();
    let keys = stack.secrets.clone();
    let plan = stack_env_plan(layout, "nextcloud", &stack, &keys);

    assert_eq!(
        plan.get("nextcloud").cloned().unwrap_or_default(),
        vec![
            "MYSQL_PASSWORD".to_owned(),
            "NEXTCLOUD_ADMIN_PASSWORD".to_owned(),
            "NEXTCLOUD_ADMIN_USER".to_owned(),
        ]
    );
    assert_eq!(
        plan.get("nextcloud_db").cloned().unwrap_or_default(),
        vec![
            "MYSQL_ROOT_PASSWORD".to_owned(),
            "MYSQL_PASSWORD".to_owned()
        ]
    );

    let paths = materialize_stack_service_envs(layout, "nextcloud", &vault, &plan)?;
    let app = std::fs::read_to_string(paths.get("nextcloud").expect("app env path"))?;
    let db = std::fs::read_to_string(paths.get("nextcloud_db").expect("db env path"))?;

    assert!(app.contains("MYSQL_PASSWORD=db-secret-value"));
    assert!(app.contains("NEXTCLOUD_ADMIN_PASSWORD=admin-secret-value"));
    assert!(!app.contains("MYSQL_ROOT_PASSWORD"));
    assert!(!app.contains("root-secret-value"));
    assert!(db.contains("MYSQL_ROOT_PASSWORD=root-secret-value"));
    assert!(db.contains("MYSQL_PASSWORD=db-secret-value"));
    assert!(!db.contains("NEXTCLOUD_ADMIN_PASSWORD"));
    assert!(!db.contains("admin-secret-value"));

    let dir_mode = std::fs::metadata(layout.stack_env_dir("nextcloud"))?
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(dir_mode, 0o700, "stack env directory must be owner-only");
    for path in paths.values() {
        let mode = std::fs::metadata(path)?.permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "service env file must be owner-only");
    }

    let guard = StackEnvGuard::new(layout.clone(), "nextcloud");
    assert!(layout.stack_env_dir("nextcloud").is_dir());
    drop(guard);
    assert!(
        !layout.stack_env_dir("nextcloud").exists(),
        "the RAII guard must remove the stack env directory"
    );
    remove_stack_env(layout, "nextcloud")?;
    Ok(())
}

#[test]
fn rendered_compose_wires_each_service_env_and_omits_secrets() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let stack = nextcloud_stack();
    let (_, yaml) = render_compose_yaml(layout, "nextcloud", &stack)?;

    let expected_app = layout
        .service_env_file("nextcloud", "nextcloud")
        .to_string_lossy()
        .into_owned();
    let expected_db = layout
        .service_env_file("nextcloud", "nextcloud_db")
        .to_string_lossy()
        .into_owned();
    assert!(
        yaml.contains(&expected_app),
        "standalone compose must reference the app service env file:\n{yaml}"
    );
    assert!(
        yaml.contains(&expected_db),
        "standalone compose must reference the db service env file:\n{yaml}"
    );
    assert!(
        !yaml.contains(&format!(
            "{}/nextcloud.env",
            layout.runtime_env_dir().to_string_lossy()
        )),
        "compose must not reference the legacy shared stack env file:\n{yaml}"
    );
    for secret in ["root-secret-value", "db-secret-value", "admin-secret-value"] {
        assert!(
            !yaml.contains(secret),
            "rendered compose must never embed secret values:\n{yaml}"
        );
    }
    Ok(())
}
