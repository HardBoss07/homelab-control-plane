//! Service-scoped runtime environment key planning for rendered stacks.

use std::collections::{BTreeMap, BTreeSet};

use hl_core::{PathLayout, SourceType, StackConfig};

use crate::model::DatabaseEngine;
use crate::presets::{Preset, find_preset};

/// Returns the sorted Compose services rendered for a stack.
#[must_use]
pub fn stack_services(stack_name: &str, stack: &StackConfig) -> Vec<String> {
    let mut services = BTreeSet::new();
    for route in &stack.routes {
        if !route.service.trim().is_empty() {
            services.insert(route.service.clone());
        }
    }
    for volume in &stack.volumes {
        if !volume.container_service.trim().is_empty() {
            services.insert(volume.container_service.clone());
        }
    }
    if services.is_empty() {
        services.insert(stack_name.to_owned());
    }
    services.into_iter().collect()
}

/// Returns the database companion service for a preset, if one exists.
#[must_use]
pub fn preset_database_service(preset: &Preset) -> Option<String> {
    for volume in &preset.volumes {
        let Some(service) = volume.service.as_deref() else {
            continue;
        };
        let Some(image) = volume.image.as_deref() else {
            continue;
        };
        if matches!(
            DatabaseEngine::from_image(image),
            Some(DatabaseEngine::Mariadb | DatabaseEngine::Mysql | DatabaseEngine::Postgres)
        ) {
            return Some(service.to_owned());
        }
    }
    if matches!(
        DatabaseEngine::from_image(&preset.image),
        Some(DatabaseEngine::Mariadb | DatabaseEngine::Mysql | DatabaseEngine::Postgres)
    ) {
        Some(preset.service_name().to_owned())
    } else {
        None
    }
}

/// Plans which vault keys are materialized into each service `.env` file.
///
/// Preset metadata determines the primary application service and database
/// companions. Database-only credentials are excluded from the application
/// container. Non-preset stacks keep every requested key on every service
/// because no service metadata exists to partition it.
#[must_use]
pub fn stack_env_plan(
    layout: &PathLayout,
    stack_name: &str,
    stack: &StackConfig,
    keys: &[String],
) -> BTreeMap<String, Vec<String>> {
    let services = stack_services(stack_name, stack);
    let mut plan: BTreeMap<String, Vec<String>> =
        services.iter().map(|service| (service.clone(), Vec::new())).collect();
    let preset = if stack.source_type == SourceType::Preset {
        stack
            .preset
            .as_deref()
            .and_then(|name| find_preset(&layout.presets_dir(), name).ok().flatten())
    } else {
        None
    };
    let Some(preset) = preset else {
        for service in &services {
            if let Some(entry) = plan.get_mut(service) {
                entry.extend(keys.iter().cloned());
            }
        }
        return plan;
    };
    let primary = primary_service(&preset, stack_name, stack, &services);
    for service in &services {
        for key in keys {
            if service_receives_key(&preset, &primary, service, key) {
                if let Some(entry) = plan.get_mut(service) {
                    entry.push(key.clone());
                }
            }
        }
    }
    plan
}

fn primary_service(
    preset: &Preset,
    stack_name: &str,
    stack: &StackConfig,
    services: &[String],
) -> String {
    let preset_primary = preset.service_name();
    if services.iter().any(|service| service == preset_primary) {
        return preset_primary.to_owned();
    }
    if let Some(route) = stack
        .routes
        .iter()
        .map(|route| route.service.as_str())
        .find(|service| services.iter().any(|name| name == service))
    {
        return route.to_owned();
    }
    if services.iter().any(|service| service == stack_name) {
        return stack_name.to_owned();
    }
    services
        .first()
        .cloned()
        .unwrap_or_else(|| stack_name.to_owned())
}

fn service_receives_key(preset: &Preset, primary: &str, service: &str, key: &str) -> bool {
    let engine = service_engine(preset, service);
    if matches!(key, "MYSQL_ROOT_PASSWORD" | "MARIADB_ROOT_PASSWORD") {
        return matches!(engine, Some(DatabaseEngine::Mariadb | DatabaseEngine::Mysql));
    }
    if matches!(key, "POSTGRES_PASSWORD" | "POSTGRES_PASSWORD_FILE") {
        return matches!(engine, Some(DatabaseEngine::Postgres));
    }
    if matches!(key, "MYSQL_PASSWORD" | "MARIADB_PASSWORD") {
        return service == primary
            || matches!(engine, Some(DatabaseEngine::Mariadb | DatabaseEngine::Mysql));
    }
    service == primary
}

fn service_engine(preset: &Preset, service: &str) -> Option<DatabaseEngine> {
    if service == preset.service_name() {
        return DatabaseEngine::from_image(&preset.image);
    }
    preset
        .volumes
        .iter()
        .find(|volume| volume.service.as_deref() == Some(service))
        .and_then(|volume| volume.image.as_deref())
        .and_then(DatabaseEngine::from_image)
}
