# AGENTS.md - Homelab Control Plane Engineering Guidelines

## 1. Project Overview

This repository implements a declarative, self-hosted homelab control plane written in Rust. Its purpose is to eliminate manual SSH server administration, scattered `.env` files, manual reverse proxy labeling, and fragile disaster recovery workflows.

Core system invariants:

- **Zero manual file editing:** All configuration, secret management, and service onboarding are driven through guided multiple-choice CLI wizards (`hl-cli`) backed by crash-safe transactional `.tmp` state files.
- **Zero upstream modifications:** Self-written Git repositories and vendored Docker images are consumed as read-only inputs. The control plane generates thin runtime override files (`compose.override.yml`) and scoped `.env` files without requiring forks or repository changes.
- **Zero router port forwarding:** Public and Zero Trust traffic enter through outbound `cloudflared` tunnels, while private administrative services bind exclusively to a Tailscale mesh interface with valid DNS-01 TLS certificates.
- **Deterministic disaster recovery:** Every stateful path lives under a standardized host directory hierarchy (`/srv/homelab/data/<stack>/`), enabling automated wipe-and-restore verification in CI.

---

## 2. Workspace Structure

The project uses a Cargo workspace (`edition = "2024"`, minimum supported Rust toolchain `1.100.0`). Shared domain logic lives in library crates (`hl-*`), executables are thin transport/presentation layers, workspace automation lives in `xtask/`, and all tests reside in the root `tests/` crate.

```text
homelab-control-plane/
├── .cargo/
│   └── config.toml         # Defines `cargo xtask` alias
├── Cargo.toml
├── AGENTS.md
├── ARCHITECTURE.md
├── README.md
├── docs/                   # Setup, audit, and reference documentation
├── example.homelab.toml
├── crates/
│   ├── hl-core/            # Manifest models, PathLayout, state diffing, atomic file I/O
│   ├── hl-inspect/         # Static parser for upstream docker-compose.yml, Dockerfile, and .env.example
│   ├── hl-wizard/          # Serializable step-by-step state machine (*.wizard.tmp persistence, source inspection, Git checkout)
│   ├── hl-secrets/         # Pure-Rust age vault, RFC 6238 TOTP verification, scoped .env writer
│   ├── hl-docker/          # Docker Engine lifecycle, compose.override.yml generator, container stats
│   ├── hl-ingress/         # Atomic Traefik dynamic.yml compiler and Cloudflare API reconciler
│   ├── hl-backup/          # Pre-backup database dump hooks, Restic runner, deterministic restore engine
│   ├── hl-ipc/             # Shared IPC wire contract, durable daemon state, audit journal, and control client
│   ├── hl-mcp/             # Model Context Protocol (MCP) tool definitions and read/deploy handlers
│   ├── homelab-d/          # Binary: Axum REST/MCP server, GitHub webhook listener, drift reconciler
│   ├── hl-cli/             # Binary: Interactive multiple-choice CLI wizard and recovery tool
│   ├── hl-tui/             # Binary: Ratatui live terminal dashboard for health, routes, and metrics
│   ├── hl-log/             # Binary: Cross-stack structured log tailer and filter
│   ├── hl-web/             # Library: Embedded web console assets served by homelab-d
├── tests/                  # Centralized test suite crate (`homelab-tests`)
│   ├── Cargo.toml
│   ├── lib.rs              # Shared isolated test fixtures (`TestEnv`)
│   └── tests/              # All integration and unit-behavior test suites
└── xtask/                  # Workspace automation and architectural linter (`cargo xtask`)
    ├── Cargo.toml
    └── src/

```

---

## 3. Coding Standards and Modularity Rules

AI coding agents and human contributors must follow these engineering rules strictly (enforced automatically by `cargo xtask arch`):

1. **Single Responsibility Principle (SRP):**

- Keep every Rust source file focused on one cohesive responsibility and at or below 250 lines of code. The 250-line cap excludes all test files and all `.mjs`, `.js`, `.css`, and `.html` files.
- Split large modules into submodules before they exceed 250 lines.

2. **Module File Naming:**

- Use modern Rust module paths (`src/foo.rs` paired with `src/foo/bar.rs`).
- Do not create `mod.rs` files anywhere in the workspace.

3. **Centralized Testing Only:**

- Place all tests inside the root `tests/tests/` directory using shared fixtures from `tests/lib.rs`.
- Do not create per-crate `crates/*/tests/` directories and do not put inline `#[cfg(test)]` modules inside source files.

4. **Error Handling:**

- Library crates (`hl-core`, `hl-inspect`, `hl-wizard`, `hl-secrets`, `hl-docker`, `hl-ingress`, `hl-backup`, `hl-ipc`, `hl-mcp`) must define typed error enums using `thiserror`.
- Every crate error enum must include one IO variant with the canonical message `"failed to read or write {path}: {source}"` for filesystem operations that carry a path and a `std::io::Error` source.
- Top-level user-facing enums (such as `DaemonError` in homelab-d or `CliError` in hl-cli) must surface domain-specific variants that wrap the library crate errors, while keeping internal-only helper errors private.
- Binary crates (`homelab-d`, `hl-cli`, `hl-tui`, `hl-log`, `xtask`) may use `anyhow::Result` at the top-level entrypoint.
- `.unwrap()`, `.expect()`, and `panic!()` are strictly forbidden in non-test code across all crates. Propagate errors explicitly using `?`.

5. **Atomic Filesystem Mutations:**

- Never overwrite active configuration, secret vaults, or Traefik routing files in place.
- Write to `<target>.tmp`, flush and sync (`File::sync_all`), and call `std::fs::rename` onto `<target>`.

6. **Path Abstraction for CI Testing:**

- Never hardcode `/srv/homelab` inside library functions.
- Always resolve paths through `hl_core::PathLayout` so integration and disaster-recovery tests can execute against temporary directories (such as `/tmp/hl-ci-test`).

7. **Secret Hygiene:**

- Never log secret values, environment maps, API tokens, or decrypted vault payloads via `tracing` or `println!`.
- Wrap sensitive in-memory byte buffers and strings in `zeroize::Zeroizing`.
- Materialized `.env` files must be written with POSIX mode `0600`, and `/srv/homelab/secrets/` must enforce mode `0700`.

8. **Documentation Style:**

- Write technical documentation in clear, concise, active-voice English (ASD-STE100 style).
- Do not use emojis, em dashes, or en dashes in documentation, comments, or CLI output.

9. **Linux-Only Target (No Platform `cfg` Blocks):**

- This repository targets Linux only. Do not add Windows or other platform compatibility code, shims, or fallback branches anywhere in the workspace.
- Do not write platform-conditional compilation attributes or macros (including `#[cfg(unix)]`, `#[cfg(not(unix))]`, `#[cfg(windows)]`, `#[cfg(target_os = ...)]`, `#[cfg(target_family = ...)]`, `#[cfg_attr(...)]` for OS/family gating, or `cfg!(...)`).
- This rule applies equally to all crate source code (`crates/`, `xtask/`) and all tests (`tests/`).
- Use Linux APIs directly (for example, `std::os::unix::fs::PermissionsExt`) without `cfg` guards.

---

## 4. Interactive CLI Design Guidelines (`hl-cli` and `hl-wizard`)

When building or extending interactive workflows:

1. **Multiple-Choice First:**

- Default to structured selection prompts (`Select`, `MultiSelect`, `Confirm` via `inquire`) for all enumerable choices: exposure tiers (`public`, `zero-trust`, `tailscale`, `internal`), build modes (`ghcr`, `local`, `image`), discovered Compose services, volume bindings, and recovery actions.
- Restrict free-text input strictly to values that cannot be enumerated (Git repository URLs, custom domain names, secret values, passphrases).

2. **Enforced Prerequisite Gates:**

- Validate dependencies immediately when a step is answered rather than failing at the end.
- Example: When a user selects `public` or `zero-trust` exposure during `hl-cli add`, `hl-wizard` immediately checks `vault.age` for valid Cloudflare credentials (`CF_API_TOKEN`, `CF_ACCOUNT_ID`, `CF_ZONE_ID`, `CF_TUNNEL_ID`). If missing, the wizard pauses the stack flow, runs the admin Cloudflare credential sub-flow, verifies the token against the Cloudflare API, saves it, and resumes the stack setup.

3. **Crash-Safe Transactions (`*.wizard.tmp`):**

- `hl-wizard` must be completely decoupled from terminal I/O (`inquire`) so the same state machine can power `hl-cli`, `hl-tui`, and the `homelab-d` web console.
- `hl-wizard` spawns `git` only for shared source inspection and shallow checkout through `hl_wizard::source`, consistent with its journal and transaction file I/O.
- Serialize the state machine to `/srv/homelab/runtime/transactions/<flow>-<id>.wizard.tmp` after every step transition.
- Do not mutate `homelab.toml` or `vault.age` until the final confirmation step completes.
- On startup, `hl-cli` must scan `runtime/transactions/*.wizard.tmp` and offer a multiple-choice prompt to **Resume** or **Discard** any interrupted setup.

---

## 5. Verification Gates

Before considering any pull request or task complete, run the offline workspace CI task:

```bash
cargo xtask ci-offline
```

`cargo xtask ci-offline` runs architecture lint, `rustfmt --check`, shell script syntax checks, JS syntax and test checks, `clippy -D warnings`, the full workspace test suite plus doc-tests, and offline dependency policy checks (`bans`, `licenses`, `sources`) with `CARGO_NET_OFFLINE=true`. Pass `--skip-js` when a parallel workflow job already runs the JS checks.

`cargo xtask ci` runs the offline gates first, followed by optional release build, the network-dependent `cargo xtask deny-advisories` RustSec check, and the online registry checks. Add `--continue-on-error` to run all requested gates and print a pass/fail summary.

`cargo xtask ci-online` runs the ignored `online_` integration tests in `tests/tests/image_pinning/online.rs`, which issue read-only HTTPS requests to Docker Hub and GHCR, with `--retries` controlling retry attempts. GitHub Actions runs `.github/workflows/ci.yml` for offline verification, `.github/workflows/security.yml` for advisories, `.github/workflows/online.yml` for registry probes, and `.github/workflows/verify-live.yml` only via manual `workflow_dispatch`.

Any change to `hl-backup`, `hl-secrets`, or `hl-core` must pass the deterministic wipe-and-restore integration test without requiring root privileges or live external network access.

## Codebase Navigation (Graphify: Optional / Desktop Only)

Before using any Graphify command, verify that **both** conditions are true:

1. `graphify-out/graph.json` exists in this repo.
2. The `graphify` CLI is available on `PATH`.

If **either** is missing (e.g., on the laptop), **skip Graphify completely** without mentioning it or trying to install it, and use normal search/file-read tools instead.

Only when **both** are available:

- Skip Graphify and its precondition checks completely when the prompt already names specific files, commits, or audit findings, read those files directly instead.
- When `graphify-out/graph.json` exists, run `graphify query "<question>"` before your first grep, search, or source-file read for a codebase question (and include this rule in subagent prompts).
- Use `graphify path "<A>" "<B>"` for relationships and `graphify explain "<concept>"` for focused concepts.
- If `graphify-out/wiki/index.md` exists, use it for broad navigation instead of raw source browsing.
- Read `graphify-out/GRAPH_REPORT.md` only for broad architecture review or when query/path/explain do not surface enough context.
- Read raw source files only for lines the graph or an earlier read already located.
- After modifying code, run `graphify update .` to keep the graph current (AST-only, no API cost).
- When the user types `/graphify`, use the installed graphify skill or instructions before doing anything else.
