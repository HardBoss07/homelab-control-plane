//! Admin hostname routers and services for the Traefik file provider.
//!
//! The admin hostname carries two ingresses that share the hostname:
//! the provider webhook router and the operator web console router. The
//! webhook router runs at a higher priority, so `/webhooks/...` requests
//! reach the webhook backend while every other request reaches the console.
//!
//! Both admin routers attach only to the `websecure` entrypoint. The
//! `tailscale` entrypoint is reserved strictly for stacks with
//! `exposure = "tailscale"`. Operators on the mesh use the daemon console at
//! `http://<tailscale-ip>:8443` as the administrative fallback.

use super::{
    ADMIN_CONSOLE_BACKEND, ADMIN_CONSOLE_ROUTER_PRIORITY, ADMIN_CONSOLE_SERVICE,
    ADMIN_WEBHOOK_BACKEND, ADMIN_WEBHOOK_PATH, ADMIN_WEBHOOK_ROUTER_PRIORITY,
    ADMIN_WEBHOOK_SERVICE, BackendServer, CERT_RESOLVER, LoadBalancer, Router, RouterTls,
    SECURITY_MIDDLEWARE, Service, WEBSECURE_ENTRYPOINT,
};

/// Builds the webhook router for the admin hostname.
pub fn webhook_router(admin_host: &str) -> Router {
    Router {
        rule: format!("(Host(`{admin_host}`) && PathPrefix(`{ADMIN_WEBHOOK_PATH}`))"),
        entry_points: vec![WEBSECURE_ENTRYPOINT.to_owned()],
        service: ADMIN_WEBHOOK_SERVICE.to_owned(),
        middlewares: vec![format!("{SECURITY_MIDDLEWARE}@file")],
        priority: Some(ADMIN_WEBHOOK_ROUTER_PRIORITY),
        tls: Some(RouterTls {
            cert_resolver: CERT_RESOLVER.into(),
        }),
    }
}

/// Builds the webhook service pointing at the daemon webhook listener.
pub fn webhook_service() -> Service {
    Service {
        load_balancer: LoadBalancer {
            servers: vec![BackendServer {
                url: ADMIN_WEBHOOK_BACKEND.to_owned(),
            }],
        },
    }
}

/// Builds the console router for the admin hostname.
///
/// The rule matches the whole admin host; the higher-priority webhook router
/// claims `/webhooks/...` first, so this router only ever serves the console.
pub fn console_router(admin_host: &str) -> Router {
    Router {
        rule: format!("Host(`{admin_host}`)"),
        entry_points: vec![WEBSECURE_ENTRYPOINT.to_owned()],
        service: ADMIN_CONSOLE_SERVICE.to_owned(),
        middlewares: vec![format!("{SECURITY_MIDDLEWARE}@file")],
        priority: Some(ADMIN_CONSOLE_ROUTER_PRIORITY),
        tls: Some(RouterTls {
            cert_resolver: CERT_RESOLVER.into(),
        }),
    }
}

/// Builds the console service pointing at the daemon internal console listener.
pub fn console_service() -> Service {
    Service {
        load_balancer: LoadBalancer {
            servers: vec![BackendServer {
                url: ADMIN_CONSOLE_BACKEND.to_owned(),
            }],
        },
    }
}
