use anyhow::{Context, Result};
use hl_ingress::{
    DriftStatus, TAILSCALE_ENTRYPOINT, WEBSECURE_ENTRYPOINT, check_local_drift, compile_dynamic,
    render_dynamic_yaml, write_dynamic,
};
use homelab_tests::TestEnv;

use super::common::make_manifest;

#[test]
fn core_ingress_does_not_publish_websecure_on_the_host() -> Result<()> {
    let compose_path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../deploy/core-ingress/compose.yml");
    let compose = std::fs::read_to_string(&compose_path)
        .with_context(|| format!("read {}", compose_path.display()))?;
    assert!(
        !compose.contains("443:443"),
        "core ingress must not publish host port 443:\n{compose}"
    );
    assert!(
        !compose.contains("\"80:80\""),
        "core ingress must not publish host port 80:\n{compose}"
    );

    let static_yaml = hl_ingress::render_static_yaml(&make_manifest());
    assert!(
        static_yaml.contains("websecure:\n    address: \":443\""),
        "websecure must bind inside the container network only:\n{static_yaml}"
    );
    Ok(())
}

#[test]
fn core_ingress_images_are_pinned_by_digest() -> Result<()> {
    let compose_path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../deploy/core-ingress/compose.yml");
    let compose = std::fs::read_to_string(&compose_path)
        .with_context(|| format!("read {}", compose_path.display()))?;
    let images = compose
        .lines()
        .map(str::trim)
        .filter_map(|line| line.strip_prefix("image:"))
        .map(str::trim)
        .collect::<Vec<_>>();
    assert!(
        !images.is_empty(),
        "compose must declare images:\n{compose}"
    );
    for image in images {
        assert!(
            image.contains("@sha256:"),
            "image must be pinned by digest: {image}"
        );
    }
    Ok(())
}

#[test]
fn core_ingress_writes_acme_state_and_uses_distinct_internal_ports() -> Result<()> {
    let manifest = make_manifest();
    let static_yaml = hl_ingress::render_static_yaml(&manifest);
    assert!(
        static_yaml.contains("storage: /letsencrypt/acme.json"),
        "acme state must live on a writable mount outside the read-only tree:\n{static_yaml}"
    );
    assert!(
        static_yaml.contains("websecure:\n    address: \":443\""),
        "websecure must bind :443:\n{static_yaml}"
    );
    assert!(
        static_yaml.contains(&format!(
            "tailscale:\n    address: \":{}\"",
            hl_ingress::TAILSCALE_INTERNAL_PORT
        )),
        "tailscale must use a distinct internal port:\n{static_yaml}"
    );

    let dynamic_yaml = hl_ingress::render_dynamic_yaml(&manifest)?;
    assert!(
        dynamic_yaml.contains("http://host.docker.internal:8787"),
        "webhooks must reach the host daemon through the gateway alias:\n{dynamic_yaml}"
    );
    assert!(
        dynamic_yaml.contains("http://host.docker.internal:8443"),
        "the console must reach the internal listener through the gateway alias:\n{dynamic_yaml}"
    );

    let compose_path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../deploy/core-ingress/compose.yml");
    let compose = std::fs::read_to_string(&compose_path)
        .with_context(|| format!("read {}", compose_path.display()))?;
    assert!(
        compose.contains("host.docker.internal:172.17.0.1"),
        "Traefik must reach the daemon on the docker0 gateway:\n{compose}"
    );
    assert!(
        !compose.contains("8787"),
        "the webhook port must not be published on the host:\n{compose}"
    );
    assert!(compose.contains("443:8443"));
    assert!(
        compose.contains("/srv/homelab/runtime/traefik:/etc/traefik:ro"),
        "the file provider must watch the parent directory so atomic renames reload:\n{compose}"
    );
    assert!(
        !compose.contains("dynamic.yml:/etc/traefik/dynamic.yml"),
        "binding a single file hides atomic renames:\n{compose}"
    );
    assert!(
        compose.contains("/srv/homelab/data/core-ingress/letsencrypt:/letsencrypt:rw"),
        "ACME state must be a top-level mount, not nested in the read-only tree:\n{compose}"
    );
    assert!(
        compose.contains("user: \"${HOMELAB_UID:-999}:${HOMELAB_GID:-987}\""),
        "cloudflared must run as the homelab owner to read 0700 secrets:\n{compose}"
    );

    let unit_path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../deploy/homelab-d.service");
    let unit = std::fs::read_to_string(&unit_path)
        .with_context(|| format!("read {}", unit_path.display()))?;
    assert!(
        unit.contains("Environment=HOMELAB_D_WEBHOOK_ADDR=172.17.0.1:8787"),
        "the unit must bind the address pinned in compose:\n{unit}"
    );
    Ok(())
}

#[test]
fn admin_webhook_route_uses_configurable_subdomain() -> Result<()> {
    let mut manifest = make_manifest();
    let default = compile_dynamic(&manifest)?;
    assert!(
        default
            .http
            .routers
            .contains_key(hl_ingress::ADMIN_WEBHOOK_ROUTER)
    );
    assert!(
        default.http.routers[hl_ingress::ADMIN_WEBHOOK_ROUTER]
            .rule
            .contains("Host(`control.example.com`)")
    );

    manifest.ingress.admin_subdomain = "hooks".into();
    let custom = compile_dynamic(&manifest)?;
    assert!(
        custom.http.routers[hl_ingress::ADMIN_WEBHOOK_ROUTER]
            .rule
            .contains("Host(`hooks.example.com`)")
    );
    assert!(
        custom.http.routers[hl_ingress::ADMIN_WEBHOOK_ROUTER]
            .rule
            .contains(hl_ingress::ADMIN_WEBHOOK_PATH)
    );
    assert_eq!(
        custom.http.services[hl_ingress::ADMIN_WEBHOOK_SERVICE]
            .load_balancer
            .servers[0]
            .url,
        hl_ingress::ADMIN_WEBHOOK_BACKEND
    );
    Ok(())
}

#[test]
fn compiles_all_exposure_tiers_and_repairs_local_drift() -> Result<()> {
    let manifest = make_manifest();
    let config = compile_dynamic(&manifest)?;
    // Three compiled stack routes plus the webhook and console admin routers.
    assert_eq!(config.http.routers.len(), 5);
    assert_eq!(config.http.services.len(), 5);

    let websecure = config
        .http
        .routers
        .values()
        .filter(|router| router.entry_points == vec![WEBSECURE_ENTRYPOINT.to_owned()])
        .count();
    let tailscale = config
        .http
        .routers
        .values()
        .filter(|router| router.entry_points == vec![TAILSCALE_ENTRYPOINT.to_owned()])
        .count();
    assert_eq!(websecure, 4);
    assert_eq!(tailscale, 1);
    assert_eq!(
        hl_ingress::tailscale_entrypoint_address(&manifest),
        "100.64.0.1:443"
    );
    assert!(config.http.routers.values().all(|router| {
        router
            .middlewares
            .iter()
            .any(|middleware| middleware == "security-headers@file")
    }));
    assert!(
        config
            .http
            .routers
            .values()
            .all(|router| router.rule.contains("Host(`"))
    );

    let headers = &config
        .http
        .middlewares
        .get("security-headers")
        .context("security headers middleware")?
        .headers;
    assert_eq!(headers.sts_seconds, 31_536_000);
    assert!(headers.content_type_nosniff);
    assert_eq!(headers.custom_frame_options_value, "SAMEORIGIN");

    let yaml = render_dynamic_yaml(&manifest)?;
    assert!(yaml.contains("websecure"));
    assert!(
        yaml.contains("loadBalancer:"),
        "Traefik expects camelCase loadBalancer:\n{yaml}"
    );
    assert!(
        !yaml.contains("load_balancer:"),
        "snake_case keys are ignored by Traefik:\n{yaml}"
    );

    let env = TestEnv::new()?;
    let layout = env.layout();
    assert_eq!(
        check_local_drift(layout, &manifest)?,
        DriftStatus::Missing {
            desired: hl_ingress::desired_digest(&manifest)?
        }
    );
    write_dynamic(layout, &manifest)?;
    assert!(matches!(
        check_local_drift(layout, &manifest)?,
        DriftStatus::InSync { .. }
    ));

    std::fs::write(layout.traefik_dynamic_path(), "http: {}\n")?;
    assert!(matches!(
        check_local_drift(layout, &manifest)?,
        DriftStatus::Drifted { .. }
    ));
    assert!(hl_ingress::reconcile_local(layout, &manifest)?);
    assert!(!hl_ingress::reconcile_local(layout, &manifest)?);
    Ok(())
}
