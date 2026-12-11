//! Health gate classification for multi-container stacks.

use homelab_d::health::classify_inspect_output;

#[test]
fn healthy_only_when_every_container_is_running_and_settled() {
    let healthy = classify_inspect_output("/web|running|healthy\n/db|running|healthy\n");
    assert!(healthy.healthy, "detail: {}", healthy.detail);
    assert!(healthy.detail.contains("/web"));
    assert!(healthy.detail.contains("/db"));

    let no_healthcheck = classify_inspect_output("/web|running|\n");
    assert!(no_healthcheck.healthy, "detail: {}", no_healthcheck.detail);
}

#[test]
fn starting_and_unhealthy_containers_fail_the_gate() {
    let starting = classify_inspect_output("/web|running|healthy\n/db|running|starting\n");
    assert!(!starting.healthy);
    assert!(starting.detail.contains("/db"));
    assert!(starting.detail.contains("starting"));

    let unhealthy = classify_inspect_output("/web|running|unhealthy\n");
    assert!(!unhealthy.healthy);
}

#[test]
fn exited_secondary_container_fails_the_gate() {
    let status = classify_inspect_output("/web|running|healthy\n/db|exited|\n");
    assert!(!status.healthy);
    assert!(status.detail.contains("/db"));
    assert!(status.detail.contains("exited"));
}

#[test]
fn empty_inspect_output_has_no_running_container() {
    let status = classify_inspect_output("\n");
    assert!(!status.healthy);
    assert!(status.detail.contains("no container"));
}
