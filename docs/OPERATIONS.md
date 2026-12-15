# Operations Runbook

This runbook covers upgrades, rollbacks, and uninstallation for one host. It assumes the default layout:

| Item | Path |
| :--- | :--- |
| Control plane root | `/srv/homelab` |
| Manifest | `/srv/homelab/config/homelab.toml` |
| Secrets | `/srv/homelab/secrets` |
| Binaries | `/usr/local/bin/homelab-d`, `/usr/local/bin/hl-cli` |
| Unit | `/etc/systemd/system/homelab-d.service` |
| Sealed identity | `/etc/credstore.encrypted/homelab-age.cred` |
| Ingress compose file | `/srv/homelab/deploy/core-ingress/compose.yml` |

Run every command as root unless the step says otherwise. Keep a terminal open with `journalctl -u homelab-d -f` during an upgrade.

## 1. Upgrade

### 1.1 Before the upgrade

1. Confirm the current build is healthy:

   ```bash
   systemctl is-active homelab-d
   curl -fsS http://127.0.0.1:8443/healthz
   sudo -u homelab hl-cli doctor
   ```

2. Save the current binaries so a rollback is immediate:

   ```bash
   sudo install -d -m 0755 /var/lib/homelab/previous
   sudo cp -a /usr/local/bin/homelab-d /var/lib/homelab/previous/homelab-d
   sudo cp -a /usr/local/bin/hl-cli /var/lib/homelab/previous/hl-cli
   sudo cp -a /etc/systemd/system/homelab-d.service /var/lib/homelab/previous/homelab-d.service
   ```

3. Commit the manifest and deploy templates to their Git repository:

   ```bash
   cd /srv/homelab/config
   sudo -u homelab git add homelab.toml
   sudo -u homelab git commit -m "pre-upgrade snapshot"
   ```

4. Run a backup:

   ```bash
   sudo -u homelab hl-cli backup
   ```

### 1.2 Upgrade the binaries and the unit

Install the new binaries from the release archive or from `target/release`:

```bash
sudo install -m 0755 homelab-d hl-cli /usr/local/bin/
sudo install -m 0644 deploy/homelab-d.service /etc/systemd/system/homelab-d.service
sudo systemctl daemon-reload
sudo systemctl restart homelab-d
```

### 1.3 Verify the upgrade

Wait for the unit to report active, then probe the loopback readiness endpoint:

```bash
for attempt in 1 2 3 4 5; do
  if curl -fsS http://127.0.0.1:8443/healthz; then break; fi
  sleep 2
done
systemctl is-active homelab-d
sudo -u homelab hl-cli doctor --webhook-test
```

Expected results:

- `systemctl is-active` prints `active`.
- `/healthz` returns `200` with `"manifest":true` and `"state":true`.
- `hl-cli doctor --webhook-test` reports `PASS` for every check and exits `0`.

For a complete post-deploy check of all three layers, run `sudo hl-verify-live --json`. See [VERIFY_LIVE.md](VERIFY_LIVE.md).

If the upgrade fails, go to Section 2.1.

### 1.4 Upgrade the core ingress images

The core ingress images are pinned by digest in `/srv/homelab/deploy/core-ingress/compose.yml`. To upgrade:

1. Copy the new digest-pinned `compose.yml` over the deployed file.
2. Pull and recreate only the ingress containers:

   ```bash
   sudo env TAILSCALE_IP="$(tailscale ip -4)" \
     docker compose -f /srv/homelab/deploy/core-ingress/compose.yml pull
   sudo env TAILSCALE_IP="$(tailscale ip -4)" \
     docker compose -f /srv/homelab/deploy/core-ingress/compose.yml up -d
   ```

3. Confirm `traefik` and `cloudflared` are running and that one public route still answers:

   ```bash
   sudo docker ps --format "table {{.Names}}\t{{.Status}}"
   curl -fsS https://control.example.com/healthz
   ```

   Replace `control.example.com` with the admin subdomain of your node.

## 2. Rollback

### 2.1 Roll back a bad binary

Restore the saved binary and unit file, then restart:

```bash
sudo install -m 0755 /var/lib/homelab/previous/homelab-d /usr/local/bin/homelab-d
sudo install -m 0755 /var/lib/homelab/previous/hl-cli /usr/local/bin/hl-cli
sudo install -m 0644 /var/lib/homelab/previous/homelab-d.service /etc/systemd/system/homelab-d.service
sudo systemctl daemon-reload
sudo systemctl restart homelab-d
curl -fsS http://127.0.0.1:8443/healthz
```

If the daemon still fails, stop the unit and read the last log lines:

```bash
sudo systemctl stop homelab-d
sudo journalctl -u homelab-d -n 100 --no-pager
```

### 2.2 Roll back a manifest change

The manifest is a plain TOML file. Revert the last edit with Git:

```bash
cd /srv/homelab/config
sudo -u homelab git log --oneline -5
sudo -u homelab git revert --no-edit <commit>
```

If the manifest was never committed, restore the saved copy from the pre-upgrade snapshot.

Then re-render and restart the affected stacks:

```bash
sudo -u homelab hl-cli plan
sudo -u homelab hl-cli apply
sudo -u homelab hl-cli status
```

Do not restart `homelab-d` for a manifest-only change. The daemon re-reads the manifest on its reconcile interval.

### 2.3 Roll back a pinned ingress image digest

1. Open `/srv/homelab/deploy/core-ingress/compose.yml` and restore the previous `image:` digest for `traefik` or `cloudflared`. The previous digest is in the Git history of the deploy templates or in the backup copy from Section 1.1.
2. Recreate the containers with the restored file:

   ```bash
   sudo env TAILSCALE_IP="$(tailscale ip -4)" \
     docker compose -f /srv/homelab/deploy/core-ingress/compose.yml pull
   sudo env TAILSCALE_IP="$(tailscale ip -4)" \
     docker compose -f /srv/homelab/deploy/core-ingress/compose.yml up -d
   ```

3. Confirm the ingress containers are running:

   ```bash
   sudo docker ps --format "table {{.Names}}\t{{.Status}}"
   ```

### 2.4 Roll back one stack

The daemon records the previous digest for each stack. Revert the generated Compose file and restart the stack:

```bash
sudo -u homelab hl-cli rollback <stack>
```

Use `--no-start` to restore the previous Compose file without starting the containers. This command also records the rollback in `logs/events.jsonl`.

## 3. Uninstall

### 3.1 Stop and remove the services

```bash
sudo systemctl disable --now homelab-d
sudo rm -f /etc/systemd/system/homelab-d.service
sudo systemctl daemon-reload
sudo rm -f /etc/credstore.encrypted/homelab-age.cred
```

Stop the ingress containers and remove the ingress network:

```bash
sudo env TAILSCALE_IP="$(tailscale ip -4)" \
  docker compose -f /srv/homelab/deploy/core-ingress/compose.yml down
sudo docker network rm proxy-net
```

### 3.2 Stop and remove the stacks

List the Compose projects before you remove them:

```bash
sudo docker compose ls
```

For each stack, stop the containers and remove only that stack project. Do not remove volumes that hold data you still need:

```bash
sudo docker compose -p <stack> down
```

### 3.3 Remove the binaries

```bash
sudo rm -f /usr/local/bin/homelab-d /usr/local/bin/hl-cli
sudo rm -f /usr/local/bin/hl-tui /usr/local/bin/hl-log /usr/local/bin/hl-mcp
```

### 3.4 Remove the control plane root

Export a recovery bundle before you remove the root:

```bash
sudo -u homelab hl-cli export-bundle --output /root/homelab-recovery.age
```

Then remove the root. This deletes the manifest, vault, identity, runtime state, logs, and application data:

```bash
sudo rm -rf /srv/homelab
```

### 3.5 Remove the service account

Remove the user and group only after the root and the Docker resources are gone:

```bash
sudo userdel homelab
sudo groupdel homelab 2>/dev/null || true
sudo rm -rf /run/homelab-d
```

### 3.6 Remove leftover containers and networks

```bash
sudo docker ps -a --format "table {{.Names}}\t{{.Status}}"
sudo docker network ls
```

Remove any container or network that belongs to the control plane and that the previous steps did not remove.

## 4. Validation

Run the read-only checks after every upgrade or rollback:

```bash
sudo -u homelab hl-cli doctor
sudo -u homelab hl-cli doctor --webhook-test
```

`hl-cli doctor` checks the root layout, the `secrets/` mode, the daemon binary, the identity key mode, vault decryption, loopback `/healthz`, and webhook reachability. `--webhook-test` also signs a GitHub `ping` with `GITHUB_WEBHOOK_SECRET` from the vault and requires a `2xx` response. The command exits non-zero when a check fails.

## 5. Restore Drill

Run `scripts/restore-drill.sh` on a spare host or in a disposable container. Provide a bundle, a passphrase file, a TOTP file, an identity file, and a target root:

```bash
sudo scripts/restore-drill.sh \
  --bundle /root/homelab-recovery.age \
  --target /var/lib/homelab/drill \
  --passphrase-file /root/drill-passphrase \
  --totp-file /root/drill-totp \
  --identity-file /root/drill-identity.key
```

The script restores an `HLRECOV2` recovery bundle into an empty target root, checks the secret file modes, and runs `hl-cli doctor --webhook-test` against a running daemon. Add `--start-daemon` to start `homelab-d` on the restored target (use this in a disposable container). It exits non-zero on any failed check. See `docs/DEPLOYMENT_READINESS_AUDIT.md` for the latest local Docker evidence.
