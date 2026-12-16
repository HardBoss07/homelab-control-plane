//! Upstream repository inspection and preset catalog behavior.

#[path = "inspect_workflow/compose_scanner.rs"]
mod compose_scanner;
#[path = "inspect_workflow/dockerfile_user.rs"]
mod dockerfile_user;
#[path = "inspect_workflow/preset_images.rs"]
mod preset_images;

use anyhow::Result;
use hl_inspect::{
    DatabaseEngine, EnvVariable, EnvVariableClass, InspectedSource, ServiceInfo, SourceStrategy,
    builtin_presets, exposed_ports, find_preset, inspect_directory, load_custom_presets,
    parse_compose_str, parse_env_template_str,
};
use homelab_tests::TestEnv;

const COMPOSE_SAMPLE: &str = r#"
services:
  app:
    image: ghcr.io/example/app:1
    ports:
      - "8080:80"
      - target: 8443
        published: 8443
    volumes:
      - app_data:/var/lib/app
      - ./config:/etc/app:ro
  db:
    image: postgres:16
    ports:
      - 5432
    volumes:
      - db_data:/var/lib/postgresql/data
  cache:
    image: redis:7-alpine
"#;

#[test]
fn database_engine_inference_from_images() -> Result<()> {
    assert_eq!(
        DatabaseEngine::from_image("postgres:16"),
        Some(DatabaseEngine::Postgres)
    );
    assert_eq!(
        DatabaseEngine::from_image("docker.io/library/postgres@sha256:abc"),
        Some(DatabaseEngine::Postgres)
    );
    assert_eq!(
        DatabaseEngine::from_image("bitnami/postgresql:15"),
        Some(DatabaseEngine::Postgres)
    );
    assert_eq!(
        DatabaseEngine::from_image("mysql:8.0"),
        Some(DatabaseEngine::Mysql)
    );
    assert_eq!(
        DatabaseEngine::from_image("mariadb:11"),
        Some(DatabaseEngine::Mariadb)
    );
    assert_eq!(
        DatabaseEngine::from_image("redis:7-alpine"),
        Some(DatabaseEngine::Redis)
    );
    assert_eq!(DatabaseEngine::from_image("nginx:latest"), None);
    Ok(())
}

#[test]
fn inspected_source_aggregates_services_ports_and_databases() -> Result<()> {
    let mut source = InspectedSource::new(SourceStrategy::ComposeRepo);

    let mut app = ServiceInfo::new("app", Some("ghcr.io/example/app:1".to_owned()));
    app.ports = vec![8080, 8443];
    let mut db = ServiceInfo::new("db", Some("postgres:16".to_owned()));
    db.ports = vec![5432];
    db.volume_targets = vec!["/var/lib/postgresql/data".to_owned()];
    let cache = ServiceInfo::new("cache", Some("redis:7".to_owned()));

    assert_eq!(db.database, Some(DatabaseEngine::Postgres));
    assert_eq!(app.database, None);

    source.services = vec![app, db, cache];
    source.add_env_key("DATABASE_URL");
    source.add_env_key("");
    source.add_env_key("DATABASE_URL");

    assert_eq!(source.all_ports(), vec![5432, 8080, 8443]);
    assert_eq!(source.database_services().len(), 2);
    assert_eq!(
        source.database_engines(),
        vec![DatabaseEngine::Postgres, DatabaseEngine::Redis]
    );
    assert_eq!(source.env_keys, vec!["DATABASE_URL".to_owned()]);
    Ok(())
}

#[test]
fn compose_parser_detects_services_ports_volumes_and_databases() -> Result<()> {
    let inspected = parse_compose_str(COMPOSE_SAMPLE)?;
    assert_eq!(inspected.strategy, SourceStrategy::ComposeRepo);
    assert_eq!(inspected.services.len(), 3);

    let app = inspected
        .services
        .iter()
        .find(|service| service.name == "app")
        .expect("app service");
    assert_eq!(app.ports, vec![80, 8443]);
    assert_eq!(
        app.volume_targets,
        vec!["/var/lib/app".to_owned(), "/etc/app".to_owned()]
    );
    assert_eq!(
        app.volume_sources,
        vec!["app_data".to_owned(), "./config".to_owned()]
    );

    let db = inspected
        .services
        .iter()
        .find(|service| service.name == "db")
        .expect("db service");
    assert_eq!(db.database, Some(DatabaseEngine::Postgres));
    assert_eq!(db.ports, vec![5432]);
    assert_eq!(
        db.volume_targets,
        vec!["/var/lib/postgresql/data".to_owned()]
    );

    assert_eq!(
        inspected.database_engines(),
        vec![DatabaseEngine::Postgres, DatabaseEngine::Redis]
    );
    Ok(())
}

#[test]
fn env_template_extracts_keys_defaults_and_classes() -> Result<()> {
    let template = r#"
# Database connection string
DATABASE_URL=postgres://app:app@db:5432/app
# Signing key for sessions
JWT_SECRET="change-me"
PUBLIC_URL=https://app.example.com
FEATURE_FLAG=on
EMPTY_VALUE=
"#;

    let variables = parse_env_template_str(template);
    assert_eq!(variables.len(), 5);
    assert_eq!(variables[0].key, "DATABASE_URL");
    assert_eq!(variables[0].class, EnvVariableClass::Database);
    assert_eq!(
        variables[0].comment.as_deref(),
        Some("Database connection string")
    );
    assert_eq!(variables[1].class, EnvVariableClass::Secret);
    assert_eq!(variables[1].default_value.as_deref(), Some("change-me"));
    assert_eq!(variables[2].class, EnvVariableClass::PublicUrl);
    assert_eq!(variables[3].class, EnvVariableClass::General);
    assert_eq!(variables[4].default_value, None);
    assert_eq!(EnvVariable::classify("API_TOKEN"), EnvVariableClass::Secret);
    Ok(())
}

#[test]
fn dockerfile_parser_handles_expose_and_continuations() -> Result<()> {
    let dockerfile = r#"
FROM alpine:3.20
# Expose the web ports
EXPOSE 8080/tcp 9090
EXPOSE \
    7070 \
    7071/udp
CMD ["app"]
"#;
    assert_eq!(exposed_ports(dockerfile), vec![7070, 7071, 8080, 9090]);
    Ok(())
}

#[test]
fn preset_catalog_loads_builtin_and_custom_presets() -> Result<()> {
    let builtins = builtin_presets();
    assert!(builtins.iter().any(|preset| preset.name == "vaultwarden"));
    assert!(builtins.iter().any(|preset| preset.name == "immich"));
    let nextcloud = builtins
        .iter()
        .find(|preset| preset.name == "nextcloud")
        .expect("nextcloud preset");
    assert_eq!(nextcloud.volumes[0].uid, Some(33));
    assert_eq!(nextcloud.volumes[0].gid, Some(33));
    assert_eq!(nextcloud.volumes[0].service, None);
    assert_eq!(
        nextcloud.volumes[1].service.as_deref(),
        Some("nextcloud_db")
    );
    assert_eq!(nextcloud.volumes[1].uid, Some(999));
    assert_eq!(nextcloud.env_templates.len(), 4);

    let env = TestEnv::new()?;
    let custom_path = env.layout().presets_dir().join("custom_app.toml");
    std::fs::write(
        &custom_path,
        r#"
name = "custom_app"
image = "example/custom:1"
ports = [9000]
volumes = [{ host_subpath = "data", container_path = "/data" }]
backup_hook = "pg_dump custom"
"#,
    )?;

    let custom = load_custom_presets(&env.layout().presets_dir())?;
    assert_eq!(custom.len(), 1);
    assert_eq!(custom[0].name, "custom_app");
    assert_eq!(custom[0].service_name(), "custom_app");

    let found = find_preset(&env.layout().presets_dir(), "custom_app")?;
    let preset = found.expect("custom preset");
    let inspected = preset.to_inspected_source();
    assert_eq!(inspected.strategy, SourceStrategy::PresetImage);
    assert_eq!(inspected.services[0].ports, vec![9000]);
    Ok(())
}

#[test]
fn inspect_directory_prefers_compose_and_reads_env_template() -> Result<()> {
    let env = TestEnv::new()?;
    let source_dir = env.layout().stack_source_dir("demo");
    std::fs::create_dir_all(&source_dir)?;
    std::fs::write(source_dir.join("docker-compose.yml"), COMPOSE_SAMPLE)?;
    std::fs::write(
        source_dir.join(".env.example"),
        "DATABASE_URL=\nJWT_SECRET=\nPUBLIC_URL=\n",
    )?;

    let inspected = inspect_directory(&source_dir)?;
    assert_eq!(inspected.strategy, SourceStrategy::ComposeRepo);
    assert_eq!(
        inspected.env_keys,
        vec![
            "DATABASE_URL".to_owned(),
            "JWT_SECRET".to_owned(),
            "PUBLIC_URL".to_owned()
        ]
    );
    Ok(())
}
