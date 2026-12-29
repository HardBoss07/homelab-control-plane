//! Per-service runtime `.env` materialization and cleanup.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;

use hl_core::{PathLayout, RUNTIME_ENV_DIR_MODE, atomic_write_secret, chown_handoff};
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
/// explicit plan from `hl_inspect::stack_env_plan`. This wrapper only covers
/// single-service and preset stacks and keeps direct callers working while
/// still writing per-service files rather than a shared one.
#[deprecated(note = "pass hl_inspect::stack_env_plan to materialize_stack_service_envs")]
pub fn materialize_stack_env(
    layout: &PathLayout,
    stack: &str,
    data: &VaultData,
    keys: &[String],
) -> SecretsResult<PathBuf> {
    #[allow(deprecated)]
    let plan = inferred_plan(layout, stack, keys);
    let mut paths = materialize_stack_service_envs(layout, stack, data, &plan)?;
    paths
        .remove(stack)
        .ok_or_else(|| SecretsError::MissingKey(format!("stacks.{stack}.service")))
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
    let root = layout.runtime_env_dir();
    if let Some(parent) = root.parent() {
        fs::create_dir_all(parent).map_err(|source| SecretsError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
        chown_handoff(parent).map_err(secrets_io)?;
    }
    ensure_dir(&root)?;
    let dir = layout.stack_env_dir(stack);
    ensure_dir(&dir)?;
    // Root-invoked apply/init must hand the tmpfs runtime env directory to
    // the homelab service account, otherwise homelab-d cannot traverse it.
    chown_handoff(&root).map_err(secrets_io)?;
    chown_handoff(&dir).map_err(secrets_io)?;
    fs::set_permissions(&root, fs::Permissions::from_mode(RUNTIME_ENV_DIR_MODE))
        .map_err(|source| SecretsError::Io { path: root, source })?;
    fs::set_permissions(&dir, fs::Permissions::from_mode(RUNTIME_ENV_DIR_MODE))
        .map_err(|source| SecretsError::Io { path: dir, source })?;
    Ok(())
}

fn ensure_dir(dir: &std::path::Path) -> SecretsResult<()> {
    use std::io::ErrorKind;
    use std::os::unix::fs::DirBuilderExt;
    match fs::DirBuilder::new().mode(RUNTIME_ENV_DIR_MODE).create(dir) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => Ok(()),
        Err(source) => Err(SecretsError::Io {
            path: dir.to_path_buf(),
            source,
        }),
    }
}

/// Infers a per-service env key plan from the manifest without a Compose parser.
///
/// Contract: this fallback covers single-service and preset stacks using
/// `stack.image` plus manifest routes and volumes. Non-preset multi-service
/// Compose stacks MUST pass an explicit plan produced by
/// `hl_inspect::stack_env_plan` to `materialize_stack_service_envs`.
#[deprecated(note = "pass hl_inspect::stack_env_plan to materialize_stack_service_envs")]
fn inferred_plan(
    layout: &PathLayout,
    stack: &str,
    keys: &[String],
) -> BTreeMap<String, Vec<String>> {
    let mut services = BTreeSet::new();
    let mut route_primary = None;
    let config = hl_core::load_manifest(layout)
        .ok()
        .and_then(|manifest| manifest.stacks.get(stack).cloned());
    let mut stack_image = None;
    if let Some(config) = &config {
        for route in &config.routes {
            if route_primary.is_none() {
                route_primary = Some(route.service.clone());
            }
            services.insert(route.service.clone());
        }
        for volume in &config.volumes {
            services.insert(volume.container_service.clone());
        }
        stack_image = config.image.clone();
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
    let single_service = services.len() == 1;
    let database = services
        .iter()
        .filter(|service| {
            let uses_stack_image = single_service || *service == &primary;
            uses_stack_image && stack_image.as_deref().is_some_and(is_database_image)
        })
        .cloned()
        .collect::<BTreeSet<_>>();
    let mut plan: BTreeMap<String, Vec<String>> = services
        .into_iter()
        .map(|service| (service, Vec::new()))
        .collect();
    let service_names: Vec<String> = plan.keys().cloned().collect();
    for service in service_names {
        let is_primary = service == primary;
        // Inferred database detection is valid only for single-service and
        // preset stacks that use `stack.image`; multi-service Compose stacks
        // rely on the explicit `hl_inspect::stack_env_plan` classification.
        let is_database = database.contains(&service);
        let mut selected = Vec::new();
        for key in keys {
            let include = if matches!(
                key.as_str(),
                "MYSQL_ROOT_PASSWORD"
                    | "MARIADB_ROOT_PASSWORD"
                    | "POSTGRES_PASSWORD"
                    | "POSTGRES_PASSWORD_FILE"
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

fn is_database_image(image: &str) -> bool {
    let repository = image.split('@').next().unwrap_or(image);
    let last_segment = repository.rsplit('/').next().unwrap_or(repository);
    let name = last_segment.split(':').next().unwrap_or(last_segment);
    matches!(
        name.to_ascii_lowercase().as_str(),
        "postgres" | "postgresql" | "mariadb" | "mysql" | "redis"
    )
}
