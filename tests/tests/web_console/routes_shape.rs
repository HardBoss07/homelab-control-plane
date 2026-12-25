//! `/api/routes` display contract: `node` must be a plain string so the
//! console never renders a raw NodeConfig object as "[object Object]",
//! while the compiled Traefik entries stay untouched.

use std::sync::Arc;

use anyhow::{Context, Result};
use axum::http::StatusCode;
use homelab_tests::TestEnv;

use super::common::{ImageDeployer, app, call, context, request};

/// The `node` key stays a display string pairing name and root domain,
/// and `node_name` carries the bare name for sorting or comparison.
#[tokio::test]
async fn routes_report_a_display_string_node() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    let (status, body) = call(
        &app,
        request("GET", "/api/routes", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert!(
        body["node"].is_string(),
        "node must stay a display string, never a serialized NodeConfig object"
    );
    let node = body["node"]
        .as_str()
        .context("node display string missing")?;
    assert_eq!(
        node, "node (example.com)",
        "node must pair the name and the root domain"
    );
    assert_eq!(body["node_name"], "node");
    assert!(
        !node.contains("[object"),
        "the display string must never look like a stringified object"
    );
    Ok(())
}

/// The compiled Traefik sections survive the display rewrite unchanged:
/// every stack router points at a real service entry, and the admin
/// routers keep their compiled names.
#[tokio::test]
async fn routes_keep_the_compiled_traefik_entries() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    let (status, body) = call(
        &app,
        request("GET", "/api/routes", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    let routers = body["routers"]
        .as_object()
        .context("routers must stay a Traefik object")?;
    assert!(
        routers.contains_key(hl_ingress::ADMIN_WEBHOOK_ROUTER),
        "the admin webhook router must survive: {:?}",
        routers.keys().collect::<Vec<_>>()
    );
    assert!(
        routers.contains_key(hl_ingress::ADMIN_CONSOLE_ROUTER),
        "the admin console router must survive"
    );
    let services = body["services"]
        .as_object()
        .context("services must stay a Traefik object")?;
    assert!(services.contains_key(hl_ingress::ADMIN_WEBHOOK_SERVICE));

    // Every router (stack and admin) must resolve to a service entry, so
    // the display rewrite cannot orphan a backend.
    for (name, router) in routers {
        let target = router["service"]
            .as_str()
            .with_context(|| format!("router '{name}' must name a service"))?;
        assert!(
            services.contains_key(target),
            "router '{name}' points at '{target}' which has no service entry"
        );
        assert!(
            router.get("rule").is_some(),
            "router '{name}' must keep its rule"
        );
        assert!(
            router.get("entryPoints").is_some(),
            "router '{name}' must keep its entry points"
        );
    }
    let middlewares = body["middlewares"]
        .as_object()
        .context("middlewares must stay a Traefik object")?;
    assert!(!middlewares.is_empty());
    Ok(())
}
