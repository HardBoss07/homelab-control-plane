//! Loopback-only `/healthz` and the refusal to trust unverified
//! Cloudflare Access identity headers.

use std::sync::Arc;

use anyhow::Result;
use axum::http::{HeaderValue, StatusCode};
use homelab_tests::TestEnv;

use super::common::{ImageDeployer, app, call, context, request, request_from};

#[tokio::test]
async fn healthz_refuses_the_traefik_and_mesh_peers() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    // The Traefik console proxy arrives from the docker0 gateway.
    let (status, _) = call(
        &app,
        request_from(
            "GET",
            "/healthz",
            None,
            None,
            std::net::SocketAddr::from(([172, 17, 0, 1], 40000)),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Tailscale clients reach the same handler on the mesh listener.
    let (status, _) = call(
        &app,
        request_from(
            "GET",
            "/healthz",
            None,
            None,
            std::net::SocketAddr::from(([100, 64, 1, 2], 40000)),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::FORBIDDEN);

    Ok(())
}

#[tokio::test]
async fn spoofed_access_headers_never_unlock_an_endpoint() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    // An attacker who can reach the internal listener directly forges the
    // Cloudflare Access identity headers. Without the bearer token the
    // endpoint must stay locked: the daemon never trusts unverified
    // `Cf-Access-*` headers.
    let mut spoofed = request("GET", "/api/routes", None, None)?;
    spoofed.headers_mut().insert(
        "cf-access-authenticated-user-email",
        HeaderValue::from_static("attacker@example.com"),
    );
    spoofed.headers_mut().insert(
        "cf-access-jwt-assertion",
        HeaderValue::from_static("forged.jwt.token"),
    );
    let (status, _) = call(&app, spoofed).await?;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // The mutating rollback endpoint rejects spoofed headers too.
    let mut mutating = request("POST", "/api/rollback/hello-world", None, None)?;
    mutating.headers_mut().insert(
        "cf-access-authenticated-user-email",
        HeaderValue::from_static("attacker@example.com"),
    );
    mutating.headers_mut().insert(
        "cf-access-jwt-assertion",
        HeaderValue::from_static("forged.jwt.token"),
    );
    let (status, _) = call(&app, mutating).await?;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    Ok(())
}
