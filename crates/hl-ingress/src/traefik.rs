use std::collections::BTreeMap;
use std::path::PathBuf;

use hl_core::{Exposure, Manifest, PathLayout, RouteConfig, atomic_write_str};
use serde::{Deserialize, Serialize};

use crate::error::{IngressError, IngressResult};
/// Name of the shared security header middleware in the file provider.
pub const SECURITY_MIDDLEWARE: &str = "security-headers";
/// Entry point for Cloudflare-fronted public and Zero Trust traffic.
pub const WEBSECURE_ENTRYPOINT: &str = "websecure";
/// Entry point reserved for Tailscale-only traffic.
pub const TAILSCALE_ENTRYPOINT: &str = "tailscale";
/// ACME certificate resolver backed by Cloudflare DNS-01.
pub const CERT_RESOLVER: &str = "cloudflare";

/// Traefik file-provider configuration document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DynamicConfig {
    pub http: HttpConfig,
}

/// HTTP routers, services, and middlewares.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HttpConfig {
    pub routers: BTreeMap<String, Router>,
    pub services: BTreeMap<String, Service>,
    pub middlewares: BTreeMap<String, Middleware>,
}

/// Traefik router definition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Router {
    pub rule: String,
    pub entry_points: Vec<String>,
    pub service: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub middlewares: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tls: Option<RouterTls>,
}

/// Per-router TLS settings resolved by the Cloudflare DNS-01 resolver.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouterTls {
    pub cert_resolver: String,
}

/// Traefik service definition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Service {
    pub load_balancer: LoadBalancer,
}

/// Load balancer with one container backend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoadBalancer {
    pub servers: Vec<BackendServer>,
}

/// Single backend URL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackendServer {
    pub url: String,
}

/// Middleware wrapper.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Middleware {
    pub headers: Headers,
}

/// Security response headers applied to every routed service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Headers {
    pub sts_seconds: u64,
    pub force_sts_header: bool,
    pub content_type_nosniff: bool,
    pub custom_frame_options_value: String,
}

/// Returns the static entrypoint address that binds Tailscale traffic to the node IP.
///
/// Traefik file-provider documents cannot declare entrypoints, so the daemon renders this
/// value into its static configuration while this crate owns the route-level attachment.
#[must_use]
pub fn tailscale_entrypoint_address(manifest: &Manifest) -> String {
    format!("{}:443", manifest.node.tailscale_ip.trim())
}

/// Compiles the manifest into a Traefik file-provider configuration.
pub fn compile_dynamic(manifest: &Manifest) -> IngressResult<DynamicConfig> {
    let mut routers = BTreeMap::new();
    let mut services = BTreeMap::new();

    for (stack_name, stack) in &manifest.stacks {
        for (index, route) in stack.routes.iter().enumerate() {
            if route.exposure == Exposure::Internal {
                continue;
            }
            validate_route(stack_name, route)?;

            let RouterNames { router, service } = router_names(stack_name, index);
            let service_name = route.service.trim();
            let backend = format!("http://{service_name}:{}", route.port);
            let rule = build_rule(manifest, route);
            let entrypoint = entrypoint_for(route.exposure).to_owned();

            routers.insert(
                router,
                Router {
                    rule,
                    entry_points: vec![entrypoint],
                    service: service.clone(),
                    middlewares: vec![format!("{SECURITY_MIDDLEWARE}@file")],
                    priority: route.priority,
                    tls: Some(RouterTls {
                        cert_resolver: CERT_RESOLVER.into(),
                    }),
                },
            );
            services.insert(
                service,
                Service {
                    load_balancer: LoadBalancer {
                        servers: vec![BackendServer { url: backend }],
                    },
                },
            );
        }
    }

    let mut middlewares = BTreeMap::new();
    middlewares.insert(
        SECURITY_MIDDLEWARE.to_owned(),
        Middleware {
            headers: Headers {
                sts_seconds: 31_536_000,
                force_sts_header: true,
                content_type_nosniff: true,
                custom_frame_options_value: "SAMEORIGIN".into(),
            },
        },
    );

    Ok(DynamicConfig {
        http: HttpConfig {
            routers,
            services,
            middlewares,
        },
    })
}

/// Renders the Traefik configuration to YAML text.
pub fn render_dynamic_yaml(manifest: &Manifest) -> IngressResult<String> {
    let config = compile_dynamic(manifest)?;
    Ok(serde_yaml_ng::to_string(&config)?)
}

/// Compiles and atomically writes `runtime/traefik/dynamic.yml`.
pub fn write_dynamic(layout: &PathLayout, manifest: &Manifest) -> IngressResult<PathBuf> {
    let rendered = render_dynamic_yaml(manifest)?;
    let target = layout.traefik_dynamic_path();
    let directory = layout.traefik_dir();
    std::fs::create_dir_all(&directory).map_err(|source| IngressError::Io {
        path: directory,
        source,
    })?;
    atomic_write_str(&target, &rendered)?;
    Ok(target)
}

/// Returns the entrypoint used by an exposure tier.
#[must_use]
pub const fn entrypoint_for(exposure: Exposure) -> &'static str {
    match exposure {
        Exposure::Public | Exposure::ZeroTrust => WEBSECURE_ENTRYPOINT,
        Exposure::Tailscale => TAILSCALE_ENTRYPOINT,
        Exposure::Internal => "",
    }
}

struct RouterNames {
    router: String,
    service: String,
}

fn router_names(stack: &str, index: usize) -> RouterNames {
    let base = format!("{}-{index}-{}", sanitize(stack), sanitize(stack));
    RouterNames {
        router: format!("{base}-router"),
        service: format!("{base}-service"),
    }
}

fn build_rule(manifest: &Manifest, route: &RouteConfig) -> String {
    let subdomain = route.subdomain.trim();
    let host = if subdomain.contains('.') {
        subdomain.to_owned()
    } else {
        format!("{subdomain}.{}", manifest.node.domain)
    };
    let host_rule = format!("Host(`{host}`)");
    match route.path_prefix.as_deref().map(str::trim) {
        Some(prefix) if !prefix.is_empty() => {
            format!("({host_rule} && PathPrefix(`{prefix}`))")
        }
        _ => host_rule,
    }
}

fn validate_route(stack: &str, route: &RouteConfig) -> IngressResult<()> {
    if route.subdomain.trim().is_empty() {
        return Err(IngressError::InvalidRoute {
            stack: stack.to_owned(),
            reason: "non-internal route requires a subdomain".into(),
        });
    }
    if route.port == 0 {
        return Err(IngressError::InvalidRoute {
            stack: stack.to_owned(),
            reason: "route port cannot be zero".into(),
        });
    }
    if route.service.trim().is_empty() {
        return Err(IngressError::InvalidRoute {
            stack: stack.to_owned(),
            reason: "route requires a backend service".into(),
        });
    }
    Ok(())
}

fn sanitize(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    for character in value.chars() {
        if character.is_ascii_alphanumeric() {
            output.push(character.to_ascii_lowercase());
        } else if !output.ends_with('-') {
            output.push('-');
        }
    }
    output.trim_matches('-').to_owned()
}
