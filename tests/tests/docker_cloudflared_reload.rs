//! Coverage for the shared core ingress cloudflared reload assembly.
//!
//! The daemon scheduler and the CLI ingress sync both reload the core
//! ingress cloudflared container through the single `hl_docker` helper.
//! These tests prove the compose-preferred branch, the restart fallback,
//! and the loud service account failure. A recording `docker` stub captures
//! the assembled command so no test needs a live Docker daemon.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result, bail};
use hl_cli::commands::ingress_sync::reload_cloudflared;
use hl_cli::prompts::Prompt;
use hl_core::{IngressConfig, Manifest, NodeConfig, PathLayout, homelab_uid_gid};
use hl_docker::{
    core_cloudflared_command, core_cloudflared_container_name, core_ingress_compose_path,
};
use homelab_tests::TestEnv;
use zeroize::Zeroizing;

/// Fake `docker` executable that records its arguments and the reload
/// environment variables into the file named by `SHIM_LOG`.
const DOCKER_STUB: &str = r#"#!/bin/sh
{
  printf 'args'
  for arg in "$@"; do printf ' [%s]' "$arg"; done
  printf '\n'
  if [ -n "${TAILSCALE_IP:-}" ]; then printf 'TAILSCALE_IP=%s\n' "$TAILSCALE_IP"; fi
  if [ -n "${HOMELAB_UID:-}" ]; then printf 'HOMELAB_UID=%s\n' "$HOMELAB_UID"; fi
  if [ -n "${HOMELAB_GID:-}" ]; then printf 'HOMELAB_GID=%s\n' "$HOMELAB_GID"; fi
} > "$SHIM_LOG"
exit ${SHIM_EXIT:-0}
"#;

fn manifest() -> Manifest {
    Manifest {
        node: NodeConfig {
            name: "node-01".into(),
            domain: "example.com".into(),
            tailscale_ip: "100.64.0.1".into(),
            proxy_network: "proxy-net".into(),
            proxy_cidr: None,
        },
        ingress: IngressConfig {
            provider: "cloudflare".into(),
            cf_api_token_key: "CF_API_TOKEN".into(),
            cf_account_id_key: "CF_ACCOUNT_ID".into(),
            cf_zone_id_key: "CF_ZONE_ID".into(),
            cf_tunnel_id_key: "CF_TUNNEL_ID".into(),
            admin_subdomain: "control".into(),
            reconcile_interval_secs: 60,
            access_emails: Vec::new(),
        },
        backup: None,
        stacks: BTreeMap::new(),
    }
}

fn write_docker_stub(directory: &Path) -> Result<()> {
    let path = directory.join("docker");
    std::fs::write(&path, DOCKER_STUB)
        .with_context(|| format!("failed to write the docker stub {}", path.display()))?;
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))?;
    Ok(())
}

fn install_compose_template(layout: &PathLayout) -> Result<()> {
    let compose_dir = layout.root().join("deploy").join("core-ingress");
    std::fs::create_dir_all(&compose_dir)?;
    std::fs::write(compose_dir.join("compose.yml"), "services: {}\n")?;
    Ok(())
}

/// Runs the assembled command against the recording stub and returns the
/// captured invocation.
async fn run_captured(
    mut command: tokio::process::Command,
    shim: &Path,
    log: &Path,
) -> Result<String> {
    command.env(
        "PATH",
        format!(
            "{}:{}",
            shim.display(),
            std::env::var("PATH").unwrap_or_default()
        ),
    );
    command.env("SHIM_LOG", log);
    let output = command
        .output()
        .await
        .context("failed to run the stubbed docker")?;
    if !output.status.success() {
        bail!(
            "stubbed docker exited with status {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    std::fs::read_to_string(log).context("the docker stub did not record its invocation")
}

#[derive(Debug, Default)]
struct RecordingPrompt {
    messages: Vec<String>,
}

impl Prompt for RecordingPrompt {
    fn text(&mut self, _label: &str, _default: Option<&str>) -> Result<String> {
        bail!("text prompts are out of scope for this test")
    }

    fn prefilled_text(&mut self, _label: &str, _initial: &str) -> Result<String> {
        bail!("text prompts are out of scope for this test")
    }

    fn password(&mut self, _label: &str) -> Result<Zeroizing<String>> {
        bail!("password prompts are out of scope for this test")
    }

    fn select(&mut self, _label: &str, _options: &[String]) -> Result<usize> {
        bail!("select prompts are out of scope for this test")
    }

    fn multi_select(&mut self, _label: &str, _options: &[String]) -> Result<Vec<usize>> {
        bail!("multi-select prompts are out of scope for this test")
    }

    fn confirm(&mut self, _label: &str) -> Result<bool> {
        bail!("confirm prompts are out of scope for this test")
    }

    fn message(&mut self, text: &str) -> Result<()> {
        self.messages.push(text.to_owned());
        Ok(())
    }
}

#[test]
fn container_name_and_compose_path_follow_the_core_ingress_layout() -> Result<()> {
    assert_eq!(
        core_cloudflared_container_name(),
        "core-ingress-cloudflared-1"
    );
    let env = TestEnv::new()?;
    assert_eq!(
        core_ingress_compose_path(env.layout()),
        env.layout()
            .root()
            .join("deploy")
            .join("core-ingress")
            .join("compose.yml")
    );
    Ok(())
}

#[tokio::test]
async fn reload_falls_back_to_restart_when_the_compose_template_is_absent() -> Result<()> {
    let env = TestEnv::new()?;
    let shim = tempfile::TempDir::new()?;
    let log = shim.path().join("captured.txt");
    write_docker_stub(shim.path())?;

    let command = core_cloudflared_command(env.layout(), &manifest())?;
    let captured = run_captured(command, shim.path(), &log).await?;

    let args = captured
        .lines()
        .next()
        .context("the stub did not record an args line")?;
    assert_eq!(args, "args [restart] [core-ingress-cloudflared-1]");
    assert!(
        !captured.contains("TAILSCALE_IP"),
        "the restart fallback must not carry compose environment: {captured}"
    );
    Ok(())
}

#[tokio::test]
async fn reload_prefers_compose_when_the_service_account_resolves() -> Result<()> {
    // The host may or may not carry the service account, so the expectation
    // is cross-checked against the public resolver instead of assumed.
    match homelab_uid_gid() {
        Ok((uid, gid)) => {
            let env = TestEnv::new()?;
            install_compose_template(env.layout())?;
            let shim = tempfile::TempDir::new()?;
            let log = shim.path().join("captured.txt");
            write_docker_stub(shim.path())?;

            let command = core_cloudflared_command(env.layout(), &manifest())?;
            let captured = run_captured(command, shim.path(), &log).await?;

            let args = captured
                .lines()
                .next()
                .context("the stub did not record an args line")?;
            assert_eq!(
                args,
                format!(
                    "args [compose] [-f] [{}] [up] [-d] [--force-recreate] [cloudflared]",
                    env.layout()
                        .root()
                        .join("deploy")
                        .join("core-ingress")
                        .join("compose.yml")
                        .display()
                )
            );
            assert!(
                captured.contains("TAILSCALE_IP=100.64.0.1"),
                "the compose reload must carry the node address: {captured}"
            );
            assert!(
                captured.contains(&format!("HOMELAB_UID={uid}")),
                "the compose reload must map the service account uid: {captured}"
            );
            assert!(
                captured.contains(&format!("HOMELAB_GID={gid}")),
                "the compose reload must map the service account gid: {captured}"
            );
        }
        Err(_) => {
            let env = TestEnv::new()?;
            install_compose_template(env.layout())?;
            let outcome = core_cloudflared_command(env.layout(), &manifest());
            let error = match outcome {
                Ok(_) => bail!("an unresolved account must fail instead of fabricating ids"),
                Err(error) => error,
            };
            assert!(
                error.to_string().contains("useradd"),
                "the error must carry the remediation hint: {error}"
            );
        }
    }
    Ok(())
}

#[tokio::test]
async fn cli_reload_fails_loudly_when_the_service_account_is_missing() -> Result<()> {
    // The loud-failure contract only exists while the account is absent from
    // the host user database, so the assertion is gated on the public
    // resolver instead of assuming a particular host state.
    if homelab_uid_gid().is_ok() {
        return Ok(());
    }
    let env = TestEnv::new()?;
    install_compose_template(env.layout())?;

    let mut prompt = RecordingPrompt::default();
    let outcome = reload_cloudflared(env.layout(), &manifest(), &mut prompt).await;
    let error = match outcome {
        Ok(_) => bail!("the CLI reload must fail loudly when the account is unresolved"),
        Err(error) => error,
    };
    assert!(
        error.to_string().contains("useradd"),
        "the error must carry the remediation hint: {error}"
    );
    assert!(
        prompt.messages.is_empty(),
        "a failed reload must not report success: {:?}",
        prompt.messages
    );
    Ok(())
}
