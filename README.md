# Homelab Control Plane

A declarative, self-hosted control plane written in Rust for managing Docker workloads on a single Linux host. It replaces scattered `.env` files, manual reverse-proxy labels, and router port forwarding with a single manifest (`homelab.toml`), pure-Rust `age` encryption, RFC 6238 TOTP authorization, automated Cloudflare Tunnel and Traefik ingress, and verified Restic disaster recovery.

## Core Capabilities

- **Single Declarative Manifest (`homelab.toml`):** Generated and updated through interactive multiple-choice CLI and Web UI wizards backed by crash-safe `.wizard.tmp` transaction journals. Safe to commit to Git with zero plaintext secrets.
- **Zero Upstream Modifications:** Consumes existing Git repositories (with `docker-compose.yml` or `Dockerfile`), built-in presets (Nextcloud, Jellyfin, Vaultwarden, Portainer, Immich, Forgejo), or container images as read-only inputs by generating thin `compose.override.yml` overlays or standalone `compose.yml` files.
- **Zero Router Port Forwarding:** Routes external traffic through outbound `cloudflared` tunnels and restricts administrative traffic to a Tailscale CGNAT interface (`100.64.0.0/10`) with DNS-01 TLS certificates.
- **Four-Tier Exposure Model:** Supports `public`, `zero-trust` (Cloudflare Access), `tailscale`, and `internal` routing per service. The daemon reconciles Traefik `dynamic.yml`, Cloudflare Tunnel rules, DNS `CNAME` records, and Access policies at the `ingress.reconcile_interval_secs` cadence (default 60 seconds).
- **Zero-Linger Secret Lifecycle:** Encrypts all admin and stack secrets in `/srv/homelab/secrets/vault.age` using `age` (`x25519` / `scrypt`), decrypts secrets per operation inside `zeroize` memory buffers, and materializes scoped stack `.env` files onto RAM-backed `tmpfs` (`/run/homelab-d/env/`).
- **Authenticated Webhooks and Health-Gated Updates:** Verifies HMAC-SHA256 webhooks from GitHub, Forgejo, container registries, or generic senders before parsing payloads, deduplicates delivery IDs, performs digest-pinned container updates, and automatically rolls back on failed health checks.
- **Deterministic Disaster Recovery:** Standardizes host volumes under `/srv/homelab/data/<stack>/`, runs pre-backup database dump hooks into `/srv/homelab/staging/`, executes scheduled Restic snapshots with weekly `restic check --read-data-subset=5%` verification, and exports passphrase-encrypted recovery bundles.

## Workspace Architecture

The workspace targets Rust `1.100.0` (2024 edition) and sets the workspace lint `unsafe_code = "forbid"`. It also denies `unwrap`, `expect`, and `panic` in non-test code, and keeps a centralized integration test suite in `tests/`.

### Binaries

| Binary      | Crate              | Purpose                                                                                                                                                       |
| :---------- | :----------------- | :------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `homelab-d` | `crates/homelab-d` | Background systemd daemon hosting the Tailscale web console, webhook receiver, Unix socket IPC, 60s ingress reconciler, digest updater, and backup scheduler. |
| `hl-cli`    | `crates/hl-cli`    | Interactive multiple-choice CLI wizard (`init`, `add`), runtime reconciler (`plan`, `apply`, `status`, `rollback`), secret manager, and recovery tool.        |
| `hl-tui`    | `crates/hl-tui`    | Live Ratatui terminal dashboard displaying stack health, container metrics, routes, and logs.                                                                 |
| `hl-log`    | `crates/hl-log`    | Cross-stack container log tailer with severity, container, time window, and regex/substring filtering.                                                        |
| `hl-mcp`    | `crates/hl-mcp`    | Optional Model Context Protocol (MCP) JSON-RPC 2.0 server over `stdin`/`stdout` for AI-assisted diagnostics and TOTP-gated operations.                        |

### Libraries and Tooling

| Crate        | Responsibility                                                                                                               |
| :----------- | :--------------------------------------------------------------------------------------------------------------------------- |
| `hl-core`    | Declarative `homelab.toml` schema, `PathLayout`, allowlist input validation, atomic file writes, and shared constants.       |
| `hl-inspect` | Static analyzer for `docker-compose.yml`, `Dockerfile`, `.env.example`, `${VAR}` secret extraction, and built-in presets.    |
| `hl-wizard`  | Serializable finite-state machine for `init` and `add` flows with `.wizard.tmp` crash recovery and shared source inspection and Git checkout. |
| `hl-secrets` | Pure-Rust `age` vault, RFC 6238 TOTP generator/verifier with replay protection, `tmpfs` `.env` writer, unified redaction, and recovery bundles. |
| `hl-docker`  | Docker Engine (`bollard`) integration, Compose overlay/standalone rendering, and health checks.                              |
| `hl-ingress` | Traefik static/dynamic YAML compiler, core ingress finalize sequence, and Cloudflare Tunnel, DNS, and Access reconciler. |
| `hl-backup`  | Pre-backup database dump hooks, Restic snapshot runner, weekly integrity checker, and restore engine with `hl-inspect` engine detection. |
| `hl-ipc`     | Shared IPC wire contract, durable daemon state, audit journal, wall clock, and synchronous control client.                   |
| `hl-web`     | Zero-build embedded HTML/CSS/JS web console assets served with per-response CSP nonces.                                      |
| `xtask`      | Workspace architectural linter (`cargo xtask arch`), formatter, and CI runner (`cargo xtask ci`).                            |

## Host Filesystem Layout (`/srv/homelab`)

```text
/srv/homelab/
├── config/                     # Version-controlled Git repository (zero secrets)
│   ├── homelab.toml            # Global declarative manifest
│   └── presets/                # Custom service presets
├── sources/                    # Read-only shallow clones of Git-based stacks
│   └── <stack>/
├── secrets/                    # Restricted directory (chmod 0700)
│   ├── identity.key            # Master age x25519 private key (chmod 0600)
│   ├── vault.age               # Encrypted admin and stack secret store
│   ├── totp.age                # Encrypted RFC 6238 TOTP seed
│   ├── cf_dns_api_token        # Cloudflare DNS API token file for Traefik ACME
│   └── cloudflared/
│       └── credentials.json    # Cloudflare Tunnel credentials
├── runtime/                    # Ephemeral generated artifacts
│   ├── transactions/           # In-progress *.wizard.tmp sessions
│   ├── traefik/                # Generated traefik.yml and dynamic.yml
│   ├── cloudflared/            # Generated config.yml
│   ├── stacks/<stack>/         # Generated compose.yml or compose.override.yml
│   └── state.json              # Atomic deployment history and rollback digests
├── logs/
│   └── events.jsonl            # Size-rotated control-plane event journal (50 MiB cap)
├── data/                       # Persistent application volumes (Restic backup target)
│   └── <stack>/<volume>/
└── staging/                    # Temporary pre-backup SQL dumps (purged post-snapshot)
```

Scoped runtime `.env` files are written exclusively to `/run/homelab-d/env/<stack>.env` (`0700` directory, `0600` file mode) on `tmpfs`.

## Installation

For a complete, step-by-step server provisioning guide covering system accounts, Cloudflare setup, `systemd-creds` key sealing, and initial stack onboarding, see [docs/STARTUP.md](docs/STARTUP.md).

On a release host, `sudo scripts/install.sh --source-dir /path/to/release` creates the `homelab` service user, installs `homelab-d` and `hl-cli` with mode `0755`, installs the systemd unit, provisions `/srv/homelab` (`0700` on `secrets/`), and prints the remaining `systemd-creds` and `hl-cli init` steps. Add `--dry-run` to preview.

### Option A: Prebuilt Binaries (GitHub Releases)

Download the release archive for your Linux architecture (`x86_64` or `aarch64`) from the GitHub Releases page and install the binaries into `/usr/local/bin/`:

```bash
tar -xzf homelab-control-plane-linux-x86_64.tar.gz
sudo install -m 0755 homelab-d hl-cli hl-tui hl-log hl-mcp /usr/local/bin/
```

### Option B: Build from Source

Requires Rust `1.100.0` or newer:

```bash
git clone https://github.com/HardBoss07/homelab-control-plane.git
cd homelab-control-plane
cargo build --release --bins
sudo install -m 0755 target/release/homelab-d target/release/hl-cli target/release/hl-tui target/release/hl-log target/release/hl-mcp /usr/local/bin/
```

## CLI Reference

All `hl-cli`, `hl-tui`, `hl-log`, and `hl-mcp` commands accept `--root <PATH>` to override the default `/srv/homelab` directory.

### `hl-cli` Commands

```bash
hl-cli init                                  # Initialize node, age vault, and TOTP QR enrollment
hl-cli add                                   # Onboard a new stack via multiple-choice wizard
hl-cli resume                                # Resume an interrupted .wizard.tmp session
hl-cli discard                               # Discard a pending .wizard.tmp session
hl-cli plan [--json] [--detailed-exitcode]   # Preview Traefik, DNS, and Compose changes
hl-cli apply [--no-start]                    # Render runtime configs, .env files, and start stacks
hl-cli status                                # Show manifest state, drift status, and container metrics
hl-cli rollback <stack> [--no-start]         # Revert a stack to its previous Compose snapshot
hl-cli secret set                            # Store an admin or stack secret without terminal echo
hl-cli secret rotate                         # Rotate an existing secret with a new random value
hl-cli secret list                           # List configured secret key names (never values)
hl-cli backup                                # Run pre-hooks, Restic snapshot, staging purge, and prune
hl-cli export-bundle [--output <FILE>]       # Export a passphrase- and TOTP-protected recovery archive
hl-cli bootstrap [--bundle <FILE>] [--snapshot <ID>]  # Restore node and stacks on a fresh host
hl-cli restore-bundle --root <DIR> --bundle <FILE>     # Import only config/ and secrets/ (restore drill)
hl-cli doctor [--webhook-test]               # Check layout, secrets, readiness, and the signed webhook path
```

`hl-cli doctor` checks the root layout and `secrets/` mode, the installed daemon binary, the identity key mode, vault decryption, the loopback `/healthz` probe, and webhook TCP reachability. Add `--webhook-test` to sign a GitHub `ping` with `GITHUB_WEBHOOK_SECRET` from `vault.age` and require a `2xx` response. The command prints `PASS`, `FAIL`, or `SKIP` for each check and exits non-zero when any check fails. Override the probe targets with `--health-addr` and `--webhook-addr`.

For upgrade, rollback, and uninstallation procedures, see [docs/OPERATIONS.md](docs/OPERATIONS.md).

### `hl-tui` Controls

Launch the terminal dashboard with `sudo -u homelab hl-tui`:

- `Tab`: Switch focus between panels
- `Up` / `Down` or `j` / `k`: Scroll logs
- `r`: Refresh snapshot
- `q` or `Esc`: Quit

### `hl-log` Filtering

```bash
hl-log --stack web_app --level warn --since 2h --grep "timeout|error" --follow
```

Supported flags: `--stack` (repeatable), `--container`, `--level` (`trace`, `debug`, `info`, `warn`, `error`), `--grep`, `--grep-mode` (`regex` or `substring`), `--since` (for example `15m`, `2h`, `7d`), `--lines`, `--follow`, and `--no-color`.

## Live Verification

After a deploy, run the live verification suite to prove that the control plane, vault, ingress containers, all stack containers, and every exposure boundary still work:

```bash
sudo hl-verify-live --continue --json
```

`scripts/install.sh` installs the suite as `hl-verify-live` and creates `/var/log/homelab-verify` with mode `0750`. The suite reads only `config/homelab.toml` and file metadata. It never reads `vault.age`, `identity.key`, `totp.age`, or the contents of `/run/homelab-d/env/*.env`.

The three layers check:

1. `hl-cli doctor`, zero drift from `hl-cli plan`, and mode `0600` on every declared scoped env file.
2. Core ingress container state, restart counts, error logs, tunnel connectivity, and health of every declared stack service.
3. Direct Traefik, Tailscale, and public edge probes for each route, plus the Cloudflare Access gate on the admin console.

Every command is logged with its exact arguments, exit code, duration, and captured output. An EXIT trap always prints a debrief with per-layer counters, a full check table, and a Failures and Diagnostics section. Use `--verbose`, `--continue`, `--log-dir`, and `--json` to control output. Adding a stack or route to `homelab.toml` extends all three layers without editing the script.

See [docs/VERIFY_LIVE.md](docs/VERIFY_LIVE.md) for the full security model, check matrix, log layout, JSON schema, and remediation steps.

## Optional Interfaces

### Operator Web Console (`hl-web`)

`homelab-d` serves a zero-build operator web console. By default, the console binds to the node Tailscale IP on port `8443`. Set `HOMELAB_WEB_ADDR` to override the address. The daemon rejects any address that is not loopback, inside Tailscale CGNAT (`100.64.0.0/10`), or on a Docker bridge (`172.16.0.0/12`) unless `HOMELAB_ALLOW_NON_PRIVATE_BIND=1` is set; wildcard addresses are always rejected. When the console binds a Tailscale address, the daemon also listens on `127.0.0.1:8443` for the unauthenticated `GET /healthz` readiness probe, which returns `403 Forbidden` to every non-loopback peer. All `/api/*` endpoints require a `Bearer` token configured via `WEB_API_TOKEN` in `vault.age` or the `HOMELAB_WEB_TOKEN` environment variable. Mutating actions (`rollback` and `restore`) require a current 6-digit TOTP code. Log reads through `/api/logs` and `/api/logs/stream` are bounded by 64 KiB rolling-tail caps and redacted before emission; see [docs/OPERATIONS.md](docs/OPERATIONS.md) Section 6 for the runtime bounds, Cloudflare API timeouts, and auth persistence behavior.

### Model Context Protocol Server (`hl-mcp`)

`hl-mcp` is optional and runs on demand over `stdin`/`stdout` without keeping a persistent port open. Read-only tools (`list_stacks`, `inspect_routes`, `get_container_stats`, `tail_logs`) redact secret values automatically, while mutating tools (`reconcile_stack`, `trigger_backup`) require a valid 6-digit `totp_code`, share the persisted TOTP replay and lockout state at `runtime/totp_guard.toml`, and record every invocation in `logs/events.jsonl`. Route inspection reports an empty `traefik_entrypoint` for `internal` routes because Traefik defines only the `websecure` and `tailscale` entrypoints.

## Development and Verification

Run the workspace verification suite before committing changes:

```bash
cargo xtask arch   # Enforce <= 250 lines per .rs file, no mod.rs, centralized tests only
cargo xtask fmt    # Format Rust code and normalize line endings
cargo xtask test   # Run the centralized integration test suite (homelab-tests)
cargo xtask ci     # Run arch lint, cargo-deny, rustfmt check, clippy (-D warnings), and all tests
cargo xtask verify-live --json  # Run the post-deploy suite from a checkout
```

GitHub Actions runs `cargo xtask ci` on every pull request and on every push to `main` (`.github/workflows/ci.yml`). Locally, `cargo xtask ci` skips the dependency policy check when `cargo-deny` is not installed. The workflow always installs it.

## Documentation

- [docs/STARTUP.md](docs/STARTUP.md): server provisioning and onboarding guide.
- [docs/OPERATIONS.md](docs/OPERATIONS.md): upgrade, rollback, and uninstallation runbook, plus runtime bounds, Cloudflare API timeouts, log sanitization, and auth persistence.
- [docs/VERIFY_LIVE.md](docs/VERIFY_LIVE.md): live verification suite, logging, debrief, and remediation.
- [docs/SETUP_GAPS.md](docs/SETUP_GAPS.md): implemented turnkey initialization specification.
- [docs/AUDIT.md](docs/AUDIT.md): read-only structural audit snapshot.
- [docs/SECURITY_AUDIT.md](docs/SECURITY_AUDIT.md): security audit, trust model, and remediation ledger.
- [docs/IDLE_FOOTPRINT_AUDIT.md](docs/IDLE_FOOTPRINT_AUDIT.md): idle CPU, timer, and memory footprint audit.
- [docs/DEPLOYMENT_READINESS_AUDIT.md](docs/DEPLOYMENT_READINESS_AUDIT.md): deployment readiness score, blockers, and remediation path.

## License

Licensed under the [Apache License, Version 2.0](LICENSE).
