//! Guarded init-perms rendering: the recursive `chown -R` only runs when the
//! top-level mount owner does not already match the expected numeric uid and
//! gid, so already-correct mounts skip the recursive walk on later startups.

use anyhow::{Context, Result};
use hl_core::{SourceType, VolumeMapping};
use homelab_tests::TestEnv;

use super::stack_config;

#[test]
fn init_perms_script_guards_recursive_chown_with_stat_check() -> Result<()> {
    use hl_docker::render::init_perms::add_init_services;
    use serde_json::{Map, json};

    let env = TestEnv::new()?;
    let layout = env.layout();
    let mut stack = stack_config(SourceType::Git);
    stack.volumes = vec![VolumeMapping {
        container_service: "web".to_owned(),
        container_path: "/data".to_owned(),
        host_subpath: "data".to_owned(),
        uid: Some(1000),
        gid: Some(1000),
    }];

    let mut services = Map::new();
    services.insert("web".to_owned(), json!({ "image": "web:latest" }));

    add_init_services(layout, "user_app", &stack, "alpine:3", &mut services);

    let init = services
        .get("init-perms-web")
        .context("init-perms service must exist")?;
    let script = init["entrypoint"][2].as_str().unwrap_or_default();

    // Errexit keeps a failing guarded chown from being masked.
    assert!(
        script.starts_with("set -e"),
        "unexpected init script prefix: {script}"
    );
    // The top-level mount entry is probed with a numeric ownership stat.
    assert!(
        script.contains("stat -c '%u:%g' /data"),
        "missing ownership probe: {script}"
    );
    // The recursive chown stays behind the stat guard, never unconditional.
    assert!(
        script.contains("!= '1000:1000' ]; then chown -R 1000:1000 /data; fi"),
        "chown must stay behind the stat guard: {script}"
    );
    Ok(())
}

#[test]
fn init_perms_script_uses_uid_only_stat_when_gid_absent() -> Result<()> {
    use hl_docker::render::init_perms::add_init_services;
    use serde_json::{Map, json};

    let env = TestEnv::new()?;
    let layout = env.layout();
    let mut stack = stack_config(SourceType::Git);
    stack.volumes = vec![VolumeMapping {
        container_service: "api".to_owned(),
        container_path: "/api/data".to_owned(),
        host_subpath: "api".to_owned(),
        uid: Some(1001),
        gid: None,
    }];

    let mut services = Map::new();
    services.insert("api".to_owned(), json!({ "image": "api:latest" }));

    add_init_services(layout, "user_app", &stack, "alpine:3", &mut services);

    let init = services
        .get("init-perms-api")
        .context("init-perms service must exist")?;
    let script = init["entrypoint"][2].as_str().unwrap_or_default();

    // Without a gid the probe only compares the numeric uid.
    assert!(
        script.contains("stat -c '%u' /api/data"),
        "missing uid-only ownership probe: {script}"
    );
    assert!(
        script.contains("!= '1001' ]; then chown -R 1001 /api/data; fi"),
        "chown must stay behind the uid guard: {script}"
    );
    Ok(())
}
