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
│   ├── totp.age                        # Encrypted RFC 6238 TOTP secret seed
│   ├── cf_dns_api_token                # Cloudflare DNS token file for Traefik ACME (0600)
│   └── cloudflared/
│       └── credentials.json            # Cloudflare Tunnel credentials (0600)
├── runtime/                            # Ephemeral generated artifacts (rebuilt on apply)
│   ├── transactions/                   # In-progress *.wizard.tmp crash-recovery files
│   ├── traefik/
│   │   ├── traefik.yml                 # Static entrypoints, file provider, and ACME resolver
│   │   └── dynamic.yml                 # Atomic Traefik file-provider routing config
│   ├── cloudflared/
│   │   └── config.yml                  # Tunnel ingress rules
│   ├── stacks/
│   │   └── <stack>/
│   │       ├── compose.yml             # Generated for Dockerfile-only or vendored stacks
│   │       └── compose.override.yml    # Generated overlay for upstream compose repos
│   ├── state.json                      # Atomic JSON deployment history, digests, and timestamps
│   └── state.json.bak                  # Last-good copy used for corruption recovery
├── logs/
│   └── events.jsonl                    # Append-only, size-rotated JSONL audit journal
├── data/                               # Persistent application state (Restic backup target)
│   ├── core-ingress/
│   │   └── letsencrypt/
│   │       └── acme.json               # TLS certificates (chmod 0600)
│   └── <stack>/
│       └── <volume>/
└── staging/                            # Temporary pre-backup SQL dumps (purged post-snapshot)
```

Scoped runtime `.env` files never touch `/srv/homelab`. They are materialized on `tmpfs` at `/run/homelab-d/env/<stack>.env` (directory `0700`, file `0600`). The daemon unlinks the file after the compose run finishes, whether the run succeeded or failed, so the scoped secret does not linger on `tmpfs` after a deploy. When the compose run fails, the primary compose error is reported; a cleanup failure is only surfaced when the compose run itself succeeded.

`PathLayout::ensure_acme_file` pre-creates `data/core-ingress/letsencrypt/acme.json` with mode `0600` before Traefik starts, because Traefik refuses to run when the challenge file is world-readable. A root-owned legacy file is repaired (chowned to `homelab`) when the process runs as root; when it does not, the error names the exact fix command, `sudo chown homelab:homelab <root>/data/core-ingress/letsencrypt/acme.json`. The same repair runs on every `apply`.

---

## 3. Zero-Rewrite Application Integration (`hl-inspect` + `hl-docker`)

Upstream repositories and vendored images are never modified. When onboarding a service via `hl-cli add`, `hl-inspect` analyzes the target source and classifies it into one of three deployment strategies:

### Strategy A: Upstream Repository with `docker-compose.yml`

1. The control plane clones the repository unmodified into `/srv/homelab/sources/<stack>/`.
2. `hl-inspect` discovers the Compose file through `hl_inspect::find_compose_file`, which prefers `docker-compose.yml` over `compose.yml`, and parses it with `.env.example` to extract service names, internal ports, database engines (`DatabaseEngine::from_image` for `postgres`, `mysql`, `mariadb`, and `redis`), declared volumes, and required variable names.
3. `hl-docker` generates `/srv/homelab/runtime/stacks/<stack>/compose.override.yml` and materializes the scoped runtime `.env` on `tmpfs` at `/run/homelab-d/env/<stack>.env` (`0600`).
4. The override file attaches routed services to the external proxy bridge network (`node.proxy_network`, default `proxy-net`), binds declared volumes to `/srv/homelab/data/<stack>/<volume>`, and injects the scoped `.env` file.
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

1. Users pick from built-in presets (`nextcloud`, `jellyfin`, `vaultwarden`, `portainer`, `immich`, `forgejo`, defined in `hl_inspect::presets`) or provide a container image reference.
2. `hl-docker` generates a standalone `compose.yml` and scoped `.env` with pre-configured health checks, restart policies, and `/srv/homelab/data/<stack>/` bind mounts.

Bind sources that live under the data directory are handled by `hl_docker::bind_mounts::ensure_bind_mount_dirs` during `apply`: missing directories are created and, when the process is root, handed to the `homelab` user on a best-effort basis. Existing sources, including file mounts, are never touched, and unprivileged runs defer ownership to the init-perms container. `hl-cli plan` reports the same missing directories read-only via `missing_bind_dirs`.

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
hl-cli add flow (ADD_STACK_STEPS, 7 steps):
  Step 1: Source Selection (Select: Git Repository | Built-in Preset | Custom Image)
  Step 2: Service and Port Selection (MultiSelect / Select; presets resolve from the local catalog, no Git checkout)
  Step 3: Exposure Tier (Select: public | zero-trust | tailscale | internal)
          |-- If public/zero-trust --> Check Admin CF Secrets in vault.age
          |                           |-- Missing --> Run Admin CF Sub-Flow & Verify API
  Step 4: Scoped Secrets (masked input or auto-generate a random value)
  Step 5: Volume Mapping (MultiSelect of declared volumes under data/<stack>/)
  Step 6: Database Backup Hook (Confirm; generates the pre_hook command)
  Step 7: Deployment Options (Git branch for git sources, default main; confirm auto-deploy on webhook pushes)
     v
Atomic Commit (`hl_wizard::commit_session`):
  1. Render the manifest and vault in memory, validate the TOML round-trip,
     and encrypt both with the identity before any write
  2. Write cloudflared/credentials.json (0600) when the init flow provisioned a tunnel
  3. Write vault.age.tmp -> sync -> rename to vault.age
  4. Write totp.age.tmp -> sync -> rename to totp.age (init flow only)
  5. Write homelab.toml.tmp -> sync -> rename to homelab.toml
  6. Delete *.wizard.tmp only after every write succeeds
Then hl-cli offers the apply prompt (default yes): the activation gate writes the
static ingress files, materializes the DNS token, ensures bind-mount directories,
and starts the stacks.

```

The `hl-cli init` flow uses the separate 10-step `INIT_NODE_STEPS` sequence (host prerequisites, master key backup, node identity, root domain, Tailscale IP, Cloudflare credentials, tunnel setup, TOTP enrollment, admin credentials, admin access emails), and `hl-wizard` serializes every step transition to the same `*.wizard.tmp` journal.

Because `hl-wizard` exposes pure state transitions (`WizardEngine::apply(WizardEvent, Option<&VaultData>) -> StepOutcome`), `hl-cli` renders steps with `inquire` while the `homelab-d` web console drives the identical state machine over JSON endpoints. Source inspection and shallow Git checkout are shared through `hl_wizard::source` (`inspected` and `ensure_git_checkout`), so the wizard spawns `git` for source preparation just as it performs its own journal I/O.

---

## 5. Global Secrets, Encryption at Rest, and Portable TOTP Recovery (`hl-secrets`)

### Separation of Admin and Stack Secrets

`vault.age` stores a structured TOML document encrypted at rest using the `age` v1 specification (`age` crate):

```toml
[admin]
CF_API_TOKEN = "..."
CF_ACCOUNT_ID = "..."
CF_ZONE_ID = "..."
CF_TUNNEL_ID = "..."
GITHUB_WEBHOOK_SECRET = "..."
WEB_API_TOKEN = "..."
RESTIC_REPOSITORY = "..."
RESTIC_PASSWORD = "..."

[stacks.my_web_app]
DATABASE_URL = "..."
JWT_SECRET = "..."

```

The admin keys are stored under the exact names the manifest references (for example `ingress.cf_api_token_key = "CF_API_TOKEN"`). Lookups are case-tolerant: `admin_value_case_tolerant` tries the declared key, then its uppercase and lowercase spellings, so a manifest that still points at a legacy lowercase key keeps resolving.

- **Least Privilege Materialization:** When rendering runtime files for `my_web_app`, `hl-secrets` writes only the keys under `[stacks.my_web_app]` into `/run/homelab-d/env/my_web_app.env` (`chmod 0600`) on `tmpfs`. Stacks never receive `[admin]` credentials or another stack's secrets.
- **No External Cryptographic Dependencies:** Encryption and decryption use pure-Rust `age::x25519` identities and `age::scrypt` passphrases. No external `gpg` daemon or C libraries are required.
- **Identity Resolution:** `hl_secrets::identity_path` resolves the master `age` identity, preferring `$CREDENTIALS_DIRECTORY/age-identity` (systemd `LoadCredentialEncrypted` on the daemon) and falling back to `secrets/identity.key`. `homelab-d`, `hl-cli`, and `hl-mcp` all load through `hl_secrets::load_identity`, which wraps the key in `Zeroizing` memory. `hl-cli` writes, seals, and mode-checks the plain `secrets/identity.key` path through `plain_identity_path`, because service activation seals that file into the systemd credential store.
- **Lazy Vault Loading:** A missing `vault.age` never requires an identity load. `hl-cli add`, `session`, `plan`, and `apply` return an empty vault through `load_vault_or_default` before touching the identity.
- **Per-Operation Decryption:** The daemon never caches plaintext secrets. Every HMAC verification, Cloudflare call, `.env` materialization, and backup decryption runs inside `hl_secrets::with_vault`, which loads the identity, decrypts `vault.age`, invokes the closure, and drops the `Zeroizing` buffers immediately.
- **Shared Redaction:** `hl_secrets::redact` owns the unified `Redactor` used by `homelab-d` and `hl-mcp`. It stores registered secrets in `Zeroizing` buffers, replaces them with the `REDACTED` marker, walks JSON values, and exposes opt-in age-pattern and `SENSITIVE` assignment masks.
- **Paired Env Escaping:** `hl-secrets` writes `.env` values through `escape_env_value`, and `hl-backup` reads them through the shared `unescape_env_value` so the round trip stays aligned.

### Standard RFC 6238 TOTP Gate (`totp-rs`)

- During `hl-cli init`, the control plane generates a 20-byte cryptographic seed, encodes it as an `otpauth://` URI and terminal QR code using SHA-1 6-digit TOTP (`totp-rs`), and stores the seed in `/srv/homelab/secrets/totp.age`.
- Any standard authenticator app (Bitwarden, Aegis, Ente Auth, 1Password, Apple Passwords) is supported.
- Verification uses `TotpGuard`, which rejects a reused code within the active window, locks out after repeated failures, and persists the failure and replay state so a restart cannot reset a lockout. The daemon, `hl-cli`, and `hl-mcp` load the shared guard state at `runtime/totp_guard.toml` through `TotpGuard::load`. Enrollment labels resolve through `hl_secrets::canonical_totp_issuer`, which uses the trimmed manifest node name when present and falls back to the single `TOTP_ISSUER` constant in `hl-secrets`; `TOTP_ACCOUNT` supplies the account label.
- These actions require a valid 6-digit TOTP code:
- Changing an admin-scope secret with `hl-cli secret set` or `hl-cli secret rotate`. Stack-scope edits stay ungated.
- Exporting or importing a portable recovery bundle
- Triggering remote stack rollbacks, restores, or vault unlocks via the web API or MCP

### Portable Recovery Bundle

Running `hl-cli export-bundle` collects the complete `config/` and `secrets/` trees (the manifest, every preset, `identity.key`, `vault.age`, `totp.age`, the Cloudflare DNS token file, and `cloudflared/credentials.json`) while skipping `*.tmp` scratch files, and encrypts them into a single passphrase-protected `HLRECOV2` `.age` archive. A valid TOTP code is required before any file is collected. The bundle never touches `runtime/`, `data/`, or `staging/`; application data lives in the external Restic repository.

There are two import paths:

- `hl-cli restore-bundle` imports only `config/` and `secrets/` into a target root and verifies the restored file modes. It does not start services, contact Docker, or run Restic, which makes it the drill step for a config-only restore.
- `hl-cli bootstrap` performs the full node restore on a fresh host.

On a clean Linux installation with Docker Engine and the `hl-cli` binary in place:

1. Run `hl-cli bootstrap --bundle <FILE>` (optionally `--snapshot <ID>`).
2. Enter the bundle passphrase, a current 6-digit TOTP code, and the age identity secret key from the offline backup. The bundle carries `identity.key`, but decrypting `totp.age` needs the identity up front, so the key is supplied interactively rather than via the command line.
3. `hl-cli` initializes the directory tree, imports the bundle, and saves the identity.
4. `hl-ingress` rewrites the static Traefik, dynamic Traefik, and cloudflared files, and the Cloudflare DNS token is materialized.
5. `hl-backup` runs `restic restore <latest or --snapshot ID> --target <root>`, rematerializes the scoped `tmpfs` `.env` files, and boots stacks in dependency order.
6. The activation gate then seals the age credential with `systemd-creds`, installs the `homelab-d` unit, and enables the daemon and core ingress stack when the command runs as root. Otherwise it prints the exact `sudo` commands to run in a second terminal.

---

## 6. Zero-Port-Forwarding Ingress and Drift Reconciliation (`hl-ingress`)

### Four-Tier Exposure Model

| Exposure Tier | Network Path                                                           | TLS Termination                               | Edge Auth                | Public DNS                                      |
| ------------- | ---------------------------------------------------------------------- | --------------------------------------------- | ------------------------ | ----------------------------------------------- |
| `public`      | `Internet -> Cloudflare -> cloudflared -> traefik -> container`        | Cloudflare Edge + Traefik (`websecure`)       | None                     | `CNAME` to `<tunnel>.cfargotunnel.com`          |
| `zero-trust`  | `Internet -> Cloudflare Access -> cloudflared -> traefik -> container` | Cloudflare Edge + Traefik (`websecure`)       | Cloudflare Access Policy | `CNAME` to `<tunnel>.cfargotunnel.com`          |
| `tailscale`   | `Tailscale Client -> tailscale0 -> traefik -> container`               | Traefik (`tailscale` entrypoint, DNS-01 cert) | Tailscale WireGuard ACLs | Optional split-horizon `A` record (`100.x.y.z`) |
| `internal`    | `Container -> stack_internal_net -> container`                         | None (internal bridge)                        | Docker network isolation | None                                            |

Route inspection through `hl-mcp` derives `traefik_entrypoint` from `hl_ingress::entrypoint_for`. Internal routes report an empty entrypoint because the Traefik static configuration defines only the `websecure` and `tailscale` entrypoints. The admin hostname used by Traefik, Cloudflare, and the `hl-cli` summary output resolves through `IngressConfig::admin_hostname`.

### Multi-Target Atomic Compilation

`hl-ingress` compiles the manifest into four on-disk or remote targets:

1. **Traefik Static Configuration (`/srv/homelab/runtime/traefik/traefik.yml`):**

- Declares the `websecure` entrypoint on `:443`, the `tailscale` entrypoint on `:8443`, the file provider watching `/etc/traefik`, and the Cloudflare DNS-01 ACME resolver.
- Rendered first and written only when the bytes change, so a stable manifest does not rewrite or fsync the file.

2. **Traefik File Provider (`/srv/homelab/runtime/traefik/dynamic.yml`):**

- Generates routers, services, load-balancer backend URLs, and security headers (`HSTS`, `X-Content-Type-Options`, `X-Frame-Options`).
- Attaches `public` and `zero-trust` routers to the `websecure` entrypoint, and `tailscale` routers strictly to the `tailscale` entrypoint. The admin hostname routers (`admin-console-router` and `admin-webhooks-router`) also attach only to `websecure`; `tailscale` port `443` (`:8443` inside the container) is reserved strictly for `exposure = "tailscale"` stacks. Operators use the daemon mesh console at `http://<tailscale-ip>:8443` as the administrative fallback.
- Written atomically via `.tmp` rename so Traefik hot-reloads routing tables in milliseconds without container restarts.

3. **Cloudflared Tunnel Config (`/srv/homelab/runtime/cloudflared/config.yml`):**

- Renders the tunnel ID, credential path, and per-hostname ingress rules. `hl_ingress::tunnel_id` resolves the ID from the manifest `cf_tunnel_id_key`, then the uppercase spelling, then the legacy lowercase `cf_tunnel_id` fallback. `hl_ingress::finalize_core_ingress` runs the shared static Traefik, dynamic Traefik, and DNS token write sequence for init, apply, and bootstrap. Like the static Traefik file, the cloudflared config is rewritten only when its content differs.

4. **Cloudflare Tunnel and DNS Sync:**

- Pushes the complete ingress rule array for `public` and `zero-trust` routes to `PUT /accounts/{account_id}/cfd_tunnel/{tunnel_id}/configurations`.
- Ensures matching proxied `CNAME` records exist in Cloudflare DNS and deletes only owned tunnel records when a route is removed or downgraded to `tailscale` or `internal`.

### Drift Reconciliation Loop

- Every `ingress.reconcile_interval_secs` (default 60 seconds), `homelab-d` recomputes the desired ingress state, repairs `runtime/traefik/dynamic.yml`, and checks the live Cloudflare Tunnel configuration before writing.
- The static Traefik and cloudflared files are content-conditional, so an idle, unchanged manifest produces no writes and no fsyncs.

---

## 7. Automated Deployments, Lightweight State Persistence, and Backups

### Single-Writer Daemon State (`state.json` + `logs/events.jsonl`)

Because `homelab-d` is the sole coordinator of background deployments, drift healing, and backups (serving `hl-cli`, `hl-tui`, and `hl-mcp` over `/run/homelab-d/homelab-d.sock`), the control plane avoids embedded SQL engines and C dependencies in favor of two human-inspectable files:

- **`/srv/homelab/runtime/state.json`:** Written atomically via `hl_core::atomic_write_str` whenever deployment or scheduler state changes, with a `state.json.bak` copy for corruption recovery. Stores a capped list (last 10 entries per stack) of `DeploymentRecord` items (image references, digests, timestamps) for rollback alongside the latest drift reconciliation and backup timestamps.
- **`/srv/homelab/logs/events.jsonl`:** Opened in append mode so every drift repair, webhook delivery, deploy, rollback, backup, integrity check, restore, and TOTP-verified administrative action is recorded as a newline-delimited JSON event. Each append calls `sync_data` before returning. The file rotates at 50 MiB and keeps one archive.

### Daemon Runtime and Concurrency Model

- `homelab-d` starts four long-lived tasks under a Tokio multithread runtime capped at two worker threads (`#[tokio::main(worker_threads = 2)]`): the scheduler, the IPC acceptor, the webhook acceptor, and the web console acceptor. Idle thread and scheduler state no longer scale with host CPU count.
- `DaemonContext` holds the manifest behind `RwLock<Arc<Manifest>>`. `manifest_snapshot` increments a refcount instead of deep-cloning every stack and route.
- `refresh_manifest` stats `homelab.toml` and compares its `(modified, len)` stamp with the last successful parse, so a steady-state tick does not reread or reparse the TOML.
- The scheduled update pass takes one `DaemonState` snapshot per tick instead of one clone per configured stack.
- The log SSE stream stats each log file and reads only when it grew, so an idle connected console does not reread the whole file every second.
- Scheduler cadences come from `ingress.reconcile_interval_secs` (default 60 seconds), the manifest backup cron, a weekly Restic integrity check, and a 60 second update tick. All timers use `MissedTickBehavior::Delay`.
- The systemd unit runs as the dedicated `homelab` user with `SupplementaryGroups=docker`, encrypted age credential injection, and hardening (`ProtectSystem=strict`, `NoNewPrivileges`, empty `CapabilityBoundingSet`, `PrivateDevices`, `ProtectKernelTunables`, `ProtectControlGroups`, `RestrictSUIDSGID`, `RemoveIPC`, `TasksMax=256`, `MALLOC_ARENA_MAX=2`).

### Operator Console and Webhook Listeners

`homelab-d` exposes three guarded TCP listeners plus the Unix IPC socket. Every bind address passes `parse_guarded_bind`, which parses the value as a `SocketAddr` and accepts only loopback, Tailscale CGNAT (`100.64.0.0/10`), or Docker bridge (`172.16.0.0/12`) addresses unless `HOMELAB_ALLOW_NON_PRIVATE_BIND` is set to `1` or `true` (the check is case-insensitive). Every other address, including all wildcard spellings such as `0.0.0.0`, `::`, `[::]`, and `[0:0:0:0:0:0:0:0]`, is rejected. The override removes the range check, so any parseable address, wildcard included, is accepted.

- **Tailscale console** (`HOMELAB_WEB_ADDR`, default `<tailscale_ip>:8443`, or `127.0.0.1:8443` when the manifest has no Tailscale IP): the full operator console over the mesh. When the bind address is not loopback, the daemon additionally binds `127.0.0.1:8443` serving only the unauthenticated `/healthz` readiness probe, so activation and systemd can probe locally while every other path on that listener answers `403`.
- **Internal console** (`HOMELAB_WEB_INTERNAL_ADDR`, default `172.17.0.1:8443`, pinned by the shipped unit): serves the full console router so the Traefik container can proxy `https://control.<domain>` through the Cloudflare Tunnel. `/healthz` stays loopback-only (the handler rejects non-loopback peers, which is what `hl-cli doctor`'s internal-console guard asserts with an expected `403`), and every `/api/*` route sits behind the `authorize` guard, which accepts either the constant-time bearer `WEB_API_TOKEN` or a server-side session cookie issued by `POST /api/auth/login` (`HttpOnly; SameSite=Strict; Path=/`, plus `Secure` on HTTPS requests). The login and logout routes run outside the guard they satisfy, and cookie-only requests get a CSRF origin verdict in `authorize` and in both handlers. Unverified `Cf-Access-*` headers are never trusted, so Cloudflare Access alone cannot unlock a mutating endpoint.
- **Webhook receiver** (`HOMELAB_D_WEBHOOK_ADDR`, code default `127.0.0.1:8787`; the unit file sets `172.17.0.1:8787` so Traefik and cloudflared can reach it over the docker0 bridge): the `/webhooks/{github,forgejo,registry,generic}` endpoints.

At the Cloudflare edge, `control.<domain>` is an Access allow app built from `ingress.access_emails` (fail-closed when the list is empty), while `<admin_host>/webhooks` uses a bypass policy; the HMAC signature check still authenticates every webhook request.

### GitHub Webhook and Registry Pipeline

- `homelab-d` exposes provider-specific webhook endpoints (`POST /webhooks/{github,forgejo,registry,generic}`) routed via `cloudflared`, or polls registries on a configured interval when webhooks are disabled.
- Incoming webhook payloads are authenticated before deserialization using HMAC-SHA256 (`X-Hub-Signature-256`) against the provider secret, and delivery IDs are deduplicated through a bounded replay cache.
- When a push or package event matches a tracked stack:
- If `build_mode = "ghcr"`, `hl-docker` runs `docker compose pull` and recreates only the updated stack containers.
- If `build_mode = "local"`, `hl-docker` fast-forwards `/srv/homelab/sources/<stack>/`, rebuilds the image locally, and recreates the stack containers.

- Previous container image digests and Compose snapshots are recorded in `runtime/state.json`. The daemon uses the image digests for health-gated rollback. `hl-cli rollback <stack>` restores the previous generated Compose file. It does not read the image digest from `state.json`.

### Deterministic Backups (`hl-backup`)

1. Before taking a snapshot, `hl-backup` runs each stack's configured `pre_hook` (such as `pg_dump` or `mysqldump`) into `/srv/homelab/staging/<stack>/`.
2. `restic backup` snapshots `/srv/homelab/data/` and `/srv/homelab/staging/` to the repository named by the manifest's `backup.repository_key` and `backup.password_key` (typically `RESTIC_REPOSITORY` and `RESTIC_PASSWORD`), which `hl-cli backup` resolves from `vault.age` through the case-tolerant admin lookup. `validate_restic_repository` accepts `local`, `s3`, `b2`, `rest`, `sftp`, `rclone`, `gs`, and `azure` repositories and rejects relative paths, `~/` prefixes, and any target under `/srv/homelab/data` or `/srv/homelab/staging`.
3. Staging dumps are purged immediately after snapshot verification, and retention policies (`keep-daily`, `keep-weekly`) prune old snapshots.
4. During `bootstrap_restore`, `hl-backup` boots stacks in dependency order, placing database stacks (detected through `hl_inspect::DatabaseEngine::from_image`) before application stacks, and discovers upstream Compose files through `hl_inspect::find_compose_file`.
5. Automated CI tests execute this full lifecycle inside an ephemeral `TestEnv` `PathLayout`, wipe `data/` and `runtime/`, run `bootstrap_restore`, and assert byte-for-byte file parity and Traefik config hashes.

---

## 8. Workspace Crate Map and Documentation

### Crates

| Crate           | Kind       | Responsibility                                                                                                                                                                                                                                                         |
| :-------------- | :--------- | :--------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `hl-core`       | Library    | `homelab.toml` schema and `load_manifest`, `PathLayout`, shared validation (`is_valid_env_key`, `validate_cron`, `validate_restic_repository`, `validate_stack_name`) and guarded Git revision checks, atomic file I/O, shared constants, and event journal constants. |
| `hl-inspect`    | Library    | Static parser for upstream `docker-compose.yml` and `compose.yml` discovery, `Dockerfile`, and `.env.example`, `${VAR}` scanning, built-in presets, and `DatabaseEngine::from_image` (`hl-inspect`).                                                                    |
| `hl-wizard`     | Library    | Serializable `init` and `add` state machine with `.wizard.tmp` crash recovery, atomic commit, and shared source inspection and Git checkout (`hl-inspect`, spawns `git`).                                                                                              |
| `hl-secrets`    | Library    | Pure-Rust `age` vault, `TotpSeed` and replay/lockout `TotpGuard`, recovery bundles, unified redaction, and `tmpfs` `.env` writer (`regex`, `serde_json`).                                                                                                              |
| `hl-docker`     | Library    | Docker Engine (`bollard`) lifecycle, Compose override and standalone rendering with shared `ComposeInvocation::args_prefix`, image digests, and health checks.                                                                                                         |
| `hl-ingress`    | Library    | Static and dynamic Traefik YAML, cloudflared config, core ingress finalize, and Cloudflare Tunnel, DNS, and Access reconciliation (`hl-secrets`).                                                                                                                      |
| `hl-backup`     | Library    | Pre-backup database hooks, Restic runner, weekly integrity check, and deterministic restore engine (`hl-inspect` engine detection and Compose discovery).                                                                                                              |
| `hl-ipc`        | Library    | Shared IPC wire contract, durable daemon state, audit journal, wall clock, and control client used by `homelab-d`, `hl-cli`, `hl-tui`, and `hl-mcp`.                                                                                                                   |
| `hl-web`        | Library    | Zero-build embedded HTML, CSS, and JS console assets with per-response CSP nonces.                                                                                                                                                                                     |
| `homelab-d`     | Binary     | Axum web console, multi-provider webhook receiver, Unix socket IPC, scheduler, drift reconciler, and backup/update coordinator.                                                                                                                                        |
| `hl-cli`        | Binary     | Multiple-choice CLI wizard (`init`, `add`), `plan`/`apply`/`status`/`rollback`, secret management, and recovery tooling.                                                                                                                                               |
| `hl-tui`        | Binary     | Ratatui terminal dashboard for health, routes, and container metrics.                                                                                                                                                                                                  |
| `hl-log`        | Binary     | Cross-stack structured log tailer with severity, container, time, and regex filters.                                                                                                                                                                                   |
| `hl-mcp`        | Binary     | Model Context Protocol JSON-RPC server over `stdin`/`stdout` backed by the daemon IPC executor, with shared redaction, persisted TOTP guard state, and `hl_ingress::entrypoint_for` route metadata.                                                                    |
| `xtask`         | Binary     | Workspace automation: `arch` linter, formatter, and `ci` gate.                                                                                                                                                                                                         |
| `homelab-tests` | Test crate | Centralized integration and behavior suite under `tests/tests/` using `TestEnv` fixtures.                                                                                                                                                                              |

### Documentation

| Document                             | Purpose                                                                      |
| :----------------------------------- | :--------------------------------------------------------------------------- |
| `AGENTS.md`                          | Engineering rules, workspace layout, and verification gates.                 |
| `ARCHITECTURE.md`                    | This technical design document.                                              |
| `README.md`                          | Project overview, crate map, installation, CLI reference, and interfaces.    |
| `docs/STARTUP.md`                    | Step-by-step server provisioning and onboarding guide.                       |
| `docs/OPERATIONS.md`                 | Upgrade, rollback, uninstall, recovery, and runtime reference.               |
| `docs/SETUP_GAPS.md`                 | Implemented turnkey initialization specification and verification reference. |
| `docs/AUDIT.md`                      | Read-only structural audit and plan traceability snapshot.                   |
| `docs/SECURITY_AUDIT.md`             | Security audit, trust model, findings, and remediation ledger.               |
| `docs/DEPLOYMENT_READINESS_AUDIT.md` | Deployment readiness audit with dated resolution notes.                      |
| `docs/IDLE_FOOTPRINT_AUDIT.md`       | Idle CPU, timer, allocation, and memory footprint audit.                     |
| `docs/EXTRACTION_LEAVES.md`          | Extraction and cleanup notes for removed upstream scaffolding.               |
| `docs/VERIFY_LIVE.md`                | Live-host verification model, check matrix, and remediation steps.           |
