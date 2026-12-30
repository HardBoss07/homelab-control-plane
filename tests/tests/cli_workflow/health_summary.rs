//! Post-deploy health summary formatting for exited containers and health checks.

use hl_cli::commands::apply::format_metric;
use hl_docker::ContainerMetrics;
use homelab_tests::strip_ansi;

fn metric(status: &str, exit_code: Option<i64>, health: Option<&str>) -> ContainerMetrics {
    ContainerMetrics {
        id: "id".to_owned(),
        name: "init".to_owned(),
        status: status.to_owned(),
        health: health.map(str::to_owned),
        image: None,
        image_digest: None,
        started_at: None,
        exit_code,
        cpu_percent: 0.0,
        memory_bytes: 0,
    }
}

#[test]
fn exited_init_containers_report_success_or_failure_exit_codes() {
    let ok = strip_ansi(&format_metric(&metric("exited", Some(0), None)));
    assert!(ok.contains("exited (0) OK"), "{ok}");
    assert!(
        ok.contains("health=none (no Docker HEALTHCHECK configured)"),
        "{ok}"
    );
    let failed = strip_ansi(&format_metric(&metric("exited", Some(137), None)));
    assert!(failed.contains("exited (137) FAILED"), "{failed}");
}

#[test]
fn running_containers_report_configured_health() {
    let healthy = strip_ansi(&format_metric(&metric("running", None, Some("healthy"))));
    assert!(healthy.contains("running health=healthy"), "{healthy}");
    assert!(
        !healthy.contains("no Docker HEALTHCHECK configured"),
        "{healthy}"
    );
    let unchecked = strip_ansi(&format_metric(&metric("running", None, None)));
    assert!(
        unchecked.contains("health=none (no Docker HEALTHCHECK configured)"),
        "{unchecked}"
    );
}
