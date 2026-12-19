//! Manifest validation tests for stack volume uid/gid rules.

use std::collections::BTreeMap;

use hl_core::{
    BuildMode, IngressConfig, Manifest, NodeConfig, SourceType, StackConfig, UpdatePolicy,
    VolumeMapping,
};

fn manifest_with_volumes(volumes: Vec<VolumeMapping>) -> Manifest {
    let mut stacks = BTreeMap::new();
    stacks.insert(
        "app".to_owned(),
        StackConfig {
            source_type: SourceType::Image,
            repo: None,
            branch: None,
            preset: None,
            image: Some("nginx:latest".to_owned()),
            build_mode: BuildMode::Image,
            auto_deploy: false,
            secrets: Vec::new(),
            volumes,
            routes: Vec::new(),
            backup: None,
            update: UpdatePolicy::default(),
        },
    );

    Manifest {
        node: NodeConfig {
            name: "node-01".to_owned(),
            domain: "example.com".to_owned(),
            tailscale_ip: "100.64.0.1".to_owned(),
            proxy_network: "proxy-net".to_owned(),
            proxy_cidr: None,
        },
        ingress: IngressConfig {
            provider: "cloudflare".to_owned(),
            cf_api_token_key: "CF_API_TOKEN".to_owned(),
            cf_account_id_key: "CF_ACCOUNT_ID".to_owned(),
            cf_zone_id_key: "CF_ZONE_ID".to_owned(),
            cf_tunnel_id_key: "CF_TUNNEL_ID".to_owned(),
            admin_subdomain: "admin".to_owned(),
            access_emails: Vec::new(),
            reconcile_interval_secs: 60,
        },
        backup: Default::default(),
        stacks,
    }
}

#[test]
fn validates_optional_proxy_cidr() {
    let mut manifest = manifest_with_volumes(Vec::new());
    assert!(manifest.validate().is_ok());

    manifest.node.proxy_cidr = Some("10.89.0.0/16".to_owned());
    assert!(manifest.validate().is_ok());

    manifest.node.proxy_cidr = Some("fd00::/64".to_owned());
    assert!(manifest.validate().is_ok());

    for invalid in ["10.89.0.0/33", "not-a-cidr", "10.89.0.0"] {
        manifest.node.proxy_cidr = Some(invalid.to_owned());
        assert!(
            manifest.validate().is_err(),
            "{invalid} must be rejected as a CIDR"
        );
    }
}

#[test]
fn validates_proxy_network_name() {
    let mut manifest = manifest_with_volumes(Vec::new());
    assert!(manifest.validate().is_ok());

    for valid in ["proxy-net", "custom_net.1", "A1"] {
        manifest.node.proxy_network = valid.to_owned();
        assert!(manifest.validate().is_ok(), "{valid} must be accepted");
    }

    for invalid in [
        "",
        " proxy-net",
        "proxy-net ",
        "proxy net",
        "-proxy",
        "proxy/net",
        "proxy;id",
        "proxy$(id)",
    ] {
        manifest.node.proxy_network = invalid.to_owned();
        assert!(
            manifest.validate().is_err(),
            "{invalid:?} must be rejected as a network name"
        );
    }
}

#[test]
fn proxy_network_name_length_bounds() {
    let mut manifest = manifest_with_volumes(Vec::new());
    let max = hl_core::validation::MAX_HOSTNAME_LEN;

    manifest.node.proxy_network = "n".repeat(max);
    assert!(
        manifest.validate().is_ok(),
        "a {max} character network name must be accepted"
    );

    manifest.node.proxy_network = "n".repeat(max + 1);
    let err = manifest
        .validate()
        .expect_err("one character past the limit must be rejected");
    assert!(
        err.to_string().contains("1-253"),
        "the error must state the 1-253 length bound: {err}"
    );
}

#[test]
fn rejects_volume_gid_without_uid() {
    let manifest = manifest_with_volumes(vec![VolumeMapping {
        container_service: "web".to_owned(),
        container_path: "/data".to_owned(),
        host_subpath: "data".to_owned(),
        uid: None,
        gid: Some(1000),
    }]);

    let err = manifest.validate().expect_err("gid without uid must fail");
    assert!(err.to_string().contains("gid without uid"));
}

#[test]
fn rejects_conflicting_uid_gid_on_same_service() {
    let manifest = manifest_with_volumes(vec![
        VolumeMapping {
            container_service: "web".to_owned(),
            container_path: "/data".to_owned(),
            host_subpath: "data".to_owned(),
            uid: Some(1000),
            gid: Some(1000),
        },
        VolumeMapping {
            container_service: "web".to_owned(),
            container_path: "/cache".to_owned(),
            host_subpath: "cache".to_owned(),
            uid: Some(1001),
            gid: Some(1001),
        },
    ]);

    let err = manifest
        .validate()
        .expect_err("conflicting uid/gid on same service must fail");
    assert!(err.to_string().contains("conflicting uid/gid"));
}
