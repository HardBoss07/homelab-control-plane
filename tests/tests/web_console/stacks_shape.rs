//! `/api/stacks` display contract: `backup_hook` renders as a clean
//! trimmed string or null, and the additive preset keys let the console
//! explain every null instead of guessing.

use std::os::unix::fs::PermissionsExt;
use std::process::Command;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use axum::{extract::State, http::StatusCode};
use hl_core::{Manifest, SourceType, StackBackupConfig, StackConfig};
use hl_secrets::{TotpSeed, VaultIdentity};
use homelab_d::DaemonContext;
use homelab_d::clock::now_unix;
use homelab_tests::TestEnv;
use serde_json::{Value, json};

use super::common::{ImageDeployer, app, call, request, web_state};

/// Extends the shared fixture with one manifest-hooked and one
/// preset-only stack so all three hook states appear in one response.
fn manifest_with_hooks() -> Manifest {
    let mut manifest = super::common::manifest();
    let base = manifest.stacks["web_app"].clone();
    manifest.stacks.insert(
        "db_app".to_owned(),
        StackConfig {
            repo: Some("https://github.com/owner/db-app.git".to_owned()),
            image: Some("ghcr.io/owner/db-app:latest".to_owned()),
            routes: Vec::new(),
            // Padded on purpose: the API must trim, never echo blanks.
            backup: Some(StackBackupConfig {
                pre_hook: Some("  pg_dump -U db db  ".to_owned()),
            }),
            ..base.clone()
        },
    );
    manifest.stacks.insert(
        "media".to_owned(),
        StackConfig {
            source_type: SourceType::Preset,
            repo: None,
            branch: None,
            preset: Some("immich".to_owned()),
            image: None,
            routes: Vec::new(),
            ..base
        },
    );
    manifest
}
/// Every stack entry carries the three hook keys, and the values match
/// the manifest, the preset catalog, or the explicit "none" state.
#[tokio::test]
async fn stacks_report_clean_backup_hook_fields() -> Result<()> {
    let env = TestEnv::new()?;
    let context = DaemonContext::new(
        env.layout().clone(),
        manifest_with_hooks(),
        Arc::new(ImageDeployer::default()),
    )?;
    let app = app(context);
    let (status, body) = call(
        &app,
        request("GET", "/api/stacks", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    let stacks = body["stacks"].as_array().context("stacks array missing")?;
    assert_eq!(stacks.len(), 3);
    for entry in stacks {
        assert!(
            entry.get("backup_hook").is_some(),
            "stack '{}' must carry the backup_hook key",
            entry["name"].as_str().unwrap_or("?")
        );
        assert!(
            entry.get("preset_backup_hook").is_some(),
            "stack '{}' must carry the preset_backup_hook key",
            entry["name"].as_str().unwrap_or("?")
        );
        assert!(
            entry.get("backup_hook_state").is_some(),
            "stack '{}' must carry the backup_hook_state key",
            entry["name"].as_str().unwrap_or("?")
        );
        assert!(
            entry["backup_hook"].is_null() || entry["backup_hook"].as_str().is_some(),
            "backup_hook must be a clean string or null, never an object"
        );
        assert!(
            matches!(
                entry["backup_hook_state"].as_str(),
                Some("preset" | "manifest" | "none")
            ),
            "backup_hook_state must name the active hook source"
        );
    }
    let by_name = |name: &str| {
        stacks
            .iter()
            .find(|entry| entry["name"] == name)
            .with_context(|| format!("stack '{name}' missing from the listing"))
    };
    // No hook anywhere: both keys stay null and the state names the gap.
    let plain = by_name("web_app")?;
    assert!(plain["backup_hook"].is_null());
    assert!(plain["preset_backup_hook"].is_null());
    assert_eq!(plain["backup_hook_state"], "none");
    // A manifest hook wins and arrives trimmed to a clean string.
    let hooked = by_name("db_app")?;
    assert_eq!(hooked["backup_hook"], "pg_dump -U db db");
    assert!(hooked["preset_backup_hook"].is_null());
    assert_eq!(hooked["backup_hook_state"], "manifest");
    // A preset-only stack exposes the catalog hook for the UI to offer.
    let preset = by_name("media")?;
    assert!(preset["backup_hook"].is_null());
    assert_eq!(
        preset["preset_backup_hook"],
        "PGPASSWORD=\"$POSTGRES_PASSWORD\" pg_dump -U immich immich"
    );
    assert_eq!(preset["backup_hook_state"], "preset");
    Ok(())
}
const REMOVE_CHILD: &str = "HOMELAB_STACK_REMOVE_REFRESH_CHILD";
const REMOVE_TEST: &str = "removed_stack_disappears_from_manifest_snapshot";
fn removal_fixture(env: &TestEnv) -> Result<(TotpSeed, Manifest)> {
    let layout = env.layout();
    let identity = VaultIdentity::generate();
    hl_cli::identity::save_identity(layout, &identity)?;
    let seed = TotpSeed::generate();
    hl_secrets::store_totp(layout, &identity, &seed)?;
    let manifest = removal_manifest()?;
    std::fs::write(layout.manifest_path(), manifest.to_toml_string()?)?;
    Ok((seed, manifest))
}
fn removal_manifest() -> Result<Manifest> {
    let mut manifest = super::common::manifest();
    let web = manifest
        .stacks
        .get_mut("web_app")
        .context("missing web_app fixture")?;
    web.routes
        .first_mut()
        .context("missing web_app route")?
        .exposure = hl_core::Exposure::Public;
    Ok(manifest)
}
async fn spawn_cloudflare_mock() -> Result<(
    String,
    Arc<Mutex<Option<Value>>>,
    tokio::task::JoinHandle<()>,
)> {
    let captured = Arc::new(Mutex::new(None));
    let app = axum::Router::new()
        .fallback(cloudflare_mock)
        .with_state(Arc::clone(&captured));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Ok((format!("http://{address}"), captured, server))
}
async fn cloudflare_mock(
    State(captured): State<Arc<Mutex<Option<Value>>>>,
    request: axum::extract::Request,
) -> axum::Json<Value> {
    let method = request.method().clone();
    let path = request.uri().path().to_owned();
    if method == axum::http::Method::PUT && path.ends_with("/configurations") {
        let bytes = axum::body::to_bytes(request.into_body(), 1 << 20)
            .await
            .unwrap_or_default();
        if let Ok(mut slot) = captured.lock() {
            *slot = Some(serde_json::from_slice(&bytes).unwrap_or(Value::Null));
        }
    }
    let result = match (method.as_str(), path.ends_with("/configurations")) {
        ("GET", true) => json!({}),
        ("GET", _) => json!([]),
        ("POST", _) if path.ends_with("/apps") => json!({ "id": "app-1" }),
        _ => json!({}),
    };
    axum::Json(json!({ "success": true, "result": result }))
}

/// Removing a stack must refresh the shared manifest snapshot before the
/// handler returns, so neither remote sync nor later reads see stale state.
#[tokio::test]
async fn removed_stack_disappears_from_manifest_snapshot() -> Result<()> {
    if std::env::var_os(REMOVE_CHILD).is_some() {
        return run_removal_child().await;
    }
    let temp = tempfile::tempdir()?;
    let bin = temp.path().join("bin");
    std::fs::create_dir_all(&bin)?;
    let script = bin.join("docker");
    std::fs::write(&script, "#!/bin/sh\nexit 0\n")?;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))?;
    let existing = std::env::var_os("PATH").unwrap_or_default();
    let mut entries = vec![bin];
    entries.extend(std::env::split_paths(&existing));
    let path = std::env::join_paths(entries)?;
    let output = Command::new(std::env::current_exe()?)
        .arg(REMOVE_TEST)
        .arg("--nocapture")
        .env(REMOVE_CHILD, "1")
        .env("PATH", path)
        .output()?;
    if !output.status.success() {
        anyhow::bail!(
            "child removal test failed\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    Ok(())
}

async fn run_removal_child() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let (seed, manifest_fixture) = removal_fixture(&env)?;
    std::fs::create_dir_all(layout.runtime_stack_dir("web_app"))?;
    let code = seed.generate_code("node", "admin", now_unix())?;
    let (base, captured, server) = spawn_cloudflare_mock().await?;
    let client = hl_ingress::CloudflareClient::new("token", "account", "zone")?.with_base_url(base);
    let runtime = homelab_d::CloudflareRuntime {
        client,
        tunnel_id: "tunnel-1".into(),
    };
    let context = DaemonContext::new(
        layout.clone(),
        manifest_fixture,
        Arc::new(ImageDeployer::default()),
    )?
    .with_cloudflare(runtime);
    let state = web_state(context);
    let app = homelab_d::web_router(Arc::clone(&state));
    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/stacks/web_app/remove",
            Some("test-token"),
            Some(json!({ "code": code, "confirm": "web_app" })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK, "removal failed: {body}");
    let manifest = state.context().manifest_snapshot().await;
    assert!(
        !manifest.stacks.contains_key("web_app"),
        "manifest_snapshot must not retain the removed stack"
    );
    let put = captured.lock().ok().and_then(|slot| slot.clone());
    let put = put.context("missing tunnel config PUT")?;
    let rules = put["config"]["ingress"].as_array().into_iter().flatten();
    let hosts: Vec<&str> = rules.filter_map(|rule| rule["hostname"].as_str()).collect();
    assert!(
        !hosts.contains(&"app.example.com"),
        "stale manifest leaked removed route: {hosts:?}"
    );
    assert!(
        hosts.contains(&"control.example.com"),
        "admin route missing from sync: {hosts:?}"
    );
    server.abort();
    Ok(())
}
