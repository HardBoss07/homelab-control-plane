//! Strict allowlist validators for names, hosts, addresses, and paths.

use anyhow::Result;
use hl_core::validation::{
    MAX_LABEL_LEN, PortClaim, PortScope, ResticRootIssue, validate_cgnat_ip, validate_cron,
    validate_email, validate_git_https_url, validate_hostname, validate_port, validate_port_claims,
    validate_restic_root, validate_socket_addr, validate_stack_name, validate_volume_path,
};

#[test]
fn stack_names_and_hostnames_follow_the_allowlist() -> Result<()> {
    assert!(validate_stack_name("web_app-1").is_ok());
    assert!(validate_stack_name(&"a".repeat(MAX_LABEL_LEN)).is_ok());
    for bad in [
        "",
        "Web_App",
        "web app",
        "web/app",
        "../web",
        "wéb",
        "a\\b",
        "..",
        ".hidden",
        "web\x00app",
        &"a".repeat(MAX_LABEL_LEN + 1),
    ] {
        assert!(validate_stack_name(bad).is_err(), "{bad} must be rejected");
    }

    assert!(validate_hostname("app.example.com").is_ok());
    assert!(validate_hostname("control").is_ok());
    for bad in [
        "",
        "-app.example.com",
        "app..example.com",
        "app_example.com",
        "app.",
    ] {
        assert!(validate_hostname(bad).is_err(), "{bad} must be rejected");
    }
    Ok(())
}

#[test]
fn cgnat_ports_and_emails_are_bounded() -> Result<()> {
    assert!(validate_cgnat_ip("100.64.0.10").is_ok());
    assert!(validate_cgnat_ip("100.127.255.254").is_ok());
    for bad in ["100.63.0.1", "100.128.0.1", "192.168.1.2", "not-an-ip"] {
        assert!(validate_cgnat_ip(bad).is_err(), "{bad} must be rejected");
    }

    assert!(validate_port(1).is_ok());
    assert!(validate_port(65535).is_ok());
    assert!(validate_port(0).is_err());
    assert!(validate_socket_addr("100.64.0.1:8443").is_ok());
    assert!(validate_socket_addr("100.64.0.1:0").is_err());

    assert!(validate_email("alice@example.com").is_ok());
    for bad in [
        "alice",
        "alice@@example.com",
        ".alice@example.com",
        "alice@exa_mple.com",
    ] {
        assert!(validate_email(bad).is_err(), "{bad} must be rejected");
    }
    Ok(())
}

#[test]
fn restic_root_classification_accepts_managed_and_remote_targets() {
    for valid in [
        "/srv/homelab/backups",
        "/srv/homelab/backups/",
        "/srv/homelab/backups/restic",
        "local:/srv/homelab/backups/restic",
        "s3:bucket/path",
        "b2:bucket",
        "sftp:user@host/path",
        "rest:https://backup.example.com/repo",
        "LOCAL:/srv/homelab/backups/restic",
    ] {
        assert_eq!(
            validate_restic_root(valid),
            None,
            "{valid} must be accepted"
        );
    }

    for relative in [
        "",
        "   ",
        "yes",
        "./backups",
        "../backups",
        "backups/restic",
        "~/backups",
        "local:relative",
        "LOCAL:relative",
    ] {
        assert_eq!(
            validate_restic_root(relative),
            Some(ResticRootIssue::Relative),
            "{relative} must be reported as relative"
        );
    }

    for typo in [
        "/svr/homelab/backups/",
        "/svr/homelab/backups/restic",
        "local:/svr/homelab/backups/",
        "/srv/homelab/backup/restic",
    ] {
        assert_eq!(
            validate_restic_root(typo),
            Some(ResticRootIssue::RootTypo),
            "{typo} must be reported as a root typo"
        );
    }

    for outside in [
        "/srv/homelab/data",
        "/srv/homelab/data/restic",
        "/srv/homelab/staging",
        "/srv/homelab/backups-other",
        "/srv/homelab/backups-other/restic",
        "/srv/homelab/backups/../data",
        "/mnt/usb/backups",
        "local:/mnt/usb/backups",
    ] {
        assert_eq!(
            validate_restic_root(outside),
            Some(ResticRootIssue::OutsideRoot),
            "{outside} must be reported as outside the managed root"
        );
    }
}

#[test]
fn cron_https_urls_and_volume_paths_are_strict() -> Result<()> {
    assert!(validate_cron("0 2 * * 1").is_ok());
    assert!(validate_cron("*/5 * * * *").is_ok());
    assert!(validate_cron("0-30/5 0 1,15 * *").is_ok());
    for bad in [
        "* * * *",
        "60 * * * *",
        "* 24 * * *",
        "* * 0 * *",
        "*/0 * * * *",
    ] {
        assert!(validate_cron(bad).is_err(), "{bad} must be rejected");
    }

    assert!(validate_git_https_url("https://github.com/acme/app.git").is_ok());
    for bad in [
        "http://github.com/acme/app.git",
        "https://user:pass@github.com/acme/app.git",
        "https://github.com",
        "ssh://github.com/acme/app.git",
    ] {
        assert!(
            validate_git_https_url(bad).is_err(),
            "{bad} must be rejected"
        );
    }

    assert!(validate_volume_path("/var/lib/postgresql/data").is_ok());
    assert!(validate_volume_path("db").is_ok());
    for bad in ["", "../etc", "/srv/data/../../etc", "~/secrets"] {
        assert!(validate_volume_path(bad).is_err(), "{bad} must be rejected");
    }
    Ok(())
}

fn claim(owner: &str, scope: PortScope, port: u16) -> PortClaim {
    PortClaim {
        owner: owner.to_owned(),
        scope,
        port,
    }
}

#[test]
fn internal_ports_may_repeat_but_host_ports_may_not() -> Result<()> {
    // Shared internal container port 80 behind Traefik on proxy-net is allowed.
    let shared_internal = vec![
        claim("nextcloud", PortScope::Internal, 80),
        claim("jellyfin", PortScope::Internal, 80),
        claim("immich", PortScope::Internal, 80),
    ];
    assert!(
        validate_port_claims(&shared_internal).is_ok(),
        "internal port reuse across stacks must pass"
    );

    // A shared host-published port 8080 is a collision and must fail.
    let shared_host = vec![
        claim("nextcloud", PortScope::Host, 8080),
        claim("jellyfin", PortScope::Host, 8080),
    ];
    assert!(
        validate_port_claims(&shared_host).is_err(),
        "host port 8080 reuse across stacks must fail"
    );

    // Distinct host ports with a shared internal port still pass.
    let mixed = vec![
        claim("nextcloud", PortScope::Host, 8080),
        claim("jellyfin", PortScope::Host, 8081),
        claim("nextcloud", PortScope::Internal, 80),
        claim("jellyfin", PortScope::Internal, 80),
    ];
    assert!(
        validate_port_claims(&mixed).is_ok(),
        "unique host ports must pass"
    );

    // Out-of-range ports are rejected regardless of scope.
    let bad = vec![claim("nextcloud", PortScope::Internal, 0)];
    assert!(
        validate_port_claims(&bad).is_err(),
        "port 0 must be rejected"
    );
    Ok(())
}
