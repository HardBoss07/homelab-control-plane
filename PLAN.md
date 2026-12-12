# Implementation Plan: homelab-control-plane

## 1. Vision & Scope

`homelab-control-plane` is a self-hosted, zero-trust homelab orchestrator written in Rust. Phases 1 through 10 established the core workspace (`hl-core`, `hl-secrets`, `hl-docker`, `hl-ingress`, `hl-inspect`, `hl-backup`, `hl-log`, `hl-tui`, `hl-mcp`, `hl-wizard`, `hl-cli`, `hl-web`, `homelab-d`, and `xtask`), closed all Phase 2 security audit findings (`F-01` to `F-03`, `H-01` to `H-07`), and consolidated shared constants across crates.

Phases 11 through 14 transform the control plane into a zero-maintenance, turnkey appliance with:

- Zero-linger ephemeral secret handling in memory (`zeroize`) and RAM-backed (`tmpfs`) runtime `.env` materialization.
- Zero-trust external webhook routing (`https://control.<domain>/webhooks/{provider}`) behind `cloudflared` and Traefik, paired with digest-pinned automatic container updates and health-check rollbacks.
- Guided, step-by-step Web UI and CLI onboarding (`init` and `add`) with strict typed form validation, zero raw JSON inputs, and automatic Compose `${VAR}` secret extraction.
- Persistent event journaling, multi-facet log filtering, weekly Restic integrity verification, and TOTP-gated one-click stack restores.

---

## 2. Non-Negotiable Architectural & Security Invariants

Every phase must preserve these invariants (verified by `cargo xtask arch` and `cargo xtask ci`):

1. **Zero-Trust Network Boundary:**
   - Zero naive port forwarding on the host or router. All external traffic enters through `cloudflared` (and/or Tailscale CGNAT `100.64.0.0/10`) and terminates at Traefik with zero published host ports.
   - `homelab-d` binds exclusively to loopback (`127.0.0.1`) and the node Tailscale IP. Public admin endpoints (such as `/webhooks/{provider}`) are routed explicitly through Traefik to `127.0.0.1:8787`, while interactive control-plane routes require Cloudflare Access / Tailscale plus TOTP-authenticated sessions.
2. **Zero-Linger Secret Lifecycle:**
   - Plaintext secrets and the `age` master identity are never cached in long-lived daemon state (`AppState`) and never written to persistent disk.
   - Every secret buffer and master key uses `zeroize::Zeroizing<T>` (no `Clone` on secret wrappers, no `format!` heap copies of raw secrets).
   - `vault.age` is decrypted strictly per operation inside the narrowest possible lexical scope so secret bytes are wiped immediately after the exact operation (HMAC check, Cloudflare API call, or runtime `.env` write) completes.
   - Runtime stack `.env` files are materialized exclusively onto a `0700` RAM-backed `tmpfs` directory (`/run/homelab-d/env/<stack>.env` with mode `0600`).
3. **Strict Typed Form & Input Validation:**
   - Raw JSON input fields (`event-json`) are completely eliminated from `hl-web`.
   - Every CLI prompt, Web UI form step, and HTTP API payload is deserialized into strongly typed Rust structs and validated server-side (and mirrored client-side) against strict allowlists (DNS hostnames, CGNAT `100.64.0.0/10` IPs, TCP ports `1..=65535`, email addresses, 5-field cron expressions, safe relative paths, and injection rejection for newlines, shell metacharacters, and HTML/YAML control sequences).
4. **Codebase & Module Discipline:**
   - Every `.rs` file under `crates/` and `xtask/` is `<= 250` lines.
   - Rust 2018 module paths only (`foo.rs` and `foo/bar.rs`); `mod.rs` files are forbidden.
   - Production code forbids `.unwrap()`, `.expect(`, `panic!`, `todo!`, `unimplemented!`, and `unsafe`.
   - All tests live in the centralized `tests/tests/` integration suite (no inline `#[cfg(test)]` modules in `crates/`).
   - `hl-web` remains 100% self-contained in Rust (`include_str!`) with zero Node.js/npm build dependencies and strict per-response CSP nonces.

---

## 3. Completed Baseline (Phases 1 to 10 + Security & Refactoring)

- **Core & Secrets (`hl-core`, `hl-secrets`):** `manifest.toml` schema, `PathLayout`, atomic file writes (`0700` secrets dir, `0600` files), `age` encryption unlocked via `systemd-creds`, TOTP enrollment and verification with replay protection and persistent lockout state, and shared `hl-core::constants`.
- **Docker, Ingress, Backup & Inspection (`hl-docker`, `hl-ingress`, `hl-backup`, `hl-inspect`):** Compose lifecycle runner, Traefik file-provider config generator (`HTTPS_PORT = 443`, `DNS_RESOLVER = "1.1.1.1:53"`), Cloudflare DNS + Tunnel + Access reconciliation with stale policy cleanup, Restic snapshot wrapper, and built-in app presets (Nextcloud, Jellyfin, Vaultwarden, Portainer, Immich, Forgejo).
- **Daemon & Interfaces (`homelab-d`, `hl-cli`, `hl-tui`, `hl-web`, `hl-mcp`, `hl-log`):** Unprivileged `systemd` daemon (`User=homelab`), Unix domain socket IPC (`0600`), GitHub HMAC webhook receiver with delivery-ID replay cache, cron backup scheduler, TUI monitor, MCP stdio/IPC bridge with secret redaction, and CSP-hardened web console.

---

## 4. Execution Checklist (Phases 11 to 14)

Items are ordered so each depends only on items above it. Check off one item at a time.

### Phase 11: Ephemeral Secret Hardening and `tmpfs` Runtime `.env`

- [x] P11.1 Zeroizing secret types: ensure decrypted API tokens, TOTP seeds, webhook secrets, and age identity use `Zeroizing` wrappers without `Clone` or `format!` copies.
- [x] P11.2 Scoped per-operation decryption: add `with_secret` closure helpers in `hl-secrets`, decrypt per operation, and remove cached plaintext credentials from `homelab-d` `DaemonContext`.
- [x] P11.3a `tmpfs` runtime `.env` layout and writer: add `/run/homelab-d/env/<stack>.env` path helpers with `0700` directory and `0600` file modes.
- [x] P11.3b Compose `env_file` wiring, service unit `RuntimeDirectory`, and unlink after `docker compose up -d` or stack removal.

### Phase 12: Multi-Provider Webhooks and Safe Digest-Pinned Image Updater

- [x] P12.1 Configurable admin subdomain (`admin_subdomain`, default `control`) in `IngressConfig` and Cloudflare Tunnel plus Traefik route for `https://<admin_subdomain>.<domain>/webhooks/*` to `127.0.0.1:8787`.
- [x] P12.2 Multi-provider webhook auth and router for `github`, `forgejo`, `registry`, and `generic`: auth and replay checks before body deserialization, `401` and `409` responses.
- [x] P12.3a Per-stack `update` policy model (`mode`, `schedule`, `pre_update_backup`, `health_timeout_secs`) in `hl-core`.
- [x] P12.3b Digest-pinned image updater with previous-digest tracking, optional pre-update backup, and auto-rollback on failed health checks.
- [x] P12.4 Unprivileged host OS update monitor reading `/var/run/reboot-required` and `/var/lib/update-notifier/updates-available`.

### Phase 13: Guided Web/CLI Onboarding and Strict Typed Form Validation

- [x] P13.1 Strict allowlist validators in `hl-core::validation` for names, hostnames, CGNAT IPs, ports, emails, cron, Git HTTPS URLs, and volume paths.
- [x] P13.2 Compose `${VAR}` secret scanner and CSPRNG generator in `hl-inspect::compose_scanner`.
- [x] P13.3 Typed wizard endpoints (`POST /api/wizard/init/step`, `POST /api/wizard/add/step`) with live Cloudflare token and zone verification; remove raw `event-json` input.
- [x] P13.4 Modular zero-build web UI split into `index.html`, `styles.css`, `app.js`, and `wizard.js` with CSP nonces and safe DOM rendering.

### Phase 14: Structured Event Journal, Filtered Logs, and Verified Backup Restore

- [x] P14.1 Size-rotated control-plane event journal (`/srv/homelab/logs/events.jsonl`, 50 MiB plus one archive) exposed through the daemon API.
- [x] P14.2 Multi-facet log and journal filtering for stack, container, severity, time window, and bounded substring or safe regex search.
- [x] P14.3 Automated weekly Restic integrity verification (`restic check --read-data-subset=5%`) recorded in the journal and dashboard status.
- [x] P14.4 TOTP-gated one-click per-stack restore: snapshot listing, pre-restore safety snapshot, stop, restore, restart, and journal entry.

---

## 5. Upcoming Roadmap

### Phase 11: Ephemeral Secret Hardening & `tmpfs` Runtime `.env`

**Goal:** Guarantee that decrypted secrets and the `age` master identity exist in RAM only for the exact operation that requires them, are deterministically wiped on drop, and never touch persistent storage.

**Crates & Files:**

- `Cargo.toml` (workspace `zeroize` dependency)
- `crates/hl-secrets/src/` (`vault.rs`, `totp.rs`, `env_materializer.rs`)
- `crates/hl-ingress/src/cloudflare/client.rs`
- `crates/hl-wizard/src/commit/`
- `crates/homelab-d/src/` (`context.rs`, `webhook.rs`, `web/wizard.rs`, `main.rs`)
- `deploy/homelab-d.service` (`RuntimeDirectory=homelab-d`, `RuntimeDirectoryMode=0700`)
- `tests/tests/secrets_workflow/`

**Deliverables:**

1. Add `zeroize` (with `derive`) to workspace dependencies and wrap all decrypted secret values, API tokens, TOTP seeds, webhook secrets, and `age` identity strings in `Zeroizing<String>` or `Zeroizing<Vec<u8>>` without `Clone`.
2. Refactor `hl-secrets` vault accessors into scoped closure/callback helpers (e.g., `with_secret(key, |secret: &Zeroizing<String>| -> Result<T>)`) that read the `systemd-creds` key, decrypt `vault.age`, invoke the callback, and drop/zeroize both key and plaintext immediately upon return.
3. Remove any cached plaintext credentials from `homelab-d` `AppContext`; update Cloudflare reconciliation, webhook HMAC verification, and stack deployment to invoke `with_secret` per operation.
4. Relocate runtime materialized `.env` files from persistent disk to `/run/homelab-d/env/<stack>.env` (`0700` parent directory, `0600` file permissions) backed by `tmpfs`, updating generated `docker-compose` / `env_file` references and cleaning up `.env` files immediately after `docker compose up -d` or on stack removal.

**Acceptance Criteria:**

- Zero persistent `.env` files containing plaintext secrets exist under `/srv/homelab`.
- `cargo xtask arch` and `cargo test --workspace --no-fail-fast` pass, including regression tests verifying `tmpfs` `.env` creation, `0600` permissions, and cleanup.

---

### Phase 12: Multi-Provider Webhooks & Safe Digest-Pinned Image Updater

**Goal:** Eliminate polling overhead for custom and vendored software via authenticated public webhook routing while automating safe, rollback-protected container image updates and host OS update visibility.

**Crates & Files:**

- `crates/hl-core/src/` (`manifest.rs`, `constants.rs`)
- `crates/hl-ingress/src/` (`traefik.rs`, `cloudflare.rs`)
- `crates/hl-docker/src/` (`engine.rs`, `updater.rs`)
- `crates/homelab-d/src/` (`webhook.rs`, `webhook/router.rs`, `webhook/providers.rs`, `scheduler.rs`, `health.rs`)
- `deploy/homelab-d.service`
- `tests/tests/daemon_workflow/`

**Deliverables:**

1. **Configurable Admin Subdomain & Webhook Route:**
   - Extend `IngressConfig` in `manifest.toml` with an optional `admin_subdomain` (default `"control"`, e.g., `control.<root_domain>`).
   - Configure Cloudflare Tunnel + Traefik routing so `https://<admin_subdomain>.<domain>/webhooks/*` forwards through Traefik to `127.0.0.1:8787`, while all other paths on `<admin_subdomain>.<domain>` require Cloudflare Access Zero-Trust or Tailscale access.
2. **Multi-Provider Webhook Verification & Dispatch (`/webhooks/{provider}`):**
   - Support `github`, `forgejo`, `registry` (GHCR / Docker Hub / OCI push events), and `generic` (authenticated trigger for a named stack).
   - Authenticate every request (HMAC-SHA256 signature header or constant-time bearer/query token loaded via `with_secret`) and check replay IDs BEFORE deserializing request bodies; return `401 Unauthorized` on invalid auth and `409 Conflict` on replayed delivery IDs.
   - Route matched repository events to Git sync + redeploy and matched image events to the safe image updater.
3. **Safe Digest-Pinned Image Updater & Auto-Rollback:**
   - Add per-stack `update` policy in `manifest.toml` (`mode = "pinned_digest" | "manual" | "floating"`, `schedule = "0 2 * * 1"`, `pre_update_backup = true`, `health_timeout_secs = 60`).
   - In `pinned_digest` mode, pull the updated digest for the configured tag without crossing major/minor tag boundaries, record the previous image digest, optionally trigger a Restic backup, run `docker compose up -d`, and poll container health for `health_timeout_secs`. Automatically revert to the previous digest and re-run `docker compose up -d` if any container becomes unhealthy or exits.
   - Support optional slow-interval registry polling (e.g., every 6 hours) only for stacks explicitly opted in when upstream registries cannot send webhooks.
4. **Host OS Maintenance Monitor:**
   - Keep `homelab-d` unprivileged (`User=homelab`). Read `/var/run/reboot-required` and `/var/lib/update-notifier/updates-available` (when present) in `homelab-d/src/health.rs` to surface pending OS security updates and reboot-required status in `hl-web` and `hl-tui`.

**Acceptance Criteria:**

- Regression tests in `tests/tests/daemon_workflow/` verify pre-parse `401` rejection across all four webhook providers, `409` replay rejection, `pinned_digest` update success, and automatic rollback on simulated unhealthy container status.
- `cargo xtask arch` and `cargo test --workspace --no-fail-fast` pass.

---

### Phase 13: Guided Web/CLI Onboarding & Strict Typed Form Validation

**Goal:** Deliver a beginner-friendly, end-to-end setup and service-addition workflow in both `hl-web` and `hl-cli` backed by `hl-wizard`, eliminating raw JSON inputs and enforcing strict validation against injection on every field.

**Crates & Files:**

- `crates/hl-core/src/validation.rs` (shared strict validators)
- `crates/hl-inspect/src/` (`presets.rs`, `compose_scanner.rs`)
- `crates/hl-wizard/src/` (`flows/init.rs`, `flows/add.rs`, `events.rs`, `validation.rs`)
- `crates/hl-cli/src/wizard/` (`init.rs`, `add.rs`)
- `crates/hl-web/src/` (`lib.rs`, `routes.rs`, `ui/index.html`, `ui/styles.css`, `ui/app.js`, `ui/wizard.js`)
- `tests/tests/wizard_workflow/` and `tests/tests/web_console/`

**Deliverables:**

1. **Strict Validation Layer (`hl-core::validation`):**
   - Implement reusable, non-panicking validators for stack names (`[a-z0-9][a-z0-9-]{0,62}`), hostnames/subdomains, Tailscale CGNAT IPs (`100.64.0.0/10`), TCP ports (`1..=65535`), email addresses, 5-field cron schedules, Git HTTPS URLs, and safe volume/mount paths (rejecting `..`, null bytes, control characters, and shell/YAML injection sequences).
   - Remove the raw `event-json` textarea and untyped JSON wizard endpoint from `hl-web`; replace them with typed HTTP form/JSON endpoints (`POST /api/wizard/init/step`, `POST /api/wizard/add/step`) that validate every field before mutating wizard state.
2. **Lean `init` Onboarding Flow:**
   - Guide the operator through node name, root domain, Tailscale IP (`100.64.0.0/10`), Cloudflare API token, and Zone ID.
   - Perform a live Cloudflare API permission/zone check before encrypting the token into `vault.age`, generate the TOTP secret + QR code for authenticator enrollment, and bootstrap Traefik + `cloudflared` + `control.<domain>`.
3. **Full Guided `add` Service Flow & Compose Secret Scanner:**
   - Support three service sources in both Web UI and CLI:
     1. **Built-in App Preset** (Nextcloud, Jellyfin, Vaultwarden, Portainer, Immich, Forgejo, plus custom presets).
     2. **Git Repository URL** (with branch and webhook provider selection).
     3. **Uploaded / Pasted `docker-compose.yml`** (parsed and validated against dangerous host privileges unless explicitly acknowledged).
   - Scan the resolved Compose specification for `${VAR}` placeholders, automatically generate 32-byte CSPRNG secrets for internal keys/passwords (`*_PASSWORD`, `*_SECRET`, `*_KEY`, `*_TOKEN`), prompt via masked password inputs for external credentials (SMTP, OIDC, API keys), and store all values directly in `vault.age`.
   - Configure exposure mode (`Public`, `Cloudflare Access Zero-Trust` with validated allowed email list, or `Tailscale-only`) and maintenance schedules (update cron + backup cron), then render a human-readable diff/preview of `manifest.toml`, DNS records, and Access policies prior to applying.
4. **Modular Zero-Build Web UI (`crates/hl-web/src/ui/`):**
   - Split the embedded UI into `index.html`, `styles.css`, `app.js`, and `wizard.js` (each `<= 250` lines, embedded via `include_str!`), served under per-response CSP nonces with zero inline event handlers (`onclick`) and strict DOM `textContent` rendering (no `innerHTML` with user-controlled strings).

**Acceptance Criteria:**

- Regression tests in `tests/tests/wizard_workflow/` and `tests/tests/web_console/` verify rejection of malformed/injection payloads (newlines, HTML tags, path traversal, invalid cron/ports/emails/CIDRs), automatic Compose `${VAR}` secret extraction into `vault.age`, and end-to-end `init` + `add` state transitions.
- `cargo xtask arch` and `cargo test --workspace --no-fail-fast` pass.

---

### Phase 14: Structured Event Journal, Filtered Logs & Verified Backup Restore

**Goal:** Give operators fast, searchable visibility across live container logs and persistent control-plane history, paired with automated backup verification and safe TOTP-gated restores.

**Crates & Files:**

- `crates/hl-core/src/` (`constants.rs`, `journal.rs`)
- `crates/hl-backup/src/` (`snapshot.rs`, `verify.rs`, `restore.rs`)
- `crates/hl-log/src/` (`filter.rs`, `main.rs`)
- `crates/hl-tui/src/ui.rs`
- `crates/homelab-d/src/` (`scheduler.rs`, `web/logs.rs`, `web/backups.rs`, `web/journal.rs`)
- `crates/hl-cli/src/commands/` (`backup.rs`, `logs.rs`)
- `crates/hl-web/src/ui/` (`logs.js`, `backups.js`)
- `tests/tests/backup_workflow/` and `tests/tests/web_console/`

**Deliverables:**

1. **Size-Rotated Control-Plane Event Journal:**
   - Persist structured JSONL events to `/srv/homelab/logs/events.jsonl` (rotated automatically at `50 MiB`, keeping current + previous archive) for image updates, health-check rollbacks, webhook deliveries, Git syncs, backup runs, integrity checks, and restores.
   - Expose queryable journal history in `hl-web`, `hl-tui`, and `hl-cli` so overnight failures remain inspectable even after containers are recreated.
2. **Multi-Facet Log Filtering (`hl-web`, `hl-tui`, `hl-cli`):**
   - Extend live SSE container log streaming and historical log queries with server-side and client-side filters for **stack**, **container**, **severity (`ERROR`, `WARN`, `INFO`)**, **time window**, and **case-insensitive substring / safe regex search** (with bounded pattern length and compilation timeout to prevent ReDoS).
3. **Automated Weekly Restic Integrity Verification:**
   - Extend `hl-backup` with `restic check --read-data-subset=5%` scheduled weekly after the daily backup window, recording verification status, snapshot count, and last-verified timestamp in the event journal and dashboard status API.
4. **TOTP-Gated One-Click Per-Stack Restore:**
   - Expose snapshot listing by stack and timestamp in `hl-web` and `hl-cli`.
   - Execute restores as a guarded workflow requiring a valid 6-digit TOTP code: take a pre-restore safety snapshot of current stack data, stop the target stack via `hl-docker`, restore the chosen Restic snapshot to its bind-mounted paths, restart the stack, and record the outcome in `events.jsonl`.

**Acceptance Criteria:**

- Regression tests in `tests/tests/backup_workflow/` and `tests/tests/web_console/` verify journal rotation at the size cap, multi-facet log filtering, weekly `restic check` status reporting, and TOTP enforcement on restore endpoints.
- `cargo xtask ci` passes cleanly with every `.rs` file `<= 250` lines.
