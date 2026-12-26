use std::fs;

use hl_core::{Manifest, PROXY_NETWORK, PathLayout, StackConfig};
use hl_inspect::{Preset, PresetEnvTemplate};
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

/// Reads the node proxy CIDR from the manifest on disk, defaulting to the bridge pool.
pub fn manifest_proxy_cidr(layout: &PathLayout) -> String {
    let Some(text) = fs::read_to_string(layout.manifest_path()).ok() else {
        return DEFAULT_PROXY_CIDR.to_owned();
    };
    let Ok(manifest) = Manifest::from_toml_str(&text) else {
        return DEFAULT_PROXY_CIDR.to_owned();
    };
    manifest
        .node
        .proxy_cidr
        .as_deref()
        .map(str::trim)
        .filter(|cidr| !cidr.is_empty())
        .unwrap_or(DEFAULT_PROXY_CIDR)
        .to_owned()
}

/// Reads the node proxy network from the manifest on disk, defaulting to `PROXY_NETWORK`.
pub fn manifest_proxy_network(layout: &PathLayout) -> String {
    let Some(text) = fs::read_to_string(layout.manifest_path()).ok() else {
        return PROXY_NETWORK.to_owned();
    };
    let Ok(manifest) = Manifest::from_toml_str(&text) else {
        return PROXY_NETWORK.to_owned();
    };
    let network = manifest.node.proxy_network.trim();
    if network.is_empty() {
        PROXY_NETWORK.to_owned()
    } else {
        network.to_owned()
    }
}

/// Injects resolved reverse-proxy environment defaults declared by the stack preset.
pub fn apply_preset_env(
    layout: &PathLayout,
    stack: &StackConfig,
    service: &str,
    domain: Option<&str>,
    body: &mut Map<String, Value>,
) {
    let Some(preset_name) = stack.preset.as_deref() else {
        return;
    };
    let Ok(Some(preset)) = hl_inspect::find_preset(&layout.presets_dir(), preset_name) else {
        return;
    };
    if !applies_to_service(&preset, stack, service) {
        return;
    }
    let hosts = route_hosts(stack, domain);
    let host = hosts.first().map(String::as_str).unwrap_or("");
    let has_hosts = !hosts.is_empty();
    let hosts_value = hosts.join(" ");
    let domain_value = domain.unwrap_or("");
    let has_domain = !domain_value.trim().is_empty();
    let primary = effective_primary(&preset, stack, service);
    let proxy_cidr = if preset
        .env_templates
        .iter()
        .any(|template| template.template.contains("{proxy_cidr}"))
    {
        manifest_proxy_cidr(layout)
    } else {
        DEFAULT_PROXY_CIDR.to_owned()
    };
    let mut env = Map::new();
    for (key, value) in preset.static_env(service) {
        if !stack.secrets.iter().any(|secret| secret == key) {
            env.insert(key.to_owned(), Value::String(value.to_owned()));
        }
    }
    for template in &preset.env_templates {
        if template_service(template, &primary) != service {
            continue;
        }
        if !has_domain && template.key == "OVERWRITECLIURL" {
            continue;
        }
        let needs_host =
            template.template.contains("{host}") || template.template.contains("{hosts}");
        if needs_host && !has_hosts {
            continue;
        }
        let value = template
            .template
            .replace("{host}", host)
            .replace("{hosts}", &hosts_value)
            .replace("{domain}", domain_value)
            .replace("{proxy_cidr}", &proxy_cidr);
        env.insert(template.key.clone(), Value::String(value));
    }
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
            || !preset.static_env(service).is_empty()
            || preset
                .env_templates
                .iter()
                .any(|template| template.service.as_deref() == Some(service))
    } else {
        routed_services(stack).contains(service)
    }
}

/// Resolves the primary service name for the stack, falling back to the routed name.
fn effective_primary(preset: &Preset, stack: &StackConfig, service: &str) -> String {
    if referenced_services(stack).contains(preset.service_name()) {
        preset.service_name().to_owned()
    } else {
        service.to_owned()
    }
}

fn template_service<'a>(template: &'a PresetEnvTemplate, primary: &'a str) -> &'a str {
    template.service.as_deref().unwrap_or(primary)
}
