//! Access application revocation when identities or routes are removed.

use std::sync::Mutex;

use anyhow::Result;
use hl_ingress::{AccessApplication, plan_ingress, reconcile};

use super::common::{MockProvider, make_manifest};

#[tokio::test]
async fn revokes_stale_access_apps_and_narrows_identities() -> Result<()> {
    let mut manifest = make_manifest();
    manifest.ingress.access_emails = vec!["alice@example.com".into()];
    let desired = plan_ingress(&manifest, "tunnel-123");
    let live_name = desired.access[0].name.clone();

    let provider = MockProvider {
        existing: desired.dns.clone(),
        live: Some(desired.tunnel.clone()),
        apps: vec![
            AccessApplication {
                id: "live-app".into(),
                name: live_name,
                domain: "admin.example.com".into(),
            },
            AccessApplication {
                id: "stale-app".into(),
                name: "homelab-old_app-0-old.example.com".into(),
                domain: "old.example.com".into(),
            },
            AccessApplication {
                id: "dashboard-app".into(),
                name: "manual-dashboard-app".into(),
                domain: "manual.example.com".into(),
            },
        ],
        policies: Mutex::new(Vec::new()),
        calls: Mutex::new(Vec::new()),
    };

    reconcile(&provider, &manifest, "tunnel-123").await?;
    let calls = provider.calls();
    assert!(calls.iter().any(|call| call == "delete-access:stale-app"));
    assert!(!calls.iter().any(|call| call == "delete-access:live-app"));
    assert!(
        !calls
            .iter()
            .any(|call| call == "delete-access:dashboard-app"),
        "apps without the managed prefix must be left alone: {calls:?}"
    );

    let policies = provider
        .policies
        .lock()
        .map(|policies| policies.clone())
        .unwrap_or_default();
    assert_eq!(policies.len(), 3);
    assert_eq!(policies[0].allowed_emails, vec!["alice@example.com"]);
    Ok(())
}

#[tokio::test]
async fn removing_zero_trust_route_deletes_its_access_app() -> Result<()> {
    let mut manifest = make_manifest();
    manifest.stacks.remove("zero_app");
    let desired = plan_ingress(&manifest, "tunnel-123");
    let provider = MockProvider {
        existing: desired.dns.clone(),
        live: Some(desired.tunnel.clone()),
        apps: vec![AccessApplication {
            id: "removed-app".into(),
            name: "homelab-zero_app-0-admin.example.com".into(),
            domain: "admin.example.com".into(),
        }],
        policies: Mutex::new(Vec::new()),
        calls: Mutex::new(Vec::new()),
    };

    reconcile(&provider, &manifest, "tunnel-123").await?;
    let calls = provider.calls();
    assert!(calls.iter().any(|call| call == "delete-access:removed-app"));
    assert!(
        !calls.iter().any(|call| call == "access:admin.example.com"),
        "the removed route's Access app must not be reapplied"
    );
    Ok(())
}
