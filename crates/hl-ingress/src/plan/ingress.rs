//! Traefik router, service, and middleware diff against the live file.

use std::collections::BTreeMap;

use hl_core::{Manifest, PathLayout};
use serde::Serialize;

use crate::error::{IngressError, IngressResult};
use crate::traefik::{DynamicConfig, HttpConfig, compile_dynamic};

/// Traefik router, service, and middleware differences.
#[derive(Debug, Clone, Default, Serialize)]
pub struct IngressPlan {
    pub current_present: bool,
    pub routers_added: Vec<String>,
    pub routers_removed: Vec<String>,
    pub routers_changed: Vec<String>,
    pub services_added: Vec<String>,
    pub services_removed: Vec<String>,
    pub services_changed: Vec<String>,
    pub middlewares_added: Vec<String>,
    pub middlewares_removed: Vec<String>,
    pub middlewares_changed: Vec<String>,
}

impl IngressPlan {
    /// Returns true when no router, service, or middleware differs.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.routers_added.is_empty()
            && self.routers_removed.is_empty()
            && self.routers_changed.is_empty()
            && self.services_added.is_empty()
            && self.services_removed.is_empty()
            && self.services_changed.is_empty()
            && self.middlewares_added.is_empty()
            && self.middlewares_removed.is_empty()
            && self.middlewares_changed.is_empty()
    }
}

/// Compiles the desired Traefik config and diffs it against `dynamic.yml`.
/// A missing file is the normal first-run state and plans against an empty
/// baseline; a corrupt or unreadable file fails the plan instead of
/// collapsing into `current_present: false` and reporting every entry new.
pub fn plan_ingress_diff(layout: &PathLayout, manifest: &Manifest) -> IngressResult<IngressPlan> {
    let desired = compile_dynamic(manifest)?;
    let path = layout.traefik_dynamic_path();
    let current = match std::fs::read_to_string(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => {
            return Err(IngressError::Io {
                path,
                source: error,
            });
        }
        Ok(text) => {
            Some(serde_yaml_ng::from_str::<DynamicConfig>(&text).map_err(IngressError::Yaml)?)
        }
    };
    let current_present = current.is_some();
    let current = current.unwrap_or(DynamicConfig {
        http: HttpConfig {
            routers: BTreeMap::new(),
            services: BTreeMap::new(),
            middlewares: BTreeMap::new(),
        },
    });
    let routers = diff(&current.http.routers, &desired.http.routers);
    let services = diff(&current.http.services, &desired.http.services);
    let middlewares = diff(&current.http.middlewares, &desired.http.middlewares);
    Ok(IngressPlan {
        current_present,
        routers_added: routers.0,
        routers_removed: routers.1,
        routers_changed: routers.2,
        services_added: services.0,
        services_removed: services.1,
        services_changed: services.2,
        middlewares_added: middlewares.0,
        middlewares_removed: middlewares.1,
        middlewares_changed: middlewares.2,
    })
}

fn diff<T: PartialEq>(
    current: &BTreeMap<String, T>,
    desired: &BTreeMap<String, T>,
) -> (Vec<String>, Vec<String>, Vec<String>) {
    let added = desired
        .keys()
        .filter(|key| !current.contains_key(*key))
        .cloned()
        .collect();
    let removed = current
        .keys()
        .filter(|key| !desired.contains_key(*key))
        .cloned()
        .collect();
    let changed = desired
        .iter()
        .filter(|(key, value)| current.get(*key).is_some_and(|existing| existing != *value))
        .map(|(key, _)| key.clone())
        .collect();
    (added, removed, changed)
}
