//! Per-service runtime `.env` materialization and cleanup.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;

use hl_core::{PathLayout, RUNTIME_ENV_DIR_MODE, atomic_write_secret};
use zeroize::Zeroizing;

use crate::env_writer::render_env_file;
use crate::error::{SecretsError, SecretsResult};
use crate::vault::secrets_io;
use crate::vault_model::VaultData;

/// Materializes one `.env` file per service under `<runtime-env>/<stack>/`.
///
/// Parent directories are tightened to `0700` and each file is written with
/// mode `0600` at open. Every service in `plan` receives a file, even when its
/// key list is empty, so rendered Compose `env_file` entries always resolve.
pub fn materialize_stack_service_envs(
    layout: &PathLayout,
    stack: &str,
    data: &VaultData,
    plan: &BTreeMap<String, Vec<String>>,
) -> SecretsResult<BTreeMap<String, PathBuf>> {
    let empty = BTreeMap::new();
    let values = match data.stack_values(stack) {
        Some(values) => values,
        None if plan.values().all(Vec::is_empty) => &empty,
        None => return Err(SecretsError::MissingKey(format!("stacks.{stack}"))),
    };

    let mut rendered = BTreeMap::new();
    for (service, keys) in plan {
        let mut seen = BTreeSet::new();
        let mut entries = Vec::with_capacity(keys.len());
        for key in keys {
            if !seen.insert(key.as_str()) {
                continue;
            }
            let value = values
                .get(key)
                .ok_or_else(|| SecretsError::MissingKey(format!("stacks.{stack}.{key}")))?;
            entries.push((key.clone(), value.as_str()));
        }
        rendered.insert(service.clone(), Zeroizing::new(render_env_file(&entries)?));
    }

    ensure_stack_env_dir(layout, stack)?;
    let mut paths = BTreeMap::new();
    for (service, contents) in rendered {
        let target = layout.service_env_file(stack, service.as_str());
        if let Err(error) = atomic_write_secret(&target, contents.as_bytes()) {
            let _ = remove_stack_env(layout, stack);
            return Err(secrets_io(error));
        }
        paths.insert(service, target);
    }
    Ok(paths)
}

/// Backwards-compatible single-stack materializer that infers services from the manifest.
///
/// Production deploy paths call `materialize_stack_service_envs` with an
/// explicit plan from `hl_inspect::stack_env_plan`. This wrapper keeps direct
/// callers working and still writes per-service files rather than a shared one.
pub fn materialize_stack_env(
    layout: &PathLayout,
    stack: &str,
    data: &VaultData,
    keys: &[String],
) -> SecretsResult<PathBuf> {
    let plan = inferred_plan(layout, stack, keys);
    let mut paths = materialize_stack_service_envs(layout, stack, data, &plan)?;
    if let Some(path) = paths.remove(stack) {
        return Ok(path);
    }
    paths
        .into_values()
        .next()
        .ok_or_else(|| SecretsError::MissingKey(format!("stacks.{stack}")))
}

/// Removes the per-stack runtime env directory and any legacy shared file.
pub fn remove_stack_env(layout: &PathLayout, stack: &str) -> SecretsResult<()> {
    let directory = layout.stack_env_dir(stack);
    match fs::remove_dir_all(&directory) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(source) => {
            return Err(SecretsError::Io {
                path: directory,
                source,
            });
        }
    }
    let legacy = layout.stack_env_file(stack);
    match fs::remove_file(&legacy) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(SecretsError::Io {
            path: legacy,
            source,
        }),
    }
}

fn ensure_stack_env_dir(layout: &PathLayout, stack: &str) -> SecretsResult<()> {
    use std::os::unix::fs::PermissionsExt;
    for dir in [layout.runtime_env_dir(), layout.stack_env_dir(stack)] {
        fs::create_dir_all(&dir).map_err(|source| SecretsError::Io {
            path: dir.clone(),
            source,
        })?;
        fs::set_permissions(&dir, fs::Permissions::from_mode(RUNTIME_ENV_DIR_MODE)).map_err(
            |source| SecretsError::Io {
                path: dir,
                source,
            },
        )?;
    }
    Ok(())
}

fn inferred_plan(
    layout: &PathLayout,
    stack: &str,
    keys: &[String],
) -> BTreeMap<String, Vec<String>> {
    let mut services = BTreeSet::new();
    let mut route_primary = None;
    if let Ok(manifest) = hl_core::load_manifest(layout)
        && let Some(config) = manifest.stacks.get(stack)
    {
        for route in &config.routes {
            if route_primary.is_none() {
                route_primary = Some(route.service.clone());
            }
            services.insert(route.service.clone());
        }
        for volume in &config.volumes {
            services.insert(volume.container_service.clone());
        }
    }
    if services.is_empty() {
        services.insert(stack.to_owned());
    }
    let primary = match route_primary {
        Some(service) if services.contains(&service) => service,
        _ if services.contains(stack) => stack.to_owned(),
        _ => services
            .iter()
            .next()
            .cloned()
            .unwrap_or_else(|| stack.to_owned()),
    };
    let database = services
        .iter()
        .filter(|service| is_database_service(service))
        .cloned()
        .collect::<BTreeSet<_>>();
    let mut plan: BTreeMap<String, Vec<String>> =
        services.into_iter().map(|service| (service, Vec::new())).collect();
    let service_names: Vec<String> = plan.keys().cloned().collect();
    for service in service_names {
        let is_primary = service == primary;
        let is_database = database.contains(&service);
        let mut selected = Vec::new();
        for key in keys {
            let include = if matches!(key.as_str(), "MYSQL_ROOT_PASSWORD" | "MARIADB_ROOT_PASSWORD")
            {
                is_database
            } else if matches!(
                key.as_str(),
                "POSTGRES_PASSWORD" | "POSTGRES_PASSWORD_FILE"
            ) {
                is_database
            } else if matches!(key.as_str(), "MYSQL_PASSWORD" | "MARIADB_PASSWORD") {
                is_primary || is_database
            } else {
                is_primary
            };
            if include {
                selected.push(key.clone());
            }
        }
        if let Some(entry) = plan.get_mut(&service) {
            *entry = selected;
        }
    }
    plan
}

fn is_database_service(service: &str) -> bool {
    let name = service.to_ascii_lowercase();
    name.contains("db")
        || name.contains("database")
        || name.contains("mysql")
        || name.contains("mariadb")
        || name.contains("postgres")
}
