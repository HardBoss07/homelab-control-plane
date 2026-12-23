//! `plan_ingress_diff` error handling: a missing file is the normal
//! first-run state, while a corrupt file must fail the plan instead of
//! collapsing into an "everything is new" report.

use anyhow::Result;
use hl_ingress::IngressError;
use homelab_tests::TestEnv;

use super::common::make_manifest;

#[test]
fn plan_treats_missing_dynamic_file_as_first_run() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    assert!(!layout.traefik_dynamic_path().exists());
    let plan = hl_ingress::plan_ingress_diff(layout, &make_manifest())?;
    assert!(
        !plan.current_present,
        "a missing file is the first-run state"
    );
    assert!(
        !plan.routers_added.is_empty(),
        "the first run plans every compiled router as added: {:?}",
        plan
    );
    Ok(())
}

#[test]
fn plan_fails_on_corrupt_dynamic_file() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    std::fs::write(layout.traefik_dynamic_path(), "http: 42\n")?;
    let error = hl_ingress::plan_ingress_diff(layout, &make_manifest())
        .expect_err("corrupt YAML must fail the plan");
    assert!(
        matches!(error, IngressError::Yaml(_)),
        "expected a YAML error, got: {error}"
    );
    Ok(())
}
