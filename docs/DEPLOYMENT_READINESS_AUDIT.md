# Deployment Readiness Audit: homelab-control-plane

## 1. Audit Metadata

| Field                                                    | Value                                                                                                                                                                                                                                                                                                                                                                                                  |
| :------------------------------------------------------- | :----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Audit date                                               | 2026-12-13                                                                                                                                                                                                                                                                                                                                                                                             |
| Repository                                               | homelab-control-plane                                                                                                                                                                                                                                                                                                                                                                                  |
| Mode                                                     | Read-only static inspection plus documentation remediation                                                                                                                                                                                                                                                                                                                                             |
| Commands run                                             | File reads, content searches, `git status --short`                                                                                                                                                                                                                                                                                                                                                     |
| Compiler commands run                                    | None                                                                                                                                                                                                                                                                                                                                                                                                   |
| Source, test, manifest, deploy, and Cargo files modified | None                                                                                                                                                                                                                                                                                                                                                                                                   |
| Files created                                            | `docs/DEPLOYMENT_READINESS_AUDIT.md`                                                                                                                                                                                                                                                                                                                                                                   |
| Files edited                                             | Existing Markdown documentation only                                                                                                                                                                                                                                                                                                                                                                   |
| Latest remediation                                       | 2026-12-14: `scripts/install.sh`, `docs/OPERATIONS.md`, `scripts/restore-drill.sh`, and `hl-cli restore-bundle` added; `hl-cli doctor` documented in `README.md` and `docs/STARTUP.md`; score updated to 9.5. 2026-12-21: dated notes appended for the expanded `scripts/install.sh` scope (five binaries, live verification tools, ACME pre-creation) in the Section 2.1 rubric and Section 6 item 1. |

This audit does not run `cargo`, does not build the workspace, and does not contact Docker, Cloudflare, Restic, or a live Linux host. Every code claim below cites a file and line that existed at the audit baseline. The documentation remediation in this change does not change those code lines.

## 2. Readiness Score

### 2.1 Weighted Rubric

| Area                                          |   Weight | Score | Weighted score | Main reason                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| :-------------------------------------------- | -------: | ----: | -------------: | :-------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Daemon, IPC, and durable state                |      20% |   9.8 |           1.96 | Atomic state writes, corrupt-state recovery, socket mode, TOTP guard, scheduler delays, a loopback-only `/healthz` probe, and restart-safe bearer lockout state are implemented. `homelab-d` sends `READY=1` and watchdog heartbeats.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| Packaging, systemd, and install               |      15% |   9.4 |           1.41 | The unit is hardened, runs as `homelab`, uses `Type=notify`, sets `WatchdogSec`, and runs an `ExecStartPost` readiness probe. Activation checks the installed daemon binary. `cargo xtask deny` gates advisories, licenses, and sources. `scripts/install.sh` creates the service user, installs `homelab-d` and `hl-cli` with mode `0755`, installs the unit, and provisions `/srv/homelab` with `0700` on `secrets/`; a live systemd install on the target host is not yet verified. Scope expanded 2026-12-21: the script now installs all five binaries (`homelab-d`, `hl-cli`, `hl-tui`, `hl-log`, `hl-mcp`) plus `hl-verify-live` and `hl-verify-live-report.py`, copies `deploy/` under the root, pre-creates `data/core-ingress/letsencrypt/acme.json` with mode `0600` and `homelab:homelab` ownership, and prints the ufw, credential-sealing, doctor, verification, and wipe next steps. |
| Secrets and TOTP                              |      20% |   9.5 |           1.90 | Vault, TOTP replay guard, lockout, recovery bundle, scoped `.env` writer, TOTP-gated admin mutation, and secret-key name validation exist. Web bearer failures persist across restarts. Recovery bundles carry a keyed manifest digest and import through a verified staging tree.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| Ingress, Docker, and backup                   |      20% |   9.1 |           1.82 | Static Traefik and cloudflared files are generated. DNS deletes are scoped. Snapshot verification precedes staging purge. Images are digest-pinned. The resolved backup cadence is exposed through `/api/status`. Dependency advisories have a documented gate.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| Operator interfaces (CLI, TUI, log, MCP, web) |      15% |   9.3 |           1.40 | The CLI, TUI, log tailer, and live MCP providers are real. Activation probes loopback `/healthz`. `hl-cli doctor` checks the root layout, identity mode, vault decryption, `/healthz`, webhook reachability, and a signed GitHub self-test. `hl-cli restore-bundle` performs a non-interactive bundle-only restore for drills. `cargo xtask deny` is available.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| Documentation accuracy                        |      10% |   9.7 |           0.97 | The startup guide and README match the bind guard, the loopback-only readiness probe, the webhook path, and the web `init` guard. `docs/OPERATIONS.md` documents upgrade, rollback, and uninstall, and both README and STARTUP document `hl-cli doctor`. This audit records the local Docker restore-drill evidence.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| **Total**                                     | **100%** |       |        **9.5** |                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |

**Readiness score at audit baseline: 7.1 / 10.**

The documentation remediation raised the total to about 7.4 / 10. The C-01, C-02, and H-03 fixes raised it to about 7.9 / 10. The H-02 and H-04 fixes raised it to 8.4 / 10. The H-01 and M-03 fixes raised it to 8.5 / 10. The loopback-only readiness probe, systemd watchdog, and remaining medium fixes raised it to 8.9 / 10. Batch 1 (M-04, M-05, M-06) raised it to 9.2 / 10. `hl-cli doctor` and the signed webhook self-test raised it to 9.3 / 10. The one-command installer, upgrade/rollback/uninstall runbook, and automated restore drill raise it to 9.5 / 10. The remaining gap is the web identity bootstrap, the browser walkthrough, and live target-host verification, not the core daemon.

### 2.2 Score Bands

| Band        | Meaning                                            |
| :---------- | :------------------------------------------------- |
| 9.0 to 10.0 | Ready for unattended production.                   |
| 8.0 to 8.9  | Ready for a supervised first deployment.           |
| 7.0 to 7.9  | Usable in a homelab with known manual workarounds. |
| 6.0 to 6.9  | Significant blockers. Do not deploy without fixes. |
| Below 6.0   | Not deployable.                                    |

## 3. Critical Blockers

### C-01: Webhook traffic cannot reach `homelab-d`

**Evidence**

- `deploy/homelab-d.service:22` sets `Environment=HOMELAB_D_WEBHOOK_ADDR=127.0.0.1:8787`.
- `crates/hl-ingress/src/traefik.rs:30` sets `ADMIN_WEBHOOK_BACKEND` to `http://host.docker.internal:8787`.
- `crates/hl-ingress/src/traefik.rs:110` uses that constant as the admin webhook service URL.
- `deploy/core-ingress/compose.yml:14-15` adds `host.docker.internal:host-gateway` to the Traefik container.
- `crates/homelab-d/src/net.rs:13-15` rejects a wildcard bind but accepts a loopback bind.

**Failure scenario**

Cloudflare sends a GitHub delivery to `https://control.<domain>/webhooks/github`. Cloudflared forwards it to Traefik. Traefik connects to `host.docker.internal:8787`. On Linux, `host.docker.internal` resolves to the host bridge address, not to `127.0.0.1`. The daemon listens only on `127.0.0.1:8787`. The connection is refused, and the provider sees a 502 response.

**Impact**

Automatic deployment on push, registry notifications, and generic webhooks do not work on the documented default deployment. Manual `hl-cli apply` and scheduled updates still work. A failed webhook is easy to miss because the daemon stays healthy.

**Fix**

1. Bind the webhook listener to an address that the Traefik container can reach, for example the `proxy-net` gateway address. Add a firewall rule that admits only the Docker bridge subnet.
2. Or add a small reverse proxy on `proxy-net` that forwards to the daemon and is the only consumer of the loopback listener.
3. Add a post-install check that resolves `host.docker.internal`, opens a TCP connection, and posts a signed test payload.
4. Update `docs/STARTUP.md` with the chosen address and the firewall rule.

**Status (2026-12-13): partially resolved.** The unit binds `172.17.0.1:8787`, the compose file pins `host.docker.internal` to `172.17.0.1`, and the port is not published. `docs/STARTUP.md` documents the firewall rule. Verified with `cargo test --test ingress_workflow`.

**Status (2026-12-14): resolved.** `hl-cli doctor --webhook-test` reads `GITHUB_WEBHOOK_SECRET` from `vault.age`, signs a GitHub `ping` payload with HMAC-SHA256, sends it to the configured webhook listener, and requires a `2xx` response. `hl-cli doctor` also reports TCP reachability of the webhook listener separately from the signed request. A real `homelab-d` accepted the self-test with `HTTP/1.1 200 OK` under `ubuntu:24.04` in local Docker, and a closed port produced a non-zero exit. Verified with `cargo test --test cli_workflow doctor`.

### C-02: The web console `init` flow cannot commit on a fresh host

**Evidence**

- `crates/homelab-d/src/main.rs:24-31` stops the daemon when `homelab.toml` is missing. The web console cannot start before `hl-cli init` writes a manifest.
- `crates/homelab-d/src/web/wizard.rs:34` starts the `init` flow.
- `crates/homelab-d/src/web/wizard.rs:75-76` loads the existing identity at commit time.
- `crates/hl-cli/src/commands/init.rs:44-52` is the only path that generates and saves the age identity.
- `crates/homelab-d/src/web/wizard.rs:152-154` returns only an event template for the master key step. It does not return a key, a recipient, or a QR code.

**Failure scenario**

An operator opens the web console on a new host, starts `init`, and completes all steps. The commit endpoint calls `load_identity`. No identity file exists. The request fails with an internal error. The session journal remains, and the operator cannot finish the flow from the browser. On a host with no manifest, the daemon does not start, so the web console is not reachable at all.

**Impact**

The browser flow is not a recovery path for a lost CLI or a headless provisioning session. It also contradicts `docs/STARTUP.md`, which says the console can run the `init` wizard.

**Fix**

1. Generate the identity on the server when the `init` session starts, or add a dedicated identity step.
2. Return the public recipient and the secret key exactly once, show the QR code, and require an explicit backup acknowledgement.
3. Save the identity with mode `0600` before any commit attempt.
4. Until the flow is complete, remove the `init` claim from the console documentation and return a clear error for web `init` sessions when no identity exists.

**Status (2026-12-13): partially resolved.** The web console no longer advertises a working `init` flow. Starting or committing a web `init` session without `identity.key` returns `400 Bad Request` with instructions to run `sudo hl-cli init`. The browser flow still cannot create the identity. Verified with `cargo test --test web_console wizard`.

## 4. High Findings

### H-01: Production MCP statistics and log tools return empty data

**Evidence**

- `crates/hl-mcp/src/server.rs:42` wires `StaticStatsProvider::default()`, which has no entries.
- `crates/hl-mcp/src/server.rs:43` wires `FileLogProvider`.
- `crates/hl-mcp/src/providers.rs:76` reads `runtime/logs/<stack>.log`.
- No production code writes `runtime/logs/<stack>.log`. The daemon journal is `/srv/homelab/logs/events.jsonl` (`crates/hl-core/src/constants.rs:39`).
- The unit test suite injects real providers through `with_stats` and `with_logs` (`crates/hl-mcp/src/server.rs:66-77`), so the empty default is not covered.

**Failure scenario**

An AI client calls `get_container_stats` or `tail_logs` against a real host. The tool returns an empty list and `isError: false`. The client reports that no containers or logs exist.

**Impact**

The advertised diagnostic interface is misleading. An operator may conclude that stacks are down or that logs are missing when the real fault is the provider wiring.

**Fix**

1. Add a Docker-backed `StatsProvider` in `hl-docker` and wire it in `McpServer::new`.
2. Add a Docker-backed log provider, or write per-stack log files under `runtime/logs` from the daemon.
3. Return an explicit error when a provider is not configured, rather than an empty success.

**Status (2026-12-13): resolved.** `McpServer::new` wires `DockerStatsProvider` and `ComposeLogProvider`. The stats provider reads `docker ps` and `docker stats` for the Compose project of each stack. The log provider reads `docker compose logs --tail` for each manifest stack. A missing or failing Docker executable returns an explicit provider error instead of an empty success. The static and file providers remain available for tests. Verified with `cargo test --test observability_mcp`.

### H-02: Admin secret mutation is not TOTP-gated

**Evidence**

- `crates/hl-cli/src/commands/secret.rs:25-41` implements `secret set` without a TOTP prompt or verification.
- `crates/hl-cli/src/commands/secret.rs:43-61` implements `secret rotate` without a TOTP prompt or verification.
- `ARCHITECTURE.md:168` acknowledges that the CLI does not enforce a TOTP gate for these two commands.

**Failure scenario**

A local user with access to the `homelab` account and the age identity runs `hl-cli secret set`, selects the admin scope, and overwrites `WEB_API_TOKEN`, a Cloudflare token, or a webhook secret. No second factor is requested.

**Impact**

The documented high-privilege control is absent on the path that changes ingress and webhook credentials. An attacker who reaches the service account can lock out the operator or redirect ingress without a TOTP code.

**Fix**

1. Require a current TOTP code before any admin-scope `secret set` or `secret rotate`.
2. Reuse `TotpGuard` so replay and lockout rules apply.
3. Keep stack-scope secret edits frictionless, or gate them behind a separate policy.
4. Alternatively, remove the claim from `ARCHITECTURE.md` and document the actual trust model.

**Status (2026-12-13): resolved.** `crates/hl-cli/src/commands/secret.rs` verifies a current 6-digit code with `TotpGuard` before any admin-scope `secret set` or `secret rotate`. Stack-scope edits do not prompt. Verified with `cargo test --test cli_workflow secrets`.

### H-03: The web console bind guard accepts any non-wildcard address

**Evidence**

- `crates/homelab-d/src/main.rs:100-103` reads `HOMELAB_WEB_ADDR` and calls `parse_guarded_bind` with `allow_unspecified = false`.
- `crates/homelab-d/src/net.rs:9-16` rejects only the unspecified address.
- At the audit baseline, `README.md` stated that the console is restricted to Tailscale CGNAT or loopback addresses.

**Failure scenario**

An operator sets `HOMELAB_WEB_ADDR=192.168.1.10:8443` to troubleshoot. The daemon accepts the address and binds the console to the LAN interface. The bearer token and TOTP still apply, but the admin surface is now reachable from the LAN.

**Impact**

The documented network restriction is not enforced. A token leak, a browser extension, or a misconfigured reverse proxy exposes the console beyond the Tailscale mesh.

**Fix**

1. Parse the address and require a loopback address or an address inside `100.64.0.0/10`.
2. Apply the same rule to the webhook listener. Add `HOMELAB_ALLOW_PUBLIC_WEB` for an explicit override.
3. Keep the default `node.tailscale_ip:8443` and reject every other value with a clear error.

**Status (2026-12-13): resolved.** `parse_guarded_bind` accepts only loopback, `100.64.0.0/10`, and `172.16.0.0/12` unless `HOMELAB_ALLOW_NON_PRIVATE_BIND=1` is set. The same rule applies to `HOMELAB_WEB_ADDR` and `HOMELAB_D_WEBHOOK_ADDR`. The error message names the override. Verified with `cargo test --test daemon_workflow net`.

### H-04: Core ingress images are not pinned by digest

**Evidence**

- `deploy/core-ingress/compose.yml:8` uses `traefik:v3.3`.
- `deploy/core-ingress/compose.yml:28` uses `cloudflare/cloudflared:latest`.
- `docs/SECURITY_AUDIT.md` records this as backlog item `B-02`.

**Failure scenario**

The upstream tag is retagged, compromised, or broken. The next `docker compose pull` changes the ingress data plane or the Cloudflare Access enforcement point without a manifest change.

**Impact**

A supply-chain event or an accidental upstream break takes down ingress or weakens Access enforcement. There is no digest record for rollback.

**Fix**

1. Pin both images by digest in `deploy/core-ingress/compose.yml`.
2. Add a documented update procedure with a tested previous digest.
3. Add a CI check that rejects floating tags in `deploy/`.

**Status (2026-12-13): resolved.** Both images are pinned to their manifest list digests (`traefik:v3.3@sha256:2cd5cc75...`, `cloudflare/cloudflared:latest@sha256:cfe98613...`). A test requires `@sha256:` on every `image:` line in the core ingress compose file. The digest upgrade and rollback procedure is documented in `docs/OPERATIONS.md`. A fleet-wide floating tag gate remains open. Verified with `cargo test --test ingress_workflow`.

### H-05: `--root` is not honored by the init checks and the core ingress templates

**Evidence**

- `crates/hl-cli/src/host_checks.rs:28-29` stats `/srv/homelab`.
- `crates/hl-cli/src/host_checks.rs:146-153` creates and chowns `/srv/homelab`.
- `deploy/core-ingress/compose.yml:21-23` and `:34-35` mount `/srv/homelab` paths.
- `README.md:100` states that `--root <PATH>` overrides the default for the CLI tools.

**Failure scenario**

An operator runs `hl-cli --root /opt/homelab init`. The wizard verifies and repairs `/srv/homelab`, not `/opt/homelab`. The committed manifest and vault live under `/opt/homelab`, but the service unit and ingress compose file still reference `/srv/homelab`.

**Impact**

A non-default root produces mixed state and a service that cannot read its manifest or secrets. The `--root` flag is safe for read-only commands, not for `init`, `apply`, or activation.

**Fix**

1. Pass the root into `HostStatus` and `auto_install` and replace the hardcoded paths.
2. Render the ingress compose file from `PathLayout` instead of storing absolute paths in a static file.
3. Or document `--root` as a test-only feature and reject it for `init` and activation.

**Status (2026-12-14): resolved by explicit rejection.** `CliCommand::requires_system_root` marks `init` and `bootstrap` as system-root commands. `crates/hl-cli/src/main.rs` refuses a `--root` override for those commands with a clear error, so a non-default root can no longer produce mixed state during activation. Read-only and stack commands still accept `--root` for tests. Verified with `cargo test --test cli_workflow activation`.

## 5. Medium and Low Findings

### M-01: Scoped `.env` files are not removed after start

At the audit baseline, `ARCHITECTURE.md` stated that runtime `.env` files are removed after `docker compose up -d`. `crates/homelab-d/src/context/env.rs:25` writes the file. No code removes it. The file remains on `tmpfs` with mode `0600` until the daemon stops or the host reboots. This change corrects the document.

Impact: the documentation overstates the secret lifetime. The file is still protected by `tmpfs` and mode `0600`, so the practical risk is small.

Fix: correct the document, or unlink the file after the containers start and after every operation that needs it.

**Status (2026-12-17): resolved. Superseded by the 2026-12-18 update below.** Every deploy path unlinks the scoped `.env` after the compose run finishes, whether the run succeeded or failed: `crates/homelab-d/src/deploy.rs:94` (image and vendored stacks), `crates/homelab-d/src/deploy/docker.rs:32` (local builds), and `crates/hl-backup/src/runtime.rs:133` (post-backup start). When the compose run fails, the primary compose error is reported and cleanup still runs; a cleanup failure is only surfaced when the compose run succeeded. The scoped secret never lingers on `tmpfs` after a deploy, and `ARCHITECTURE.md` documents this lifecycle. Regression coverage: `tests/tests/backup_env.rs` and `tests/tests/daemon_workflow/deploy.rs`.

**Status (2026-12-18): updated. Superseded by the 2026-12-19 update below.** Security finding `F-04` in `docs/SECURITY_AUDIT.md` is resolved. Cleanup was limited to the compose-run window, so pre-compose errors, cancellation of the deploy future, and failed backup bootstrap could leave the file behind. `hl_secrets::StackEnvGuard` (`crates/hl-secrets/src/env_guard.rs`) now unlinks the scoped `.env` on every drop, and the deploy, rollback, and bootstrap flows hold it for their full scope (`crates/homelab-d/src/context/deploy.rs:31-33,108-110`, `crates/hl-backup/src/runtime.rs:96-99`, `crates/hl-backup/src/restore.rs:73-88`). The claim above now holds for every failure and cancellation path. The CLI apply and rollback paths also clean up guarded `.env` files, rollback materializes stack secrets before compose, and backup pre-hooks unlink the scoped `.env` after reading it (`crates/hl-cli/src/commands/apply.rs`, `crates/hl-cli/src/commands/apply/rollback.rs`, `crates/hl-backup/src/snapshot.rs`). Regression coverage: `tests/tests/daemon_workflow/env_guard.rs`, `tests/tests/backup_env_guard.rs`, `tests/tests/backup_env.rs`, and `tests/tests/cli_workflow/lifecycle.rs`.

**Status (2026-12-19): updated.** A follow-up closed the last backup bootstrap leak. The `StackEnvGuard` approach from 2026-12-18 is unchanged and still covers the deploy, rollback, and CLI flows. Before this change the backup path could still leave scoped `.env` files behind: a partial materialize left the already written stacks' files, and a failing `boot_stacks` left the never booted stacks' files, relying on a caller side cleanup loop in `bootstrap_restore`. Both functions now self clean at the API boundary. `materialize_runtime` (`crates/hl-backup/src/runtime.rs:20-55`) unlinks every `.env` it materialized when materialization or the dynamic config write fails. `boot_stacks` (`crates/hl-backup/src/runtime.rs:79-102`) unlinks every manifest stack `.env` when any stack fails to boot, so a partial boot cannot leave decrypted secrets on `tmpfs`. `bootstrap_restore` (`crates/hl-backup/src/restore.rs:63-89`) relies on this source level cleanup and no longer runs its own loop. The `homelab-d` guards and the `ComposeBootstrapper::boot` guard are unchanged (`crates/homelab-d/src/context/deploy.rs:31-33,108-110`, `crates/hl-backup/src/runtime.rs:138-140`). Regression coverage added in `tests/tests/backup_env_guard.rs`: `materialize_runtime_partial_failure_unlinks_completed_envs` and `boot_stacks_partial_failure_unlinks_remaining_envs`.

### M-02: The backup cron parser has a partial fallback

`crates/homelab-d/src/scheduler.rs:32` defines `FALLBACK_BACKUP_INTERVAL_SECS` as six hours. `crates/homelab-d/src/scheduler.rs:42` logs a warning when the expression has the wrong field count. The resolved interval is not exposed through the status endpoint, so an operator cannot confirm the active cadence without reading the journal. Some valid cron shapes also fall back because the parser supports only common daily, weekly, hourly, and per-minute forms (`crates/homelab-d/src/scheduler.rs:34-37`).

Fix: expose the resolved interval in the status response, and reject or warn on valid but unsupported expressions instead of falling back silently.

**Status (2026-12-14): resolved.** `backup_interval` now logs the resolved cadence at `info` on every start, and `GET /api/status` returns `backup_interval_secs`. Unsupported expressions still fall back with the existing warning, which the status field makes observable. Verified with `cargo test --test web_console status`.

### M-03: `homelab-d` has no external readiness probe

`crates/homelab-d/src/main.rs:16-45` starts the scheduler and the three listeners. `crates/hl-cli/src/service_activation.rs:187-204` checks `systemctl is-active` and the presence of the `traefik` and `cloudflared` containers. It does not call `/api/status`, the IPC socket, or the webhook endpoint.

Impact: a daemon that starts but cannot read the vault, bind the socket, or parse the manifest can pass the installation check.

Fix: add an unauthenticated loopback-only `/healthz` endpoint and check it after `systemctl enable --now`.

**Status (2026-12-14): resolved and hardened.** `crates/homelab-d/src/web/health.rs` serves `GET /healthz` outside the bearer middleware. It reads `ConnectInfo<SocketAddr>` and returns `403 Forbidden` to every non-loopback peer, `503` when the in-memory manifest or `runtime/state.json` is unusable, and `200` otherwise. The console listener uses `into_make_service_with_connect_info::<SocketAddr>()`. When the console binds a non-loopback address, `homelab-d` also serves the probe on `127.0.0.1:8443`. `hl-cli` probes loopback `127.0.0.1:8443` after activation. Verified with `cargo test --test web_console status` and `cargo test --test cli_workflow activation`, and against `ubuntu:24.04` in local Docker.

### M-04: TOTP and bearer failure counters are partially in memory

`crates/homelab-d/src/web.rs:39-42` keeps bearer failure state in memory. A daemon restart clears the cooldown. `TotpGuard` persists its own state (`crates/hl-secrets/src/totp/guard.rs`), but the web bearer guard does not.

Impact: an attacker can reset the bearer cooldown with a daemon restart. The token is operator-chosen, so the exposure is limited.

Fix: persist the bearer failure state, or add a small fixed delay on failure.

**Status (2026-12-14): resolved.** Every failed bearer attempt sleeps `AUTH_FAILURE_DELAY_MS` (250 ms) before returning `401`. The failure count and lockout timestamp are persisted atomically to `runtime/web-auth.json` through `hl_core::atomic_write_str` and loaded by `WebState::with_token`, so a restart preserves both the counter and an active cooldown. A successful login resets and persists the cleared state. A missing or corrupt file falls back to an empty state with a warning. Verified with `cargo test --test web_console security` and `cargo test --test web_console auth_state`.

### M-05: Dependency advisory remains open

`docs/SECURITY_AUDIT.md` records `RUSTSEC-2026-0620` for `curve25519-dalek 4.1.3` through `age`. The default build does not enable the affected AVX-512 backend. The advisory cannot be removed without an `age` update.

Impact: low for the default build. A future toolchain or feature change could enable the affected path.

Fix: track the `age` release that pulls a fixed `curve25519-dalek`, and add a CI advisory gate with a documented allow list.

**Status (2026-12-14): resolved.** `deny.toml` at the workspace root defines advisory, license, ban, and source policies. `RUSTSEC-2026-0620` (`curve25519-dalek 4.1.3` through `age`) is the only advisory ignore, with the rationale that the affected AVX-512 backend is not enabled in the default build. `cargo xtask deny` runs `cargo deny check` when the subcommand is installed and reports a skip otherwise; `cargo xtask ci` runs the same gate. `cargo xtask deny` reports `advisories ok, bans ok, licenses ok, sources ok` on this lock file.

Dependency update plan:

1. Watch the `age` releases that raise the `curve25519-dalek` minimum to a fixed version. The current tree is `age 0.11.5` with `curve25519-dalek 4.1.3`.
2. When a fixed `age` is available, update `age` in `Cargo.toml`, run `cargo update -p curve25519-dalek`, and confirm the advisory disappears from `cargo deny check`.
3. Remove the ignore entry only after `cargo xtask deny` passes without it.
4. Keep the `webpki-roots` `CDLA-Permissive-2.0` license allowance and the duplicate-version warnings under review at each dependency bump.

### M-06: Recovery bundle import trusts the archive contents after path validation

`crates/hl-secrets/src/bundle/archive.rs` validates entry paths and rejects traversal, and the security audit records this as `R-05`. The restored `config/` and `secrets/` still overwrite the target tree. A corrupt or malicious bundle from an untrusted source can replace the manifest and vault.

Impact: the operator must trust the bundle source. The bundle is passphrase-encrypted and TOTP-gated, so this is a trust-boundary note, not a defect.

Fix: verify the bundle with an authenticated digest, or restore into a staging directory and require an explicit confirmation before activation.

**Status (2026-12-14): resolved.** `crates/hl-secrets/src/bundle/archive.rs` uses format `HLRECOV2` and appends an HMAC-SHA256 tag keyed by the SHA-256 of the bundle passphrase. The tag covers the magic header, entry count, every path, and every content block. Import verifies the tag before it parses entries and before it writes anything. `crates/hl-secrets/src/bundle/staging.rs` validates every path, extracts into `runtime/bundle-import-<pid>-<nanos>/`, and promotes `config/` and `secrets/` with directory renames. A failed promotion removes the partial tree and restores the previous directories. `config/` stays with normal permissions and `secrets/` is forced to mode `0700`. Verified with `cargo test --test secrets_workflow bundle_security`.

### M-07: The CLI does not validate secret key names

`crates/hl-cli/src/commands/secret.rs:29-38` accepts a free-text key and stores it in the vault. The key is later serialized into TOML and joined into an `.env` line. The TOML serializer escapes the key, but a key with `=` or a newline can produce a confusing `.env` entry.

Impact: low. The operator controls the key, and the value is not printed.

Fix: require `[A-Za-z_][A-Za-z0-9_]*` for secret keys and reject duplicates with a clear message.

**Status (2026-12-14): resolved.** `hl_cli::util::valid_secret_key` enforces `[A-Za-z_][A-Za-z0-9_]*`. `secret set` rejects an invalid key and rejects a key that already exists, pointing the operator to `secret rotate`. Verified with `cargo test --test cli_workflow secrets`.

### M-08: `hl-cli init` requires a preinstalled `homelab-d` binary

`crates/hl-cli/src/service_activation.rs:111-120` runs `systemctl enable --now homelab-d` after installing the unit. It does not verify that `/usr/local/bin/homelab-d` exists.

Impact: a missed binary install produces a failed unit and a partially activated host. The operator sees a `systemctl` error, but the wizard has already committed the manifest and vault.

Fix: check the binary path before activation and print the install command when it is missing.

**Status (2026-12-14): resolved.** `service_activation::daemon_installed` checks `/usr/local/bin/homelab-d`. Root activation aborts with the exact install command, and the interactive path prints the same note before showing the sudo commands. Verified with `cargo test --test cli_workflow activation`.

## 6. Missing Features

The following features are absent or incomplete. They are ordered by deployment impact.

1. A one-command installer that creates the `homelab` user, installs binaries and `deploy/`, seals the credential, and enables the unit. Implemented 2026-12-14: `scripts/install.sh` creates the user and group, installs `homelab-d` and `hl-cli` into `/usr/local/bin`, installs `deploy/homelab-d.service`, and provisions `/srv/homelab` with `0700` on `secrets/`. It prints the `systemd-creds`, `sudo hl-cli init`, and `systemctl enable --now` steps instead of sealing credentials automatically. Scope expanded 2026-12-21: the installer now installs all five binaries (`homelab-d`, `hl-cli`, `hl-tui`, `hl-log`, `hl-mcp`) and the live verification tools (`hl-verify-live`, `hl-verify-live-report.py`), copies `deploy/` under the root, pre-creates `data/core-ingress/letsencrypt/acme.json` with mode `0600` and `homelab:homelab` ownership so the first unprivileged `hl-cli apply` never hits a root-owned legacy copy, and prints the ufw rule fallbacks, credential sealing, `hl-cli doctor --webhook-test`, `hl-verify-live --json`, and `hl-cli wipe` next steps.
2. A web `init` flow that can create and back up the age identity.
3. A webhook self-test and a reachable default webhook bind. The bind and `hl-cli doctor --webhook-test` are implemented 2026-12-14.
4. Real MCP statistics and log providers. Implemented 2026-12-13.
5. TOTP enforcement for admin secret mutation in the CLI.
6. A loopback-only health endpoint and a systemd watchdog or `ExecStartPost` check. Implemented 2026-12-13; loopback filtering, `Type=notify`, `WatchdogSec`, and `ExecStartPost` added 2026-12-14.
7. Digest pinning and an update procedure for the core ingress images. Implemented 2026-12-14: `docs/OPERATIONS.md` documents the digest upgrade and rollback steps for `deploy/core-ingress/compose.yml`.
8. A full `--root` implementation for init, activation, and ingress compose rendering.
9. An upgrade and rollback path for the daemon, the unit file, and the manifest schema. Implemented 2026-12-14: `docs/OPERATIONS.md` documents binary and unit upgrades with `/healthz` verification and rollback for binaries, manifest changes, ingress digests, and stacks. `hl-cli restore-bundle` adds a non-interactive bundle-only restore for custom target roots.
10. An automated restore drill that starts from a bare host and verifies the webhook path, TLS, and stack health. Implemented 2026-12-14: `scripts/restore-drill.sh` restores an `HLRECOV2` bundle into an empty target, verifies secret modes, starts `homelab-d` with `--start-daemon`, and runs `hl-cli doctor --webhook-test`. Verified in local `ubuntu:24.04` Docker; TLS and stack health need a live host.
11. A `deny.toml` and a CI advisory gate. Implemented 2026-12-14.
12. A `hl-cli doctor` command that checks permissions, identity resolution, vault decryption, and endpoint reachability. Implemented 2026-12-14.

## 7. Documentation Gaps

The following statements were inaccurate at the audit baseline. This change corrects the referenced documents.

| Document                 | Inaccurate statement                                                    | Code truth                                                                                                                                            |
| :----------------------- | :---------------------------------------------------------------------- | :---------------------------------------------------------------------------------------------------------------------------------------------------- |
| `docs/STARTUP.md`        | The MCP mutating tools are audited in `audit.jsonl`.                    | The daemon journal is `logs/events.jsonl` (`crates/hl-core/src/constants.rs:39`).                                                                     |
| `docs/STARTUP.md`        | Step 2 and Step 3 are joined on one line.                               | The steps are separate procedures.                                                                                                                    |
| `docs/STARTUP.md`        | The web console can run the `init` wizard.                              | Web `init` requires an existing identity and returns `400` without it (C-02).                                                                         |
| `docs/STARTUP.md`        | The web console binds strictly to the Tailscale IP.                     | The guard accepts loopback, Tailscale CGNAT, and Docker bridge addresses (H-03).                                                                      |
| `docs/STARTUP.md`        | `hl-cli init` always transfers ownership and starts services.           | These actions run only when the command runs as root (`crates/hl-cli/src/commands/init.rs:64-66`, `crates/hl-cli/src/service_activation.rs:140-154`). |
| `README.md`              | The web console is restricted to Tailscale CGNAT or loopback addresses. | The guard also accepts Docker bridge addresses (H-03).                                                                                                |
| `README.md`              | The workspace has `#![forbid(unsafe_code)]`.                            | The policy is the workspace lint `unsafe_code = "forbid"` (`Cargo.toml:44`).                                                                          |
| `ARCHITECTURE.md`        | Runtime `.env` files are removed after `docker compose up -d`.          | The files remain on `tmpfs` (M-01). Superseded 2026-12-17: every deploy path unlinks the file after the compose run, whether it succeeded or failed.  |
| `ARCHITECTURE.md`        | Modifying `[admin]` credentials requires TOTP.                          | The CLI does not enforce TOTP for admin secrets (H-02).                                                                                               |
| `docs/AUDIT.md`          | The systemd unit sets `User=root`.                                      | The unit sets `User=homelab` and `Group=homelab` (`deploy/homelab-d.service:10-11`).                                                                  |
| `docs/SECURITY_AUDIT.md` | Three confirmed issues remain, including `User=root`.                   | `F-01` through `F-03` are marked resolved, and the unit runs as `homelab`. The detailed text was stale.                                               |

## 8. Prioritized Path to 10/10

### 8.1 Must Fix Before First Deployment

- [x] Make the webhook path work. Bind `homelab-d` to a reachable address, add a firewall rule, and add a signed self-test. Resolves C-01. Resolved 2026-12-13: the unit binds `172.17.0.1:8787`, `deploy/core-ingress/compose.yml` pins `host.docker.internal` to `172.17.0.1`, and port `8787` is not published. Resolved 2026-12-14: `hl-cli doctor --webhook-test` sends a signed GitHub ping and requires `2xx`. Verified with `cargo test --test ingress_workflow` and `cargo test --test cli_workflow doctor`.
- [x] Complete or disable web `init`. Do not advertise a flow that cannot commit. Resolves C-02. Resolved 2026-12-13: starting or committing a web `init` session without `identity.key` returns `400 Bad Request` with instructions to run `sudo hl-cli init`. The web flow still cannot create the identity. Verified with `cargo test --test web_console wizard`.
- [x] Enforce TOTP for admin secret mutation, or correct the architecture claim. Resolves H-02. Resolved 2026-12-13: `secret set` and `secret rotate` require a current 6-digit code through `TotpGuard` whenever the scope is `admin`. Stack-scoped edits stay ungated. Verified with `cargo test --test cli_workflow secrets`.
- [x] Restrict `HOMELAB_WEB_ADDR` and `HOMELAB_D_WEBHOOK_ADDR` to Tailscale or loopback, with an explicit override. Resolves H-03. Resolved 2026-12-13: `parse_guarded_bind` accepts only loopback, `100.64.0.0/10`, and `172.16.0.0/12` unless `HOMELAB_ALLOW_NON_PRIVATE_BIND=1` is set. Verified with `cargo test --test daemon_workflow net`.
- [x] Pin the core ingress images by digest. Resolves H-04. Resolved 2026-12-13: `deploy/core-ingress/compose.yml` pins `traefik:v3.3` and `cloudflare/cloudflared:latest` to `@sha256` manifest digests. `tests/tests/ingress_workflow/compile.rs` rejects any unpinned `image:` line. Verified with `cargo test --test ingress_workflow`.
- [x] Correct `docs/STARTUP.md` and `README.md` before an operator follows them. Resolved 2026-12-13 and completed 2026-12-14: `docs/STARTUP.md` documents the full bind guard, the docker0 webhook path, the web `init` limitation, and the `logs/events.jsonl` journal. `README.md` documents the default Tailscale bind, the full bind guard, the loopback-only `/healthz` probe, the bearer token gate, the TOTP gate, the web `init` limitation, and the event journal. The stale "any non-wildcard address" sentence is removed.

The H-02, H-04, H-01, and M-03 fixes are complete. The loopback-only readiness probe, systemd watchdog, and the M-02/M-04/M-07/M-08 fixes are also complete. Batch 1 completed M-05 and M-06. `hl-cli doctor` and the signed webhook self-test close the remaining C-01 item. The installer, runbook, and restore drill close the operational lifecycle items. The current score is 9.5 / 10.

### 8.2 Recommended Before Unattended Production

1. [x] Wire real MCP statistics and log providers. Resolves H-01. Resolved 2026-12-13: `McpServer::new` uses `DockerStatsProvider` and `ComposeLogProvider`. Verified with `cargo test --test observability_mcp`.
2. [x] Add the loopback health endpoint and an activation check. Resolves M-03. Resolved 2026-12-13: `GET /healthz` is unauthenticated on the guarded console listener. Activation requires a `200` response. Verified with `cargo test --test web_console status` and `cargo test --test cli_workflow activation`.
3. [x] Make `--root` work for init and activation, or reject it with a clear error. Resolves H-05. Resolved 2026-12-14: `init` and `bootstrap` reject `--root` because they activate the fixed system root. Other commands keep the test override.
4. [x] Persist the bearer failure state and add a fixed failure delay. Resolves M-04. Resolved 2026-12-14: failures and lockout timestamps persist atomically to `runtime/web-auth.json` and reload on start, alongside the 250 ms failure delay.
5. [x] Add `deny.toml`, an advisory gate, and a dependency update plan. Resolves M-05. Resolved 2026-12-14: `cargo xtask deny` runs `cargo deny check`, `cargo xtask ci` includes it, and `RUSTSEC-2026-0620` has a documented ignore and removal plan.
6. [x] Add the upgrade, rollback, and uninstall procedures. Resolved 2026-12-14: `docs/OPERATIONS.md` covers binary and unit upgrades with `/healthz` verification, binary and manifest rollback, pinned ingress digest rollback, stack rollback, and clean uninstallation. README and STARTUP link the runbook.
7. [x] Add an automated bare-host restore and webhook drill. Resolved 2026-12-14: `scripts/restore-drill.sh` restores an `HLRECOV2` bundle into an empty target root, checks `0700`/`0600` modes, starts the daemon on the restored root with `--start-daemon`, and runs `hl-cli doctor --webhook-test`. The drill passed in a disposable local `ubuntu:24.04` container.

The systemd unit now sends `Type=notify` readiness, `WatchdogSec=30`, and an `ExecStartPost` loopback `/healthz` probe. The readiness endpoint rejects non-loopback peers with `403`. The current score is 9.5 / 10.

### 8.3 Polish

1. [x] Validate secret key names. Resolves M-07. Resolved 2026-12-14: `[A-Za-z_][A-Za-z0-9_]*` and duplicate keys are rejected.
2. [x] Log the resolved backup interval when the cron parser falls back. Resolves M-02. Resolved 2026-12-14: the cadence is logged and exposed as `backup_interval_secs`.
3. [x] Verify the daemon binary before activation. Resolves M-08. Resolved 2026-12-14: activation checks `/usr/local/bin/homelab-d` and prints the install command.
4. [x] Add a staged bundle import with a digest check. Resolves M-06. Resolved 2026-12-14: the archive carries a passphrase-keyed HMAC-SHA256 tag, import verifies it before extraction, stages under `runtime/`, and promotes `config/` and `secrets/` only after every entry is written.
5. [x] Add a `hl-cli doctor` command. Resolved 2026-12-14: checks root layout and `secrets/` mode, `/usr/local/bin/homelab-d`, `identity.key` mode, vault decryption, loopback `/healthz`, webhook TCP reachability, and an optional signed GitHub ping. Exits non-zero on any failure. Verified with `cargo test --test cli_workflow doctor` and local `ubuntu:24.04` Docker.
6. Add screenshots and a browser walkthrough for the console.

The current score after the installer, runbook, and restore drill is 9.5 / 10. The web identity bootstrap and the browser walkthrough account for the rest.

## 9. Verification Performed

- `git status --short` after the change lists only this audit file and the edited Markdown files.
- No Rust source, test, Cargo, manifest, or deploy file was modified.
- No `cargo` command was run.
- Each code citation was checked against the file content at the audit baseline.
- The documentation changes preserve commands, paths, TOML keys, and systemd directives verbatim.

Follow-up verification (2026-12-13), after the C-01, C-02, and H-03 fixes:

- `cargo test` passes every workspace suite.
- `cargo clippy --workspace --all-targets -- -D warnings` reports no diagnostics.
- `cargo fmt --all --check` reports no changes.
- The only toolchain note is the pre-existing `proc-macro-error2` future-incompatibility warning from a dependency.

Follow-up verification (2026-12-13), after the H-02 and H-04 fixes:

- `cargo test --test cli_workflow secrets` passes all admin TOTP cases.
- `cargo test --test ingress_workflow` passes the digest pin test.
- `cargo test` passes every workspace suite.
- `cargo clippy --workspace --all-targets -- -D warnings` reports no diagnostics.
- `cargo fmt --all --check` reports no changes.

Follow-up verification (2026-12-14), after the H-01 and M-03 fixes:

- `cargo test --test observability_mcp` passes the live provider and redaction cases.
- `cargo test --test web_console status` passes the unauthenticated `/healthz` case.
- `cargo test --test cli_workflow activation` passes the readiness probe parsing case.
- `cargo test` passes every workspace suite.
- `cargo clippy --workspace --all-targets -- -D warnings` reports no diagnostics.
- `cargo fmt --all --check` reports no changes.
- `cargo xtask arch` reports no violations.
- The only toolchain note is the pre-existing `proc-macro-error2` future-incompatibility warning from a dependency.

Follow-up verification (2026-12-14), after the loopback probe, watchdog, and medium fixes:

- `cargo test` passes every workspace suite.
- `cargo clippy --workspace --all-targets -- -D warnings` reports no diagnostics.
- `cargo fmt --all --check` reports no changes.
- `cargo xtask arch` reports no violations.
- A release `homelab-d` built in `rust:1.100-bookworm` ran under `ubuntu:24.04` in local Docker with `HOMELAB_WEB_ADDR=0.0.0.0:8443` and `HOMELAB_ALLOW_NON_PRIVATE_BIND=1`.
- `GET http://127.0.0.1:8443/healthz` returned `200 OK` with `{"status":"ok","node":"docker-test","stacks":0,"manifest":true,"state":true}`.
- `GET http://172.17.0.2:8443/healthz` from the container interface returned `403 Forbidden` with `{"status":"forbidden","reason":"healthz is loopback-only"}`.
- A corrupt `runtime/state.json` was quarantined to `state.json.corrupt.<stamp>`, the daemon started with empty state, and `/healthz` still returned `200 OK`.
- A disposable Compose project named `hl_mcp_probe` produced live `get_container_stats` output (`cpu_percent`, `memory_bytes`, `status: running`) and `tail_logs` output containing `mcp-probe-line`.
- With `PATH` emptied, `get_container_stats` returned `isError: true` and an explicit `failed to run docker ps ... program not found` provider error.
- All temporary containers, Compose networks, and volumes were removed after the test.

Follow-up verification (2026-12-14), after batch 1 (M-04, M-05, M-06):

- `cargo test --workspace` passes every workspace suite, including the new `web_console security`/`auth_state` and `secrets_workflow bundle_security` cases.
- `cargo clippy --workspace --all-targets -- -D warnings` reports no diagnostics.
- `cargo fmt --all --check` reports no changes.
- `cargo xtask arch` reports no violations; every new source file stays below 250 lines.
- `cargo xtask deny` reports `advisories ok, bans ok, licenses ok, sources ok` with `cargo-deny 0.22.2`.
- The only toolchain note is the pre-existing `proc-macro-error2` future-incompatibility warning from a dependency.

Follow-up verification (2026-12-14), after `hl-cli doctor` and the signed webhook self-test:

- `cargo test --test cli_workflow doctor` passes 8 cases covering root layout, identity mode, vault corruption, daemon binary presence, `/healthz` status parsing, webhook TCP reachability, signed self-test success, wrong-secret rejection, and verifier compatibility.
- A release `homelab-d` and `hl-cli` built in `rust:1.100-bookworm` ran under `ubuntu:24.04` in local Docker with `HOMELAB_ROOT=/root/hl-root`, `HOMELAB_D_WEBHOOK_ADDR=127.0.0.1:8787`, and `HOMELAB_WEB_ADDR=127.0.0.1:8443`.
- `hl-cli doctor` reported `PASS` for root layout (`0700`), daemon binary, identity key (`0600`), vault decryption, `/healthz` (`200 OK`), and webhook reachability, with the self-test skipped by default.
- `hl-cli doctor --webhook-test` reported `PASS` for the self-test with `HTTP/1.1 200 OK` from the real daemon.
- The same command against the closed port `127.0.0.1:1` reported `FAIL` for reachability and the self-test and exited non-zero.
- Docker reported no leftover container, network, or volume from the run (`--rm`, no named volumes).

Follow-up verification (2026-12-14), after the installer, operations runbook, and restore drill:

- `cargo xtask ci` exits `0` (arch lint, `cargo deny`, `cargo fmt --check`, clippy with `-D warnings`, and every workspace test).
- `bash -n scripts/install.sh` and `bash -n scripts/restore-drill.sh` exit `0`.
- `cargo test --test deploy_units` passes 5 cases, including installer and restore-drill syntax checks plus the expected `/usr/local/bin`, `/etc/systemd/system`, `homelab-d.service`, `systemd-creds`, `0700`, and `hl-cli doctor --webhook-test` paths.
- `cargo test --test cli_workflow restore` passes 3 cases: non-interactive bundle import with `0700` on `secrets/` and `0600` on `identity.key`, `vault.age`, and `totp.age`; wrong-TOTP rejection; and missing-bundle rejection.
- A small fixture root created with the `hl-cli` wizard exported a passphrase- and TOTP-protected `HLRECOV2` bundle with `GITHUB_WEBHOOK_SECRET` in the vault.
- Release `homelab-d` and `hl-cli` built in `rust:1.100-bookworm` ran in a disposable `ubuntu:24.04` container with an empty `/root/drill` target.
- `scripts/restore-drill.sh --start-daemon` restored the bundle into `/root/drill`, reported `secrets` mode `700` and `identity.key`, `vault.age`, and `totp.age` mode `600`, started `homelab-d` on the restored root, and ran `hl-cli doctor --webhook-test`.
- `hl-cli doctor --webhook-test` reported `PASS` for root layout, daemon binary, identity key, vault decryption, `/healthz` (`200 OK`), webhook reachability, and the signed ping (`HTTP/1.1 200 OK`), and exited `0`.
- All drill containers and the temporary build volume were removed. No drill container, network, or volume remained. Pre-existing unrelated containers were not touched.

## 10. Residual Uncertainty

The following items require a live Linux host and were not verified:

1. Whether `172.17.0.1` is the reachable `docker0` gateway on the target host. The unit and the compose file now pin the same address, but a host with a different Docker address pool needs a matching override in both files.
2. Whether `systemd-creds` can bind to TPM2 on the target host. The unit and the activation command are correct, but the host capability is unknown.
3. Whether the Tailscale interface accepts the `:443` host port mapping without a conflict.
4. Whether Cloudflare Access policy replacement revokes a removed identity immediately. The reconciler now deletes stale managed applications, but the edge behavior needs a live check.
5. Whether Restic repository credentials and retention work against the operator's storage backend.
6. Whether the browser console renders correctly in every supported browser.
7. Whether `scripts/install.sh` creates the service user, unit link, and permissions correctly on a live `systemd` host. The script passed `bash -n` and the content test, not a systemd installation.
8. Whether the restore drill succeeds against the operator's real Restic repository and Cloudflare edge. The local Docker drill verified bundle import, permissions, and the signed webhook path only. The training manifest used dummy Cloudflare credentials, so the daemon logged one expected reconcile warning.

Until these checks run on the target host, treat the score as a static readiness estimate, not a deployment guarantee. The 2026-12-14 runtime checks ran against local Docker on a workstation, not the target hardware.
