use std::fs;

use hl_core::{Manifest, PathLayout, StackConfig};
use hl_inspect::Preset;
use serde_json::{Map, Value};

use super::yaml::{referenced_services, routed_services};

/// Default Docker bridge address pool trusted by reverse-proxied presets.
pub const DEFAULT_PROXY_CIDR: &str = "172.16.0.0/12";

/// Reads the node root domain from the manifest on disk, if present.
pub fn manifest_domain(layout: &PathLayout) -> Option<String> {
    let text = fs::read_to_string(layout.manifest_path()).ok()?;
    let manifest = Manifest::from_toml_str(&text).ok()?;
    Some(manifest.node.domain)
}

/// Injects resolved reverse-proxy environment defaults declared by the stack preset.
pub fn apply_preset_env(
    layout: &PathLayout,
    stack: &StackConfig,
    service: &str,
    domain: Option<&str>,
    body: &mut Map<String, Value>,
) {
    let hosts = route_hosts(stack, domain);
    let Some(host) = hosts.first() else {
        return;
    };
    let Some(preset_name) = stack.preset.as_deref() else {
        return;
    };
    let Ok(Some(preset)) = hl_inspect::find_preset(&layout.presets_dir(), preset_name) else {
        return;
    };
    if !applies_to_service(&preset, stack, service) {
        return;
    }
    let hosts_value = hosts.join(" ");
    let domain_value = domain.unwrap_or("");
    let has_domain = !domain_value.trim().is_empty();
    let env = preset
        .env_templates
        .iter()
        .filter(|template| has_domain || template.key != "OVERWRITECLIURL")
        .map(|template| {
            let value = template
                .template
                .replace("{host}", host)
                .replace("{hosts}", &hosts_value)
                .replace("{domain}", domain_value)
                .replace("{proxy_cidr}", DEFAULT_PROXY_CIDR);
            (template.key.clone(), Value::String(value))
        })
        .collect::<Map<_, _>>();
    if !env.is_empty() {
        merge_environment(body, env);
    }
}

fn merge_environment(body: &mut Map<String, Value>, env: Map<String, Value>) {
    let mut merged = match body.get("environment") {
        Some(Value::Object(existing)) => existing.clone(),
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(|item| match item.split_once('=') {
                Some((key, value)) => (key.to_owned(), Value::String(value.to_owned())),
                None => (item.to_owned(), Value::Null),
            })
            .collect(),
        _ => Map::new(),
    };
    for (key, value) in env {
        merged.entry(key).or_insert(value);
    }
    if !merged.is_empty() {
        body.insert("environment".to_owned(), Value::Object(merged));
    }
}

fn route_hosts(stack: &StackConfig, domain: Option<&str>) -> Vec<String> {
    let domain = domain.map(str::trim).filter(|value| !value.is_empty());
    let mut hosts = Vec::new();
    for route in &stack.routes {
        let subdomain = route.subdomain.trim();
        if subdomain.is_empty() {
            continue;
        }
        let host = match domain {
            Some(domain) => format!("{subdomain}.{domain}"),
            None => subdomain.to_owned(),
        };
        if !hosts.contains(&host) {
            hosts.push(host);
        }
    }
    hosts
}

fn applies_to_service(preset: &Preset, stack: &StackConfig, service: &str) -> bool {
    if referenced_services(stack).contains(preset.service_name()) {
        service == preset.service_name()
    } else {
        routed_services(stack).contains(service)
    }
}
