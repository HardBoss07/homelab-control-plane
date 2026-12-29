//! Admin hostname router compilation: the console router and its priority
//! relative to the higher-priority webhook router.

use anyhow::{Context, Result};
use hl_ingress::{WEBSECURE_ENTRYPOINT, compile_dynamic, render_dynamic_yaml};

use super::common::make_manifest;

#[test]
fn admin_console_router_covers_the_whole_host_below_the_webhook_priority() -> Result<()> {
    let manifest = make_manifest();
    let config = compile_dynamic(&manifest)?;

    let console = config
        .http
        .routers
        .get(hl_ingress::ADMIN_CONSOLE_ROUTER)
        .context("console router")?;
    assert_eq!(console.rule, "Host(`control.example.com`)");
    assert_eq!(console.entry_points, vec![WEBSECURE_ENTRYPOINT.to_owned()]);
    assert!(console.priority < Some(hl_ingress::ADMIN_WEBHOOK_ROUTER_PRIORITY));
    assert_eq!(
        config.http.services[hl_ingress::ADMIN_CONSOLE_SERVICE]
            .load_balancer
            .servers[0]
            .url,
        hl_ingress::ADMIN_CONSOLE_BACKEND
    );

    // The webhook router keeps the higher priority so /webhooks wins on the
    // same hostname.
    let webhook = config
        .http
        .routers
        .get(hl_ingress::ADMIN_WEBHOOK_ROUTER)
        .context("webhook router")?;
    assert!(webhook.priority > console.priority);
    assert!(webhook.rule.contains(hl_ingress::ADMIN_WEBHOOK_PATH));

    // Both admin routers stay on websecure; tailscale is reserved for
    // exposure = "tailscale" stacks.
    for router in [console, webhook] {
        assert_eq!(router.entry_points, vec![WEBSECURE_ENTRYPOINT.to_owned()]);
        assert!(
            !router
                .entry_points
                .contains(&hl_ingress::TAILSCALE_ENTRYPOINT.to_owned())
        );
    }

    // /healthz must never be routable from outside the host.
    let yaml = render_dynamic_yaml(&manifest)?;
    assert!(
        !yaml.contains("healthz"),
        "no external router may expose /healthz:\n{yaml}"
    );
    Ok(())
}
