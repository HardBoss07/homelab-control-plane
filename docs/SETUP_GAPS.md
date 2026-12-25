# SETUP_GAPS.md - Turnkey Initialization and Provisioning Specification

Status: All gaps `GAP-01` through `GAP-10` are implemented and covered by the centralized test suite. This document is retained as the implemented initialization workflow and verification reference.

This document specifies the gap analysis between the target turnkey initialization workflow and the codebase across `hl-core`, `hl-secrets`, `hl-ingress`, `hl-wizard`, `hl-cli`, `hl-log`, `hl-web`, `homelab-d`, and `deploy/`.

Every section is written as an implementation specification so an engineering agent can implement and verify the changes without guessing module layouts, types, or CLI prompts.

## Deployment readiness cross-reference

The initialization gaps in this document are complete. The related deployment readiness findings in `docs/DEPLOYMENT_READINESS_AUDIT.md` now have the following status:

| Finding                      | Status                    | Evidence                                                                                                                                                                                                        |
| :--------------------------- | :------------------------ | :-------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| C-01 (webhook reachability)  | Resolved                  | The unit binds `172.17.0.1:8787`, and the ingress compose file pins `host.docker.internal` to the same address. Verified with `cargo test --test ingress_workflow`.                                             |
| C-02 (web `init` commit)     | Resolved by a clear guard | A web `init` session without `identity.key` returns `400` with instructions to run `sudo hl-cli init`. The browser flow still cannot create the identity. Verified with `cargo test --test web_console wizard`. |
| H-02 (admin secret TOTP)     | Resolved                  | `hl-cli secret set` and `hl-cli secret rotate` verify a current code with `TotpGuard` for the admin scope. Stack-scope edits stay ungated. Verified with `cargo test --test cli_workflow secrets`.              |
| H-03 (console bind guard)    | Resolved                  | `parse_guarded_bind` accepts only loopback, `100.64.0.0/10`, and `172.16.0.0/12` unless `HOMELAB_ALLOW_NON_PRIVATE_BIND=1` is set. Verified with `cargo test --test daemon_workflow net`.                       |
| H-04 (ingress image digests) | Resolved                  | Both core ingress images are pinned to `@sha256` digests, and a test rejects an unpinned `image:` line. Verified with `cargo test --test ingress_workflow`.                                                     |

---

## 1. Engineering Constraints for Implementation

All changes implementing these gaps must pass `cargo xtask ci` and follow `AGENTS.md`:

1. **File Size Limit:** Every `.rs` file under `crates/` and `xtask/` must remain at or below 250 lines. Split new logic into submodules (`foo.rs` + `foo/bar.rs`).
2. **No `mod.rs`:** Use Rust 2018 module paths only. Never create `mod.rs`.
3. **Centralized Tests Only:** Place all unit-behavior and integration tests in `tests/tests/`. Never add `#[cfg(test)]` inside `crates/`.
4. **Error Handling:** Use `thiserror` enums in library crates (`hl-*`) and `anyhow::Result` in binaries (`hl-cli`, `homelab-d`, `hl-log`). Never use `.unwrap()`, `.expect()`, or `panic!()` in non-test code.
5. **Secret Hygiene:** Wrap all secret strings and byte buffers in `zeroize::Zeroizing<T>`. Never serialize raw secrets into `*.wizard.tmp` journal files (`#[serde(skip)]` on secret fields in `hl-wizard`). Enforce `0700` on secret directories and `0600` on secret files.
6. **Documentation and Output Style:** Do not use emojis, em dashes, or en dashes in comments, CLI prompts, or documentation.

---

## 2. `InitNodeFlow` State Machine (`hl-wizard` + `hl-cli` + `hl-web`)

The shipped `INIT_NODE_STEPS` array in `crates/hl-wizard/src/steps.rs` is a 10-step deterministic state machine shared across `hl-cli` and `hl-web`:

```text
Step 1: HostPrerequisites    -> Detect sudo vs unprivileged; verify/install Docker, Compose v2,
                                `homelab` user/group, `/srv/homelab` ownership, and `proxy-net`
Step 2: MasterKeyBackup      -> Generate/load `age` x25519 key; display text + half-block terminal QR code;
                                require explicit password-manager backup confirmation
Step 3: NodeIdentity         -> Validate `node.name` (`[a-zA-Z0-9_-]+`)
Step 4: RootDomain           -> Validate `node.domain` (dotted FQDN)
Step 5: TailscaleIp          -> Validate `node.tailscale_ip` inside `100.64.0.0/10`
Step 6: CloudflareSetup      -> Guided instructions + URLs for `CF_API_TOKEN`, `CF_ACCOUNT_ID`,
                                `CF_ZONE_ID`; live `CloudflareClient::verify_zone()` gate
Step 7: TunnelSetup          -> Multiple-choice tunnel provisioning:
                                  [1] Create new tunnel via API (Recommended)
                                  [2] Reuse existing tunnel from account API
                                  [3] Bring your own manually created tunnel (ID + credentials path)
Step 8: TotpEnrollment       -> Generate 20-byte RFC 6238 seed; display `otpauth://` URI + half-block terminal QR;
                                require backup confirmation AND live 6-digit code verification
Step 9: AdminCredentials     -> Auto-generate `WEB_API_TOKEN` (32-byte hex) + confirm saved;
                                optional Restic repository + password; optional webhook secrets
Step 10: AccessEmails        -> Enter the operator email addresses allowed to reach the admin
                                console at `control.<domain>` (comma-separated); each address is
                                validated and rejected with a reason when invalid; a blank list
                                warns that it fails closed and asks for explicit confirmation
  |
  v
Atomic Commit (`WizardEngine::commit`):
  - Encrypt `vault.age` (`0600`) and `totp.age` (`0600`)
  - Write `homelab.toml`, `traefik.yml`, `dynamic.yml`, `cloudflared/config.yml`
  - Materialize `secrets/cf_dns_api_token` (`0600`) and `secrets/cloudflared/credentials.json` (`0600`)
  - Delete `init-*.wizard.tmp`
  |
  v
Post-Commit CLI Gate (`hl-cli` only): ServiceActivation
  - Seal `identity.key` with `systemd-creds encrypt`
  - Install and start `homelab-d.service`
  - Pull and start `deploy/core-ingress/compose.yml` (`traefik` + `cloudflared`)
  - Poll systemd unit status + container health until active
```

---

## 3. Summary Matrix of Gaps

| Status | ID       | Severity | Affected Crates / Files                          | Gap Summary                                                                                                          |
| :----: | :------- | :------- | :----------------------------------------------- | :------------------------------------------------------------------------------------------------------------------- |
|  [x]   | `GAP-01` | Critical | `deploy/core-ingress/compose.yml`, `hl-ingress`  | Traefik bridge networking breaks `127.0.0.1:8787` webhooks, `<tailscale_ip>:443` binding, and read-only `acme.json`  |
|  [x]   | `GAP-02` | Critical | `hl-core`, `hl-secrets`, `hl-cli`, `hl-ingress`  | `init` and `apply` do not generate `traefik.yml`, `cloudflared/config.yml`, or `secrets/cf_dns_api_token`            |
|  [x]   | `GAP-03` | Critical | `hl-wizard`, `hl-cli`                            | `init` lacks privilege detection, Docker/user/network prerequisite checks, and two-terminal unprivileged guidance    |
|  [x]   | `GAP-04` | Critical | `hl-secrets`, `hl-wizard`, `hl-cli`              | `init` does not render a QR code for `identity.key` (`AGE-SECRET-KEY-1...`) or require backup confirmation           |
|  [x]   | `GAP-05` | High     | `hl-wizard`, `hl-cli`, `homelab-d`, `hl-web`     | `TotpEnrollment` does not require verifying a live 6-digit TOTP code before advancing                                |
|  [x]   | `GAP-06` | High     | `hl-ingress`, `hl-wizard`, `hl-cli`, `homelab-d` | `init` omits guided Cloudflare credential entry, live zone check, and 3-mode tunnel creation/import                  |
|  [x]   | `GAP-07` | High     | `hl-wizard`, `hl-cli`                            | `init` does not generate `WEB_API_TOKEN` or automate/verify `systemd-creds`, `homelab-d`, and `core-ingress` startup |
|  [x]   | `GAP-08` | High     | `homelab-d`, `example.homelab.toml`              | `cloudflare_runtime` performs a case-sensitive lookup for `CF_*` vault keys                                          |
|  [x]   | `GAP-09` | Medium   | `hl-log`, `hl-cli`                               | `hl-log` passes a stale persistent `.env` path, and `hl-cli init` skips `.wizard.tmp` session recovery               |
|  [x]   | `GAP-10` | Medium   | `hl-secrets`, `hl-cli`                           | `hl-cli bootstrap` does not archive/restore `cloudflared/credentials.json` or re-render core ingress files           |

---

## 4. Detailed Gap Specifications

### GAP-01: Core Ingress Networking, Webhook Reachability, and Writable ACME Storage

- **Severity:** Critical
- **Target Files:**
  - `deploy/core-ingress/compose.yml`
  - `crates/hl-ingress/src/traefik.rs`
  - `crates/hl-ingress/src/static_config.rs`

#### Original Defect (resolved)

1. `crates/hl-ingress/src/traefik.rs` sets `ADMIN_WEBHOOK_BACKEND = "http://127.0.0.1:8787"`. In `deploy/core-ingress/compose.yml`, the `traefik` container uses bridge networking (`proxy-net`) without host networking, so `127.0.0.1:8787` connects to Traefik's own container loopback instead of the host where `homelab-d` listens (`HOMELAB_D_WEBHOOK_ADDR=127.0.0.1:8787`).
2. `crates/hl-ingress/src/static_config.rs` binds the `tailscale` entrypoint to `<node.tailscale_ip>:443`, while `deploy/core-ingress/compose.yml` publishes zero host ports. Tailscale clients cannot reach `tailscale`-tier routes on port `443`.
3. `static_config.rs` sets `certificatesResolvers.cloudflare.acme.storage: /etc/traefik/acme.json`, while `deploy/core-ingress/compose.yml` mounts `/srv/homelab/runtime/traefik:/etc/traefik:ro` read-only. Traefik cannot write TLS certificates to `/etc/traefik/acme.json`.

#### Implementation Steps

- [x] Update `crates/hl-ingress/src/static_config.rs`:
  - Set `certificatesResolvers.cloudflare.acme.storage` to `/letsencrypt/acme.json`.
  - Bind the `tailscale` entrypoint inside Traefik to `:8443` (or keep `:443` if using host port mapping `<tailscale_ip>:443:8443` so it never collides with `websecure` `:443` inside the container).
- [x] Update `deploy/core-ingress/compose.yml`:
  - Add an `extra_hosts` entry mapping `host.docker.internal` to the Docker bridge gateway on the `traefik` service. This mapping is host-dependent: use the `host-gateway` special value, or pin the per-host Docker bridge IP when `docker0` differs, as the shipped `deploy/core-ingress/compose.yml` does with an override comment. Row C-01 above records the shipped pin as deliberate.
  - Publish `<tailscale_ip>:443:8443` (or bind `homelab-d` webhook listener to the `proxy-net` bridge gateway IP and set `ADMIN_WEBHOOK_BACKEND` to `http://host.docker.internal:8787`).
  - Mount `/srv/homelab/data/core-ingress/letsencrypt:/letsencrypt:rw` on the `traefik` service.
- [x] Update `ADMIN_WEBHOOK_BACKEND` in `crates/hl-ingress/src/traefik.rs` to `"http://host.docker.internal:8787"` (or make it configurable via `IngressConfig` with `http://host.docker.internal:8787` as default).

#### Tests to Add

- `tests/tests/ingress_workflow/compile.rs`: Assert `render_static_yaml` outputs `/letsencrypt/acme.json` and distinct internal ports for `websecure` (`:443`) and `tailscale` (`:8443`), and assert `render_dynamic_yaml` routes `/webhooks` to `http://host.docker.internal:8787`.

---

### GAP-02: Missing Core Ingress Configs and `cf_dns_api_token` Materialization

- **Severity:** Critical
- **Target Files:**
  - `crates/hl-core/src/layout.rs`
  - `crates/hl-secrets/src/env_writer.rs` (or new `crates/hl-secrets/src/ingress_files.rs`)
  - `crates/hl-cli/src/commands/init.rs`
  - `crates/hl-cli/src/commands/apply.rs`

#### Original Defect (resolved)

1. `PathLayout::ensure_base_dirs()` creates `runtime/traefik/` and `secrets/`, but does not create `runtime/cloudflared/`, `secrets/cloudflared/`, or `data/core-ingress/letsencrypt/`.
2. `hl-cli init` and `hl-cli apply` (`render_runtime`) never invoke `hl_ingress::write_core_ingress`, leaving `runtime/traefik/traefik.yml` and `runtime/cloudflared/config.yml` missing until `homelab-d` runs its background tick.
3. Neither `hl-cli init` nor `hl-cli apply` writes `/srv/homelab/secrets/cf_dns_api_token` (`chmod 0600`) from `CF_API_TOKEN` in `vault.age`, which `deploy/core-ingress/compose.yml` mounts into Traefik.

#### Implementation Steps

- [x] In `crates/hl-core/src/layout.rs`:
  - Add helper methods `cloudflared_secrets_dir(&self) -> PathBuf` (`self.secrets_dir().join("cloudflared")`), `cf_dns_token_path(&self) -> PathBuf` (`self.secrets_dir().join("cf_dns_api_token")`), `cloudflared_credentials_path(&self) -> PathBuf` (`self.cloudflared_secrets_dir().join("credentials.json")`), and `acme_dir(&self) -> PathBuf` (`self.stack_data_dir("core-ingress").join("letsencrypt")`).
  - Create these directories in `ensure_base_dirs()` and enforce `0700` on `cloudflared_secrets_dir()`.
- [x] Add `materialize_cf_dns_token(layout: &PathLayout, vault: &VaultData) -> SecretsResult<bool>` in `hl-secrets`:
  - Look up `CF_API_TOKEN` (or `cf_api_token`) in `vault.admin`.
  - If present and non-empty, write it atomically via `atomic_write_secret(&layout.cf_dns_token_path(), token.as_bytes())` (`0600`) and return `Ok(true)`.
- [x] In `crates/hl-cli/src/commands/apply.rs` (`render_runtime`) and `crates/hl-cli/src/commands/init.rs`:
  - Read `CF_TUNNEL_ID` from `vault` and call `hl_ingress::write_core_ingress(layout, &manifest, tunnel_id.as_deref())?`.
  - Call `hl_secrets::materialize_cf_dns_token(layout, &vault)?`.

#### Tests to Add

- `tests/tests/cli_workflow/flows.rs`: Verify `render_runtime` creates `runtime/traefik/traefik.yml`, `runtime/traefik/dynamic.yml`, `runtime/cloudflared/config.yml`, and `secrets/cf_dns_api_token` (`0600` on Unix).

---

### GAP-03: Privilege-Aware Host Prerequisites Gate (`sudo` vs. Two-Terminal Unprivileged Mode)

- **Severity:** Critical
- **Target Files:**
  - `crates/hl-wizard/src/steps.rs`
  - `crates/hl-wizard/src/events.rs`
  - `crates/hl-wizard/src/flows/init.rs`
  - `crates/hl-cli/src/commands/init.rs`
  - `crates/hl-cli/src/wizard/init.rs`
  - `crates/hl-cli/src/host_checks.rs` (new submodule)

#### Original Defect (resolved)

`hl-cli init` assumes `docker`, `docker compose`, the `homelab` user/group, `/srv/homelab` ownership, and `proxy-net` are already configured manually before running the CLI. It neither checks their presence nor guides the operator through creating them.

#### Implementation Steps

- [x] **Privilege Detection (`crates/hl-cli/src/host_checks.rs`):**
  - Implement `is_root() -> bool` (`libc::geteuid() == 0` on Unix, or `id -u` check without adding unsafe code).
  - When `!is_root()`, print a clear startup notice before step 1:
    `Notice: Running without sudo. Automated system setup is disabled; you will be shown exact commands to run in a second terminal and verified at each step. Running 'sudo hl-cli init' is recommended on a fresh server.`
- [x] **System Probe Struct (`HostStatus`):**
  - Check and report:
    - `docker_version: Option<String>` (via `docker --version`, verifying Docker Engine >= 24.0)
    - `compose_version: Option<String>` (via `docker compose version`, verifying Compose v2)
    - `homelab_user_exists: bool` (via `id -u homelab`)
    - `homelab_in_docker_group: bool` (via `id -nG homelab`)
    - `root_owned_by_homelab: bool` (stat `/srv/homelab` UID/GID matches `homelab`)
    - `proxy_net_exists: bool` (via `docker network inspect proxy-net`)
    - `tailscale_detected_ip: Option<String>` (via `tailscale ip -4`, pre-filling Step 5 default if valid `100.64.0.0/10`)
- [x] **Interactive Gate Behavior in `crates/hl-cli/src/wizard/init.rs`:**
  - **If `is_root()` is true:**
    - Display a summary table of missing prerequisites and ask `Confirm("Automatically install/update missing prerequisites and configure the homelab user?")`.
    - If confirmed, run:
      - Install or upgrade Docker Engine + `docker-compose-plugin` if missing or outdated (`curl -fsSL https://get.docker.com | sh` or `apt-get install -y docker-ce docker-ce-cli containerd.io docker-compose-plugin`).
      - `useradd --system --home-dir /srv/homelab --shell /usr/sbin/nologin homelab` (if missing) and `usermod -aG docker homelab`.
      - `mkdir -p /srv/homelab && chown -R homelab:homelab /srv/homelab`.
      - `docker network create proxy-net` (if missing).
    - Re-run `HostStatus::probe()` and emit `WizardEvent::HostPrerequisitesVerified`.
  - **If `is_root()` is false (or operator declines auto-install):**
    - Loop until `status.all_ready()` is true:
      - Print each failing check with `[MISSING]` and the exact copy-pasteable `sudo` command to run in a second terminal window.
      - Present a `Select` menu: `["Re-check prerequisites now", "Abort setup"]`.
      - Only advance once `status.all_ready()` returns `true` and the user confirms.
- [x] **Permissions on Commit when Run via `sudo`:**
  - When `hl-cli init` runs as `root`, ensure `chown -R homelab:homelab /srv/homelab` is executed after `engine.commit(&identity)` so unprivileged `homelab-d` (`User=homelab`) and `sudo -u homelab hl-cli` can read `config/` and `secrets/`.

#### Tests to Add

- `tests/tests/wizard_workflow/init.rs`: Test `WizardStep::HostPrerequisites` state transitions and rejection when `verified: false`.

---

### GAP-04: Mandatory Master `age` Encryption Key QR Code and Backup Confirmation

- **Severity:** Critical
- **Target Files:**
  - `crates/hl-secrets/src/vault.rs`
  - `crates/hl-wizard/src/steps.rs`
  - `crates/hl-wizard/src/events.rs`
  - `crates/hl-wizard/src/flows/init.rs`
  - `crates/hl-cli/src/commands/init.rs`
  - `crates/hl-cli/src/wizard/init.rs`

#### Original Defect (resolved)

`hl-cli init` saves `/srv/homelab/secrets/identity.key` silently and prints a single line at the very end without rendering a scannable QR code or forcing the operator to confirm they backed up the key before proceeding. If the host disk fails, `vault.age` and `totp.age` are unrecoverable.

#### Implementation Steps

- [x] In `crates/hl-secrets/src/vault.rs`:
  - Add `pub fn qr_ascii(&self) -> SecretsResult<String>` on `VaultIdentity` using `totp_rs::qrcodegen_image::qrcodegen::{QrCode, QrCodeEcc}` to encode `self.secret_key().as_str()` into half-block terminal QR output (reusing the shared renderer from `totp.rs`).
- [x] Add `WizardStep::MasterKeyBackup` as Step 2 of `INIT_NODE_STEPS` and `WizardEvent::MasterKeyConfirmed { confirmed: bool }`.
- [x] Reject `MasterKeyConfirmed { confirmed: false }` in `crates/hl-wizard/src/flows/init.rs` with `WizardError::Validation("master age key backup must be confirmed before continuing".into())`.
- [x] In `crates/hl-cli/src/wizard/init.rs`:
  - Display:
    - Public recipient (`age1...`)
    - Secret key (`AGE-SECRET-KEY-1...`)
    - Scannable compact half-block terminal QR code (`identity.qr_ascii()?`)
    - Instructions to store the key or scan the QR code into a password manager (Bitwarden, 1Password, KeePassXC, Apple Passwords) or offline safe.
  - Require `Confirm("Have you saved the master age encryption key in a safe place?")` to return `true` before advancing.

#### Tests to Add

- `tests/tests/secrets_workflow/vault.rs`: Verify `VaultIdentity::qr_ascii()` returns a non-empty half-block terminal QR matrix for a generated identity.
- `tests/tests/wizard_workflow/init.rs`: Verify `MasterKeyBackup` blocks progression when `confirmed` is `false` and advances when `true`.

---

### GAP-05: Live 6-Digit TOTP Code Verification Gate During `init`

- **Severity:** High
- **Target Files:**
  - `crates/hl-wizard/src/events.rs`
  - `crates/hl-wizard/src/flows/init.rs`
  - `crates/hl-cli/src/wizard/init.rs`
  - `crates/homelab-d/src/web/wizard/step.rs`
  - `crates/hl-web/src/ui/wizard.js`

#### Original Defect (resolved)

In `hl-cli`, `TotpEnrollment` displays the QR code and asks `Confirm("TOTP enrollment scanned?")` without checking whether the user's authenticator app actually imported the secret. In `hl-web`, `TotpEnrollment` submits with zero verification input. A failed scan leaves the operator unable to approve rollbacks, restores, or recovery bundle exports.

#### Implementation Steps

- [x] Extend `WizardEvent::TotpEnrollment` in `crates/hl-wizard/src/events.rs`:
  ```rust
  TotpEnrollment {
      seed: Vec<u8>,
      verification_code: String,
      unix_time: u64,
  }
  ```
- [x] In `crates/hl-wizard/src/flows/init.rs`:
  - Construct `TotpSeed::from_slice(&seed)?` and validate `verification_code` via `totp.verify_code(TOTP_ISSUER, TOTP_ACCOUNT, &verification_code, unix_time)`.
  - Return `WizardError::Validation` if the 6-digit code does not match, allowing the user to retry without regenerating the seed.
- [x] In `crates/hl-cli/src/wizard/init.rs`:
  - Render the half-block terminal QR code and `otpauth://` URI.
  - Require `Confirm("Yes, I have scanned and saved the TOTP seed in my authenticator app")` (`true`).
  - Prompt `Text("Enter the current 6-digit code from your authenticator app")` and loop until `engine.apply` succeeds.
- [x] Update `StepInput::TotpEnrollment { code: String }` in `crates/homelab-d/src/web/wizard/step.rs` and `crates/hl-web/src/ui/wizard.js` to include a 6-digit code input field.

#### Tests to Add

- `tests/tests/wizard_workflow/init.rs`: Verify `TotpEnrollment` rejects an invalid 6-digit code (`"000000"`) and advances when given the code generated by `TotpSeed::generate_code`.

---

### GAP-06: Guided Cloudflare Credentials, Live Zone Check, and Three-Mode Tunnel Provisioning

- **Severity:** High
- **Target Files:**
  - `crates/hl-ingress/src/cloudflare/client.rs`
  - `crates/hl-wizard/src/steps.rs`
  - `crates/hl-wizard/src/data.rs`
  - `crates/hl-wizard/src/events.rs`
  - `crates/hl-wizard/src/flows/init.rs`
  - `crates/hl-wizard/src/commit.rs`
  - `crates/hl-cli/src/wizard/init.rs`
  - `crates/homelab-d/src/web/wizard/step.rs`

#### Original Defect (resolved)

`hl-cli init` does not ask for Cloudflare credentials, does not verify the Cloudflare API token or Zone ID, and provides no way to create, select, or import a Cloudflare Tunnel.

#### Implementation Steps

- [x] **Extend `CloudflareClient` (`crates/hl-ingress/src/cloudflare/client.rs`):**
  - Add `pub struct CreatedTunnel { pub id: String, pub name: String, pub credentials_json: Zeroizing<String> }`.
  - Implement `pub async fn create_tunnel(&self, name: &str) -> IngressResult<CreatedTunnel>`:
    - Generate a 32-byte random tunnel secret encoded as base64.
    - Call `POST /accounts/{account_id}/cfd_tunnel` with `{"name": name, "tunnel_secret": base64_secret, "config_src": "cloudflare"}`.
    - Format the standard `cloudflared` credentials JSON (`{"AccountTag": account_id, "TunnelSecret": base64_secret, "TunnelID": id}`) wrapped in `Zeroizing<String>`.
  - Implement `pub async fn list_tunnels(&self) -> IngressResult<Vec<TunnelSummary>>` (`GET /accounts/{account_id}/cfd_tunnel?is_deleted=false`).
- [x] **Add `WizardStep::CloudflareSetup` (Step 6):**
  - Display step-by-step instructions and direct dashboard links:
    - API Token URL: `https://dash.cloudflare.com/profile/api-tokens` (Create Custom Token with `Zone:DNS:Edit`, `Account:Cloudflare Tunnel:Edit`, `Account:Access:Apps and Policies:Edit`).
    - Account ID and Zone ID URL: `https://dash.cloudflare.com/` (Select your domain -> Overview -> right-hand API sidebar).
  - Prompt for `CF_API_TOKEN` (masked password), `CF_ACCOUNT_ID`, and `CF_ZONE_ID`.
  - Immediately call `CloudflareClient::new(token, account_id, zone_id).verify_zone().await` before advancing; on error, display the Cloudflare API error message and re-prompt.
- [x] **Add `WizardStep::TunnelSetup` (Step 7):**
  - Present a multiple-choice `Select` prompt with three options:
    1.  **`Create a new Cloudflare Tunnel automatically (Recommended)`:**
        - Prompt for tunnel name (default `<node_name>-tunnel`).
        - Call `client.create_tunnel(&name).await`.
        - Store `CF_TUNNEL_ID` and `credentials_json` in `NodeInitData` (`#[serde(skip)]`).
    2.  **`Reuse an existing Cloudflare Tunnel`:**
        - Call `client.list_tunnels().await` and let the operator pick an existing tunnel from a `Select` list (or enter its Tunnel UUID).
        - Prompt for the local file path to its `<TUNNEL_ID>.json` credentials file, validate it parses as JSON containing `TunnelID` and `TunnelSecret`, and read it into `Zeroizing<String>`.
    3.  **`Configure a tunnel manually (Bring Your Own)`:**
        - Display instructions (`https://one.dash.cloudflare.com/` -> Networks -> Tunnels -> Create a tunnel -> Cloudflared).
        - Prompt for `CF_TUNNEL_ID` (UUID) and the local file path to `credentials.json`, validate JSON keys (`AccountTag`, `TunnelSecret`, `TunnelID`), and read into `Zeroizing<String>`.
- [x] **Persist on Commit (`crates/hl-wizard/src/commit.rs`):**
  - Store `CF_API_TOKEN`, `CF_ACCOUNT_ID`, `CF_ZONE_ID`, and `CF_TUNNEL_ID` in `vault.age` under `[admin]`.
  - Write `credentials_json` atomically via `atomic_write_secret(&layout.cloudflared_credentials_path(), creds.as_bytes())` (`0600`).

#### Tests to Add

- `tests/tests/ingress_workflow/reconcile.rs`: Add mock HTTP server tests for `CloudflareClient::create_tunnel` and `CloudflareClient::list_tunnels`.
- `tests/tests/wizard_workflow/init.rs`: Verify all three tunnel setup modes (`CreateNew`, `ReuseExisting`, `ManualByo`) validate inputs and commit `CF_TUNNEL_ID` + `credentials.json`.

---

### GAP-07: Automatic `WEB_API_TOKEN` Generation and Post-Commit Service Activation Gate

- **Severity:** High
- **Target Files:**
  - `crates/hl-wizard/src/flows/init.rs`
  - `crates/hl-cli/src/wizard/init.rs`
  - `crates/hl-cli/src/commands/init.rs`

#### Original Defect (resolved)

1. `WEB_API_TOKEN` is never generated during `init`, leaving the operator web console locked out until the user discovers and manually runs `hl-cli secret set`.
2. After `engine.commit(&identity)`, `hl-cli init` exits without sealing `identity.key` via `systemd-creds`, starting `homelab-d.service`, or launching `deploy/core-ingress/compose.yml`.

#### Implementation Steps

- [x] **Web Console Token Generation in `AdminCredentials` (Step 9):**
  - Generate a 32-byte random hex `WEB_API_TOKEN` via `hl_wizard::gates::generate_secret(32)`.
  - Display `WEB_API_TOKEN` once in the terminal and require `Confirm("Have you saved WEB_API_TOKEN to your password manager?")` (`true`) before advancing.
  - Optionally ask `Confirm("Configure a GitHub webhook secret now?")` and store `GITHUB_WEBHOOK_SECRET` if requested.
- [x] **Post-Commit `ServiceActivation` Gate (`crates/hl-cli/src/commands/init.rs`):**
  - Locate `deploy/homelab-d.service` and `deploy/core-ingress/compose.yml` (checking `/srv/homelab/deploy/` first, then relative `./deploy/`).
  - **When `is_root()` is true:**
    - Create `/etc/credstore.encrypted` (`0700`) and execute:
      `systemd-creds encrypt --name=age-identity /srv/homelab/secrets/identity.key /etc/credstore.encrypted/homelab-age.cred`
    - Install `homelab-d.service` to `/etc/systemd/system/homelab-d.service` (`0644`), run `systemctl daemon-reload`, and run `systemctl enable --now homelab-d`.
    - Run `docker compose -f <deploy_dir>/core-ingress/compose.yml pull` and `up -d`.
    - Verify `systemctl is-active homelab-d` returns `active` and both `traefik` and `cloudflared` containers are running.
  - **When `is_root()` is false:**
    - Print the exact block of `sudo` commands to run in the second terminal window (`systemd-creds encrypt`, `install` unit file, `systemctl enable --now homelab-d`, and `docker compose -f ... up -d`).
    - Loop with a `Select` prompt (`["Verify services are running now", "Finish without starting services"]`), checking `systemctl is-active homelab-d` and `docker ps` until active.
  - Print the final summary showing the Tailscale Web Console URL (`http://<tailscale_ip>:8443`), admin webhook URL (`https://control.<domain>/webhooks/github`), and next step (`hl-cli add`).

---

### GAP-08: Case-Insensitive Admin Secret Lookup in `DaemonContext`

- **Severity:** High
- **Target Files:**
  - `crates/homelab-d/src/context/secrets.rs`
  - `example.homelab.toml`

#### Original Defect (resolved)

`cloudflare_runtime` in `crates/homelab-d/src/context/secrets.rs` calls `vault.admin_value(&ingress.cf_api_token_key)` with exact case matching. `build_init_manifest` sets uppercase keys (`CF_API_TOKEN`), whereas `example.homelab.toml` uses lowercase keys (`cf_api_token`). Any mismatch silently disables Cloudflare reconciliation.

#### Implementation Steps

- [x] Add a helper `lookup_admin<'a>(vault: &'a VaultData, key: &str) -> Option<&'a str>` in `crates/homelab-d/src/context/secrets.rs` that tries `key`, `key.to_ascii_uppercase()`, and `key.to_ascii_lowercase()`.
- [x] Use `lookup_admin` in `cloudflare_runtime` for `cf_api_token_key`, `cf_account_id_key`, `cf_zone_id_key`, and `cf_tunnel_id_key`.
- [x] Update `example.homelab.toml` lines 14-17 to use uppercase keys (`CF_API_TOKEN`, `CF_ACCOUNT_ID`, `CF_ZONE_ID`, `CF_TUNNEL_ID`) to match `build_init_manifest`.

#### Tests to Add

- `tests/tests/daemon_workflow/state.rs`: Verify `cloudflare_snapshot` succeeds with both uppercase and lowercase keys in `vault.age`.

---

### GAP-09: Stale `.env` Path in `hl-log` and Missing `init` Session Recovery

- **Severity:** Medium
- **Target Files:**
  - `crates/hl-log/src/main.rs`
  - `crates/hl-cli/src/commands/init.rs`
  - `crates/hl-cli/src/commands/session.rs`

#### Original Defect (resolved)

1. `crates/hl-log/src/main.rs` (`build_command`) passes `--env-file /srv/homelab/runtime/stacks/<stack>/.env` to `docker compose logs`, even though runtime `.env` files were moved to `/run/homelab-d/env/<stack>.env` and unlinked after `docker compose up -d`.
2. `crates/hl-cli/src/commands/init.rs` does not call `session::offer_resume` for interrupted `init-*.wizard.tmp` files.

#### Implementation Steps

- [x] In `crates/hl-log/src/main.rs`:
  - Resolve `let env_file = layout.runtime_env_dir().join(format!("{stack}.env"));` and only append `--env-file` when `env_file.is_file()`.
- [x] In `crates/hl-cli/src/commands/session.rs` and `crates/hl-cli/src/commands/init.rs`:
  - Add `offer_init_resume(layout, prompt)` filtering `list_pending_transactions(layout)` where `transaction.session.node_data().is_some()`.
  - Invoke `offer_init_resume` at the start of `crates/hl-cli/src/commands/init.rs` before checking `layout.manifest_path().is_file()`.

#### Tests to Add

- `tests/tests/cli_workflow/flows.rs`: Verify `offer_init_resume` detects an interrupted `init-*.wizard.tmp` journal and resumes at the saved step.

---

### GAP-10: Incomplete Bare-Metal `hl-cli bootstrap` Recovery

- **Severity:** Medium
- **Target Files:**
  - `crates/hl-secrets/src/bundle.rs`
  - `crates/hl-cli/src/commands/backup.rs`

#### Original Defect (resolved)

`export_recovery_bundle` archives `config/` and `secrets/vault.age` + `secrets/totp.age`, omitting `secrets/cloudflared/credentials.json`. During `hl-cli bootstrap`, `traefik.yml`, `dynamic.yml`, `cloudflared/config.yml`, and `secrets/cf_dns_api_token` are not materialized, and `proxy-net` is not ensured before booting stacks.

#### Implementation Steps

- [x] In `crates/hl-secrets/src/bundle.rs`:
  - Include `secrets/cloudflared/credentials.json` in the recovery bundle archive when present, and restore it with `0600` permissions during `import_recovery_bundle`.
- [x] In `crates/hl-cli/src/commands/backup.rs` (`bootstrap`):
  - After `import_recovery_bundle` and `save_identity`, materialize `cf_dns_api_token`, call `hl_ingress::write_core_ingress` and `hl_ingress::write_dynamic`, ensure `proxy-net` exists via `DockerEngine::ensure_default_proxy_network()`, and print the `systemd-creds encrypt` and `core-ingress` startup commands (or execute them automatically when running as `root`).

#### Tests to Add

- `tests/tests/disaster_recovery/restore.rs`: Verify `export_recovery_bundle` followed by `import_recovery_bundle` preserves `secrets/cloudflared/credentials.json` byte-for-byte with mode `0600`.
