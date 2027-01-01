# Operations Runbook

This runbook covers upgrades, rollbacks, and uninstallation for one host. It assumes the default layout:

| Item                 | Path                                                                                                                                                                                                       |
| :------------------- | :--------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Control plane root   | `/srv/homelab`                                                                                                                                                                                             |
| Manifest             | `/srv/homelab/config/homelab.toml`                                                                                                                                                                         |
| Secrets              | `/srv/homelab/secrets`                                                                                                                                                                                     |
| Binaries             | `/usr/local/bin/homelab-d`, `/usr/local/bin/hl-cli`, `/usr/local/bin/hl-tui`, `/usr/local/bin/hl-log`, `/usr/local/bin/hl-mcp`, `/usr/local/bin/hl-verify-live`, `/usr/local/bin/hl-verify-live-report.py` |
| Unit                 | `/etc/systemd/system/homelab-d.service`                                                                                                                                                                    |
| Sealed identity      | `/etc/credstore.encrypted/homelab-age.cred`                                                                                                                                                                |
| Ingress compose file | `/srv/homelab/deploy/core-ingress/compose.yml`                                                                                                                                                             |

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

4. Run a backup through the daemon: use the web console backup action or `POST /api/backup` with a current TOTP code (see Section 6.6 for the full TOTP requirement split). Do not run `sudo -u homelab hl-cli backup` for container-owned data because it does not inherit the daemon's ambient `CAP_DAC_READ_SEARCH`, and do not run `hl-cli backup` as `root` because it leaves root-owned files in the Restic repository.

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

Before you uninstall, decide which path you want:

- **Manual uninstall** (sections 3.1 to 3.7): step-by-step removal with full control over every command.
- **Built-in wipe** (section 3.8): `hl-cli wipe` plans and removes the installation in a defined order, keeps the installed binaries and `<root>/deploy/`, and leaves the host in the post-install state so `sudo hl-cli init` works directly afterwards.

### 3.1 Export the recovery bundle first

Export the bundle BEFORE you remove any binaries or state. The exporter runs from the installed `hl-cli`, so it must run while the installation is intact:

```bash
sudo -u homelab hl-cli export-bundle --output /tmp/homelab-recovery.age
```

The command prompts for a recovery bundle passphrase (twice, for confirmation) and a current TOTP code (see Section 6.6), then collects `config/` and `secrets/` (the manifest, the vault, and the sealed identity material) into one authenticated `.age` bundle written atomically to the output path. The default output is `homelab-recovery.age` in the working directory; pass an explicit `--output` path such as `/tmp/homelab-recovery.age` so the file lands in a predictable location. Store the bundle offline together with your `AGE-SECRET-KEY-1...` identity backup.

### 3.2 Stop and remove the services

```bash
sudo systemctl disable --now homelab-d
sudo rm -f /etc/systemd/system/homelab-d.service
sudo rm -rf /etc/systemd/system/homelab-d.service.d
sudo systemctl daemon-reload
sudo rm -f /etc/credstore.encrypted/homelab-age.cred
```

Stop the ingress containers and remove the ingress network:

```bash
sudo env TAILSCALE_IP="$(tailscale ip -4)" \
  docker compose -f /srv/homelab/deploy/core-ingress/compose.yml down
sudo docker network rm proxy-net
```

### 3.3 Stop and remove the stacks

List the Compose projects before you remove them:

```bash
sudo docker compose ls
```

For each stack, stop the containers and remove only that stack project. Do not remove volumes that hold data you still need:

```bash
sudo docker compose -p <stack> down
```

### 3.4 Remove the binaries

```bash
sudo rm -f /usr/local/bin/homelab-d /usr/local/bin/hl-cli
sudo rm -f /usr/local/bin/hl-tui /usr/local/bin/hl-log /usr/local/bin/hl-mcp
sudo rm -f /usr/local/bin/hl-verify-live /usr/local/bin/hl-verify-live-report.py
```

### 3.5 Remove the control plane root

Now that the bundle is safely exported, remove the root. This deletes the manifest, vault, identity, runtime state, logs, and application data:

```bash
sudo rm -rf /srv/homelab
```

### 3.6 Remove the service account

Remove the user and group only after the root and the Docker resources are gone:

```bash
sudo userdel homelab
sudo groupdel homelab 2>/dev/null || true
sudo rm -rf /run/homelab-d
```

### 3.7 Remove leftover containers and networks

```bash
sudo docker ps -a --format "table {{.Names}}\t{{.Status}}"
sudo docker network ls
```

Remove any container or network that belongs to the control plane and that the previous steps did not remove.

### 3.8 Full host reset with `hl-cli wipe`

`hl-cli wipe` is the supported one-command teardown. It builds a typed plan, prints it, and only then asks for confirmation before executing:

1. Stop and disable `homelab-d`, remove its unit file and the `homelab-d.service.d` drop-in directory, and reload systemd.
2. Delete the sealed credential `/etc/credstore.encrypted/homelab-age.cred`.
3. Tear down every tracked Compose project: stacks named in `homelab.toml`, the `core-ingress` project, and any Compose project discovered from control-plane labels. The shared `proxy-net` network is removed only when no non-control-plane container is attached.
4. Delete the root state directories: `config`, `secrets`, `runtime`, `sources`, `data`, `logs`, `staging`, and `backups`, plus the RAM-backed daemon state directory `/run/homelab-d`. The `deploy/` directory is preserved.

A wipe preserves the installed binaries under `/usr/local/bin`, the `homelab` user and group, and `<root>/deploy/`, so `sudo hl-cli init` works directly after a wipe.

Flags:

```bash
hl-cli wipe --dry-run               # Print every action without changing the host (no root needed)
hl-cli wipe --include-volumes       # Pass -v to docker compose down and delete stack volumes
hl-cli wipe --confirm 'WIPE <node>' # Exact phrase, for scripted runs
hl-cli wipe --i-know-there-is-no-undo  # Final acknowledgment, for scripted runs
```

Confirmation and safety properties:

- A real wipe must run as root (`sudo hl-cli wipe`); `--dry-run` never mutates the host and needs no root.
- There is no `--yes` shortcut. An interactive run requires you to type the exact confirmation phrase (the default is `WIPE homelab-control-plane`; with a manifest present it is `WIPE <node.name>`) and then answer a final warning prompt that there is no undo. Scripted runs must pass both `--confirm` and `--i-know-there-is-no-undo`.
- Without `--include-volumes`, Docker volumes are preserved and the plan names each one. With `--include-volumes`, the plan warns that volumes of tracked projects will be removed.
- The plan lists external resources that a wipe does NOT touch: the Cloudflare Tunnel, DNS CNAME records, and `homelab-` Access applications (remove them in the Cloudflare dashboard or API), and any Restic repository stored outside the control plane root (remove it manually from the object storage backend).

### 3.9 Troubleshooting notes

- **Web console plan returns permission denied for `/run/homelab-d/env/<stack>/<service>.env`:** A root `hl-cli apply` created the tmpfs env directory as `root:root`. Current builds hand ownership to `homelab`, but repair existing state with `sudo chown -R homelab:homelab /run/homelab-d/env` or rerun `sudo hl-cli apply` from the current binary.
- **Restic backup cannot read container-owned files:** The failure reports `permission denied` for files under `/srv/homelab/data/<stack>` owned by container UIDs. Confirm the installed `homelab-d.service` grants only `CAP_DAC_READ_SEARCH` in `CapabilityBoundingSet` and `AmbientCapabilities` as documented in [STARTUP.md](STARTUP.md) under Backups and Bare-Metal Restore, then reload and restart `homelab-d`. Run manual backups through the daemon, not as `root` or an unprivileged `hl-cli backup`. Do not skip unreadable files in the backup command.
- **Overlapping or garbled QR codes:** the half-block QR rendering used by `hl-cli init` and the wizard depends on a monospaced font whose character cell is about twice as tall as it is wide. If the terminal client does not provide that cell geometry (non-monospace font, custom scaling, or a multiplexer with resized cells), the half-block rows visually overlap. This is a client-side rendering property, not a server bug: switch to a standard monospace font or enlarge the terminal window, then re-run the step.
- **`wipe must run as root`:** run with `sudo`, or use `--dry-run` to inspect the plan without root.
- **Confirmation refused in a script:** pass `--confirm 'WIPE <node>'` together with `--i-know-there-is-no-undo`.

## 4. Validation

Run the read-only checks after every upgrade or rollback:

```bash
sudo -u homelab hl-cli doctor
sudo -u homelab hl-cli doctor --webhook-test
```

`hl-cli doctor` checks the root layout, the `secrets/` mode, the daemon binary, the identity key mode, vault decryption, loopback `/healthz`, the internal console listener guard, and webhook reachability. The internal console guard dials `HOMELAB_WEB_INTERNAL_ADDR` (default `172.17.0.1:8443`, override with `--internal-addr`) and requires a `403` from `/healthz`, which proves the Traefik-facing listener is up and the loopback-only guard is enforced. `--webhook-test` also signs a GitHub `ping` with `GITHUB_WEBHOOK_SECRET` from the vault and requires a `2xx` response. The command exits non-zero when a check fails.

## 5. Restore Drill

Run `scripts/restore-drill.sh` on a spare host or in a disposable container. Provide a bundle, a passphrase file, a TOTP file, an identity file, and a target root:

```bash
sudo scripts/restore-drill.sh \
  --bundle /tmp/homelab-recovery.age \
  --target /var/lib/homelab/drill \
  --passphrase-file /root/drill-passphrase \
  --totp-file /root/drill-totp \
  --identity-file /root/drill-identity.key
```

The script restores an `HLRECOV2` recovery bundle into an empty target root, checks the secret file modes, and runs `hl-cli doctor --webhook-test` against a running daemon. Add `--start-daemon` to start `homelab-d` on the restored target (use this in a disposable container). It exits non-zero on any failed check. See `docs/DEPLOYMENT_READINESS_AUDIT.md` for the latest local Docker evidence.

## 6. Runtime Bounds and Hardening

This section records the operational bounds the daemon and its tools enforce. It is the canonical reference for log bounds, outbound timeouts, path sanitization, and auth persistence.

### 6.1 Bounded Log Reads

Every log read path keeps a bounded rolling tail and never loads a whole file or an unbounded command output into memory:

- The shared cap is `hl_core::rolling_tail::ROLLING_TAIL_LIMIT_BYTES` (`64 * 1024` bytes, 64 KiB), applied through `hl_core::rolling_tail::read_bounded_tail`.
- `hl-backup` keeps the trailing 64 KiB of each command stream it runs. The compatibility alias is `hl_backup::OUTPUT_TAIL_LIMIT_BYTES`.
- `hl-log` keeps the trailing 64 KiB of the followed process stderr. The compatibility alias is `hl_log::STDERR_TAIL_LIMIT`.
- The web endpoints `/api/logs` and `/api/logs/stream` redact each full line before applying the shared 64 KiB trailing-byte cap (`MAX_LOG_LINE_BYTES`). Oversized lines keep their trailing bytes instead of being dropped. The snapshot scans backward in 64 KiB chunks (`SNAPSHOT_CHUNK_BYTES`); the stream reader caps each poll read at 64 KiB (`MAX_SSE_READ_BYTES`) and refreshes its redactor when the vault file identity changes.

### 6.2 Stack Name and Log Path Sanitization

A stack name must pass `hl_core::is_valid_stack_name` before any path join: 1 to 63 characters (`MAX_LABEL_LEN = 63`), first character `[a-z0-9]`, remainder `[a-z0-9_-]`. Traversal sequences (`/`, `\`, `..`), NUL bytes, empty names, overlong names, and dot-prefixed names are rejected. Log files open read-only through `hl_core::open_no_follow` (Linux `O_NOFOLLOW`), so a symlinked final component fails with `ELOOP` instead of being followed.

### 6.3 Redaction Behavior

Lines served by `/api/logs` and `/api/logs/stream` are redacted before parsing and before truncation, so a secret that straddles a cut boundary cannot leak as a fragment. Redaction is literal substring matching against vault-registered secrets, so a secret obfuscated with interleaved control characters is not matched.

### 6.4 Cloudflare API Timeouts

The `hl-ingress` Cloudflare HTTP client sets explicit timeouts: `CF_CONNECT_TIMEOUT` 10 seconds, `CF_REQUEST_TIMEOUT` 30 seconds, and `CF_POOL_IDLE_TIMEOUT` 90 seconds (`crates/hl-ingress/src/cloudflare/client/http.rs`). These are distinct from the post-deploy health-gate `health_timeout_secs = 60` in `example.homelab.toml`. No subprocess timeout constants exist yet; one-shot child processes currently have no timeout.

### 6.5 Auth Failure Persistence

The web console auth failure store persists to `runtime/web-auth.json` through an atomic write (temp sibling, fsync, rename, parent-directory fsync) at mode `0600`. A revision guard prevents an older revision from overwriting a newer one, and a failed write is retried on the next event. The loopback `/healthz` probe reports persistence freshness as an additive `auth_persistence` object with `lagging`, `last_write_failed`, `current_revision`, and `persisted_revision`. `lagging` is true while the persisted revision trails memory or the last write failed, and clears automatically once persistence catches up. Cooldown lockouts (5 failures, 60 second cooldown, `AUTH_MAX_FAILURES` and `AUTH_COOLDOWN_SECS`) are decided on a monotonic clock, while the persisted `locked_until` stays in unix seconds.

### 6.6 Operator TOTP Requirements (CLI vs. Web)

Both entry points verify the same 6-digit TOTP code against the encrypted admin seed created by `hl-cli init`. The CLI verifies through `hl_secrets::TotpGuard` (`require_admin_totp` in `crates/hl-cli/src/commands/secret.rs`), and the daemon verifies through `verify_totp` in `crates/homelab-d/src/web.rs`. The split below is intentional and grounded in the current code.

Operations that require a current 6-digit TOTP code:

| Operation                                                                | How the code is supplied                                                                                                                      | Source                                                                         |
| :----------------------------------------------------------------------- | :-------------------------------------------------------------------------------------------------------------------------------------------- | :----------------------------------------------------------------------------- |
| `hl-cli export-bundle`                                                   | Prompts for the bundle passphrase (twice), then prompts for the TOTP code before writing the bundle.                                          | `crates/hl-cli/src/commands/backup.rs` (`export_bundle`)                       |
| `hl-cli bootstrap`                                                       | Prompts for the passphrase, the TOTP code, and the age identity secret key.                                                                   | `crates/hl-cli/src/commands/backup.rs` (`bootstrap`)                           |
| `hl-cli restore-bundle`                                                  | Reads the TOTP code from `--totp-file`, or prompts when omitted.                                                                              | `crates/hl-cli/src/commands/restore.rs`                                        |
| `hl-cli secret set` and `hl-cli secret rotate` (Admin scope)             | Prompts for the TOTP code before any admin-scope vault mutation. Stack scope requires no TOTP.                                                | `crates/hl-cli/src/commands/secret.rs` (`require_admin_totp`)                  |
| Web `POST /api/backup`                                                   | The `totp` field in the JSON body. The manifest policy check runs first, so unconfigured or disabled backups reject without consuming a code. | `crates/homelab-d/src/web/backup.rs`                                           |
| Web `POST /api/secrets/set` and `POST /api/secrets/rotate` (admin scope) | The `totp` field in the JSON body. Stack scope skips the second factor to match the `hl-cli` secret commands.                                 | `crates/homelab-d/src/web/secrets.rs` (`resolve_scope_and_gate_admin`)         |
| Web stack update, rollback, per-stack restore, and stack remove          | The `code` field in the JSON body.                                                                                                            | `crates/homelab-d/src/web/update.rs`, `rollback.rs`, `restore.rs`, `stacks.rs` |

Operations that are prompt-free and require no TOTP code:

- `hl-cli backup`: runs locally for the operator and the documented non-interactive scheduled pass, where a TOTP prompt would break automation. Cross-process serialization of the staging purge happens inside `hl_backup::run_backup`. Manual backups for container-owned data should still run through the daemon (Section 1.1), because this process does not inherit the daemon's ambient `CAP_DAC_READ_SEARCH`.
- `hl-cli secret list` and the web secret inventory (`GET /api/secrets`): read-only key listings only, no TOTP.
- Web per-stack snapshot listing (`GET /api/stacks/{stack}/snapshots`): read-only, no TOTP.

Rule of thumb: mutating operations that are remotely reachable through `homelab-d` (backup run, admin secret set or rotate, stack update, rollback, restore, remove) and bundle export or restore all require a fresh 6-digit TOTP code. The local `hl-cli backup` and read-only listings do not.

### 6.7 MariaDB UID/GID 999 Collision (F-24)

MariaDB writes stack data under `/srv/homelab/data/nextcloud/var-lib-mysql` as container UID `999` and GID `999`. On `m4tt3oserver` host user `homelab` is UID `999` and GID `999` is the `systemd-journal` group, so read access to the database files is an accidental host UID/GID collision. It widens host exposure to `systemd-journal` group members and breaks as soon as either ID mapping changes. Do not rely on it.

Backup rule:

- Backups of container-owned data must run through the daemon, which holds ambient `CAP_DAC_READ_SEARCH` (`deploy/homelab-d.service`, see [STARTUP.md](STARTUP.md) under Backups and Bare-Metal Restore), or use an isolated database dump taken inside the container. A plain file copy as `homelab` works only by accident and is not a supported backup path.

Mitigation options:

- Keep backups running through the daemon (`CAP_DAC_READ_SEARCH`) or via an in-container database dump; never rely on host `homelab` file access.
- Restrict host permissions on the MariaDB data directory or its parent directory so `systemd-journal` group members cannot traverse or read the files.
- Move either the MariaDB container UID/GID or the host `homelab` UID/GID off the colliding `999` mapping (or isolate via user-namespace remapping) and re-run the checklist after any change.

Live verification checklist on `m4tt3oserver`:

```bash
stat -c '%u:%g %U:%G %a' /srv/homelab/data/nextcloud/var-lib-mysql
id homelab
getent group systemd-journal
namei -l /srv/homelab/data/nextcloud/var-lib-mysql
```

Expected results: before mitigation, `stat` showing `999:999` reproduces the collision when UID `999` matches the UID reported by `id homelab` and GID `999` matches the GID of `systemd-journal` as reported by `getent group systemd-journal`, which also lists the host accounts in that group. After mitigation, the passing state is either that the container and host IDs no longer share UID/GID `999`, or that the data directory or its parent permissions block unintended read and traverse access for `systemd-journal` group members and others, verified by re-running the checklist on `m4tt3oserver`. `namei -l` inspects path ownership, group, and mode bits along the directory chain, not group membership, and should confirm that non-owners (the `systemd-journal` group and others) lack unintended read or traverse permissions on the MariaDB path. F-24 in [FINDINGS.md](FINDINGS.md) stays open until mitigation and live verification pass on `m4tt3oserver`.
