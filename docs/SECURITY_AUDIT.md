# Security Audit: homelab-control-plane

## 1. Audit Metadata and Summary

### 1.0 Metadata and Static Checks

| Field               | Value                                                                                                                                                                                        |
| ------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Repository          | homelab-control-plane                                                                                                                                                                        |
| Branch              | main                                                                                                                                                                                         |
| HEAD commit         | `2c94328ae2aaf4f4deecb3dde5e3821dc5d1f350` (2026-12-18 10:36:51 +0100)                                                                                                                       |
| Audit baseline      | `9337fb93270922636286a2e9a0d586742445868a`                                                                                                                                                   |
| Previous baseline   | `8e426489f8a8b18fa3eaa8c1791761c9bf5a88c2` (2026-12-11 17:59:12 +0100)                                                                                                                       |
| Audit date          | 2026-12-18                                                                                                                                                                                   |
| Mode                | Phase C read-only audit. Phase A edits were applied before the report; only `docs/SECURITY_AUDIT.md` was written during Phase C.                                                             |
| Scope               | Entire Cargo workspace, `deploy/`, tests, dependency graph                                                                                                                                   |
| Prior audit         | `docs/SECURITY_AUDIT.md` (2026-12-11) and `docs/AUDIT.md`, carried forward into Sections 3 through 6                                                                                         |
| Working tree impact | Phase A edits in `ARCHITECTURE.md`, `crates/hl-core/src/manifest.rs`, `crates/hl-core/src/validation.rs`, and `tests/tests/manifest_validation.rs`, plus this report. No staging or commits. |

Commands executed and observed results:

| Check              | Command                                          | Exit | Result                                                                                                       |
| ------------------ | ------------------------------------------------ | ---- | ------------------------------------------------------------------------------------------------------------ |
| Formatting check   | `cargo fmt --all -- --check`                     | 0    | No formatting differences                                                                                    |
| CI gate            | `cargo xtask ci`                                 | 0    | Arch lint, `cargo deny check`, formatting, clippy with `-D warnings`, and workspace tests all pass           |
| Advisory scan      | `cargo audit --no-fetch`                         | 0    | 421 dependencies; `.cargo/audit.toml` ignores `RUSTSEC-2026-0620` and eight warnings (see `B-01` and `B-04`) |
| Policy scan        | `cargo deny check`                               | 0    | Output reports `advisories ok, bans ok, licenses ok, sources ok`; duplicate-version warnings only            |
| Unsafe scan        | `unsafe` over `crates/`                          | n/a  | 1 match, the literal error string at `crates/hl-secrets/src/bundle/staging.rs:112`; no unsafe blocks         |
| Panic scan         | `.unwrap()`, `.expect(`, `panic!` over `crates/` | n/a  | 0 matches in non-test code                                                                                   |
| Process spawn scan | `Command::new` over `crates/`                    | n/a  | 21 matches; all pass argument vectors, with no shell interpolation                                           |
| Marker scan        | `TODO`, `FIXME`, `HACK` over `crates/`           | n/a  | 0 matches                                                                                                    |
| Source size scan   | line count over `crates/**/*.rs`                 | 0    | Maximum file 249 lines; no `mod.rs`; no `#[cfg(test)]` in `crates/`                                          |

### 1.0.1 Backlog

- [x] B-01 Advisory `RUSTSEC-2026-0620` on `curve25519-dalek 4.1.3` (AVX-512 arithmetic bug, fixed in >= 5.1.0). Resolved 2026-12-20: the workspace `age` dependency moved 0.11 -> 0.13, which pulls `curve25519-dalek 5.1.0`, past the affected range. The `RUSTSEC-2026-0620` ignores in `.cargo/audit.toml` and `deny.toml` are removed; `cargo audit` and `cargo deny check` exit 0 without them. The classic x25519 vault key scheme is kept because deployed vaults, systemd credential identities, and recovery bundles use it. Age 0.13 deprecates `x25519::Identity::generate`, so `crates/hl-secrets/src/vault.rs` carries a documented `#[allow(deprecated)]` on `VaultIdentity::generate()`. A post-quantum identity migration would break deployed key formats and is out of scope. Verified by `cargo clippy -p hl-secrets --all-targets -- -D warnings` (exit 0) and `cargo test -p homelab-tests --test secrets_workflow` (23 passed, 0 failed).
- [x] B-02 Container images in `deploy/core-ingress/compose.yml` (`traefik:v3.3` at line 8 and `cloudflare/cloudflared:latest` at line 32) are pinned by digest. Resolved 2026-12-17 and closed in Phase A; promoted to `C-16`.
- [x] B-03 `cargo deny` configuration now exists at root `deny.toml`, with the advisory ignore, license allow-list, ban policy, and source policy configured. Resolved and closed in Phase A; promoted to `C-17`.
- [x] B-04 Upgrade debt resolved 2026-12-20. The workspace `ratatui` moved 0.29 -> 0.30, `inquire` 0.7 -> 0.9, and `crossterm` aligned 0.28 -> 0.29. This removes `paste` (RUSTSEC-2024-0436), `fxhash` (RUSTSEC-2025-0057), and `proc-macro-error2` (RUSTSEC-2026-0173) from the tree, collapses `crossterm` to a single 0.29.0, and leaves `lru` at 0.18.5 only, which satisfies both lru advisories (RUSTSEC-2026-0002 patched >= 0.16.3, RUSTSEC-2026-0253 patched >= 0.18.2). Those five ignores are removed from `.cargo/audit.toml`. Three unmaintained warnings remain and are externally blocked, because no fixed upstream release exists for any of them: `basic-toml` 0.1.10 (RUSTSEC-2026-0374, reached via `age` -> `i18n-embed-fl` -> `i18n-config`, all at latest versions), `chrono` 0.4.46 (RUSTSEC-2026-0543, a lockfile edge through `serde_with`'s optional `chrono_0_4` dependency that is not in the resolved build graph, and all versions are affected), and `unsafe-libyaml` 0.2.11 (RUSTSEC-2024-0449, tracked under B-05). No version bump can clear these, so they stay ignored with documented blockers. Verified by `cargo audit` and `cargo deny check` exiting 0, and `cargo clippy --workspace --all-targets -- -D warnings` exiting 0.
- [ ] B-05 Externally blocked, no local fix exists. `unsafe-libyaml` 0.2.11 (RUSTSEC-2024-0449, unmaintained, no fixed release) is a transitive YAML parser used for Traefik and cloudflared output rendering. Rendering uses trusted internal structures, not remote input, so current reachability is low. The latest `serde_yaml_ng` is 0.10.0 and still depends on `unsafe-libyaml ^0.2.11`; no replacement exists upstream. The ignore stays in `.cargo/audit.toml` until `serde_yaml_ng` or `unsafe-libyaml` ships a fix. Verified: `cargo audit` exits 0 with the documented ignore list.

### 1.1 Severity Counts

Open findings:

| Severity      | Open | Resolved |
| ------------- | ---- | -------- |
| Critical      | 0    | 0        |
| High          | 0    | 1        |
| Medium        | 0    | 2        |
| Low           | 0    | 1        |
| Informational | 0    | 0        |
| Total         | 0    | 4        |

Additional ledgers:

| Ledger                         | Open | Resolved |
| ------------------------------ | ---- | -------- |
| Findings `F-xx`                | 0    | 4        |
| Live-verification leads `N-xx` | 6    | 1        |
| Hardening items `H-xx`         | 0    | 7        |
| Backlog `B-xx`                 | 1    | 4        |
| Closed prior fixes `C-xx`      | 0    | 21       |
| Rejected candidates `R-xx`     | 0    | 6        |

Checkbox recount: Sections 3 through 6 contain 45 checkbox entries, with 6 open and 39 resolved. Including the backlog in Section 1.0.1, the document contains 50 checkbox entries, with 7 open and 43 resolved after B-01 and B-04 closed on 2026-12-20.

### 1.2 Executive Summary

Phase B static gates pass: `cargo fmt --all -- --check`, `cargo xtask ci`, `cargo audit --no-fetch`, and `cargo deny check` all exit 0. The audit exit 0 depends on `.cargo/audit.toml`, which ignores three unmaintained-crate advisories with no fixed release, so the dependency advisory state is not clean upstream. `B-01` and `B-04` were closed on 2026-12-20, and only `B-05` stays open. The workspace remains free of `unsafe` blocks, panic paths in production code, inline tests outside `tests/`, and files above 250 lines.

This Phase C review confirms one new Low finding, `F-04`: scoped stack `.env` files can remain on `tmpfs` when deployment fails before the compose block, when the deploy future is cancelled, after a post-compose error, and when backup bootstrap returns early. The file mode is `0600` inside a `0700` directory, so exploitation requires host-local access, and the documentation claim at `docs/DEPLOYMENT_READINESS_AUDIT.md:241` that the secret "never lingers on `tmpfs`" overstated the guarantee while the gap was open. Phase C is read-only, so the finding is reported, not fixed, in this report. A follow-up change has since remediated `F-04` with an RAII cleanup guard and closed the documentation gap. See Section 3 for the resolved entry.

The three prior confirmed findings remain resolved: `F-01` removed direct host exposure of `websecure`, `F-02` added Access application revocation, and `F-03` moved the daemon off `root` with a scoped write set. Run 1, Run 2, and Phase A alignment items are closed in Section 6. Open live leads remain `N-01`, `N-02`, `N-04`, `N-05`, `N-06` (`LEAF-008`), and `N-07` (`LEAF-011`), because no live Linux host or Cloudflare account is available. No evidence of remote code execution, credential leakage, or authentication bypass on the JSON API was found.

## 2. Trust Model

### 2.1 Untrusted Entrypoints

- GitHub webhook `POST /webhooks/{provider}` (`crates/homelab-d/src/webhook/router.rs:20-124`, `crates/homelab-d/src/webhook.rs:16-49`). Trusted only after constant-time HMAC verification and delivery-id replay checking (`crates/homelab-d/src/context.rs:104-109`, `crates/homelab-d/src/webhook/replay.rs`).
- Operator console `/api/*` (`crates/homelab-d/src/web/router.rs:14-53`, `crates/homelab-d/src/web.rs:152-191`). Trusted only after the `Authorization` bearer token matches in constant time or a server-side session cookie issued by `POST /api/auth/login` resolves to a live session; cookie-only mutations additionally pass a CSRF origin verdict. Failures are counted and paced.
- Static console `/`, `/index.html`, and the split asset modules under `ui/` served through the `ASSETS` table (`crates/hl-web/src/lib.rs:24-41`, `crates/hl-web/src/assets.rs:128-170`). Deliberately unauthenticated, no data, and served with a per-response CSP nonce and security headers.
- Local IPC line protocol (`crates/homelab-d/src/ipc.rs:61-115`). Trusted by transport: Unix socket mode `0600` (`crates/hl-ipc/src/wire.rs:15`, `crates/homelab-d/src/ipc.rs:81-86`), or loopback TCP on non-Unix platforms (`crates/homelab-d/src/ipc.rs:106-110`).
- Upstream Git sources and Compose files (`crates/homelab-d/src/git_sync.rs:10-66`, `crates/hl-wizard/src/source.rs:19-104`, `crates/hl-docker/src/render`). Untrusted content, read as build input. Git runs through argument vectors; revision strings pass `validate_revision` (`crates/hl-core/src/git.rs:10-30`).
- Cloudflare API responses (`crates/hl-ingress/src/cloudflare/client.rs` and related modules). Untrusted JSON, deserialized into typed models.
- MCP JSON-RPC on stdin (`crates/hl-mcp/src/main.rs:21-43`). Trusted local caller. Production actions route through `IpcActionExecutor` (`crates/hl-mcp/src/server.rs:47`).
- CLI arguments and wizard free text (`crates/hl-cli`, `crates/hl-wizard`). Validated at each step, including stack, network, env-key, cron, and restic repository validators.

### 2.2 Principals and Boundaries

- Tailscale operator: can reach the console listener and the `tailscale` Traefik entrypoint. Must still present the bearer token for data routes.
- LAN or public peer: must not reach `websecure` directly. `F-01` is closed; `deploy/core-ingress/compose.yml:21` publishes only the Tailscale address on port 8443.
- Cloudflare edge: terminates public and Zero Trust traffic and enforces Access. Trusted only when the origin has no direct reachable path and Access applications are reconciled.
- GitHub: source of signed webhook deliveries. Authenticated by HMAC only, with delivery deduplication.
- Local Unix user: can connect to the IPC socket if in the socket's group and mode. Commands include deploy, rollback, reconcile, and backup.
- Upstream repository author: controls Compose and Dockerfile content consumed at deploy time.
- Service account `homelab`: holds the age identity delivery, vault plaintext, Docker group access, and stack data. Docker group access remains root-equivalent on the host.

### 2.3 Coverage Ledger

| Area         | Files reviewed                                                                                                                                                                               | Boundary                                | Result                                    |
| ------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------- | ----------------------------------------- |
| `hl-core`    | `layout.rs`, `fs_atomic.rs`, `manifest.rs`, `git.rs`, `validation.rs`, `validation/*`                                                                                                        | Path layout, atomic I/O, manifest model | Covered, `C-21`                           |
| `hl-inspect` | `source.rs`, parsers                                                                                                                                                                         | Upstream Compose and Dockerfile input   | Covered, no open issue                    |
| `hl-wizard`  | `session.rs`, `journal.rs`, `engine.rs`, `gates.rs`, `source.rs`, `commit.rs`, `commit/manifest.rs`, `data.rs`, `flows/add_stack/validation.rs`                                              | Step state machine, journal, source use | Covered, no open issue                    |
| `hl-secrets` | `totp.rs`, `totp/guard.rs`, `env_writer.rs`, `redact.rs`, `scoped.rs`, `bundle.rs`, `bundle/archive.rs`, `bundle/staging.rs`, vault                                                          | Secret storage, TOTP, recovery bundle   | Covered, `H-07`, `N-07`                   |
| `hl-docker`  | `compose_runner.rs`, `engine.rs`, `render.rs`, `render/*`                                                                                                                                    | Compose generation and execution        | Covered, `C-20`                           |
| `hl-ingress` | `cloudflare.rs`, `cloudflare/client.rs`, `cloudflare/reconcile.rs`, `traefik.rs`, `static_config.rs`, `reconciler.rs`                                                                        | Edge routing, DNS, Access               | Covered, `F-01`, `F-02`, `C-02`           |
| `hl-backup`  | `runner.rs`, `runtime.rs`, `snapshot.rs`, `snapshot/*`                                                                                                                                       | Restic execution, restore               | Covered, `F-04`                           |
| `hl-ipc`     | `wire.rs`, `client.rs`, `state.rs`, `rollback.rs`                                                                                                                                            | Shared IPC contract and durable state   | Covered, `C-01`, `C-08`                   |
| `hl-mcp`     | `main.rs`, `tools.rs`, `server.rs`, `providers.rs`, `providers/ipc.rs`, `redact.rs`, `identity.rs`                                                                                           | Local tool execution                    | Covered, `N-06` (`LEAF-008`)              |
| `homelab-d`  | `main.rs`, `web.rs`, `web/*`, `webhook/*`, `ipc.rs`, `net.rs`, `state.rs`, `audit.rs`, `deploy.rs`, `deploy/*`, `context/*`, `context/deploy.rs`, `git_sync.rs`, `health.rs`, `scheduler.rs` | Daemon trust boundaries                 | Covered, `F-03`, `F-04`, `H-01` to `H-06` |
| `hl-cli`     | `commands/apply.rs`, `commands/apply/rollback.rs`, `commands/backup.rs`, `commands/secret.rs`, `prompts.rs`, `identity.rs`, `wizard/init.rs`                                                 | Operator CLI                            | Covered, `C-20`, `C-21`                   |
| `hl-tui`     | `snapshot.rs`, `dashboard.rs`, `main.rs`                                                                                                                                                     | Local dashboard                         | Covered, `B-04` via `lru`                 |
| `hl-log`     | `main.rs`                                                                                                                                                                                    | Local log tailer                        | Covered, no open issue                    |
| `hl-web`     | `lib.rs`, `assets.rs`, `ui/*.html`, `ui/*.js`, `ui/styles*.css`                                                                                                                              | Static console shell                    | Covered, `H-01`, `R-06`                   |
| `xtask`      | `arch_lint.rs`, `runner.rs`, `main.rs`, CI tasks                                                                                                                                             | Build gates                             | Covered, no open issue                    |
| `tests`      | `tests/**`                                                                                                                                                                                   | Test fixtures                           | Covered, `F-04` regression tests          |
| `deploy/`    | `homelab-d.service`, `core-ingress/compose.yml`                                                                                                                                              | Host and ingress deployment             | Covered, `F-01`, `F-03`, `C-16`           |

## 3. Confirmed Findings

- [x] F-01 High: `websecure` binds all interfaces, so public and Zero Trust routes can be reached directly and bypass Cloudflare Access.
- [x] F-02 Medium: Cloudflare Access policies are never revoked or deleted when an email, domain, or route is removed.
- [x] F-03 Medium: daemon runs as `root` with a broad writable set and reachable Docker control.
- [x] F-04 Low: scoped `.env` files can remain on `tmpfs` after pre-compose deployment errors, async cancellation, post-compose errors, and backup bootstrap early returns. Resolved 2026-12-18 by a follow-up RAII cleanup guard; see the F-04 entry below.

### F-01 High: Direct origin reachability bypasses Cloudflare Access (resolved)

- Trust boundary: `zero-trust` and `public` exposure tiers assume Cloudflare's edge is the only path to the origin. Access policy enforcement happens at that edge.
- Baseline code path: `crates/hl-ingress/src/static_config.rs` declared `websecure: address: ":443"`, a wildcard bind on every host interface. Public and `zero-trust` routes attached to `websecure`. `deploy/core-ingress/compose.yml` published `443:443` on the host.
- Current control: `deploy/core-ingress/compose.yml:21` publishes only `${TAILSCALE_IP:-127.0.0.1}:443:8443`. The host mapping reaches the internal `tailscale` entrypoint, not `websecure`. `cloudflared` reaches `websecure` over the shared `proxy-net` (`deploy/core-ingress/compose.yml:28-29`, `:43-44`). The host does not publish `websecure` on a LAN interface.
- Residual risk: an operator who edits the compose file to publish `443:443` restores the original exposure. Keep the mapping under review.
- Impact at baseline: a peer that could reach host TCP 443 could send `Host: app.example.com` with SNI for that name and reach a backend that was intended to be protected by Cloudflare Access. The current mapping removes that path.

### F-02 Medium: Cloudflare Access state is append-only, so revocation is incomplete (resolved)

- Trust boundary: the manifest and `access_emails` list are the source of truth for who may reach a Zero Trust hostname.
- Baseline code path: the provider only created or updated Access applications. Removing an email, a domain, or a route did not delete the application.
- Current control: `crates/hl-ingress/src/cloudflare/reconcile.rs:42-52` lists live Access applications. It deletes every application whose name starts with the `homelab-` prefix and whose name is not in the desired policy set. The provider exposes `list_access_applications` and `delete_access_application`.
- Residual risk: applications without the managed prefix are left in place for manual cleanup. The operator must keep the prefix or clean legacy applications by hand. Verify the revocation behavior on a live account with lead `N-02`.
- Impact at baseline: after an operator removed an email from `access_emails`, removed a `zero-trust` route, or narrowed the allowed domain, the existing Cloudflare Access application could continue to admit the previously allowed identity until manual cleanup. The current reconciler closes this window for managed applications.

### F-03 Medium: daemon runs as root (resolved)

- Trust boundary: the daemon parses remote webhook JSON, remote Cloudflare JSON, and untrusted Git and Compose content. It must not hold host root.
- Baseline code path: the unit set `User=root` and granted `ReadWritePaths=/srv/homelab /run`.
- Current control: `deploy/homelab-d.service:11-13` sets `User=homelab`, `Group=homelab`, and `SupplementaryGroups=docker`. `deploy/homelab-d.service:49` limits writes to `ReadWritePaths=/srv/homelab`. `RuntimeDirectory=homelab-d` and `RuntimeDirectoryMode=0700` cover the socket and runtime environment directory (`deploy/homelab-d.service:50-51`). The unit keeps `ProtectSystem=strict`, `NoNewPrivileges=true`, an empty `CapabilityBoundingSet`, and the remaining sandbox directives (`deploy/homelab-d.service:36-40`).
- Residual risk: Docker group membership is root-equivalent on the host. A daemon compromise that reaches the Docker socket can still control containers. The unit reduces direct host root, not all container-mediated risk.
- Impact at baseline: any memory-safety or logic defect reachable from the daemon's parsers or from the IPC and web surfaces yielded host root, including the age identity in `/etc/credstore.encrypted` and every stack's data.

### F-04 Low: Scoped `.env` cleanup does not cover all failure paths (resolved)

- Trust boundary: scoped `.env` files hold decrypted stack secrets on `tmpfs` under `/run/homelab-d/env/<stack>.env` (`crates/hl-core/src/layout.rs` runtime environment path, file mode `0600` in mode `0700` directory) and must be unlinked as soon as the compose run finishes. The files are generated from the vault during deployment (`crates/hl-secrets/src/env_writer.rs:17-47`) and referenced by rendered Compose `env_file` entries (`crates/hl-docker/src/render/yaml.rs:13-15,91-93`).
- Verified code path: `crates/homelab-d/src/context/deploy.rs:31-33` materializes the env before deploy, and `:109` materializes it before re-materializing rollback. Cleanup runs only inside `unlink_stack_env_after_compose` (`crates/homelab-d/src/deploy.rs:162-174`) around the compose block at `crates/homelab-d/src/deploy.rs:88-94` and `crates/homelab-d/src/deploy/docker.rs:26-32`. Pre-compose failures in `crates/homelab-d/src/deploy.rs:85-87` and `crates/homelab-d/src/deploy/docker.rs:16-25` return before cleanup. Post-compose outcome resolution at `crates/homelab-d/src/deploy.rs:96-101` and context errors at `crates/homelab-d/src/context/deploy.rs:42,48,58,61` also skip cleanup. Backup bootstrap materializes all stacks at `crates/hl-backup/src/runtime.rs:16-33`, but early returns at `crates/hl-backup/src/runtime.rs:100-106,116-122` skip the cleanup at `:135`; an earlier failing stack in `boot_stacks` (`:52-61`) leaves later stacks' env files behind.
- Missing control: there is no RAII or drop guard around materialized env files, so cancellation of the deploy future during compose execution and `SIGKILL` between materialization and cleanup leave the secret behind. The backup path also does not clean up stacks that were materialized but never booted. Existing tests at baseline did not close the gap: `tests/tests/daemon_workflow/deploy.rs` asserted the env file remained after a mock deploy and covered only compose failure. The documentation at `docs/DEPLOYMENT_READINESS_AUDIT.md:241` states the secret "never lingers on `tmpfs`", which overclaims the current guarantee.
- Current control: `hl_secrets::StackEnvGuard` (`crates/hl-secrets/src/env_guard.rs`) unlinks the materialized `.env` on every drop. `DaemonContext::deploy_stack` and `rollback_stack` hold the guard across the full flow (`crates/homelab-d/src/context/deploy.rs:31-33,108-110`), so pre-compose errors, cancellation, and post-compose errors all clean up. `ComposeBootstrapper::boot` binds the guard at the top (`crates/hl-backup/src/runtime.rs:138-140`), closing the early-return leak. On the backup path, `materialize_runtime` (`crates/hl-backup/src/runtime.rs:20-55`) unlinks every `.env` it materialized when materialization or the dynamic config write fails, and `boot_stacks` (`crates/hl-backup/src/runtime.rs:79-102`) unlinks every manifest stack `.env` when any stack fails to boot, so a partial materialize or partial boot cannot leave decrypted secrets on `tmpfs`. `bootstrap_restore` (`crates/hl-backup/src/restore.rs:63-89`) relies on this source level cleanup. The deployer unlink after a successful compose run remains and is idempotent with the guard. CLI apply failures and run paths clean up all rendered stack envs, CLI rollback materializes the scoped env before compose and cleans it on exit, and backup pre-hooks unlink the scoped env after reading it (`crates/hl-cli/src/commands/apply.rs`, `crates/hl-cli/src/commands/apply/rollback.rs`, `crates/hl-backup/src/snapshot.rs`). Regression coverage: `tests/tests/daemon_workflow/env_guard.rs`, `tests/tests/backup_env_guard.rs`, `tests/tests/backup_env.rs`, and `tests/tests/cli_workflow/lifecycle.rs`.
- Bounded impact and preconditions: reading the leftover file requires host-local access as the service account or root, or a process with access to `/run/homelab-d/env`; the directory is `0700` and the file is `0600`. The remote surfaces cannot read the file directly. The defect extends the lifetime of decrypted stack secrets on `tmpfs` after failures and can expose them through host-local backup, memory capture, or inspection. Severity is Low. The follow-up change has applied this remediation and updated the deployment audit claim.

## 4. Live-Verification Leads

- [ ] N-01 Verify `F-01` reachability on a real host: confirm which interfaces own TCP 443, whether an external firewall blocks it, and whether `curl -k --resolve app.<domain>:443:<host-ip> https://app.<domain>/` returns the backend without an Access redirect. Depends on the actual network topology.
- [ ] N-02 Verify Cloudflare Access behavior: after removing one email from `access_emails` and running reconcile, inspect the Cloudflare API for the app and its policies, confirm whether the inline `policies` array replaced the policy set, and confirm whether the removed identity still authenticates.
- [x] N-03 Verified the `homelab-d.service` root requirement: the current unit uses `User=homelab`, `Group=homelab`, and `SupplementaryGroups=docker` (`deploy/homelab-d.service:11-13`). The systemd credential supplies the age identity (`deploy/homelab-d.service:23`), and `RuntimeDirectory=homelab-d` owns the socket path (`:50-51`). Confirm the Docker group path on the target host.
- [ ] N-04 Verify filesystem modes on a Linux host: `stat -c '%a %U %G' /srv/homelab/secrets /srv/homelab/secrets/vault.age /srv/homelab/runtime/env/*.env /run/homelab-d.sock`. Expected `0700` for `secrets/` and `runtime/env/`, `0600` for vault, `.env`, and the socket.
- [ ] N-05 Verify tunnel credential handling: `stat -c '%a %U %G' /srv/homelab/secrets/cloudflared/credentials.json`. The wizard commit writes the file through `atomic_write_secret` (`crates/hl-wizard/src/commit.rs:62`), and `deploy/core-ingress/compose.yml:42` mounts it read-only.
- [ ] N-06 (`LEAF-008`) Verify the `hl-mcp` redactor env loader on a live host. A follow-up change fixed the loader defect: `crates/hl-mcp/src/redact.rs:61-87` now scans `*.env` files under `layout.runtime_env_dir()`, the directory that holds materialized stack env files. `tests/tests/observability_mcp/redaction.rs` covers the scan. Run a host canary with secrets in `/run/homelab-d/env/<stack>.env` and confirm redaction behavior on the deployed path. Live verification is pending because no target host is available.
- [ ] N-07 (`LEAF-011`) Verify the live systemd credential identity path. `deploy/homelab-d.service:23` delivers `LoadCredentialEncrypted=age-identity:/etc/credstore.encrypted/homelab-age.cred`, and `crates/hl-secrets/src/scoped.rs:17-25` prefers `$CREDENTIALS_DIRECTORY/age-identity` when that regular file exists, otherwise `secrets/identity.key`. Confirm the credential directory contents and identity resolution on the target host. Live verification is pending because no target host is available.

## 5. Hardening Items

- [x] H-01 Add console response security headers. `crates/hl-web/src/lib.rs:31-72` now emits a per-response CSP nonce plus `X-Content-Type-Options`, `Referrer-Policy`, `X-Frame-Options`, and `Cache-Control: no-store`. Covered by `tests/tests/web_console/security.rs:16,218`.
- [x] H-02 Replace string-prefix wildcard bind checks with parsed socket addresses. `crates/homelab-d/src/net.rs:10-44` parses addresses and rejects wildcard spellings; startup callers use it (`crates/homelab-d/src/main.rs:82,106,164`). Covered by `tests/tests/daemon_workflow/net.rs:6,22,38`.
- [x] H-03 Bound and zeroize web wizard state. `crates/homelab-d/src/web/sessions.rs` caps active sessions at `MAX_ACTIVE_SESSIONS`, expires idle sessions, and stores TOTP seeds in `Zeroizing` buffers. Covered by `tests/tests/web_console/sessions.rs` and `tests/tests/web_console/wizard.rs`.
- [x] H-04 Add webhook replay protection. `crates/homelab-d/src/webhook/replay.rs` bounds and expires `X-GitHub-Delivery` ids, and `crates/homelab-d/src/context.rs:176` records them after HMAC verification. Covered by `tests/tests/daemon_workflow/webhook.rs:81` and `tests/tests/daemon_workflow/replay.rs:6`.
- [x] H-05 Authenticate the non-Unix IPC transport or refuse non-loopback addresses. `crates/homelab-d/src/ipc.rs:106-110` rejects non-loopback TCP binds; Unix sockets use mode `0600` (`crates/homelab-d/src/ipc.rs:81-86`). Covered by `tests/tests/daemon_workflow/net.rs:55`.
- [x] H-06 Add a bounded failure delay or rate limit to bearer verification. `crates/homelab-d/src/web.rs:114-150` counts failures, enforces a cooldown, and delays failure responses; state persists through `crates/homelab-d/src/web/auth_state.rs`. Covered by `tests/tests/web_console/security.rs:157,187`.
- [x] H-07 Scope TOTP replay state to the account and seed, not the raw code, and persist the failure counter. `crates/hl-secrets/src/totp/guard.rs:70-137` keys replay state by seed fingerprint and time step, persists state atomically, and persists lockout state. Covered by `tests/tests/secrets_workflow/totp.rs:102,144,164`.

## 6. Closed Prior Fixes and Rejected Candidates

### 6.1 Closed Fixes

- [x] C-01 Image references normalize and compare digests from bare and `repo@sha256:` forms. `crates/hl-ipc/src/rollback.rs:9-27`; re-exported at `crates/homelab-d/src/deploy.rs:140-141`. Covered by `tests/tests/ipc_contract/rollback.rs:15-56`.
- [x] C-02 DNS deletes are limited to records matching this plan's tunnel CNAME. `crates/hl-ingress/src/cloudflare.rs:140-175`. Covered by `tests/tests/ingress_workflow/reconcile.rs:9`.
- [x] C-03 Production MCP mutating tools use `IpcActionExecutor` instead of a local executor. `crates/hl-mcp/src/server.rs:47`; `PassiveActionExecutor` remains test and offline only (`crates/hl-mcp/src/providers.rs:162-171`). Covered by `tests/tests/observability_mcp/protocol.rs` and `tests/tests/observability_mcp/totp.rs:165`.
- [x] C-04 Local builds honor the recorded deploy commit. `crates/homelab-d/src/deploy.rs:106-117`, `crates/homelab-d/src/deploy/docker.rs:16-22`; revision validation at `crates/homelab-d/src/git_sync.rs:53` and `crates/hl-core/src/git.rs:10-30`. Covered by `tests/tests/daemon_workflow/git.rs:8,43`.
- [x] C-05 Traefik static and cloudflared configuration are generated from the manifest. `crates/hl-ingress/src/static_config.rs:16-61`. Covered by `tests/tests/ingress_workflow/compile.rs:59`, `tests/tests/ingress_config.rs:44`, and `tests/tests/ingress_workflow/static_write.rs:11,40`.
- [x] C-06 Backup interval derives from the manifest schedule. `crates/homelab-d/src/main.rs:62-70`. Covered by `tests/tests/remediation.rs:45`.
- [x] C-07 Tunnel drift is checked against live Cloudflare configuration before writing. `crates/hl-ingress/src/cloudflare/reconcile.rs:20-30` and `crates/hl-ingress/src/reconciler.rs:63-85`. Covered by `tests/tests/ingress_workflow/reconcile.rs:97,118`.
- [x] C-08 Corrupt `state.json` is quarantined and recovered. `crates/hl-ipc/src/state.rs:89-125`. Covered by `tests/tests/ipc_contract/state.rs:92,107` and `tests/tests/daemon_workflow/state.rs:126`.
- [x] C-09 Stack names are validated before log file access. `crates/homelab-d/src/web/logs.rs:127`. Covered by `tests/tests/web_console/logs.rs:93`.
- [x] C-10 The API token is accepted only from the `Authorization` header. `crates/homelab-d/src/web.rs:114-129,153-159`. Covered by `tests/tests/web_console/logs.rs:112` and `tests/tests/web_console/security.rs:157,187`.
- [x] C-11 TOTP verification rejects replays and locks out after repeated failures. `crates/hl-secrets/src/totp/guard.rs:81-127`. Covered by `tests/tests/secrets_workflow/totp.rs:102,144,164` and `tests/tests/observability_mcp/totp.rs:131`.
- [x] C-12 Startup warns when no web token is configured. `crates/homelab-d/src/main.rs:117`. No dedicated test; verification is by code inspection.
- [x] C-13 The webhook listener refuses wildcard binds unless explicitly overridden. `crates/homelab-d/src/net.rs:10-34`; callers at `crates/homelab-d/src/main.rs:82,106`; unit binding at `deploy/homelab-d.service:28`. Covered by `tests/tests/daemon_workflow/net.rs:6,22,38,74`.
- [x] C-14 Atomic writes fsync the parent directory after rename. `crates/hl-core/src/fs_atomic.rs:75,92`. Covered by `tests/tests/core_workflow.rs:48`.
- [x] C-15 Bearer and webhook comparisons use constant-time equality. `crates/homelab-d/src/web.rs:127`, `crates/homelab-d/src/webhook.rs:48`. Covered by `tests/tests/web_console/security.rs:157` and `tests/tests/daemon_workflow/webhook.rs:37`.
- [x] C-16 (`B-02`) Ingress container images are pinned by digest in `deploy/core-ingress/compose.yml:8,32`. Verified in Phase A; covered by `tests/tests/ingress_workflow/compile.rs:34`.
- [x] C-17 (`B-03`) Root `deny.toml` configures advisory ignore, license allow-list, bans, and source policy. `.cargo/audit.toml` records the advisory ignores for `cargo audit`; `cargo deny check` exits 0 in Phase B. Invoked from `xtask/src/main.rs:54` and `xtask/src/runner.rs:49`.
- [x] C-18 (Run 1) Backup credential lookup matches admin keys exactly, uppercase, or lowercase. `crates/hl-secrets/src/vault_model.rs:39-48` via `crates/homelab-d/src/context/secrets.rs:28-30,129-150`; covered by `tests/tests/daemon_workflow/backup_credentials.rs:36,57,69,90`. Residual test note is closed: `credential_keys_are_matched_case_insensitively` now asserts both the repository and password values, matching the exact-spelling test. No production defect was found.
- [x] C-19 (Run 2 `LEAF-005`) Canonical TOTP issuer resolves the trimmed manifest node name or falls back to `TOTP_ISSUER`. `crates/hl-secrets/src/totp.rs:26-31`; callers at `crates/homelab-d/src/web.rs:173`, `crates/homelab-d/src/web/wizard.rs:121`, `crates/hl-mcp/src/identity.rs:14`, and `crates/hl-cli/src/wizard/init.rs:61`; documented at `ARCHITECTURE.md:166`; covered by `tests/tests/secrets_workflow/totp.rs:77`. Note: `crates/hl-secrets/src/bundle.rs:35,63` still verifies with the constant `TOTP_ISSUER`; RFC 6238 codes do not depend on issuer label and the parity test covers verification.
- [x] C-20 (Run 2 `LEAF-024`) Rendered Compose uses the manifest proxy network value. `crates/hl-docker/src/render/preset_env.rs:38-51`; CLI callers use `&manifest.node.proxy_network` at `crates/hl-cli/src/commands/apply.rs:136`, `crates/hl-cli/src/commands/backup.rs:98`, and `crates/hl-cli/src/commands/apply/rollback.rs:86`; covered by `tests/tests/docker_render_zero_touch/proxy_network.rs:16`. Phase A also updated `ARCHITECTURE.md:69`.
- [x] C-21 (Phase A alignment) `validate_network_name` enforces 1-253 character network names starting with an ASCII alphanumeric and containing only ASCII alphanumerics, `_`, `.`, or `-`; `Manifest::validate` calls it on `node.proxy_network` at `crates/hl-core/src/validation.rs:51-67` and `crates/hl-core/src/manifest.rs:137`; covered by `tests/tests/manifest_validation.rs:74`. Phase A verified the only pre-manifest `HostStatus::probe` caller is `crates/hl-cli/src/wizard/init.rs:142,153,166`; post-manifest paths use the manifest value. `ARCHITECTURE.md:69,166` was aligned with the network default and canonical TOTP issuer.

### 6.2 Rejected Candidates

- [x] R-01 Unauthenticated `/` and `/index.html` is not a finding. The shell contains no data, and every `/api/*` route is behind the `authorize` guard, which accepts the bearer token or a server-side session cookie (`crates/homelab-d/src/web/router.rs:52`, `crates/homelab-d/src/web.rs:152`). Login needs an unauthenticated page.
- [x] R-02 Predictable wizard session ids are not exploitable. Session routes require the bearer token, and active sessions are capped and expiring with zeroizing TOTP seeds (`crates/homelab-d/src/web/sessions.rs`). No data is exposed without the token.
- [x] R-03 No unsafe code or panic macros in production paths. The only `unsafe` hit is the literal error message "unsafe archive path" at `crates/hl-secrets/src/bundle/staging.rs:112`.
- [x] R-04 No shell injection in process execution. Calls use `Command::new` with argument vectors, including `crates/hl-wizard/src/source.rs:74-77`, `crates/homelab-d/src/git_sync.rs:71-73`, `crates/hl-backup/src/runner.rs`, and `crates/hl-docker/src/compose_runner.rs`.
- [x] R-05 Recovery bundle extraction validates entry paths and rejects traversal. `crates/hl-secrets/src/bundle/archive.rs` and `crates/hl-secrets/src/bundle/staging.rs:111-132`.
- [x] R-06 No DOM XSS sink in the console. The current console sources (`crates/hl-web/src/ui/index-*.html`, `crates/hl-web/src/ui/*.js`) contain no `innerHTML`, `insertAdjacentHTML`, `document.write`, or `eval` sinks; data rendering uses text nodes.

## 7. Final Verification

Baseline commit: `9337fb93270922636286a2e9a0d586742445868a`.
Previous baseline commit: `8e426489f8a8b18fa3eaa8c1791761c9bf5a88c2`.
Phase C working tree HEAD: `2c94328ae2aaf4f4deecb3dde5e3821dc5d1f350` on branch `main`, with Phase A changes and this report unstaged. No staging or commits were performed.

Status: Phase C audit report complete. No open confirmed findings remain; `F-04` (Low) was resolved 2026-12-18 by a follow-up change. Open live leads: `N-01`, `N-02`, `N-04`, `N-05`, `N-06` (`LEAF-008`), and `N-07` (`LEAF-011`). Open backlog: `B-05`, which is externally blocked because `serde_yaml_ng` 0.10.0 still depends on unmaintained `unsafe-libyaml` 0.2.11. Backlog items `B-01` and `B-04` were closed on 2026-12-20 by a dependency follow-up change; see Section 1.0.1 and the follow-up verification below. Closed hardening items: `H-01` through `H-07`. Closed fixes: `C-01` through `C-21` (including `B-02` as `C-16`, `B-03` as `C-17`, Run 1 as `C-18`, Run 2 as `C-19` and `C-20`, and Phase A alignment as `C-21`). Rejected candidates: `R-01` through `R-06`. Human approval was granted for `F-04`, and the follow-up change resolved it. Live leads `N-06`/`N-07` still require human approval and a target host before live verification.

Regression test mappings:

| ID   | Fix summary                                                                                                                                                                           | Regression tests                                                                                                                                    |
| ---- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------- |
| F-01 | Removed host port publication of `websecure`; tunnel reaches Traefik over `proxy-net`                                                                                                 | `tests/tests/ingress_workflow/compile.rs:11`                                                                                                        |
| F-02 | Reconciles and deletes stale managed Access applications; replaces policies to revoke removed identities                                                                              | `tests/tests/ingress_workflow/access.rs:79,131`                                                                                                     |
| F-03 | Dedicated `homelab` service account, Docker group, scoped runtime directory and write paths                                                                                           | `tests/tests/deploy_units.rs:11`                                                                                                                    |
| F-04 | RAII `StackEnvGuard` unlinks scoped `.env` on deploy, rollback, CLI apply/rollback, and pre-hook paths; backup `materialize_runtime` and `boot_stacks` unlink touched envs on failure | `tests/tests/daemon_workflow/env_guard.rs`, `tests/tests/backup_env_guard.rs`, `tests/tests/backup_env.rs`, `tests/tests/cli_workflow/lifecycle.rs` |
| H-01 | CSP nonce plus nosniff, no-referrer, DENY, and no-store on console responses                                                                                                          | `tests/tests/web_console/security.rs:16,218`                                                                                                        |
| H-02 | Parsed `SocketAddr` wildcard rejection for every IPv4 and IPv6 spelling                                                                                                               | `tests/tests/daemon_workflow/net.rs:6,22,38`                                                                                                        |
| H-03 | Bounded, expiring wizard sessions and zeroizing TOTP seeds with random session ids                                                                                                    | `tests/tests/web_console/sessions.rs`, `tests/tests/web_console/wizard.rs`                                                                          |
| H-04 | `X-GitHub-Delivery` TTL deduplication after HMAC verification                                                                                                                         | `tests/tests/daemon_workflow/webhook.rs:81`, `tests/tests/daemon_workflow/replay.rs:6`                                                              |
| H-05 | Non-Unix TCP IPC rejects non-loopback bind addresses                                                                                                                                  | `tests/tests/daemon_workflow/net.rs:55`                                                                                                             |
| H-06 | Bearer verification cooldown after repeated failures                                                                                                                                  | `tests/tests/web_console/security.rs:157,187`                                                                                                       |
| H-07 | Replay state keyed by seed fingerprint and matched time step; lockout persisted atomically                                                                                            | `tests/tests/secrets_workflow/totp.rs:102,144,164`                                                                                                  |
| C-01 | Normalized digest pinning for rollback                                                                                                                                                | `tests/tests/ipc_contract/rollback.rs:15-56`                                                                                                        |
| C-02 | Scoped DNS orphan deletion                                                                                                                                                            | `tests/tests/ingress_workflow/reconcile.rs:9`                                                                                                       |
| C-03 | MCP actions routed through IPC executor                                                                                                                                               | `tests/tests/observability_mcp/protocol.rs`, `tests/tests/observability_mcp/totp.rs:165`                                                            |
| C-04 | Local build rollback honors recorded commit                                                                                                                                           | `tests/tests/daemon_workflow/git.rs:8,43`                                                                                                           |
| C-05 | Manifest-rendered Traefik and cloudflared config                                                                                                                                      | `tests/tests/ingress_workflow/compile.rs:59`, `tests/tests/ingress_config.rs:44`, `tests/tests/ingress_workflow/static_write.rs:10,39`              |
| C-06 | Backup interval derived from manifest cron                                                                                                                                            | `tests/tests/remediation.rs:45`                                                                                                                     |
| C-07 | Tunnel drift checked against live configuration                                                                                                                                       | `tests/tests/ingress_workflow/reconcile.rs:97,118`                                                                                                  |
| C-08 | Corrupt state quarantine and backup recovery                                                                                                                                          | `tests/tests/ipc_contract/state.rs:92,107`, `tests/tests/daemon_workflow/state.rs:126`                                                              |
| C-09 | Validated stack names before log access                                                                                                                                               | `tests/tests/web_console/logs.rs:93`                                                                                                                |
| C-10 | Header-only bearer token                                                                                                                                                              | `tests/tests/web_console/logs.rs:112`, `tests/tests/web_console/security.rs:157,187`                                                                |
| C-11 | TOTP replay rejection and lockout                                                                                                                                                     | `tests/tests/secrets_workflow/totp.rs:102,144,164`, `tests/tests/observability_mcp/totp.rs:131`                                                     |
| C-12 | Startup warning when no web token is configured                                                                                                                                       | None (verified by code inspection at `crates/homelab-d/src/main.rs:117`)                                                                            |
| C-13 | Webhook wildcard bind refusal unless explicitly overridden                                                                                                                            | `tests/tests/daemon_workflow/net.rs:6,22,38,74`                                                                                                     |
| C-14 | Parent directory fsync after atomic rename                                                                                                                                            | `tests/tests/core_workflow.rs:48`                                                                                                                   |
| C-15 | Constant-time bearer and webhook comparisons                                                                                                                                          | `tests/tests/web_console/security.rs:157`, `tests/tests/daemon_workflow/webhook.rs:37`                                                              |
| C-16 | Digest-pinned ingress images (`B-02`)                                                                                                                                                 | `tests/tests/ingress_workflow/compile.rs:34`                                                                                                        |
| C-17 | Root dependency policy (`B-03`)                                                                                                                                                       | `cargo deny check` in Phase B                                                                                                                       |
| C-18 | Case-insensitive backup admin credential lookup (Run 1)                                                                                                                               | `tests/tests/daemon_workflow/backup_credentials.rs:36,57,69,90`                                                                                     |
| C-19 | Canonical TOTP issuer (Run 2 `LEAF-005`)                                                                                                                                              | `tests/tests/secrets_workflow/totp.rs:77`                                                                                                           |
| C-20 | Manifest proxy network override (Run 2 `LEAF-024`)                                                                                                                                    | `tests/tests/docker_render_zero_touch/proxy_network.rs:16`                                                                                          |
| C-21 | Manifest proxy network validation and documentation alignment (Phase A)                                                                                                               | `tests/tests/manifest_validation.rs:74`                                                                                                             |

Verification commands run and observed results:

```bash
cargo fmt --all -- --check
cargo xtask ci
cargo audit --no-fetch
cargo deny check
```

| Check                        | Exit | Result                                                                                                 |
| ---------------------------- | ---- | ------------------------------------------------------------------------------------------------------ |
| `cargo fmt --all -- --check` | 0    | No formatting differences                                                                              |
| `cargo xtask ci`             | 0    | Arch lint, deny check, formatting, clippy with `-D warnings`, and workspace tests all pass             |
| `cargo audit --no-fetch`     | 0    | 421 dependencies; ignores configured in `.cargo/audit.toml` for `RUSTSEC-2026-0620` and eight warnings |
| `cargo deny check`           | 0    | `advisories ok, bans ok, licenses ok, sources ok`; duplicate-version warnings only                     |

Follow-up change, 2026-12-20, backlog items `B-01` and `B-04`. Workspace dependency bumps in `Cargo.toml`: `age` 0.11 -> 0.13, `ratatui` 0.29 -> 0.30, `inquire` 0.7 -> 0.9, and `crossterm` 0.28 -> 0.29. Config pruning: `.cargo/audit.toml` keeps only the three upstream-blocked unmaintained ignores (RUSTSEC-2026-0374, RUSTSEC-2026-0543, RUSTSEC-2024-0449), and `deny.toml` drops the `RUSTSEC-2026-0620` ignore. One code change: a documented `#[allow(deprecated)]` on `VaultIdentity::generate()` in `crates/hl-secrets/src/vault.rs`.

Follow-up verification commands run and observed results:

| Check                                                     | Exit | Result                                                                                          |
| --------------------------------------------------------- | ---- | ----------------------------------------------------------------------------------------------- |
| `cargo clippy -p hl-secrets --all-targets -- -D warnings` | 0    | Age 0.13 compiles clean; the deprecated x25519 generate call is covered by the documented allow |
| `cargo test -p homelab-tests --test secrets_workflow`     | 0    | 23 passed, 0 failed; vault behavior unchanged                                                   |
| `cargo clippy --workspace --all-targets -- -D warnings`   | 0    | Ratatui 0.30, inquire 0.9, and crossterm 0.29 compile with no API breaks                        |
| `cargo test`                                              | 0    | 310 tests passed, 0 failed across the workspace                                                 |
| `cargo audit`                                             | 0    | 493 lockfile dependencies scanned; only the three documented upstream-blocked ignores remain    |
| `cargo deny check`                                        | 0    | `advisories ok, bans ok, licenses ok, sources ok`; the stale `RUSTSEC-2026-0620` ignore is gone |
| `cargo xtask ci`                                          | 0    | Arch lint, deny, formatting, clippy with `-D warnings`, and workspace tests all pass            |

Live-verification leads `N-01`, `N-02`, `N-04`, `N-05`, `N-06`, and `N-07` still require a real Linux host and Cloudflare account. Backlog items `B-01` and `B-04` were closed by the 2026-12-20 dependency follow-up above; open backlog item `B-05` remains an externally blocked dependency follow-up. Finding `F-04` is resolved by a follow-up change (Section 3). Human approval is requested before live verification of the open leads.
