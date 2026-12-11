use anyhow::{Context, Result};
use hl_ingress::{
    DriftStatus, TAILSCALE_ENTRYPOINT, WEBSECURE_ENTRYPOINT, check_local_drift, compile_dynamic,
    render_dynamic_yaml, write_dynamic,
};
use homelab_tests::TestEnv;

use super::common::make_manifest;

#[test]
fn compiles_all_exposure_tiers_and_repairs_local_drift() -> Result<()> {
    let manifest = make_manifest();
    let config = compile_dynamic(&manifest)?;
    assert_eq!(config.http.routers.len(), 3);
    assert_eq!(config.http.services.len(), 3);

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
    assert_eq!(websecure, 2);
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
            .all(|router| router.rule.starts_with("Host(`"))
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
