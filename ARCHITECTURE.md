# ARCHITECTURE.md - Homelab Control Plane Technical Design

## 1. System Goals and Design Principles

The Homelab Control Plane manages self-hosted applications on a single Linux host (with multi-node federation planned for v2) using Docker Engine as the container runtime. It solves four recurring operational problems:

1. **Configuration Fragmentation:** Replaces scattered `.env` files, shell scripts, and repetitive reverse-proxy container labels with one declarative manifest (`homelab.toml`) generated through guided CLI wizards.
2. **Upstream Coupling:** Consumes user-authored Git repositories and vendored Docker images without forks or source modifications by inspecting upstream files and generating thin runtime overrides.
3. **Home Network Constraints:** Eliminates router port forwarding and dynamic DNS scripts by routing external traffic through `cloudflared` and private administrative traffic over a Tailscale mesh interface.
4. **Fragile Recovery:** Standardizes host data paths under `/srv/homelab/data/<stack>/` and pairs pure-Rust `age` vaults with Restic snapshots for deterministic, CI-verified disaster recovery.

---

## 2. Host Filesystem Layout (`/srv/homelab`)

Every file managed by the control plane resides under a single root (`PathLayout::root`, defaulting to `/srv/homelab`):

```text
/srv/homelab/
├── config/                             # Version-controlled Git repo (zero secrets)
│   ├── homelab.toml                    # Global declarative manifest
│   └── presets/                        # Reusable blueprints for vendored images
├── sources/                            # Read-only shallow clones of user Git repos
│   └── <stack>/
├── secrets/                            # Excluded from Git (chmod 0700)
│   ├── identity.key                    # Master age x25519 private key (chmod 0600)
│   ├── vault.age                       # Pure-Rust age-encrypted secret store
│   └── totp.age                        # Encrypted RFC 6238 TOTP secret seed
├── runtime/                            # Ephemeral generated artifacts (rebuilt on apply)
│   ├── transactions/                   # In-progress *.wizard.tmp crash-recovery files
│   ├── traefik/
│   │   └── dynamic.yml                 # Atomic Traefik file-provider routing config
│   ├── stacks/
│   │   └── <stack>/
│   │       ├── compose.yml             # Generated for Dockerfile-only or vendored stacks
│   │       ├── compose.override.yml    # Generated overlay for upstream compose repos
│   │       └── .env                    # Scoped environment variables (chmod 0600)
│   ├── state.json                      # Atomic JSON deployment history, digests, and timestamps
│   └── audit.jsonl                     # Append-only JSONL drift and TOTP action audit log
├── data/                               # Persistent application state (Restic backup target)
│   ├── core-ingress/
│   │   └── letsencrypt/
│   │       └── acme.json               # TLS certificates (chmod 0600)
│   └── <stack>/
│       └── <volume>/
└── staging/                            # Temporary pre-backup SQL dumps (purged post-snapshot)
```

---

## 3. Zero-Rewrite Application Integration (`hl-inspect` + `hl-docker`)

Upstream repositories and vendored images are never modified. When onboarding a service via `hl-cli add`, `hl-inspect` analyzes the target source and classifies it into one of three deployment strategies:

### Strategy A: Upstream Repository with `docker-compose.yml`

1. The control plane clones the repository unmodified into `/srv/homelab/sources/<stack>/`.
2. `hl-inspect` parses `docker-compose.yml` and `.env.example` to extract service names, internal ports, database images (`postgres`, `mysql`, `mariadb`, `redis`), declared volumes, and required variable names.
3. `hl-docker` generates `/srv/homelab/runtime/stacks/<stack>/compose.override.yml` and `/srv/homelab/runtime/stacks/<stack>/.env` (`0600`).
4. The override file attaches routed services to the external `proxy-net` bridge network, binds declared volumes to `/srv/homelab/data/<stack>/<volume>`, and injects the scoped `.env` file.
5. Containers are started via:

```bash
docker compose \
  -f /srv/homelab/sources/<stack>/docker-compose.yml \
  -f /srv/homelab/runtime/stacks/<stack>/compose.override.yml \
  up -d --remove-orphans

```

### Strategy B: Upstream Repository with `Dockerfile` Only

1. `hl-inspect` detects the absence of a Compose file and inspects `EXPOSE` directives and `.env.example`.
2. `hl-docker` generates a complete `/srv/homelab/runtime/stacks/<stack>/compose.yml` configured with either `build: /srv/homelab/sources/<stack>` (`build_mode = "local"`) or `image: <registry_image>` (`build_mode = "ghcr"`).

### Strategy C: Vendored Service or Preset

1. Users pick from built-in presets (such as Nextcloud, Jellyfin, Vaultwarden, Portainer, Immich, Forgejo) or provide a container image reference.
2. `hl-docker` generates a standalone `compose.yml` and scoped `.env` with pre-configured health checks, restart policies, and `/srv/homelab/data/<stack>/` bind mounts.

---

## 4. Crash-Safe Wizard State Machine (`hl-wizard`)

`hl-wizard` models interactive setup flows as deterministic finite state machines persisted to disk after every step:

```text
[Start Flow]
     |
     v
Check runtime/transactions/*.wizard.tmp
     |-- Found --> Prompt: [Resume] or [Discard]
     |                |-- Discard --> Delete .tmp file -> Fresh Start
     |                +-- Resume  --> Deserialize state -> Jump to saved step
     v
Step 1: Source Type (Select: Git Repository | Vendored Preset | Custom Image)
     v
Step 2: Source Inspection & Service/Port Selection (MultiSelect / Select)
     v
Step 3: Exposure Tier (Select: public | zero-trust | tailscale | internal)
     |-- If public/zero-trust --> Check Admin CF Secrets in vault.age
     |                               |-- Missing --> Run Admin CF Sub-Flow & Verify API
     v
Step 4: Scoped Secrets & Auto-Generation (Masked input or auto-generate random secret)
     v
Step 5: Persistent Volumes & Database Backup Hook Confirmation
     v
Atomic Commit:
  1. Write vault.age.tmp -> sync -> rename to vault.age
  2. Write homelab.toml.tmp -> sync -> rename to homelab.toml
  3. Delete *.wizard.tmp
  4. Notify homelab-d via Unix socket to reconcile

```

Because `hl-wizard` exposes pure state transitions (`WizardEngine::apply(WizardEvent, Option<&VaultData>) -> StepOutcome`), `hl-cli` renders steps with `inquire` while the future v1.x Web UI can drive the identical state machine over JSON endpoints.

---

## 5. Global Secrets, Encryption at Rest, and Portable TOTP Recovery (`hl-secrets`)

### Separation of Admin and Stack Secrets

`vault.age` stores a structured TOML document encrypted at rest using the `age` v1 specification (`age` crate):

```toml
[admin]
cf_api_token = "..."
cf_account_id = "..."
cf_zone_id = "..."
cf_tunnel_id = "..."
github_webhook_secret = "..."
restic_repository = "..."
restic_password = "..."

[stacks.my_web_app]
DATABASE_URL = "..."
JWT_SECRET = "..."

```

- **Least Privilege Materialization:** When rendering runtime files for `my_web_app`, `hl-secrets` writes only the keys under `[stacks.my_web_app]` into `/srv/homelab/runtime/stacks/my_web_app/.env` (`chmod 0600`). Stacks never receive `[admin]` credentials or another stack's secrets.
- **No External Cryptographic Dependencies:** Encryption and decryption use pure-Rust `age::x25519` identities and `age::scrypt` passphrases. No external `gpg` daemon or C libraries are required.
- **Daemon Key Injection:** On systemd hosts, `homelab-d` receives the master `age` identity key via `LoadCredentialEncrypted` (bound to host TPM2 or host key) and holds it in `Zeroizing` memory.

### Standard RFC 6238 TOTP Gate (`totp-rs`)

- During `hl-cli init`, the control plane generates a 20-byte cryptographic seed, encodes it as an `otpauth://` URI and terminal QR code using SHA-1 6-digit TOTP (`totp-rs`), and stores the seed in `/srv/homelab/secrets/totp.age`.
- Any standard authenticator app (Bitwarden, Aegis, Ente Auth, 1Password, Apple Passwords) is supported.
- High-privilege actions require a valid 6-digit TOTP code:
- Exporting or importing a portable recovery bundle
- Modifying `[admin]` credentials
- Triggering remote stack rollbacks or vault unlocks via API/MCP

### Portable Recovery Bundle

Running `hl-cli export-bundle --output recovery.age` bundles `config/homelab.toml`, `config/presets/`, `secrets/vault.age`, and `secrets/totp.age` into a single passphrase-encrypted `.age` archive. On a clean Linux installation:

1. Install Docker Engine and place the `hl-cli` binary on the host.
2. Run `hl-cli bootstrap --bundle recovery.age`.
3. Enter the bundle passphrase and a current 6-digit TOTP code.
4. `hl-cli` initializes `/srv/homelab`, decrypts the vault, restores Restic data snapshots, compiles Traefik and Cloudflare routes, and brings all stacks online.

---

## 6. Zero-Port-Forwarding Ingress and Drift Reconciliation (`hl-ingress`)

### Four-Tier Exposure Model

| Exposure Tier | Network Path                                                           | TLS Termination                               | Edge Auth                | Public DNS                                      |
| ------------- | ---------------------------------------------------------------------- | --------------------------------------------- | ------------------------ | ----------------------------------------------- |
| `public`      | `Internet -> Cloudflare -> cloudflared -> traefik -> container`        | Cloudflare Edge + Traefik (`websecure`)       | None                     | `CNAME` to `<tunnel>.cfargotunnel.com`          |
| `zero-trust`  | `Internet -> Cloudflare Access -> cloudflared -> traefik -> container` | Cloudflare Edge + Traefik (`websecure`)       | Cloudflare Access Policy | `CNAME` to `<tunnel>.cfargotunnel.com`          |
| `tailscale`   | `Tailscale Client -> tailscale0 -> traefik -> container`               | Traefik (`tailscale` entrypoint, DNS-01 cert) | Tailscale WireGuard ACLs | Optional split-horizon `A` record (`100.x.y.z`) |
| `internal`    | `Container -> stack_internal_net -> container`                         | None (internal bridge)                        | Docker network isolation | None                                            |

### Dual-Target Atomic Compilation

`hl-ingress` compiles every route defined in `homelab.toml` into two targets simultaneously:

1. **Traefik File Provider (`/srv/homelab/runtime/traefik/dynamic.yml`):**

- Generates routers, services, load-balancer backend URLs, and security headers (`HSTS`, `X-Content-Type-Options`, `X-Frame-Options`).
- Attaches `public` and `zero-trust` routers to the `websecure` entrypoint, and `tailscale` routers strictly to the `tailscale` entrypoint bound to `node.tailscale_ip`.
- Written atomically via `.tmp` rename so Traefik hot-reloads routing tables in milliseconds without container restarts.

2. **Cloudflare Tunnel and DNS Sync:**

- Pushes the complete ingress rule array for `public` and `zero-trust` routes to `PUT /accounts/{account_id}/cfd_tunnel/{tunnel_id}/configurations`.
- Ensures matching proxied `CNAME` records exist in Cloudflare DNS and deletes orphaned DNS records when a route is removed or downgraded to `tailscale` or `internal`.

3. **Drift Reconciliation Loop:**

- Every 60 seconds, `homelab-d` computes a SHA-256 digest of the desired ingress state and compares it against `runtime/traefik/dynamic.yml` and the live Cloudflare Tunnel configuration endpoint, automatically repairing any drift.

---

## 7. Automated Deployments, Lightweight State Persistence, and Backups

### Single-Writer Daemon State (`state.json` + `audit.jsonl`)

Because `homelab-d` is the sole coordinator of background deployments, drift healing, and backups (serving `hl-cli` and `hl-tui` over `/run/homelab-d.sock`), the control plane avoids embedded SQL engines and C dependencies in favor of two human-inspectable files:

- **`/srv/homelab/runtime/state.json`:** Written atomically via `hl_core::atomic_write_str` whenever deployment or scheduler state changes. Stores a capped list (last 10 entries per stack) of `DeploymentRecord` items (image references, digests, timestamps) for rollback alongside the latest drift reconciliation and backup timestamps.
- **`/srv/homelab/runtime/audit.jsonl`:** Opened in append mode (`O_APPEND`) so every drift repair, webhook trigger, and TOTP-verified administrative action is recorded as a newline-delimited JSON event without rewriting prior entries.

### GitHub Webhook and Registry Pipeline

- `homelab-d` exposes a webhook endpoint (`POST /webhooks/github`) routed via `cloudflared` (or polled on a configurable interval if webhooks are disabled).
- Incoming webhook payloads are verified using HMAC-SHA256 (`X-Hub-Signature-256`) against `admin.github_webhook_secret`.
- When a push or package event matches a tracked stack:
- If `build_mode = "ghcr"`, `hl-docker` runs `docker compose pull` and recreates only the updated stack containers.
- If `build_mode = "local"`, `hl-docker` fast-forwards `/srv/homelab/sources/<stack>/`, rebuilds the image locally, and recreates the stack containers.

- Previous container image digests and Compose snapshots are recorded in `runtime/state.json` to support single-command rollback (`hl-cli rollback <stack>`).

### Deterministic Backups (`hl-backup`)

1. Before taking a snapshot, `hl-backup` runs each stack's configured `pre_hook` (such as `pg_dump` or `mysqldump`) into `/srv/homelab/staging/<stack>/`.
2. `restic backup` snapshots `/srv/homelab/data/` and `/srv/homelab/staging/` to the configured S3, B2, SFTP, or local Restic repository using `admin.restic_password`.
3. Staging dumps are purged immediately after snapshot verification, and retention policies (`keep-daily`, `keep-weekly`) prune old snapshots.
4. Automated CI tests execute this full lifecycle inside an ephemeral `TestEnv` `PathLayout`, wipe `data/` and `runtime/`, run `bootstrap_restore`, and assert byte-for-byte file parity and Traefik config hashes.
