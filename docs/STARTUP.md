# Server Startup and Provisioning Guide

This guide covers every step required to provision a Linux host from scratch with `homelab-control-plane`, from installing binaries and Docker to configuring Cloudflare, sealing the master encryption key, starting `homelab-d` and Traefik/`cloudflared`, and deploying your first application stack.

> **Note on Setup Automation:** Some steps in this guide (such as installing Docker, creating the `homelab` system user, sealing `systemd-creds`, and enabling systemd units) are currently executed via the shell commands below while the unified `hl-cli init` wizard enhancements tracked in `docs/SETUP_GAPS.md` are being rolled out. Follow every section in order for a guaranteed working deployment.

---

## 1. Prepare Host Prerequisites

### 1.1 Supported Host Environment

- **Operating System:** A `systemd`-based Linux host (Ubuntu 24.04 LTS or Debian 12 recommended) with `systemd-creds` installed.
- **Tailscale:** Installed and connected to your tailnet with an IPv4 address in `100.64.0.0/10`. Verify your Tailscale IP:
  ```bash
  tailscale ip -4
  ```
- **Base Packages:** Install `git`, `curl`, `tar`, `openssl`, and `restic`:
  ```bash
  sudo apt-get update && sudo apt-get install -y git curl tar openssl restic
  ```

### 1.2 Install or Update Docker Engine and Compose v2

Docker Engine and the Docker Compose v2 plugin (`docker compose`) are required. If Docker is not installed or is outdated, install the official Docker packages:

```bash
curl -fsSL [https://get.docker.com](https://get.docker.com) | sudo sh
sudo systemctl enable --now docker
```

Verify both Docker Engine and Compose v2 are installed:

```bash
docker --version
docker compose version
```

---

## 2. Install `homelab-control-plane` Binaries

### Option A: Prebuilt Release Binaries (Recommended)

Download the release archive for your Linux CPU architecture (`x86_64` or `aarch64`) from GitHub Releases and install the five binaries into `/usr/local/bin/`:

```bash
mkdir -p /tmp/homelab-install && cd /tmp/homelab-install
curl -fsSL -o homelab-control-plane.tar.gz \
  https://github.com/HardBoss07/homelab-control-plane/releases/latest/download/homelab-control-plane-linux-x86_64.tar.gz
tar -xzf homelab-control-plane.tar.gz
sudo install -m 0755 homelab-d hl-cli hl-tui hl-log hl-mcp /usr/local/bin/
```

Clone the repository shallowly so the `deploy/` templates are available on disk:

```bash
git clone --depth 1 https://github.com/HardBoss07/homelab-control-plane.git /tmp/homelab-repo
```

### Option B: Build from Source

Requires Rust `1.100.0` or newer:

```bash
git clone https://github.com/HardBoss07/homelab-control-plane.git /tmp/homelab-repo
cd /tmp/homelab-repo
cargo build --release --bins
sudo install -m 0755 \
  target/release/homelab-d \
  target/release/hl-cli \
  target/release/hl-tui \
  target/release/hl-log \
  target/release/hl-mcp \
  /usr/local/bin/
```

Confirm all binaries are executable:

```bash
hl-cli --version
```

---

## 3. Create the `homelab` Service User, Directories, and Docker Network

`homelab-d` runs as a dedicated, unprivileged `homelab` system account with `docker` group access.

1. Create the `homelab` user and add it to the `docker` group:
   ```bash
   sudo useradd --system --home-dir /srv/homelab --shell /usr/sbin/nologin homelab
   sudo usermod -aG docker homelab
   ```
2. Create the `/srv/homelab` directory tree and copy the deployment templates:
   ```bash
   sudo mkdir -p /srv/homelab/deploy /srv/homelab/secrets/cloudflared /srv/homelab/runtime/cloudflared /srv/homelab/data/core-ingress/letsencrypt
   sudo cp -r /tmp/homelab-repo/deploy/* /srv/homelab/deploy/
   sudo chown -R homelab:homelab /srv/homelab
   sudo chmod 0700 /srv/homelab/secrets /srv/homelab/secrets/cloudflared
   ```
3. Create the shared external Docker bridge network (`proxy-net`) used by Traefik, `cloudflared`, and routed containers:
   ```bash
   sudo docker network create proxy-net
   ```

---

## 4. Gather Cloudflare Credentials and Provision a Tunnel

Before initializing the node, gather four values from Cloudflare:

1. **Account ID and Zone ID:**
   - Open `https://dash.cloudflare.com/` and select your root domain.
   - On the **Overview** page, scroll down to the **API** section in the right sidebar and copy both **Zone ID** and **Account ID**.
2. **Scoped Cloudflare API Token (`CF_API_TOKEN`):**
   - Open `https://dash.cloudflare.com/profile/api-tokens` and click **Create Token** -> **Create Custom Token**.
   - Add these three permissions:
     - `Zone` | `DNS` | `Edit` (Include -> Specific zone -> your root domain)
     - `Account` | `Cloudflare Tunnel` | `Edit`
     - `Account` | `Access: Apps and Policies` | `Edit` (required if you use `zero-trust` routes)
   - Click **Continue to summary** -> **Create Token** and copy the token value.
3. **Cloudflare Tunnel (`CF_TUNNEL_ID` and `credentials.json`):**
   - Open `https://one.dash.cloudflare.com/` -> **Networks** -> **Tunnels** -> **Create a tunnel** -> select **Cloudflared**.
   - Name the tunnel (for example `homelab-node-01-tunnel`) and save it.
   - Copy the **Tunnel ID** (UUID) and save the tunnel credentials JSON file (`<TUNNEL_ID>.json`) containing `AccountTag`, `TunnelSecret`, and `TunnelID`.
   - Note: You do not need to manually add public hostnames in the Cloudflare dashboard; `homelab-d` manages the tunnel ingress rules and DNS `CNAME` records automatically via the Cloudflare API.

---

## 5. Run Node Initialization (`hl-cli init`)

Run `hl-cli init` as the `homelab` user:

```bash
sudo -u homelab hl-cli init
```

Complete every step in the wizard:

1. **Node name:** Enter a hostname identifier using letters, digits, `-`, or `_` (for example `homelab-node-01`).
2. **Root domain:** Enter your Cloudflare-managed domain (for example `example.com`).
3. **Tailscale IPv4 address (`100.64.0.0/10`):** Paste the IP returned by `tailscale ip -4`.
4. **TOTP 2FA Enrollment:**
   - Scan the terminal ASCII QR code with your authenticator app (Bitwarden, Aegis, Ente Auth, 1Password, or Apple Passwords).
   - Confirm `TOTP enrollment scanned?` (`y`).
5. **Backups (Optional):**
   - Enter your Restic repository URI (for example `s3:https://...`, `b2:...`, `sftp:...`, or a local path), or leave blank to disable backups.
   - If you entered a repository, enter the Restic repository encryption password when prompted.

### Mandatory Master Encryption Key Backup

`hl-cli init` generates your master `age` encryption key at `/srv/homelab/secrets/identity.key`. Immediately back up this key to your password manager or offline safe before adding secrets:

```bash
sudo cat /srv/homelab/secrets/identity.key
```

Copy the entire `AGE-SECRET-KEY-1...` line into a secure note in your password manager. Without this key, `vault.age` and `totp.age` cannot be decrypted during disaster recovery.

---

## 6. Store Admin Secrets and Ingress Credentials

### 6.1 Encrypt Cloudflare, Web Console, and Webhook Secrets into `vault.age`

Generate a strong random bearer token for the operator web console:

```bash
openssl rand -hex 32
```

Run `sudo -u homelab hl-cli secret set` for each required admin secret. At each prompt, select **Admin (control plane)** as the scope:

| Key                       | Required | Description                                                                            |
| :------------------------ | :------- | :------------------------------------------------------------------------------------- |
| `CF_API_TOKEN`            | Yes      | Scoped Cloudflare API token created in Section 4                                       |
| `CF_ACCOUNT_ID`           | Yes      | Cloudflare Account ID                                                                  |
| `CF_ZONE_ID`              | Yes      | Cloudflare Zone ID for your root domain                                                |
| `CF_TUNNEL_ID`            | Yes      | Cloudflare Tunnel UUID                                                                 |
| `WEB_API_TOKEN`           | Yes      | The 64-character hex bearer token generated above (save this in your password manager) |
| `GITHUB_WEBHOOK_SECRET`   | Optional | Random HMAC secret (`openssl rand -hex 32`) for GitHub webhooks                        |
| `FORGEJO_WEBHOOK_SECRET`  | Optional | Random HMAC secret for Forgejo/Gitea webhooks                                          |
| `REGISTRY_WEBHOOK_SECRET` | Optional | Random HMAC secret for OCI registry webhooks                                           |
| `GENERIC_WEBHOOK_SECRET`  | Optional | Random HMAC secret for generic webhooks                                                |

Verify all secret keys are stored (secret values are never printed):

```bash
sudo -u homelab hl-cli secret list
```

### 6.2 Write Traefik DNS Token and `cloudflared` Credentials

1. Write your Cloudflare API token to `/srv/homelab/secrets/cf_dns_api_token` (`chmod 0600`) so Traefik can solve Let's Encrypt DNS-01 TLS challenges:
   ```bash
   sudo -u homelab install -m 0600 /dev/null /srv/homelab/secrets/cf_dns_api_token
   sudo -u homelab sh -c 'printf "%s" "YOUR_CF_API_TOKEN" > /srv/homelab/secrets/cf_dns_api_token'
   ```
2. Install your Cloudflare Tunnel credentials JSON to `/srv/homelab/secrets/cloudflared/credentials.json` (`chmod 0600`):
   ```bash
   sudo install -o homelab -g homelab -m 0600 /path/to/<TUNNEL_ID>.json /srv/homelab/secrets/cloudflared/credentials.json
   ```

---

## 7. Seal the `age` Master Key with `systemd-creds`

`deploy/homelab-d.service` loads the master `age` key via `LoadCredentialEncrypted=age-identity:/etc/credstore.encrypted/homelab-age.cred` so the key is encrypted with the host TPM2 or machine key and decrypted only inside the daemon's private credential directory.

1. Create `/etc/credstore.encrypted` and seal `identity.key`:
   ```bash
   sudo mkdir -p /etc/credstore.encrypted
   sudo chmod 0700 /etc/credstore.encrypted
   sudo systemd-creds encrypt --name=age-identity \
     /srv/homelab/secrets/identity.key \
     /etc/credstore.encrypted/homelab-age.cred
   ```
2. Verify the encrypted credential file exists:
   ```bash
   sudo ls -la /etc/credstore.encrypted/homelab-age.cred
   ```
   Keep `/srv/homelab/secrets/identity.key` (`0600`, owned by `homelab:homelab`) on disk so `sudo -u homelab hl-cli` commands can unlock `vault.age` during interactive CLI runs.

---

## 8. Start `homelab-d` and Core Ingress (`Traefik` + `cloudflared`)

1. Install and enable the `homelab-d` systemd unit:
   ```bash
   sudo install -m 0644 /srv/homelab/deploy/homelab-d.service /etc/systemd/system/homelab-d.service
   sudo systemctl daemon-reload
   sudo systemctl enable --now homelab-d
   ```
2. Confirm `homelab-d` is running and has compiled the initial Traefik and `cloudflared` configuration files:
   ```bash
   sudo systemctl status homelab-d
   ls -la /srv/homelab/runtime/traefik/ /srv/homelab/runtime/cloudflared/
   ```
3. Start `Traefik` and `cloudflared`:
   ```bash
   sudo docker compose -f /srv/homelab/deploy/core-ingress/compose.yml up -d
   sudo docker compose -f /srv/homelab/deploy/core-ingress/compose.yml ps
   ```

`homelab-d` now reconciles `dynamic.yml`, Cloudflare Tunnel rules, proxied DNS `CNAME` records, and Cloudflare Access policies every 60 seconds, and exposes `https://control.<your-domain>/webhooks/{provider}` to `127.0.0.1:8787`.

---

## 9. Onboard and Deploy Your First Stack

1. Run the interactive stack onboarding wizard:
   ```bash
   sudo -u homelab hl-cli add
   ```
   Follow the multiple-choice prompts:
   - **Source type:** Choose `Git repository`, `Vendored preset` (`nextcloud`, `jellyfin`, `vaultwarden`, `portainer`, `immich`, `forgejo`), or `Container image`.
   - **Services and port:** Select the container service(s) and published internal port.
   - **Exposure tier:**
     - `public`: `https://<subdomain>.<domain>` via Cloudflare Tunnel + Traefik.
     - `zero-trust`: `https://<subdomain>.<domain>` protected by Cloudflare Access.
     - `tailscale`: `https://<subdomain>.<domain>` reachable exclusively over Tailscale (`100.64.0.0/10`) with a DNS-01 TLS certificate.
     - `internal`: Isolated on internal Docker networks with no external route.
   - **Scoped secrets:** Enter secret values without terminal echo.
   - **Persistent volumes and backup hook:** Select container paths to persist under `/srv/homelab/data/<stack>/` and optionally enter a database dump command using `$STAGING_DIR`.
2. Preview all planned Traefik, DNS, and Compose changes:
   ```bash
   sudo -u homelab hl-cli plan
   ```
3. Apply the configuration and start the stack:
   ```bash
   sudo -u homelab hl-cli apply
   ```
4. Check container health and drift status:
   ```bash
   sudo -u homelab hl-cli status
   ```

---

## 10. Optional: Operator Web Console

`homelab-d` serves a zero-build operator web console bound strictly to your Tailscale IP on port `8443`.

1. From a device on your Tailscale network, open:
   ```text
   http://<tailscale-ip>:8443
   ```
2. Paste your `WEB_API_TOKEN` into the **API token** input in the header.
3. Use the web console to run `init` or `add` wizards, inspect active routes, stream filtered logs, query `/srv/homelab/logs/events.jsonl`, check host OS pending updates, or trigger TOTP-gated rollbacks and Restic restores.

---

## 11. Optional: Connect an AI Assistant via `hl-mcp`

`hl-mcp` is optional and runs on demand over `stdio` without opening any network port.

1. Add the server to your AI client's `mcp.json`:
   ```json
   {
     "mcpServers": {
       "homelab": {
         "command": "ssh",
         "args": [
           "homelab@100.64.0.10",
           "/usr/local/bin/hl-mcp",
           "--root",
           "/srv/homelab"
         ]
       }
     }
   }
   ```
2. Available MCP tools:
   - **Read-only (secret-redacted):** `list_stacks`, `inspect_routes`, `get_container_stats`, `tail_logs`
   - **TOTP-gated (audited in `audit.jsonl`):** `reconcile_stack`, `trigger_backup`

---

## 12. Day-2 Operations and Disaster Recovery

### Monitoring and Logs

- Live terminal dashboard:
  ```bash
  sudo -u homelab hl-tui
  ```
- Filtered multi-stack logs:
  ```bash
  sudo -u homelab hl-log --level warn --since 1h
  ```

### Backups and Bare-Metal Restore

1. Run an immediate backup pass:
   ```bash
   sudo -u homelab hl-cli backup
   ```
2. Export an offline recovery bundle (`config/` and encrypted `secrets/`):
   ```bash
   sudo -u homelab hl-cli export-bundle --output /tmp/homelab-recovery.age
   ```
   Store `/tmp/homelab-recovery.age` offline alongside your `AGE-SECRET-KEY-1...` string.
3. On a clean replacement Linux server with Docker, `restic`, and `hl-cli` installed, restore the entire node:
   ```bash
   sudo -u homelab hl-cli bootstrap --bundle /path/to/homelab-recovery.age
   ```
   Enter the bundle passphrase, a current 6-digit TOTP code, and your `AGE-SECRET-KEY-1...` key when prompted.
