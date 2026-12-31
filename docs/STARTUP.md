# Server Startup and Provisioning Guide

This guide covers every step required to provision a Linux host from scratch with `homelab-control-plane`, from installing the binaries and `deploy/` templates to running the interactive `hl-cli init` wizard, verifying `homelab-d` and Traefik/`cloudflared`, and deploying your first application stack.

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

### 1.2 Docker Engine and Compose v2 (Optional Pre-Install)

`sudo hl-cli init` checks for Docker Engine (`>= 24`) and the Docker Compose v2 plugin (`docker compose`) and offers to install them automatically if missing. If you prefer to install them ahead of time:

```bash
curl -fsSL https://get.docker.com | sudo sh
sudo systemctl enable --now docker
```

Verify both Docker Engine and Compose v2 are installed:

```bash
docker --version
docker compose version
```

---

## 2. Install `homelab-control-plane` Binaries and `deploy/` Templates

### One-Command Installer

On a release host, unzip the archive and run the installer from the repository or release directory:

```bash
sudo scripts/install.sh --source-dir /path/to/release
```

The installer is idempotent. It creates the `homelab` system user and group, installs `homelab-d`, `hl-cli`, `hl-tui`, `hl-log`, and `hl-mcp` into `/usr/local/bin` with mode `0755`, installs `deploy/homelab-d.service` into `/etc/systemd/system`, installs the live verification tools `hl-verify-live` and `hl-verify-live-report.py`, creates the `/srv/homelab` directory tree with mode `0700` on `secrets/` and `staging/`, pre-creates the Traefik ACME challenge file `/srv/homelab/data/core-ingress/letsencrypt/acme.json` with mode `0600` owned by `homelab` (Traefik refuses to start on a world-readable file), copies the `deploy/` templates into `/srv/homelab/deploy/`, and prints the `systemd-creds` sealing, `sudo hl-cli init`, `systemctl enable --now`, and `hl-cli wipe` steps. Use `--root`, `--bin-dir`, `--source-dir`, and `--dry-run` to preview a custom layout.

### Option A: Prebuilt Release Binaries (Recommended)

Download the release archive for your Linux CPU architecture (`x86_64` or `aarch64`) from GitHub Releases and install the five binaries into `/usr/local/bin/`:

```bash
mkdir -p /tmp/homelab-install && cd /tmp/homelab-install
curl -fsSL -o homelab-control-plane.tar.gz \
  https://github.com/HardBoss07/homelab-control-plane/releases/latest/download/homelab-control-plane-linux-x86_64.tar.gz
tar -xzf homelab-control-plane.tar.gz
sudo install -m 0755 homelab-d hl-cli hl-tui hl-log hl-mcp /usr/local/bin/
```

Clone the repository shallowly and copy the `deploy/` templates into `/srv/homelab/deploy/`:

```bash
git clone --depth 1 https://github.com/HardBoss07/homelab-control-plane.git /tmp/homelab-repo
sudo mkdir -p /srv/homelab/deploy
sudo cp -r /tmp/homelab-repo/deploy/* /srv/homelab/deploy/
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
sudo mkdir -p /srv/homelab/deploy
sudo cp -r deploy/* /srv/homelab/deploy/
```

Confirm the CLI binary is executable:

```bash
hl-cli --version
```

### 2.1 Create the Directory Layout and Permissions

`hl-cli init` creates the directory tree. To prepare it manually, run these commands:

```bash
sudo install -d -m 0755 -o homelab -g homelab /srv/homelab
sudo install -d -m 0700 -o homelab -g homelab /srv/homelab/secrets
sudo install -d -m 0700 -o homelab -g homelab /srv/homelab/secrets/cloudflared
sudo install -d -m 0755 -o homelab -g homelab \
  /srv/homelab/config \
  /srv/homelab/config/presets \
  /srv/homelab/sources \
  /srv/homelab/runtime \
  /srv/homelab/runtime/transactions \
  /srv/homelab/runtime/traefik \
  /srv/homelab/runtime/cloudflared \
  /srv/homelab/runtime/stacks \
  /srv/homelab/data \
  /srv/homelab/data/core-ingress/letsencrypt \
  /srv/homelab/logs \
  /srv/homelab/staging
sudo install -m 0600 -o homelab -g homelab /dev/null /srv/homelab/data/core-ingress/letsencrypt/acme.json
```

The control plane uses this layout:

| Path                                                   | Purpose                           | Mode   |
| :----------------------------------------------------- | :-------------------------------- | :----- |
| `/srv/homelab/config/homelab.toml`                     | Declarative manifest              | `0644` |
| `/srv/homelab/config/presets/`                         | Custom service presets            | `0755` |
| `/srv/homelab/sources/<stack>/`                        | Read-only Git clones              | `0755` |
| `/srv/homelab/secrets/`                                | Vault, TOTP seed, and identity    | `0700` |
| `/srv/homelab/secrets/identity.key`                    | Master age private key            | `0600` |
| `/srv/homelab/secrets/vault.age`                       | Encrypted admin and stack secrets | `0600` |
| `/srv/homelab/secrets/totp.age`                        | Encrypted TOTP seed               | `0600` |
| `/srv/homelab/secrets/cf_dns_api_token`                | Traefik DNS-01 token              | `0600` |
| `/srv/homelab/secrets/cloudflared/credentials.json`    | Tunnel credentials                | `0600` |
| `/srv/homelab/runtime/`                                | Generated runtime files           | `0755` |
| `/srv/homelab/data/<stack>/`                           | Persistent application data       | `0755` |
| `/srv/homelab/data/core-ingress/letsencrypt/acme.json` | Traefik ACME challenge state      | `0600` |
| `/srv/homelab/logs/events.jsonl`                       | Control plane event journal       | `0600` |
| `/srv/homelab/staging/`                                | Temporary pre-backup dumps        | `0700` |
| `/run/homelab-d/env/<stack>.env`                       | Scoped runtime secret file        | `0600` |

If a legacy root-owned `acme.json` exists, `hl-cli apply` and `hl-cli init` repair the ownership when they run as root. When they run unprivileged, the error names the exact fix command: `sudo chown homelab:homelab /srv/homelab/data/core-ingress/letsencrypt/acme.json`.

---

## 3. Gather Cloudflare Credentials

Before running `hl-cli init`, gather your Cloudflare account, zone, and API token details:

1. **Account ID and Zone ID:**

- Open [dash.cloudflare.com](https://dash.cloudflare.com/) and select your root domain.
- On the **Overview** page, scroll down to the **API** section in the right sidebar and copy both **Zone ID** and **Account ID**.

2. **Scoped Cloudflare API Token (`CF_API_TOKEN`):**

- Open [dash.cloudflare.com/profile/api-tokens](https://dash.cloudflare.com/profile/api-tokens) and click **Create Token** -> **Create Custom Token**.
- Add these three permissions:
- `Zone` | `DNS` | `Edit` (Include -> Specific zone -> your root domain)
- `Account` | `Cloudflare Tunnel` | `Edit`
- `Account` | `Access: Apps and Policies` | `Edit` (required if you use `zero-trust` routes)

- Click **Continue to summary** -> **Create Token** and copy the token value.

3. **Cloudflare Tunnel (`CF_TUNNEL_ID` and `credentials.json`):**

- **Recommended:** Let `hl-cli init` create a new Cloudflare Tunnel automatically during Step 7 and write `/srv/homelab/secrets/cloudflared/credentials.json` for you.
- **Alternative:** If you already created a tunnel in [one.dash.cloudflare.com](https://one.dash.cloudflare.com/) (**Networks** -> **Tunnels**), have its Tunnel UUID and `<TUNNEL_ID>.json` credentials file (`AccountTag`, `TunnelSecret`, `TunnelID`) ready to reuse or import during Step 7.
- You do not need to manually add public hostnames in the Cloudflare dashboard; `homelab-d` manages tunnel ingress rules and DNS `CNAME` records automatically via the Cloudflare API.

---

## 4. Run Node Initialization (`hl-cli init`)

Run `hl-cli init` with `sudo` on a fresh server so it can verify and install host prerequisites, assign `/srv/homelab` ownership to the `homelab` system user, seal `identity.key` with `systemd-creds`, and start `homelab-d` and `core-ingress`:

```bash
sudo hl-cli init
```

If you run `hl-cli init` without `sudo`, it displays a notice, prints the exact `sudo` commands to execute in a second terminal at the prerequisite and service-activation gates, and verifies readiness before continuing. If a previous initialization was interrupted, re-running `hl-cli init` detects the saved session journal and offers to resume at the saved step.

Complete all ten steps in the wizard:

1. **Host prerequisites:** Probes Docker Engine `>= 24`, Docker Compose v2, the `homelab` system user, `docker` group membership, `/srv/homelab` ownership, and the `proxy-net` Docker bridge network. Confirm the automatic setup prompt when running with `sudo` (or run the printed `sudo` commands in a second terminal). After the prerequisites pass, the wizard checks `ufw`: when `ufw` is installed and active it lists the three missing rules (Tailscale console port 8443, Docker bridge to webhook port 8787, Docker bridge to internal console port 8443) and offers to add them when running as root, or prints the exact `sudo ufw ...` commands otherwise. When `ufw` is absent or inactive, the check is skipped with a notice.
2. **Master key backup:** Displays your generated `age` public recipient, `AGE-SECRET-KEY-1...` secret key, and a scannable compact half-block terminal QR code. Save the secret key or scan the QR code into your password manager or offline safe, then confirm the backup prompt. Without this key, `vault.age` and `totp.age` cannot be decrypted during disaster recovery.
3. **Node identity:** Enter a hostname identifier using letters, digits, `-`, or `_` (for example `homelab-node-01`).
4. **Root domain:** Enter your Cloudflare-managed domain (for example `example.com`).
5. **Tailscale IPv4 address (`100.64.0.0/10`):** Paste the IP returned by `tailscale ip -4`.
6. **Cloudflare credentials:** Enter `CF_API_TOKEN`, `CF_ACCOUNT_ID`, and `CF_ZONE_ID`. The wizard validates them live against the Cloudflare API before advancing.
7. **Tunnel setup:** Choose one of three modes:

- **Create a new Cloudflare Tunnel automatically (Recommended):** Creates the tunnel via the Cloudflare API and generates `credentials.json`.
- **Reuse an existing Cloudflare Tunnel:** Lists active tunnels on your account and imports the path to your tunnel credentials JSON file.
- **Configure a tunnel manually (Bring Your Own):** Prompts for `CF_TUNNEL_ID` and the path to `credentials.json`.

8. **TOTP 2FA enrollment:** Scan the compact half-block terminal QR code (or copy the `otpauth://` URI) into your authenticator app (Bitwarden, Aegis, Ente Auth, 1Password, or Apple Passwords), confirm it is saved, and enter a current 6-digit code from the app to verify enrollment. The wizard rejects an invalid code and asks again.

   If the QR code renders with overlapping rows, the terminal font cell is not roughly twice as tall as it is wide. This is a client-side rendering property: switch to a standard monospace font or enlarge the terminal window, then re-run the step.

9. **Admin credentials and backups:**
   - Generates a 64-character hex `WEB_API_TOKEN`, displays it once in the terminal, and asks you to confirm that you saved it to your password manager. The wizard refuses to continue until you confirm.
   - Generates a `GITHUB_WEBHOOK_SECRET` the same way (shown once, confirm to save). The daemon verifies incoming GitHub webhooks against it; `hl-cli doctor --webhook-test` signs a `ping` with it.
   - Enter your Restic repository target (for example `local:/srv/homelab/backups/restic`, `s3:https://...`, `b2:...`, `rest:...`, `sftp:...`, `rclone:...`, `gs:...`, or an `azure:` URI), or leave blank to disable backups. The wizard validates the value: it must be an absolute local path or a supported backend URI (`local`, `s3`, `b2`, `rest`, `sftp`, `rclone`, `gs`, or `azure`), and it rejects relative paths, `~/`, and any path under the reserved `/srv/homelab/data` or `/srv/homelab/staging` trees. It re-prompts with the reason on rejection.
   - When a repository is entered and the command runs as root, the wizard prepares it: it creates the directory with mode `0700` owned by `homelab:homelab`. When the path lies outside `/srv/homelab` (systemd's `ReadWritePaths` only covers the managed root), it also installs the systemd drop-in `/etc/systemd/system/homelab-d.service.d/restic-path.conf` granting `ReadWritePaths` for that path; `homelab-d` picks it up after the daemon-reload during service activation. When running unprivileged, the wizard prints the exact commands to run in a second terminal instead.
   - Enter the Restic repository encryption password (`RESTIC_PASSWORD`) with masked input.

10. **Admin access emails:** Enter the operator email addresses allowed to reach the admin console at `control.<domain>`, comma-separated. Each address is validated; invalid entries are rejected with a reason and you re-enter the list. Leave blank to leave the list empty: the wizard warns that an empty list fails closed and denies all requests to `control.<domain>` until emails are configured, then asks you to confirm. The reconciler turns this list into a Cloudflare Access policy for the console application (see Section 7): an empty list creates no Access policy, and Cloudflare denies every request to `control.<domain>` until emails are configured.

### What `hl-cli init` Configures on Commit

When Step 10 finishes, `hl-cli init` automatically:

- Encrypts `vault.age` (`CF_API_TOKEN`, `CF_ACCOUNT_ID`, `CF_ZONE_ID`, `CF_TUNNEL_ID`, `WEB_API_TOKEN`, `GITHUB_WEBHOOK_SECRET`, and optional `RESTIC_PASSWORD`) and `totp.age` under `/srv/homelab/secrets/`.
- Writes `/srv/homelab/secrets/cf_dns_api_token` (`0600`) for Traefik DNS-01 challenges and `/srv/homelab/secrets/cloudflared/credentials.json` (`0600`).
- Renders `/srv/homelab/config/homelab.toml`, `/srv/homelab/runtime/traefik/traefik.yml`, `/srv/homelab/runtime/traefik/dynamic.yml`, and `/srv/homelab/runtime/cloudflared/config.yml`.
- Transfers ownership of `/srv/homelab` to `homelab:homelab` when the command runs as root.
- Seals `/srv/homelab/secrets/identity.key` to `/etc/credstore.encrypted/homelab-age.cred` with `systemd-creds`, installs `/etc/systemd/system/homelab-d.service`, starts `homelab-d`, starts `/srv/homelab/deploy/core-ingress/compose.yml` with `TAILSCALE_IP` set, and verifies that `homelab-d`, `traefik`, and `cloudflared` are active. These steps run automatically only when the command runs as root. Otherwise, the wizard prints the exact `sudo` commands to run in a second terminal.

---

## 5. Verify Services and Add Optional Webhook Secrets

### 5.1 Verify `homelab-d` and Core Ingress

Confirm the daemon and core ingress containers are healthy:

```bash
sudo systemctl status homelab-d
sudo docker ps --format "table {{.Names}}\t{{.Status}}\t{{.Ports}}"
```

`homelab-d` reconciles `dynamic.yml`, Cloudflare Tunnel rules, proxied DNS `CNAME` records, and Cloudflare Access policies at the `ingress.reconcile_interval_secs` cadence (default 60 seconds). Traefik binds `${TAILSCALE_IP}:443:8443` on your Tailscale interface. Traefik forwards `https://control.<your-domain>/webhooks/{provider}` to `http://host.docker.internal:8787` and `https://control.<your-domain>/` to the internal console listener at `http://host.docker.internal:8443`.

The shipped unit binds the webhook listener to `172.17.0.1:8787` and the internal console listener to `172.17.0.1:8443`, the `docker0` gateway. The Traefik service pins `host.docker.internal` to the same address. Ports `8787` and `8443` are not published on the LAN or the public interface. The bind guard accepts only loopback, `100.64.0.0/10`, and `172.16.0.0/12` addresses.

If the host firewall is enabled, admit only the traffic the node needs. `hl-cli init` checks `ufw` during the host prerequisites step and offers to add these three rules automatically when running as root; apply them manually if you skipped that check:

```bash
sudo ufw allow in on tailscale0 to any port 8443 proto tcp
sudo ufw allow from 172.16.0.0/12 to 172.17.0.1 port 8787 proto tcp
sudo ufw allow from 172.16.0.0/12 to 172.17.0.1 port 8443 proto tcp
```

The first rule opens the Tailscale operator console port on the mesh interface. The other two admit Docker bridge traffic to the webhook listener and the internal console listener that Traefik proxies `control.<domain>` to.

If `docker0` uses a different subnet, change `HOMELAB_D_WEBHOOK_ADDR` in `/etc/systemd/system/homelab-d.service` and the `host.docker.internal` entry in `/srv/homelab/deploy/core-ingress/compose.yml` to match it. To disable the guard entirely, set `HOMELAB_ALLOW_NON_PRIVATE_BIND=1`. Do not use this override on a public host.

If you skipped service activation during an unprivileged `hl-cli init` run, activate the services manually:

```bash
sudo install -d -m 0700 /etc/credstore.encrypted
sudo systemd-creds encrypt --name=age-identity \
  /srv/homelab/secrets/identity.key \
  /etc/credstore.encrypted/homelab-age.cred
sudo install -m 0644 /srv/homelab/deploy/homelab-d.service /etc/systemd/system/homelab-d.service
sudo systemctl daemon-reload
sudo systemctl enable --now homelab-d
sudo env TAILSCALE_IP=$(tailscale ip -4) HOMELAB_UID=$(id -u homelab) HOMELAB_GID=$(id -g homelab) \
  docker compose -f /srv/homelab/deploy/core-ingress/compose.yml pull
sudo env TAILSCALE_IP=$(tailscale ip -4) HOMELAB_UID=$(id -u homelab) HOMELAB_GID=$(id -g homelab) \
  docker compose -f /srv/homelab/deploy/core-ingress/compose.yml up -d
```

`systemctl enable --now homelab-d` installs the autostart link and starts the unit. To start the unit at every boot, keep the unit enabled:

```bash
sudo systemctl enable homelab-d
```

To verify the installation after a reboot, run these commands:

```bash
systemctl is-enabled homelab-d
systemctl is-active homelab-d
sudo journalctl -u homelab-d -n 50 --no-pager
sudo docker ps --format "table {{.Names}}\t{{.Status}}"
stat -c '%a %U %G %n' \
  /srv/homelab/secrets \
  /srv/homelab/secrets/identity.key \
  /srv/homelab/secrets/vault.age \
  /srv/homelab/secrets/totp.age \
  /srv/homelab/secrets/cf_dns_api_token \
  /srv/homelab/secrets/cloudflared/credentials.json \
  /run/homelab-d/homelab-d.sock
sudo -u homelab hl-cli status
```

Expected results: `homelab-d` reports `enabled` and `active`. The `traefik` and `cloudflared` containers report `Up`. The `secrets/` directory reports mode `0700`. Secret files and the socket report mode `0600`. `hl-cli status` reads the manifest without an error.

Run the full readiness check:

```bash
sudo -u homelab hl-cli doctor --webhook-test
```

`hl-cli doctor` reports `PASS`, `FAIL`, or `SKIP` for the root layout, `secrets/` mode, daemon binary, identity key mode, vault decryption, loopback `/healthz`, the internal console listener guard, and webhook reachability. The internal console guard dials `HOMELAB_WEB_INTERNAL_ADDR` (default `172.17.0.1:8443`, override with `--internal-addr`) and requires a `403` from `/healthz`, which proves the Traefik-facing listener is up and the loopback-only guard is enforced. `--webhook-test` additionally signs a GitHub `ping` with `GITHUB_WEBHOOK_SECRET` from the vault and requires a `2xx` response. The command exits non-zero when any check fails. Use `--health-addr`, `--internal-addr`, and `--webhook-addr` when the listeners use non-default addresses.

To test the local IPC socket, run:

```bash
sudo -u homelab hl-cli status
```

If the command cannot connect, confirm that `HOMELAB_D_SOCKET` in the unit matches the socket path and that the `homelab` user owns the runtime directory.

### 5.2 Optional: Store Webhook HMAC Secrets

`hl-cli init` generates and stores `GITHUB_WEBHOOK_SECRET` automatically. The other providers are optional. If you use automated Forgejo/Gitea, OCI registry, or generic webhooks, store the corresponding HMAC secrets in `vault.age` under the **Admin (control plane)** scope. The daemon verifies the signature header each provider sends and matches the payload against your auto-deploy stacks:

| Provider (`/webhooks/<name>`) | Signature header       | Vault admin key(s)                                 |
| ----------------------------- | ---------------------- | -------------------------------------------------- |
| `github`                      | `x-hub-signature-256`  | `GITHUB_WEBHOOK_SECRET`                            |
| `forgejo`                     | `x-forgejo-signature`  | `FORGEJO_WEBHOOK_SECRET` or `GITEA_WEBHOOK_SECRET` |
| `registry`                    | `x-registry-signature` | `REGISTRY_WEBHOOK_SECRET`                          |
| `generic`                     | `x-webhook-signature`  | `GENERIC_WEBHOOK_SECRET`                           |

Generate a random secret with `openssl rand -hex 32`, then store it:

```bash
sudo -u homelab hl-cli secret set
sudo -u homelab hl-cli secret list
```

The `/webhooks/*` routes bypass Cloudflare Access (the daemon keeps them reachable when `access_emails` is empty), but every request must still carry a valid HMAC signature. An empty or missing secret always fails, so an unconfigured daemon never accepts a webhook.

---

## 6. Onboard and Deploy Your First Stack

1. Run the interactive stack onboarding wizard:

```bash
sudo -u homelab hl-cli add
```

Follow the prompts:

- **Source type:** Choose `Git repository`, `Vendored preset` (`nextcloud`, `jellyfin`, `vaultwarden`, `portainer`, `immich`, `forgejo`), or `Container image`. For `Git repository`, also choose a stack name and a build mode (`Build and push to ghcr.io` or `Build locally on the node`). For `Vendored preset`, the wizard lists the built-in catalog plus any custom presets under `/srv/homelab/config/presets/`.
- **Services and port:** Select the container service(s) and published internal port. The wizard inspects the upstream `compose.yml` (or the preset definition) and offers the discovered services and ports.
- **Exposure tier:**
- `public`: `https://<subdomain>.<domain>` via Cloudflare Tunnel + Traefik.
- `zero-trust`: `https://<subdomain>.<domain>` protected by Cloudflare Access.
- `tailscale`: `https://<subdomain>.<domain>` reachable exclusively over Tailscale (`100.64.0.0/10`) with a DNS-01 TLS certificate. The control plane publishes no public DNS record and configures no Tailscale Split DNS for this tier; see Section 6.1 for client-side name resolution.
- `internal`: Isolated on internal Docker networks with no external route.

When you select `public` or `zero-trust`, the wizard checks the vault for the Cloudflare admin credentials (`CF_API_TOKEN`, `CF_ACCOUNT_ID`, `CF_ZONE_ID`, `CF_TUNNEL_ID`) before advancing. If they are missing, it pauses the stack flow, runs the admin credential sub-flow, verifies the token against the Cloudflare API, saves it, and resumes.

- **Scoped secrets:** For presets, the wizard walks the preset's declared secret specs. Generatable secrets offer `Generate a strong random password` or `Enter a value manually`; optional secrets also offer `Skip (leave unset)`. Generated passwords are shown once and require a save confirmation before they are accepted. Manually entered weak values trigger a strength warning that you must explicitly accept. For Git and image sources, the wizard prompts for each env key discovered in the upstream `.env.example`. You can also add custom secrets with any valid key name.
- **Persistent volumes and backup hook:** Select container paths to persist under `/srv/homelab/data/<stack>/` and optionally enter a database dump command using `$STAGING_DIR`. `hl-cli apply` creates missing bind-mount source directories under the data directory and hands them to the `homelab` user (or defers to the init-perms container when unprivileged).
- **Deployment options:** For Git sources, confirm the branch to track (default `main`), then choose whether to deploy automatically on webhook pushes.

After the last step, `hl-cli add` commits the stack to `homelab.toml` and `vault.age`, then asks `Apply changes and start/restart affected services now?` (default yes). Answering yes runs the apply immediately. Declining, or running in a non-interactive session, leaves the stack committed but not started; run `hl-cli apply` when ready. If the session was interrupted before the commit, `hl-cli resume` picks it up from the saved `*.wizard.tmp` state and `hl-cli discard` removes it.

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

### 6.1 Access `tailscale`-Tier Stacks Without Public DNS

A `tailscale`-tier stack serves `https://<subdomain>.<root-domain>` on the node's Tailscale address. The control plane creates no public Cloudflare record for this tier and configures no Tailscale Split DNS, so a client on the tailnet gets `NXDOMAIN` until it can resolve the hostname. Use one of the two options below.

**Option 1: hosts file entry (one device at a time).**

Get the node's Tailscale IP with `tailscale ip -4` on the node, then add one line to the hosts file of the client device:

| Platform | File                                           | Privilege     |
| :------- | :--------------------------------------------- | :------------ |
| Windows  | `C:\Windows\System32\drivers\etc\hosts`        | Administrator |
| Linux    | `/etc/hosts`                                   | root          |

Line format: `<tailscale-ip> <subdomain>.<root-domain>`

For a node with Tailscale IP `100.72.232.96` and a `forgejo` stack under root domain `m4tt3o.dev`, the line is:

```text
100.72.232.96 forgejo.m4tt3o.dev
```

Open `https://forgejo.m4tt3o.dev/` from that device. The DNS-01 certificate covers this exact hostname, so TLS verification passes. Every other device on the tailnet still needs its own entry, or Option 2.

**Option 2: Tailscale Split DNS (whole tailnet).**

1. Run a DNS server inside the tailnet that serves the root domain, for example AdGuard Home, Pi-hole, or CoreDNS with a zone file for `<root-domain>`.
2. Add that server as a nameserver for `<root-domain>` in the Tailscale admin console DNS settings.
3. Add an address record that maps each stack hostname to the node's Tailscale IP, for example `forgejo.m4tt3o.dev` A `100.72.232.96`.
4. Enable DNS override on each device, for example `tailscale set --accept-dns=true`, so the tailnet nameserver wins over the local resolver.

Every device on the tailnet then resolves `https://<subdomain>.<root-domain>` without a hosts edit.

Verify from a tailnet device:

```bash
curl -fsS https://forgejo.m4tt3o.dev/
```

Expected result: the stack answers, for example the Forgejo install page on a first run. [VERIFY_LIVE.md](VERIFY_LIVE.md) defines the probe contract for each exposure tier.

---

## 7. Optional: Operator Web Console

`homelab-d` serves a zero-build operator web console. The console is reachable two ways:

- **Tailscale (private):** `http://<tailscale-ip>:8443`, bound by `HOMELAB_WEB_ADDR`.
- **Cloudflare Access (public):** `https://control.<your-domain>/`, proxied by Traefik from the internal console listener at `http://host.docker.internal:8443`, bound by `HOMELAB_WEB_INTERNAL_ADDR`.

The daemon accepts only loopback, Tailscale CGNAT (`100.64.0.0/10`), and Docker bridge (`172.16.0.0/12`) addresses on both listeners. It rejects a LAN address and a wildcard address. To bind another address for troubleshooting, set `HOMELAB_ALLOW_NON_PRIVATE_BIND=1`. This override exposes the console beyond the Tailscale mesh.

The public console sits behind a Cloudflare Access self-hosted application. The email allow list comes from `ingress.access_emails` in `homelab.toml`:

- With emails configured, Access prompts for a one-time code sent to those addresses.
- With `access_emails` empty, the reconciler creates **no Access policy** for the console app. Cloudflare then denies every request to `https://control.<your-domain>/` (fail-closed). The daemon logs one warning per transition into this state. Configure emails with `hl-cli` or set `ingress.access_emails` in `homelab.toml` and re-run reconciliation.

`WEB_API_TOKEN` remains required to sign in to the console, even behind Cloudflare Access. The daemon does not verify `Cf-Access-Jwt-Assertion` tokens (RS256/JWKS verification is not implemented), so it never trusts unverified `Cf-Access-*` headers. Access alone cannot unlock an endpoint. Sign in sends the token once to `POST /api/auth/login`, which trades it for an `HttpOnly`, `SameSite=Strict` session cookie; every later request, including log streams, rides that cookie, and **Sign Out** revokes it through `POST /api/auth/logout`. The cookie never carries the token.

1. From a device on your Tailscale network, open `http://<tailscale-ip>:8443`, or from anywhere, open `https://control.<your-domain>/` and complete the Cloudflare Access one-time code prompt.
2. Paste the `WEB_API_TOKEN` generated during `hl-cli init` into the **API token** input in the header and press **Sign In**. The daemon trades the token for a session cookie; the header then shows the signed-in status and a **Sign Out** button.
3. Use the web console to inspect active routes, stream filtered logs, query `/srv/homelab/logs/events.jsonl`, check host OS pending updates, or trigger TOTP-gated backups, rollbacks, Restic restores, and stack image updates.
4. Run the `init` wizard from the host with `sudo hl-cli init` before you use the web console. The web console does not create the master age identity. A web `init` start or commit request returns `400 Bad Request` with this instruction when `identity.key` does not exist.

`POST /api/update/{stack}` requires a JSON body `{"code": "123456"}` with a current 6-digit TOTP code. The daemon validates the stack name and checks that the stack exists with `update.mode = "pinned_digest"` before it verifies the TOTP code, so malformed requests do not consume a TOTP window. The audit journal records `image-update` events with the sanitized `X-Homelab-Actor` header value (default `web`).

The web `init` wizard verifies Cloudflare with `CF_API_TOKEN`, `CF_ACCOUNT_ID`, and `CF_ZONE_ID`, matching `hl-cli`. The TunnelSetup step then offers the same three provisioning modes as the CLI: `create` builds a tunnel server side from the session credentials (an optional name defaults to the node name), `reuse` lists active tunnels so you can pick one, and `manual` takes a tunnel id plus a credentials JSON document with `AccountTag`, `TunnelSecret`, and `TunnelID`. Credentials never appear in wizard responses or the transaction journal.

The AdminCredentials step generates `WEB_API_TOKEN` and `GITHUB_WEBHOOK_SECRET` server side. The same values stay available across step responses until you commit, abort, or the session expires, and the step requires both to be confirmed stored before it advances. When a Restic repository is set, the step also requires `RESTIC_PASSWORD`. Because `homelab-d` runs unprivileged (`User=homelab`, `ProtectSystem=strict`, `NoNewPrivileges=true`), it cannot create a repository directory or install a systemd drop-in the way `hl-cli` does with sudo. For a local repository path, run the host preparation commands the step prints (`install -d -m 0700 '<path>'` and `chown homelab:homelab '<path>'`). A repository outside the managed root also needs write access granted through the systemd drop-in `/etc/systemd/system/homelab-d.service.d/restic-path.conf` with `[Service]` and `ReadWritePaths=<path>`, followed by a systemd reload. The AccessEmails step validates every address with the same rules as `hl-cli`, and an empty list is rejected unless you explicitly confirm it: an empty list is fail-closed, because `control.<your-domain>` then denies all requests until emails are configured.

Stack lifecycle start, stop, and restart are web-only operator actions. Start, stop, and restart materialize the stack scoped `.env` file under the console vault lock before running Compose and remove it when the Compose run exits, matching the deploy guard behavior. Removing a stack re-reads and validates `homelab.toml` before stopping containers and again before writing the removal; it keeps `data/<stack>`, `runtime/stacks/<stack>`, and the stack keys in `vault.age`, and the console confirmation states those retained items. CLI manifest writers do not take the daemon vault lock, so avoid concurrent `hl-cli` manifest edits during a console removal. `POST /api/rollback/{stack}` accepts an optional `no_start: true` body field that re-renders the stack Compose file for the recorded digest and pins it without starting containers, matching `hl-cli rollback --no-start`. A rollback that changes the Compose strategy removes the other strategy's stale Compose file and snapshot, leaving exactly one live layout on disk. The Rollback panel exposes this as the Pin only (no start) checkbox.

`GET /healthz` stays loopback-only on every listener. Requests from Tailscale, the Docker bridge, or the public proxy path receive `403 Forbidden`; only `http://127.0.0.1:8443/healthz` answers `200 OK`.

---

## 8. Optional: Connect an AI Assistant via `hl-mcp`

`hl-mcp` runs on demand over `stdio` without opening any network port.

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
- **TOTP-gated (audited in `logs/events.jsonl`):** `reconcile_stack`, `trigger_backup`

---

## 9. Day-2 Operations and Disaster Recovery

### Monitoring and Logs

- Live terminal dashboard:

```bash
sudo -u homelab hl-tui
```

- Filtered multi-stack logs:

```bash
sudo -u homelab hl-log --level warn --since 1h
```

### Upgrades, Rollbacks, and Uninstall

Follow [docs/OPERATIONS.md](OPERATIONS.md) for binary and unit upgrades, `/healthz` verification, binary and manifest rollbacks, ingress digest rollbacks, and full uninstallation. Run `sudo -u homelab hl-cli doctor --webhook-test` after every upgrade or rollback.

### Backups and Bare-Metal Restore

1. Run an immediate backup pass through the daemon: use the web console backup action or `POST /api/backup` with a current TOTP code.

An `<all>` backup includes only data directories for stacks currently listed in `homelab.toml`, plus `data/core-ingress` and `staging`. Leftover `data/<stack>` directories from removed stacks stay on disk but are not included until the stack is added back to the manifest.

Container workloads often create files owned by container UIDs such as `www-data` (33) or `999`. The unprivileged `homelab` user cannot read those files with plain discretionary permissions, so `restic` fails instead of silently dropping data. The shipped `deploy/homelab-d.service` grants only `CAP_DAC_READ_SEARCH` through `CapabilityBoundingSet` and `AmbientCapabilities`, so backups run by the daemon can read those files without `chown`ing app data.

Manual backups for container-owned data must run through the daemon (`POST /api/backup` or the web console). An interactive `sudo -u homelab hl-cli backup` does not inherit `homelab-d`'s ambient `CAP_DAC_READ_SEARCH` capability, and running `hl-cli backup` as `root` leaves root-owned files in the Restic repository. If a host still runs an older unit without the capability, install the current `deploy/homelab-d.service`, then run `sudo systemctl daemon-reload` and `sudo systemctl restart homelab-d`.

Do not use `--ignore-inode` or other options that skip unreadable files. A backup that exits zero while omitting unreadable files hides data loss. The daemon must still read its own runtime env directory; if a previous root invocation left `/run/homelab-d/env` owned by root, run `sudo chown -R homelab:homelab /run/homelab-d/env` or run `sudo hl-cli apply` with the current binary to repair it.

2. Export an offline recovery bundle (`config/` and encrypted `secrets/`, including `cloudflared/credentials.json`):

```bash
sudo -u homelab hl-cli export-bundle --output /tmp/homelab-recovery.age
```

Store `/tmp/homelab-recovery.age` offline alongside your `AGE-SECRET-KEY-1...` string.

3. On a replacement Linux server with Docker, `restic`, `hl-cli`, and `/srv/homelab/deploy/` installed, restore the entire node:

```bash
sudo hl-cli bootstrap --bundle /path/to/homelab-recovery.age
```

Enter the bundle passphrase, a current 6-digit TOTP code, and your `AGE-SECRET-KEY-1...` key when prompted. `bootstrap` restores `config/` and `secrets/` (preserving `0600` permissions on `cloudflared/credentials.json`), re-renders `traefik.yml`, `dynamic.yml`, `cloudflared/config.yml`, and `cf_dns_api_token`, ensures `proxy-net` exists, and seals `systemd-creds` and starts `homelab-d` and `core-ingress`.

4. Run a restore drill against a spare directory or a disposable host. The command imports only `config/` and `secrets/`, saves the identity, and leaves services stopped:

```bash
sudo scripts/restore-drill.sh \
  --bundle /path/to/homelab-recovery.age \
  --target /var/lib/homelab/drill \
  --passphrase-file /root/drill-passphrase \
  --totp-file /root/drill-totp \
  --identity-file /root/drill-identity.key \
  --webhook-addr 127.0.0.1:8787
```

The drill refuses a non-empty target unless you pass `--force`, checks mode `0700` on `secrets/` and mode `0600` on the identity, vault, and TOTP files, and runs `hl-cli doctor --webhook-test` against the running daemon. In a disposable container, add `--start-daemon` to start `homelab-d` on the restored target and stop it when the drill exits.
