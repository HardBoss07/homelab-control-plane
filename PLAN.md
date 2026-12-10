# PLAN.md - Homelab Control Plane Implementation Plan

This document tracks the step-by-step implementation of the Homelab Control Plane from workspace foundation through v1.0 release and v1.x extensions.

Status markers:

- `[x]` Completed and verified with `cargo xtask ci`
- `[ ]` Pending implementation

---

## Phase 0: Workspace Foundation and Core Primitives (`hl-core`, `xtask`, `homelab-tests`)

- [x] Initialize 12-crate Cargo workspace (`edition = "2024"`, Rust `1.100.0`, Apache-2.0) with strict workspace Clippy lints (`unwrap_used`, `expect_used`, `panic` denied in non-test code)
- [x] Configure `rust-toolchain.toml`, `clippy.toml`, `.gitattributes` (CRLF normalization), and `.gitignore`
- [x] Author foundational documentation (`AGENTS.md`, `ARCHITECTURE.md`, `IDEAS.md`, `example.homelab.toml`)
- [x] Implement `xtask` automation (`cargo xtask arch`, `fmt`, `test`, `ci`) enforcing SRP (`<= 250` lines per file), modern module paths (no `mod.rs`), and centralized testing
- [x] Implement `hl-core` (`PathLayout`, `atomic_write`, `atomic_write_secret`, `sha256_hex`, `Manifest` parser/validator)
- [x] Create centralized `homelab-tests` crate (`tests/lib.rs` with `TestEnv` and `tests/tests/core_workflow.rs`)

---

## Phase 1: Pure-Rust Secrets Vault, TOTP Gate, and Scoped `.env` Engine (`hl-secrets`)

Goal: Store `[admin]` and `[stacks.<name>]` secrets encrypted at rest using pure-Rust `age`, enforce RFC 6238 TOTP verification for privileged actions, materialize least-privilege `0600` `.env` files, and pack portable recovery bundles.

- [x] **Error & Data Models (`crates/hl-secrets/src/error.rs`, `src/vault_model.rs`)**
  - [x] Define `SecretsError` with `thiserror` (encryption/decryption failure, invalid TOTP code, missing key, I/O error)
  - [x] Define `VaultData` struct separating `admin: BTreeMap<String, String>` from `stacks: BTreeMap<String, BTreeMap<String, String>>`
  - [x] Wrap decrypted secret values and passphrases in `zeroize::Zeroizing`
- [x] **Pure-Rust `age` Encryption (`crates/hl-secrets/src/vault.rs`)**
  - [x] Implement `age::x25519` identity generation and `vault.age` encrypt/decrypt routines without external `gpg` binaries
  - [x] Implement passphrase-based `age::scrypt` encryption/decryption for portable recovery bundles
  - [x] Persist `vault.age` atomically via `hl_core::atomic_write_secret` (`0600` permissions)
- [x] **RFC 6238 TOTP Gate (`crates/hl-secrets/src/totp.rs`)**
  - [x] Implement `totp-rs` 20-byte seed generation, `otpauth://` URI formatting, and ASCII terminal QR rendering
  - [x] Store encrypted TOTP seed in `secrets/totp.age`
  - [x] Implement time-window verification (`verify_code`) with clock-skew tolerance for standard authenticator apps
- [x] **Scoped `.env` Materializer & Recovery Bundles (`crates/hl-secrets/src/env_writer.rs`, `src/bundle.rs`)**
  - [x] Render `/srv/homelab/runtime/stacks/<stack>/.env` (`0600`) containing only keys listed in the stack's `secrets` array
  - [x] Escape special characters and multiline values safely for Docker Compose `.env` parsing
  - [x] Implement `export_recovery_bundle` and `import_recovery_bundle` packing `config/` and `secrets/` into a single `scrypt`-encrypted `.age` archive gated by TOTP verification
- [x] **Centralized Tests (`tests/tests/secrets_workflow.rs`)**
  - [x] Verify round-trip `x25519` vault encryption, secret isolation between stacks, TOTP code verification, and `scrypt` recovery bundle export/import

---

## Phase 2: Upstream Repository Inspection and Preset Catalog (`hl-inspect`)

Goal: Inspect self-written Git repositories and vendored presets as read-only inputs so users never have to edit upstream files or fork repositories.

- [x] **Inspection Models & Error Types (`crates/hl-inspect/src/error.rs`, `src/model.rs`)**
  - [x] Define `InspectError` and `InspectedSource` (detected strategy: `ComposeRepo`, `DockerfileRepo`, or `PresetImage`)
  - [x] Represent discovered services, exposed ports, volume mount targets, database engine types (`postgres`, `mysql`, `mariadb`, `redis`), and required environment keys
- [x] **Compose & Dockerfile Parsers (`crates/hl-inspect/src/compose_parser.rs`, `src/dockerfile_parser.rs`)**
  - [x] Parse upstream `docker-compose.yml` / `compose.yaml` using `serde_yaml_ng` to extract services, ports, named/host volumes, and database images
  - [x] Parse `Dockerfile` `EXPOSE` instructions when no Compose file is present
- [x] **Environment Template Discovery (`crates/hl-inspect/src/env_parser.rs`)**
  - [x] Parse `.env.example` / `.env.sample` files to extract variable names, default values, and comments
  - [x] Classify variables automatically (database credentials, JWT/encryption secrets, public URLs, general config) to guide auto-generation in the wizard
- [x] **Vendored App Preset Catalog (`crates/hl-inspect/src/presets.rs`)**
  - [x] Define built-in preset blueprints (Nextcloud, Jellyfin, Vaultwarden, Portainer, Immich, Forgejo) with default images, ports, volume paths, and backup hooks
  - [x] Support loading custom user presets from `/srv/homelab/config/presets/*.toml`
- [x] **Centralized Tests (`tests/tests/inspect_workflow.rs`)**
  - [x] Test Compose multi-service detection, database type inference, `.env.example` key extraction, and preset loading

---

## Phase 3: Crash-Safe Transactional Wizard State Machine (`hl-wizard`)

Goal: Provide a UI-agnostic finite state machine for interactive service onboarding and node initialization with enforced prerequisite gates and `.wizard.tmp` crash recovery.

- [x] **State Machine & Persistence (`crates/hl-wizard/src/error.rs`, `src/machine.rs`, `src/journal.rs`)**
  - [x] Define serializable `WizardSession` structs for `InitNodeFlow` and `AddStackFlow`
  - [x] Persist state transitions atomically to `/srv/homelab/runtime/transactions/<flow>-<id>.wizard.tmp` after every step
  - [x] Implement transaction scanner (`list_pending_transactions`, `resume_transaction`, `discard_transaction`)
- [x] **Enforced Prerequisite Gates (`crates/hl-wizard/src/gates.rs`)**
  - [x] Implement immediate validation hooks on step transitions
  - [x] Trigger inline admin Cloudflare credential sub-flow whenever `public` or `zero-trust` exposure is selected and `vault.age` lacks verified Cloudflare credentials
- [x] **Step Reducers & Atomic Commit (`crates/hl-wizard/src/flows/init.rs`, `src/flows/add_stack.rs`, `src/commit.rs`)**
  - [x] Implement `InitNodeFlow` steps (node identity, root domain, Tailscale IP, TOTP enrollment, optional Cloudflare/Restic admin credentials)
  - [x] Implement `AddStackFlow` steps (source selection, inspected service/port multi-select, exposure tier, scoped secrets with auto-generation option, volume mappings, database backup hook)
  - [x] Commit completed sessions atomically to `vault.age` and `homelab.toml` before deleting the `.wizard.tmp` journal
- [x] **Centralized Tests (`tests/tests/wizard_workflow.rs`)**
  - [x] Simulate mid-wizard crash at Step 3, verify `.wizard.tmp` recovery, verify discard cleanup, and verify Cloudflare prerequisite gate interruption/resumption

---

## Phase 4: Docker Engine Lifecycle and Override Generator (`hl-docker`)

Goal: Generate thin Compose override files and manage container builds, pulls, health checks, and metrics via Docker Engine without touching upstream repositories.

- [x] **Compose & Override Renderer (`crates/hl-docker/src/error.rs`, `src/render.rs`)**
  - [x] Generate `/srv/homelab/runtime/stacks/<stack>/compose.override.yml` for upstream Compose repos (attaching routed services to `proxy-net`, binding `/srv/homelab/data/<stack>/<subpath>`, injecting `.env`)
  - [x] Generate standalone `compose.yml` files for `Dockerfile`-only repos and vendored presets
  - [x] Ensure shared external network (`proxy-net`) exists before starting stacks
- [x] **Docker Compose & Bollard Runtime (`crates/hl-docker/src/compose_runner.rs`, `src/engine.rs`)**
  - [x] Execute `docker compose -f <upstream> -f <override> up -d --remove-orphans`, `pull`, `build`, and `down` cleanly
  - [x] Connect to Docker Engine via `bollard` to query container health status, image digests, uptime, CPU%, and memory usage
  - [x] Stream container stdout/stderr logs asynchronously for `hl-log`, `hl-tui`, and `hl-mcp`
- [x] **Centralized Tests (`tests/tests/docker_render.rs`)**
  - [x] Verify generated `compose.override.yml` and standalone `compose.yml` YAML structure, volume paths, and network attachments

---

## Phase 5: Zero-Port-Forwarding Ingress and Drift Reconciler (`hl-ingress`)

Goal: Compile routes from `homelab.toml` into atomic Traefik configurations and Cloudflare Tunnel/DNS rules with zero router port forwarding and automatic drift healing.

- [x] **Traefik `dynamic.yml` Compiler (`crates/hl-ingress/src/error.rs`, `src/traefik.rs`)**
  - [x] Compile `public` and `zero-trust` routes onto Traefik `websecure` entrypoint with security header middlewares (`HSTS`, `nosniff`, `SAMEORIGIN`)
  - [x] Compile `tailscale` routes onto dedicated `tailscale` entrypoint bound strictly to `node.tailscale_ip` with Cloudflare DNS-01 TLS
  - [x] Write `/srv/homelab/runtime/traefik/dynamic.yml` atomically via `.tmp` rename for zero-downtime hot reload
- [x] **Cloudflare Tunnel & DNS Reconciler (`crates/hl-ingress/src/cloudflare.rs`)**
  - [x] Define `IngressProvider` trait so Cloudflare API calls can be mocked in offline CI tests
  - [x] Implement Cloudflare REST API client (`reqwest`) to update `cfd_tunnel` ingress rules (`PUT /accounts/{id}/cfd_tunnel/{id}/configurations`)
  - [x] Create/update proxied `CNAME` records (`<subdomain>.<domain> -> <tunnel_id>.cfargotunnel.com`) and remove orphaned records
  - [x] Attach Cloudflare Access policies for routes marked `exposure = "zero-trust"`
- [x] **Drift Detection Engine (`crates/hl-ingress/src/reconciler.rs`)**
  - [x] Compute SHA-256 digest of desired routing state and reconcile discrepancies against local `dynamic.yml` and live Cloudflare Tunnel config
- [x] **Centralized Tests (`tests/tests/ingress_workflow.rs`)**
  - [x] Verify Traefik `dynamic.yml` generation across all 4 exposure tiers and test Cloudflare sync + orphan DNS cleanup using a mock `IngressProvider`

---

## Phase 6: Deterministic Backups and CI Disaster-Recovery Suite (`hl-backup`)

Goal: Guarantee that wiping the server OS and restoring from a portable recovery bundle + Restic repository reconstructs every database, file volume, and route deterministically.

- [x] **Pre-Backup Hook & Restic Runner (`crates/hl-backup/src/error.rs`, `src/snapshot.rs`)**
  - [x] Execute stack `pre_hook` database dumps (`pg_dump`, `mysqldump`) into `/srv/homelab/staging/<stack>/`
  - [x] Run `restic backup` against `/srv/homelab/data/` and `/srv/homelab/staging/` with credentials injected via environment variables
  - [x] Purge `/srv/homelab/staging/` immediately after snapshot completion and apply retention pruning (`forget --prune`)
- [x] **Deterministic Restore Engine (`crates/hl-backup/src/restore.rs`)**
  - [x] Recreate `/srv/homelab` directory tree from a decrypted recovery bundle
  - [x] Restore latest (or specified) Restic snapshot into `/srv/homelab/data/` and `/srv/homelab/staging/`
  - [x] Materialize `.env` files, compile Traefik/Cloudflare routes, and boot stacks in dependency order
- [x] **Automated CI Wipe-and-Restore Test (`tests/tests/disaster_recovery.rs`)**
  - [x] Initialize an ephemeral `TestEnv`, populate sample data and secrets, run backup + recovery bundle export, wipe `data/` and `runtime/`, execute bootstrap restore, and assert byte-for-byte data and config hash parity

---

## Phase 7: Interactive Operator CLI (`hl-cli`) and Production Host Migration

Goal: Deliver the primary operator CLI built around multiple-choice `inquire` prompts and migrate the live homelab server onto `/srv/homelab`.

- [x] **CLI Command Surface (`crates/hl-cli/src/main.rs`, `src/prompts.rs`)**
  - [x] `hl-cli init`: Guided initial node setup, `age` vault creation, and TOTP QR enrollment
  - [x] `hl-cli add`: Multiple-choice service onboarding wizard with automatic `.wizard.tmp` resume prompt
  - [x] `hl-cli resume` / `hl-cli discard`: Manage interrupted wizard sessions
  - [x] `hl-cli apply` / `hl-cli status` / `hl-cli rollback <stack>`: Reconcile state, inspect health, and revert deployments
  - [x] `hl-cli secret set|rotate|list`: Manage admin and stack secrets without exposing plaintext in shell history
  - [x] `hl-cli backup` / `hl-cli export-bundle` / `hl-cli bootstrap`: Disaster recovery lifecycle commands
- [ ] **Production Migration Checklist**
  - [ ] Run `hl-cli init` on the production server to initialize `/srv/homelab`
  - [ ] Onboard core ingress (`traefik` + `cloudflared`), self-written web applications, and vendored services via `hl-cli add`
  - [ ] Verify public routes, Zero Trust routes, and Tailscale-only routes, then retire legacy manual scripts and root `docker-compose.yml`

---

## Phase 8: Axum Control Daemon, Webhooks, and JSON State Persistence (`homelab-d`)

Goal: Run a lightweight background systemd daemon that automates Git deployments, heals routing drift, schedules backups, and persists state in atomic JSON and append-only JSONL files without external database dependencies.

- [ ] **JSON State & Append-Only Audit Store (`crates/hl-core/src/layout.rs`, `crates/homelab-d/src/state.rs`, `src/audit.rs`)**
  - [ ] Replace `state_db_path()` in `hl_core::PathLayout` with `state_path()` (`runtime/state.json`) and `audit_log_path()` (`runtime/audit.jsonl`)
  - [ ] Implement `DaemonState` persisted atomically via `hl_core::atomic_write_str` to `runtime/state.json`, tracking capped per-stack deployment history (`DeploymentRecord` with image digests for rollback) and last reconcile/backup timestamps
  - [ ] Implement append-only `AuditLogger` writing newline-delimited JSON entries (`AuditEvent`) to `runtime/audit.jsonl` for drift repairs, webhook deployments, and TOTP-authenticated actions
- [ ] **GitHub Webhook & Git Poller (`crates/homelab-d/src/webhook.rs`, `src/git_sync.rs`)**
  - [ ] Expose `POST /webhooks/github` on Axum and verify `X-Hub-Signature-256` HMAC signatures against `admin.github_webhook_secret`
  - [ ] Trigger `docker compose pull` (`ghcr`) or shallow fetch + rebuild (`local`) exclusively for the affected stack and record the deployed image digest in `runtime/state.json`
- [ ] **Background Scheduler & Local IPC (`crates/homelab-d/src/scheduler.rs`, `src/ipc.rs`, `src/main.rs`)**
  - [ ] Run periodic ingress drift reconciliation loop (`reconcile_interval_secs`) and scheduled Restic backups, appending drift repairs to `runtime/audit.jsonl`
  - [ ] Listen on a local Unix domain socket (`/run/homelab-d.sock` on Unix, with a cross-platform IPC transport trait for Windows/CI tests) so `hl-cli` and `hl-tui` can query `DaemonState` and trigger immediate reconciliations without unauthenticated HTTP ports
  - [ ] Provide systemd unit file (`deploy/homelab-d.service`) using `LoadCredentialEncrypted` for master key injection
- [ ] **Centralized Tests (`tests/tests/daemon_workflow.rs`)**
  - [ ] Verify atomic `state.json` deployment history capping and rollback digest lookup, append-only `audit.jsonl` event logging, GitHub webhook HMAC-SHA256 verification, and local IPC reconcile requests

---

## Phase 9: Terminal Dashboard, Cross-Stack Log Tailer, and MCP Server (`hl-tui`, `hl-log`, `hl-mcp`)

Goal: Provide fast terminal observability and safe AI-assisted diagnostics over MCP.

- [ ] **Cross-Stack Log Tailer (`crates/hl-log/src/main.rs`, `src/filter.rs`)**
  - [ ] Multiplex color-coded container logs across all or selected stacks with severity filtering, regex search, and `--since` time windows
- [ ] **Ratatui Live Monitor (`crates/hl-tui/src/main.rs`, `src/ui.rs`)**
  - [ ] Display live stack health, CPU/memory bars, active Traefik/Cloudflare routes with exposure badges, recent deployments from `runtime/state.json`, and scrollable container logs
- [ ] **Model Context Protocol Server (`crates/hl-mcp/src/lib.rs`, `src/tools.rs`)**
  - [ ] Expose read-only MCP tools (`list_stacks`, `inspect_routes`, `get_container_stats`, `tail_logs`) and TOTP-gated action tools (`reconcile_stack`, `trigger_backup`)
  - [ ] Enforce strict redaction so MCP responses never leak `.env` values, `identity.key`, or `vault.age` contents
- [ ] **Centralized Tests (`tests/tests/observability_mcp.rs`)**
  - [ ] Verify log severity/regex filtering, TUI state snapshot rendering, MCP secret redaction, and TOTP gating on mutating MCP tools

---

## Phase 10: v1.x Web Console and Operator Extensions

- [ ] **Optional Web Control Plane (`hl-web` served on Tailscale entrypoint)**
  - [ ] Expose `hl-wizard` state machine transitions over JSON endpoints in `homelab-d`
  - [ ] Build lightweight web UI for service onboarding, route inspection, log streaming, and TOTP-approved rollbacks
- [ ] **Terraform-Style Execution Plan (`hl-cli plan`)**
  - [ ] Preview exact Traefik router diffs, Cloudflare DNS changes, and container recreations prior to applying changes
- [ ] **Health-Gated Auto-Rollback**
  - [ ] Watch newly deployed containers for 60 seconds and automatically revert to the prior image digest in `runtime/state.json` (logging the rollback to `runtime/audit.jsonl`) if health checks fail
