//! End-to-end coverage for the single source-of-truth ingress sync.

use std::sync::Mutex;

use anyhow::{Result, bail};
use async_trait::async_trait;
use hl_ingress::{
    AccessApplication, AccessPolicy, DnsOutcome, DnsRecord, IngressError, IngressProvider,
    SyncStage, TunnelConfiguration, plan_ingress, sync_ingress,
};
use homelab_tests::TestEnv;

use super::common::{MockProvider, make_manifest};

#[tokio::test]
async fn first_sync_writes_local_files_and_creates_dns_records() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let manifest = make_manifest();
    let provider = MockProvider {
        live: None,
        existing: Vec::new(),
        apps: Vec::new(),
        policies: Mutex::new(Vec::new()),
        calls: Mutex::new(Vec::new()),
    };

    let summary = sync_ingress(layout, &manifest, "tunnel-123", &provider, false).await?;
    assert_eq!(summary.tunnel_id, "tunnel-123");
    assert!(!summary.tunnel_reused);
    assert!(
        summary.cloudflared_config_changed,
        "first sync must write the local cloudflared config"
    );
    assert_eq!(summary.hostnames.len(), 3);
    assert!(summary.hostnames.contains(&"app.example.com".to_owned()));
    assert!(summary.hostnames.contains(&"admin.example.com".to_owned()));
    assert!(
        summary
            .hostnames
            .contains(&"control.example.com".to_owned())
    );
    assert_eq!(summary.dns_status.len(), 3);
    assert!(
        summary
            .dns_status
            .iter()
            .all(|status| status.outcome == DnsOutcome::Created)
    );

    // Local desired state must exist on disk, matching what was pushed.
    assert!(layout.traefik_static_path().is_file());
    assert!(layout.cloudflared_config_path().is_file());
    let cloudflared = std::fs::read_to_string(layout.cloudflared_config_path())?;
    assert!(cloudflared.contains("tunnel-123"));

    // The provider received the deduplicated tunnel config and every CNAME.
    let calls = provider.calls();
    assert!(
        calls.iter().any(|call| call == "tunnel:tunnel-123:4"),
        "three hostname rules plus one catch-all: {calls:?}"
    );
    assert!(calls.iter().any(|call| call == "create:app.example.com"));
    assert!(calls.iter().any(|call| call == "create:admin.example.com"));
    assert!(
        calls
            .iter()
            .any(|call| call == "create:control.example.com")
    );
    Ok(())
}

#[tokio::test]
async fn resync_with_matching_remote_state_is_a_noop() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let manifest = make_manifest();
    let desired = plan_ingress(&manifest, "tunnel-123");
    let provider = MockProvider {
        live: Some(desired.tunnel.clone()),
        existing: desired.dns.clone(),
        apps: Vec::new(),
        policies: Mutex::new(Vec::new()),
        calls: Mutex::new(Vec::new()),
    };

    // First pass writes the local files; the second must not rewrite them.
    let first = sync_ingress(layout, &manifest, "tunnel-123", &provider, true).await?;
    assert!(first.cloudflared_config_changed);
    let second = sync_ingress(layout, &manifest, "tunnel-123", &provider, true).await?;
    assert!(
        !second.cloudflared_config_changed,
        "matching local config.yml must not be rewritten"
    );
    assert!(
        second
            .dns_status
            .iter()
            .all(|status| status.outcome == DnsOutcome::Unchanged)
    );

    let calls = provider.calls();
    assert!(
        !calls.iter().any(|call| call.starts_with("tunnel:")),
        "matching live tunnel config must not be re-pushed: {calls:?}"
    );
    assert!(
        !calls
            .iter()
            .any(|call| call.starts_with("create:") || call.starts_with("update:")),
        "matching DNS records must not be touched: {calls:?}"
    );
    Ok(())
}

#[tokio::test]
async fn sync_deletes_obsolete_domain_duplicate_access_app() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let manifest = make_manifest();
    let desired = plan_ingress(&manifest, "tunnel-123");
    let wanted = desired.access[0].clone();
    let provider = MockProvider {
        live: Some(desired.tunnel.clone()),
        existing: desired.dns.clone(),
        apps: vec![
            AccessApplication {
                id: "keep-app".into(),
                name: wanted.name.clone(),
                domain: wanted.domain.clone(),
            },
            AccessApplication {
                id: "obsolete-app".into(),
                name: wanted.name.clone(),
                domain: "old-admin.example.com".into(),
            },
            AccessApplication {
                id: "foreign-app".into(),
                name: "manual-dashboard".into(),
                domain: wanted.domain.clone(),
            },
        ],
        policies: Mutex::new(Vec::new()),
        calls: Mutex::new(Vec::new()),
    };

    sync_ingress(layout, &manifest, "tunnel-123", &provider, true).await?;
    let calls = provider.calls();
    assert!(
        calls
            .iter()
            .any(|call| call == "delete-access:obsolete-app")
    );
    assert!(!calls.iter().any(|call| call == "delete-access:keep-app"));
    assert!(!calls.iter().any(|call| call == "delete-access:foreign-app"));
    Ok(())
}

#[tokio::test]
async fn tunnel_push_failure_becomes_a_typed_stage_error() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let manifest = make_manifest();
    let provider = FailingProvider;

    let error = sync_ingress(layout, &manifest, "tunnel-123", &provider, false)
        .await
        .expect_err("tunnel push must fail");
    match &error {
        IngressError::SyncFailed {
            stage, guidance, ..
        } => {
            assert!(matches!(stage, SyncStage::TunnelIngress));
            assert_eq!(*guidance, SyncStage::TunnelIngress.retry_guidance());
        }
        other => bail!("unexpected error variant: {other}"),
    }
    assert!(error.to_string().contains("tunnel ingress push"));
    // Local files are written before the remote push, so partial progress
    // is still correct and retrying `hl-cli apply` converges.
    assert!(layout.cloudflared_config_path().is_file());
    Ok(())
}

/// A provider that rejects every tunnel ingress push.
struct FailingProvider;

#[async_trait]
impl IngressProvider for FailingProvider {
    async fn put_tunnel_config(
        &self,
        _tunnel_id: &str,
        _config: &TunnelConfiguration,
    ) -> hl_ingress::IngressResult<()> {
        Err(IngressError::Provider(
            "Cloudflare rejected the tunnel config".into(),
        ))
    }

    async fn get_tunnel_config(
        &self,
        _tunnel_id: &str,
    ) -> hl_ingress::IngressResult<Option<TunnelConfiguration>> {
        Ok(None)
    }

    async fn list_dns_records(&self) -> hl_ingress::IngressResult<Vec<DnsRecord>> {
        Ok(Vec::new())
    }

    async fn create_dns_record(&self, _record: &DnsRecord) -> hl_ingress::IngressResult<()> {
        Ok(())
    }

    async fn update_dns_record(
        &self,
        _id: &str,
        _record: &DnsRecord,
    ) -> hl_ingress::IngressResult<()> {
        Ok(())
    }

    async fn delete_dns_record(&self, _id: &str) -> hl_ingress::IngressResult<()> {
        Ok(())
    }

    async fn put_access_policy(&self, _policy: &AccessPolicy) -> hl_ingress::IngressResult<()> {
        Ok(())
    }
}
