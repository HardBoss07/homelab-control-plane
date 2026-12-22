# Homelab Control Plane: Read-Only Audit

> Historical snapshot. The `PLAN.md` checklist was implemented and the scratchpad was retired; the audit findings were carried into `docs/SECURITY_AUDIT.md`.
>
> Status update: this document records the audit baseline, not the current code. Findings C1, C2, C3, H1, H2, H3, H4, H5, H6, H7, M1, M2, M3, M4, M5, M6, M8, M9, M10, L2, L5, L6, L7, I2, and I3 were remediated in later changes. The line numbers below refer to the baseline and do not describe the current files. Use `docs/DEPLOYMENT_READINESS_AUDIT.md` for the current deployment readiness assessment. The `User=root` finding I4 is closed: the unit now runs as `homelab` (`deploy/homelab-d.service:10`).

Audit performed against `PLAN.md`, `AGENTS.md`, `ARCHITECTURE.md`, `example.homelab.toml`, `Cargo.toml`, `clippy.toml`, `rust-toolchain.toml`, and `xtask/`. No files were created, edited, formatted, or deleted; no mutating git commands were run. All claims cite source lines or command output.

---

## Executive Summary

The workspace is structurally strong: `cargo xtask ci` exits 0, all 73 integration tests pass, no crate source file exceeds 250 lines, and secret redaction/TOTP plumbing exists on the mutating paths. The build quality is not the problem. The problem is that several safety mechanisms report success while doing the wrong thing.

The three findings that matter most:

1. **Rollback does not restore the previous image.** The recorded digest is `repo@sha256:...`, but `pinned_image` only accepts digests starting with `sha256:`. Every rollback therefore redeploys the floating tag, which for `ghcr.io/...:latest` is the same broken image that failed the health gate. The CLI rollback is worse: it restores only the generated Compose file and never reads `state.json`.
2. **Cloudflare reconciliation deletes unrelated DNS.** Every CNAME in the zone that is not in the current manifest desired state is a deletion candidate, with no ownership tag or name filter. One manifest edit or one wrong zone ID can delete the operator's other DNS records.
3. **Cloudflare Access is effectively unrestricted.** Zero Trust apps are created with `"include": [{"everyone": {}}]` and `decision: "allow"`, and the reconciler POSTs a new app on every pass instead of updating the existing one. Zero Trust routes are not identity-restricted as `ARCHITECTURE.md` claims.

There are also two implementation gaps that break the advertised topology: no Traefik static entrypoint configuration and no `cloudflared` configuration file are generated anywhere, and the Tailscale entrypoint helper is referenced only by a test. The `tailscale` exposure tier compiles to an entrypoint name that nothing defines.

MCP mutating tools (`reconcile_stack`, `trigger_backup`) are wired to `PassiveActionExecutor`, which returns "requested" strings and performs no work, while writing a TOTP-verified audit event. This is a functional stub behind a success-shaped API.

---

## Plan Traceability Matrix

| Phase                                       | Status                              | Evidence / gap                                                                                                                                                                                                                                                                         |
| ------------------------------------------- | ----------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 0. Workspace foundation, `hl-core`, `xtask` | Complete, minor drift               | `Cargo.toml:3-18` defines 13 crates plus `tests` and `xtask`; `AGENTS.md` workspace tree lists 12 and omits `hl-web`. `xtask/src/arch_lint.rs:10-12` scans only `crates/`, not `tests/`.                                                                                               |
| 1. Vault, TOTP, scoped `.env`               | Complete, partial zeroization       | Vault encrypt/decrypt and TOTP work (`crates/hl-secrets/src/vault.rs:73-123`, `crates/hl-secrets/src/totp.rs`). `VaultData` stores plain `String` (`vault_model.rs:11-17`) and `admin_value` returns a clone (`vault_model.rs:32-35`); only `Drop` zeroizes (`vault_model.rs:90-105`). |
| 2. Inspection and presets                   | Complete                            | Six builtin presets (`presets.rs:71-129`), custom preset loading (`presets.rs:131-178`), Compose/Dockerfile/env parsers.                                                                                                                                                               |
| 3. Wizard state machine                     | Complete, non-transactional commit  | Journal-per-transition and resume/discard work (`journal.rs:23-89`). Commit writes `totp.age`, then `vault.age`, then `homelab.toml` as three independent atomic writes (`commit.rs:24-40`); a mid-sequence failure leaves partial state.                                              |
| 4. Docker lifecycle and override generator  | Complete                            | `hl-docker` render/override/standalone paths covered by `docker_render.rs`.                                                                                                                                                                                                            |
| 5. Ingress and drift reconciler             | Partial                             | Dynamic Traefik file compiles and repairs (`reconciler.rs:27-59`). No static Traefik or `cloudflared` config generation; Tailscale entrypoint helper used only in `tests/tests/ingress_workflow.rs:93`. DNS reconciliation is destructive (`cloudflare.rs:155-177`).                   |
| 6. Backups and disaster recovery            | Partial                             | Restic backup and restore pass the wipe-and-restore test. Hooks run `sh -c` with no environment (`snapshot.rs:72`), and staging is purged without a `restic check` (`snapshot.rs:87-96`).                                                                                              |
| 7. Operator CLI and production migration    | CLI complete; checklist unchecked   | `hl-cli` command surface present (`cli.rs:19-76`). `PLAN.md` "Production Migration Checklist" is a live-host operational checklist, not missing code. It remains `[ ]`, which is honest if the host migration has not happened.                                                        |
| 8. Daemon, webhook, JSON state              | Partial                             | State/audit atomic append work (`state.rs:48-62`, `audit.rs:85-113`); webhook HMAC and IPC are tested (`daemon_workflow`). Backup interval ignores manifest schedule (`main.rs:82`); tunnel digest comparison is never called (`ARCHITECTURE.md:194` vs `scheduler.rs:42-43`).         |
| 9. TUI, log tailer, MCP                     | Partial                             | TUI and log tailer are real. MCP read tools are real; mutating tools are stubs (`providers.rs:151-160`).                                                                                                                                                                               |
| 10. Web console and extensions              | Implemented but all boxes unchecked | Web console (`homelab-d/src/web.rs:83-96`, `hl-web/src/ui/index.html`), `hl-cli plan` (`commands/plan.rs`), and health-gated rollback (`context/deploy.rs:16-18`) exist, yet `PLAN.md:197-205` leaves every Phase 10 checkbox `[ ]`.                                                   |

---

## Detailed Findings

### CRITICAL

**C1. Rollback never pins a digest, so auto-rollback redeploys the failed image**
`crates/homelab-d/src/deploy.rs:98-113` only pins when `record.digest` starts with `sha256:`.
`crates/homelab-d/src/deploy.rs:191-213` records `RepoDigests[0]`, whose format is `repo@sha256:...`, not `sha256:...`.
`crates/homelab-d/src/context/deploy.rs:193` then sets `reverted_stack.image = Some(pinned_image(target))`, which returns the original floating tag.
For `image = "ghcr.io/example/web-app:latest"` (`example.homelab.toml`), rollback pulls `:latest` again. The health gate's revert action is a no-op in practice.
`image_digest` also swallows every Docker failure and returns the image reference, making the recorded digest state unreliable.

**C2. Reconciler deletes every non-desired CNAME in the Cloudflare zone**
`crates/hl-ingress/src/cloudflare.rs:168-175` iterates all existing records and emits `Delete` for any record whose name is not in `desired`, with no ownership marker.
`crates/hl-ingress/src/cloudflare/client.rs:87-99` lists every CNAME in the zone (`type=CNAME`, up to 100).
`crates/hl-ingress/src/scheduler.rs:42-55` runs this every reconcile interval against the configured zone ID.
Any CNAME in the operator's zone that is not declared in `homelab.toml` (mail, verification, other apps) is deleted on the next pass.

**C3. MCP mutating tools are no-ops that report success and write audit events (resolved)**
At the audit baseline, the mutating tools used a passive executor. `McpServer::new` now wires `IpcActionExecutor` (`crates/hl-mcp/src/providers/ipc.rs`), which sends deploy and backup requests to `homelab-d` over IPC. `PassiveActionExecutor` remains for tests and offline diagnostics only. The text below describes the baseline.
`crates/hl-mcp/src/providers.rs:151-160` defines `PassiveActionExecutor`, whose `reconcile` and `backup` return "requested" strings without touching the host.
`crates/hl-mcp/src/actions.rs:11-43` verifies TOTP, writes `AuditKind::TotpAction`, calls the passive executor, and returns `"verified": true` with an outcome string.
An operator or AI client sees success and an audit trail for an operation that never ran. This contradicts `PLAN.md` Phase 9 ("TOTP-gated action tools") and the Phase 9 `[x]` status.

---

### HIGH

**H1. Local-build rollback rebuilds current HEAD**
`crates/homelab-d/src/deploy.rs:57-69`: the `BuildMode::Local` branch ignores `stack.image` entirely and always calls `git_sync::fast_forward` for the current branch, then `compose build`.
`crates/homelab-d/src/context/deploy.rs:193` sets only `image`, so a rollback of a locally built stack rebuilds whatever commit is current, not the prior commit stored in `record.digest` (which is a git commit hash for local builds, `deploy.rs:66-68`).

**H2. Cloudflare Access policy allows everyone and duplicates apps**
`crates/hl-ingress/src/cloudflare/client.rs:121-135` posts a self-hosted app with `"include": [{"everyone": {}}]` and `"decision": policy.decision`.
`crates/hl-ingress/src/cloudflare.rs:130-137` creates an `AccessPolicy` for every Zero Trust route with `decision: "allow"`.
There is no list/update/delete of Access apps in the provider trait (`cloudflare.rs:103-107`), so each reconcile POSTs another app. The result is unrestricted Access policies and unbounded duplicate apps.

**H3. No Traefik static configuration or `cloudflared` configuration is generated**
`crates/hl-ingress/src/traefik.rs:87-94` defines `tailscale_entrypoint_address` but no production caller exists; the only reference is `tests/tests/ingress_workflow.rs:93`.
`crates/hl-ingress/src/traefik.rs:181-187` maps `tailscale` to a `tailscale` entrypoint, but nothing writes the static file that defines it. Nothing generates the `cloudflared` ingress/config either.
`ARCHITECTURE.md:181-194` describes a running Traefik file-provider and Cloudflare tunnel; the code only writes `runtime/traefik/dynamic.yml`.

**H4. Backup schedule in the manifest is ignored**
`crates/hl-core/src/manifest.rs:45` defines `BackupConfig.schedule` and `example.homelab.toml:26` sets `"0 3 * * *"`, but `crates/homelab-d/src/main.rs:82` hardcodes `Duration::from_secs(6 * 60 * 60)` and `scheduler.rs:104-109` uses that interval. The manifest value is dead configuration.

**H5. Pre-hooks run without the stack environment; the shipped example hook fails**
`crates/hl-backup/src/snapshot.rs:72` runs `sh -c <hook>` with the daemon's inherited environment, no stack `.env`, and no compose context.
`example.homelab.toml:71` uses `$POSTGRES_USER` and `$POSTGRES_DB`, which are not exported by the daemon. `pg_dump -U ""` fails, `run_backup` returns `PreHookFailed` (`snapshot.rs:74-75`), and the whole backup aborts.
The hook output is also written to `staging/<stack>/pre_hook.sql` (`snapshot.rs:83`), while the example hook redirects to `staging/web_app.sql`, so the shipped example and the runner disagree on the artifact path.

**H6. Tunnel drift detection is claimed but never used**
`ARCHITECTURE.md:194` says the daemon hashes desired ingress and compares it with "the live Cloudflare Tunnel configuration endpoint".
`crates/hl-ingress/src/reconciler.rs:63-84` implements `check_tunnel_drift`, but the only production path is `scheduler.rs:42-43`, which calls `reconcile` unconditionally and PUTs the tunnel config every interval. `check_tunnel_drift` has no caller outside tests.

**H7. A corrupt `state.json` prevents daemon startup**
`crates/homelab-d/src/state.rs:48-54` propagates any JSON parse error with `?`. There is no backup copy, no last-good fallback, and no quarantine. A truncated or hand-edited state file stops the daemon instead of degrading to empty state or a recoverable error.

---

### MEDIUM

**M1. Secrets are held in ordinary `String`s**
`crates/hl-secrets/src/vault_model.rs:11-17` uses `BTreeMap<String, String>`; `admin_value` and `stack_secret` return clones (`vault_model.rs:32-49`). `Drop` zeroizes the originals (`vault_model.rs:90-105`), but every clone, TOML serialization, and error path can leave copies in memory. This falls short of `AGENTS.md` rule 7 ("wrap sensitive ... strings in `zeroize::Zeroizing`").

**M2. Log path traversal via the `stack` query parameter**
`crates/homelab-d/src/web/logs.rs:53-55` builds `runtime/logs/{stack}.log` and `logs.rs:135-136` does the same for snapshots. A value such as `../../config/homelab.toml` is constrained only by the appended `.log` suffix. Authentication is required, but this is still a filesystem read outside the intended directory. `crates/hl-mcp/src/providers.rs` has the same construction for `FileLogProvider`.

**M3. Bearer token accepted from the query string**
`crates/homelab-d/src/web.rs:101` accepts `authorize` from either header or `query_token`, and `web.rs:122-132` parses `token=`. Query strings are routinely logged by reverse proxies and can leak via browser history or referrers. Header-only would be safer for a mutating console.

**M4. CLI rollback does not match the architecture**
`crates/hl-cli/src/commands/apply.rs:171-201` restores the `.previous` generated Compose file and runs `compose up`. It never reads `runtime/state.json` and never pins an image.
`ARCHITECTURE.md:215` says `hl-cli rollback <stack>` is supported by recorded image digests and Compose snapshots. Only the Compose half exists.

**M5. Staging is purged without snapshot verification**
`crates/hl-backup/src/snapshot.rs:87-96` runs `restic backup`, immediately calls `purge_staging`, then runs retention. There is no `restic check`, no `restic snapshots` confirmation, and `staging_purged: true` is hardcoded in the report.
`ARCHITECTURE.md:221` claims purge happens "immediately after snapshot verification". The verification step is absent.

**M6. Wizard commit is not a single transaction**
`crates/hl-wizard/src/commit.rs:24-40` writes `totp.age`, `vault.age`, and `homelab.toml` in sequence. Each file is atomic, but the set is not. A failure after `save_vault` leaves credentials committed without the corresponding manifest entry, and the journal is only deleted at the end. Re-running commit is mostly safe, but the partial state is observable.

**M7. Phase 10 is implemented but unchecked**
`PLAN.md:197-205` marks the web console, `hl-cli plan`, and health-gated auto-rollback as `[ ]`. All three exist:

- Web console: `crates/homelab-d/src/web.rs:83-96`, `crates/hl-web/src/lib.rs`.
- Plan: `crates/hl-cli/src/commands/plan.rs`, `commands/plan/{ingress,dns}.rs`.
- Health gate: `crates/homelab-d/src/context/deploy.rs:16-18` (`HEALTH_WINDOW = 60s`).
  Update the checkboxes, or mark the implementations partially complete because of C1/H1.

**M8. Wizard-created stacks can never auto-deploy**
`crates/hl-wizard/src/commit/manifest.rs:95-110` always writes `auto_deploy: false` and `branch: None`. No wizard step collects either value. Stacks added through `hl-cli add` or the web console will not react to webhooks (`ensure_auto_deploy` in `crates/homelab-d/src/deploy.rs` requires `auto_deploy`).

**M9. Preset stack image is chosen from the first inspected service**
`crates/hl-wizard/src/commit/manifest.rs:63-72` takes `inspected.services.first().image` for `SourceType::Preset`, ignoring the user's selected service. Multi-service presets can pin the wrong image.

**M10. Static entrypoint names are referenced but undefined**
`crates/hl-ingress/src/traefik.rs:181-187` emits `tailscale` and `websecure` entrypoints. `dynamic.yml` cannot define entrypoints (the comment at `traefik.rs:89-90` acknowledges this), and no static file is generated. Traefik will reject routers that reference undefined entrypoints.

---

### LOW

**L1. Atomic writes are not durably atomic across power loss**
`crates/hl-core/src/fs_atomic.rs:31-88` writes `.tmp`, calls `File::sync_all`, and renames, but never fsyncs the parent directory. On ext4 with `data=writeback`, a crash after rename can lose the directory entry. Permissions are also `0600` on Unix only (`fs_atomic.rs:52-64`); `PathLayout::ensure_base_dirs` sets `0700` on `secrets/` only under `#[cfg(unix)]` (`layout.rs:150-159`). Windows CI cannot verify either mode. The cross-platform portion of this finding is obsolete: the repository now targets Linux only, the `#[cfg(unix)]` gating has been removed, and file modes are applied unconditionally. The directory fsync concern is resolved: the parent directory is fsynced after every rename in `crates/hl-core/src/fs_atomic.rs` (best effort when the directory cannot be opened). The line citations above are historical: the layout module has been split and `ensure_base_dirs` now lives in `crates/hl-core/src/layout/base_dirs.rs`, and the `fs_atomic.rs` ranges have shifted slightly.

**L2. `image_digest` hides Docker failures**
`crates/homelab-d/src/deploy.rs:191-213` returns the image reference on any `docker image inspect` failure. The resulting `DeploymentRecord.digest` is not a digest, and rollback logic cannot distinguish "no digest" from "tag".

**L3. Architecture lint does not cover tests**
`xtask/src/arch_lint.rs:10-12` only visits `crates/`. `tests/tests/wizard_workflow.rs` is 447 lines, exceeding the 250-line rule that applies to crate sources (`arch_lint.rs:6`). The crate sources themselves are all within the limit.

**L4. Unused workspace dependencies and metadata**
`cargo clippy` reports unused workspace dependencies `chrono`, `sqlx`, `tower-http`, and `uuid`, plus unused `workspace.package.repository` (`Cargo.toml:42`). `proc-macro-error2 v2.0.1` emits a future-incompatibility warning.

**L5. No TOTP replay or rate-limit protection**
`crates/homelab-d/src/web/rollback.rs:49-56` and `crates/hl-mcp/src/actions.rs:16-17` verify the current code but do not track used codes. Within the TOTP window, the same code can authorize repeated rollbacks or backups. No attempt counter or lockout exists.

**L6. Missing web token fails closed but silently**
`crates/homelab-d/src/web.rs:50-62` allows an empty token; `web.rs:103` rejects every request when `expected` is empty. The console returns 401 with no startup warning explaining that no token is configured. This is safe but operationally confusing.

**L7. Webhook listener has no loopback guard**
`crates/homelab-d/src/main.rs:126-135` binds `HOMELAB_D_WEBHOOK_ADDR` without the `0.0.0.0` rejection applied to the web console (`main.rs:147-149`). HMAC verification protects it, but an operator can accidentally expose the endpoint.

**L8. `deploy_lock` serializes all stacks for the full health window**
`crates/homelab-d/src/context/deploy.rs:30` holds the lock through `wait_for_health` (`context/deploy.rs:60`), which can take 60 seconds. Concurrent webhook or manual deploys queue behind it. This is safe but reduces throughput.

---

### INFO

**I1. Phase 7 checklist is operational, not code**
`PLAN.md` Phase 7 contains "Production Migration Checklist" as a live-server task. Leaving it `[ ]` is appropriate unless the migration has actually been performed. Do not treat it as an implementation gap.

**I2. `ARCHITECTURE.md` omits `hl-web` from the workspace tree (resolved)**
At the audit baseline, `ARCHITECTURE.md` and `AGENTS.md` described 12 crates and `Cargo.toml` defined 13. `hl-web` was missing from the `AGENTS.md` workspace diagram. Both files now list `hl-web`.

**I3. No deployable core ingress stack is provided (resolved)**
At the audit baseline, `ARCHITECTURE.md:41-46` showed `data/core-ingress/`, and the whole design depended on `traefik` and `cloudflared`, but `deploy/` contained only `homelab-d.service`. The repository now provides `deploy/core-ingress/compose.yml`. See `docs/DEPLOYMENT_READINESS_AUDIT.md` finding C-01 for the remaining webhook reachability defect.

**I4. Systemd unit runs as root (closed)**
At the audit baseline, `deploy/homelab-d.service:9` set `User=root`. The current unit sets `User=homelab` and `Group=homelab` at `deploy/homelab-d.service:10-11`, and it grants Docker socket access through `SupplementaryGroups=docker`. This finding is closed.

---

## Verification Output

All commands were run read-only. Exit codes were captured individually because PowerShell stderr redirection initially produced a false exit 1.

```
cargo xtask ci (cmd /c)                     -> ci_exit=0
cargo fmt --all -- --check                 -> exit 0
cargo xtask arch                           -> exit 0
cargo clippy --workspace --all-targets -- -D warnings -> exit 0
cargo test --workspace --no-fail-fast      -> exit 0
```

Test totals from the captured run (`C:\Users\matte\AppData\Local\Temp\opencode\ci-out.txt`):

```
cli_workflow            5
core_workflow           2
daemon_workflow        12
disaster_recovery       1
docker_render           3
health_gate             4
ingress_workflow        3
inspect_workflow        7
observability_mcp      13
plan_workflow           2
secrets_workflow       10
web_console             4
wizard_workflow         7
--------------------------
total                  73 passed, 0 failed
workspace doctests      0
```

Architecture check output: `Architecture check passed (SRP <= 250 lines, no mod.rs, centralized tests).`

Cargo emitted only warnings: unused workspace dependencies (`chrono`, `sqlx`, `tower-http`, `uuid`), unused `workspace.package.repository`, and a future-incompatibility warning for `proc-macro-error2 v2.0.1`. No warnings are denied by the configured lints beyond `unwrap_used`, `expect_used`, `panic`, and `unimplemented`, which pass.

---

## What Could Not Be Verified Offline

These behaviors require a live host and were not exercised:

- **Docker Engine lifecycle:** actual `docker compose pull/build/up`, container recreation, health transitions, and image `RepoDigests` values on a real registry.
- **Cloudflare API:** tunnel configuration PUT, DNS create/update/delete semantics, Access app creation/duplication, API error shapes, and token scoping.
- **Traefik runtime:** whether `websecure` and `tailscale` entrypoints exist, whether `dynamic.yml` hot-reloads, and whether routers referencing undefined entrypoints are rejected.
- **Cloudflared:** whether the tunnel actually connects, routes traffic, and serves DNS-01 certificates.
- **systemd:** `LoadCredentialEncrypted`, TPM2 binding, `ProtectSystem=strict` with `ReadWritePaths`, and socket permissions under `/run`.
- **Tailscale:** whether binding to `node.tailscale_ip:443` succeeds and whether the mesh interface carries the expected traffic.
- **Restic:** repository initialization, snapshot integrity, retention pruning, and restore against real storage backends.
- **Browser rendering:** the embedded `hl-web` console has no automated DOM or JavaScript tests; only the HTTP endpoints are covered.
- **Windows vs Linux semantics (obsolete):** file modes (`0600`/`0700`), symlink behavior, and Unix socket permissions were not exercised on the Windows audit host. The repository now targets Linux only, so this comparison no longer applies.
- **Corrupt or partial state recovery:** `state.json` corruption, interrupted wizard commits, and partial vault writes are not covered by integration tests.

I did not execute a live deployment, contact Cloudflare, or start Docker containers. Findings C1, C2, H1, H2, and H3 are derived from source inspection. Confirm them against a real host before you consider remediation complete.
