# Live Verification Suite

`hl-verify-live` runs post-deploy checks against a live host and writes a complete, shareable debrief. It proves that the control plane, the vault, the ingress containers, every declared stack, and every exposure boundary still behave as the manifest intends.

The repository copy is `scripts/verify-live.sh`. The installer copies it to `/usr/local/bin/hl-verify-live` and copies the report helper `scripts/verify-live-report.py` to `/usr/local/bin/hl-verify-live-report.py`.

## Security model

The suite reads only public configuration and file metadata:

- It reads `${HOMELAB_ROOT:-/srv/homelab}/config/homelab.toml`.
- It runs `hl-cli doctor` and `hl-cli plan`, which perform their own in-memory vault operations.
- It inspects materialized env files with `stat -c '%a %U:%G'`. It never reads their contents.
- It never opens `vault.age`, `identity.key`, `totp.age`, or any file under `/srv/homelab/secrets`.

Captured command output is passed through a redaction filter for common secret shapes before it reaches the log or the JSON report. Only file existence, ownership, and octal permissions are recorded for secret-adjacent files.

## Prerequisites

| Requirement             | Reason                                                                                                     |
| :---------------------- | :--------------------------------------------------------------------------------------------------------- |
| `bash` 4 or newer       | Runner and command tracing wrapper.                                                                        |
| `python3` 3.11 or newer | Manifest parsing with `tomllib` and debrief rendering.                                                     |
| `curl`                  | Ingress, TLS, and exposure probes.                                                                         |
| `docker`                | Container state, logs, and network inspection.                                                             |
| Running `homelab-d`     | `hl-cli doctor` checks the loopback health endpoint, the internal console guard, and the webhook listener. |
| Root or `sudo`          | The installed runner is expected to run as `sudo hl-verify-live`.                                          |

The suite does not need `root` to parse the manifest or render a debrief, but the doctor, plan, container, and runtime env checks need the privileges that the normal operator flow uses.

## Usage

```bash
sudo hl-verify-live
sudo hl-verify-live --verbose
sudo hl-verify-live --continue --json
sudo hl-verify-live --log-dir /var/log/homelab-verify
```

From a repository checkout:

```bash
cargo xtask verify-live --json
bash scripts/verify-live.sh --log-dir "$PWD/target/verify"
```

The script exits `0` when every executed check passes and `1` when any check fails. A `SKIP` verdict does not fail the run.

### Options

| Option          | Effect                                                                 |
| --------------- | ---------------------------------------------------------------------- |
| `--log-dir DIR` | Write the transcript, the JSON report, and `latest.log` into `DIR`.    |
| `--verbose`     | Print the captured stdout and stderr of every command to the terminal. |
| `--continue`    | Keep running after a failure so one run captures every issue.          |
| `--json`        | Write `verify-live-<UTC>.json` next to the `.log` file.                |
| `--help`        | Print the usage text.                                                  |

### Environment overrides

| Variable                       | Default                   | Purpose                                                  |
| ------------------------------ | ------------------------- | -------------------------------------------------------- |
| `HOMELAB_ROOT`                 | `/srv/homelab`            | Control plane root.                                      |
| `HOMELAB_LOG_DIR`              | `/var/log/homelab-verify` | Default log directory.                                   |
| `HOMELAB_RUNTIME_ENV_DIR`      | `/run/homelab-d/env`      | Materialized env directory.                              |
| `HOMELAB_HL_CLI`               | `hl-cli`                  | CLI executable.                                          |
| `HOMELAB_VERIFY_PYTHON`        | `python3`                 | Python 3.11+ interpreter.                                |
| `HOMELAB_VERIFY_HTTP_TIMEOUT`  | `15`                      | Per-probe HTTP timeout in seconds.                       |
| `HOMELAB_VERIFY_INTERNAL_ADDR` | `172.17.0.1:8443`         | Internal console listener probed by the 403 guard check. |

When the default log directory is not writable, the runner falls back to `${TMPDIR:-/tmp}/homelab-verify`.

## Verification layers

### Layer 1: control plane and vault integrity

| Check            | What it proves                                                                                                                                                                                                                                                                            |
| ---------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `hl-cli doctor`  | Root layout, `secrets/` mode `0700`, daemon binary, `identity.key` mode `0600`, vault decryption, loopback `healthz`, internal console 403 guard, and webhook reachability.                                                                                                               |
| `hl-cli plan`    | `Traefik ingress: 0 added, 0 changed, 0 removed` and `Cloudflare DNS: 0 change(s)`.                                                                                                                                                                                                       |
| Scoped env files | The script stats `/run/homelab-d/env/<stack>.env` for every stack with `secrets`. These files are transient: they exist only during the compose window and are unlinked after every deploy, apply, rollback, and removal, so a resting host fails this check until the script is updated. |
| Operator emails  | `ingress.access_emails` declares at least one operator address. An empty list fails the check: a Cloudflare Access console app with no policies denies every request (fail closed).                                                                                                       |
| Backup settings  | When `[backup]` is present, a local repository path outside the managed root needs a `ReadWritePaths` grant in `/etc/systemd/system/homelab-d.service.d/restic-path.conf`. A remote repository or a managed-root path needs no drop-in, and an absent `[backup]` section skips the check. |

### Layer 2: core ingress and stack container health

| Check                              | What it proves                                                                                              |
| ---------------------------------- | ----------------------------------------------------------------------------------------------------------- |
| `core-ingress-traefik-1` state     | Status `running` and restart count `0`.                                                                     |
| `core-ingress-cloudflared-1` state | Status `running` and restart count `0`.                                                                     |
| Traefik logs                       | No `ERR` entries in the last 24 hours.                                                                      |
| Cloudflared logs                   | No `permission denied` entries and an active `Registered tunnel connection`, `quic`, or `http2` connection. |
| ACME directory                     | `data/core-ingress/letsencrypt` is mode `0755`.                                                             |
| ACME file                          | `data/core-ingress/letsencrypt/acme.json` is mode `0600` and owned by `homelab:homelab`.                    |
| Stack containers                   | Every service named by a route or volume is `running` and `healthy` when a health check exists.             |
| Bind mount sources                 | Every declared volume bind source directory exists under `data/<stack>/<subpath>`.                          |

### Layer 3: live ingress, TLS, and exposure isolation

The parser discovers the root domain, Tailscale address, admin subdomain, and every route from the manifest. The runner then probes each route against its exposure tier, and also probes the daemon's own listeners and the Cloudflare webhook bypass path:

| Exposure               | Probes                                                                                                                                                                                                                                                                                                        |
| ---------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `public`, `zero-trust` | Traefik `websecure` directly on the container address with `Host: <fqdn>` and no `404`, `502`, `503`, `504`, or `000`. The Tailscale entrypoint with `Host: <fqdn>` must return `404`. The public edge must not return `520`, `521`, `522`, `523`, `524`, `525`, `526`, `530`, `502`, `503`, `504`, or `000`. |
| `tailscale`            | The Tailscale entrypoint must answer without `404`, `502`, `503`, `504`, or `000`. Traefik `websecure` with `Host: <fqdn>` must return `404`.                                                                                                                                                                 |
| `internal`             | Not probed over the network.                                                                                                                                                                                                                                                                                  |
| Admin console          | `https://<admin_subdomain>.<domain>` without an Access token must return `403`, or `302` to `*.cloudflareaccess.com`.                                                                                                                                                                                         |
| Internal console guard | `http://172.17.0.1:8443/healthz` from the docker0 gateway must return `403`. A `200` means the loopback-only guard leaked; `000` means the listener is down. Override the address with `HOMELAB_VERIFY_INTERNAL_ADDR`.                                                                                        |
| Mesh console           | `http://<tailscale-ip>:8443/healthz` must return `403`. The check skips when `node.tailscale_ip` is unset and the console binds loopback only.                                                                                                                                                                |
| Webhook bypass         | `GET https://<admin_host>/webhooks/github` must return `405`, proving the Cloudflare Access bypass application reaches the origin webhook router. A `302` means Access is intercepting the bypass path.                                                                                                       |

Public edge `200`, `302`, and Bot Fight Mode `403` responses are accepted. Cloudflare tunnel and origin failures are not.

Adding a stack or a route to `homelab.toml` extends all three layers automatically. No script edit is needed.

## Log and debrief format

Each run is timestamped in UTC:

```text
/var/log/homelab-verify/
  verify-live-20260101T030405Z.log
  verify-live-20260101T030405Z.json   # with --json
  latest.log                          # symlink to the newest transcript
```

The transcript contains, for every command:

1. A `[START]` line with the check ID, layer, and target.
2. A `[CMD]` line with the exact quoted command.
3. Clearly delimited `STDOUT` and `STDERR` blocks.
4. An `[EXIT]` line with the exit code and elapsed milliseconds.
5. A `[RESULT]` line with `PASS`, `FAIL`, or `SKIP` and a short reason.

At exit, the debrief is printed to the terminal and appended to the transcript. It contains the overall verdict, node name, start and end timestamps, total duration, log path, per-layer pass/fail/skip counters, a table of every check, and a Failures and Diagnostics section. Each failure repeats the command, exit code, captured output, and a remediation hint.

To share a run, send the `.log` file or the `.json` report. Both are already redacted. The JSON document has this shape:

```json
{
  "verdict": "PASS",
  "node": "example-node",
  "root": "/srv/homelab",
  "started_utc": "2026-01-01T03:04:05Z",
  "ended_utc": "2026-01-01T03:04:35Z",
  "duration_ms": 30000,
  "log_file": "/var/log/homelab-verify/verify-live-20260101T030405Z.log",
  "json_file": "/var/log/homelab-verify/verify-live-20260101T030405Z.json",
  "counters": {
    "1": { "pass": 4, "fail": 0, "skip": 0 },
    "2": { "pass": 8, "fail": 0, "skip": 0 },
    "3": { "pass": 10, "fail": 0, "skip": 0 }
  },
  "checks": [],
  "failures": []
}
```

## Common failures and remediation

| Symptom                                         | Likely cause                                                             | Remediation                                                                                                               |
| ----------------------------------------------- | ------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------- |
| `manifest parse failed`                         | Missing or invalid `homelab.toml`.                                       | Restore the file or run `sudo hl-cli init`.                                                                               |
| `plan reports pending drift`                    | Generated Traefik, DNS, or stack files do not match the manifest.        | Run `sudo -u homelab hl-cli plan`, then `sudo -u homelab hl-cli apply`.                                                   |
| `env file missing or unreadable`                | Scoped env files are transient: unlinked after every compose run.        | Informational on a resting host until the script matches this lifecycle; confirm deploys via Layer 2 container health.    |
| `mode 0644, expected 600`                       | A scoped env file has the wrong permissions.                             | Re-apply the stack and inspect the tmpfs mount options.                                                                   |
| `container not available`                       | The ingress stack or a service is stopped.                               | Run the deploy command from `docs/OPERATIONS.md` and inspect `docker ps -a`.                                              |
| `permission denied entries in tunnel logs`      | Cloudflared cannot read its credentials or config.                       | Check ownership under `/srv/homelab/secrets/cloudflared` and restart the ingress stack.                                   |
| `no registered tunnel connection found`         | The tunnel cannot reach Cloudflare.                                      | Check outbound UDP 7844 and the tunnel ID in the manifest.                                                                |
| `HTTP 502` or `HTTP 503` in Layer 3             | The Traefik route points at an unhealthy backend.                        | Check the stack container health and the routed service port.                                                             |
| `HTTP 404` on a positive probe                  | The route is not attached to the expected entrypoint.                    | Run `sudo -u homelab hl-cli apply` and inspect `runtime/traefik/dynamic.yml`.                                             |
| Isolation probe does not return `404`           | A public or Tailscale route leaked onto the wrong entrypoint.            | Inspect the generated router entrypoints and correct the exposure in `homelab.toml`.                                      |
| Admin console returns `200`                     | Cloudflare Access does not cover the admin hostname.                     | Reconcile Access policies with `sudo -u homelab hl-cli apply` and check the Cloudflare dashboard.                         |
| `no operator emails` on the Access emails check | `ingress.access_emails` is empty, which fails closed by design.          | Set operator emails through the `hl-cli init` wizard or `[ingress]` in `homelab.toml`, then reconcile.                    |
| `expected 600 homelab:homelab` for acme.json    | Legacy root-owned ACME state from an earlier install.                    | Run `hl-cli apply` as root to repair the ownership, or run the `chown` command the unprivileged error prints.             |
| `bind mount source directory missing`           | The data directory was never created.                                    | Run `sudo -u homelab hl-cli apply`, which creates missing bind directories under the data root.                           |
| `HTTP 200` from the internal guard probe        | The loopback-only health guard leaked or the listener is unguarded.      | Confirm the running daemon matches the current build and that `HOMELAB_WEB_INTERNAL_ADDR` points at the guarded listener. |
| `HTTP 302` on the webhook bypass probe          | The Cloudflare Access bypass application is not reconciled.              | Reconcile the admin ingress with `sudo -u homelab hl-cli apply`; a `302` means Access is intercepting `/webhooks`.        |
| `python3 3.11 or newer is required`             | The host Python is too old or missing `tomllib`.                         | Install Python 3.11+ or set `HOMELAB_VERIFY_PYTHON`.                                                                      |

## Offline tests

The centralized test suite validates the suite without Docker, root, systemd, or network access:

- `bash -n` syntax validation of `scripts/verify-live.sh`.
- Manifest parsing and route classification against the example manifest.
- A full stubbed run of the script that checks command logging, debrief generation, and secret redaction.
- LF line ending and guardrail assertions for the script source.

Run them with:

```bash
cargo test -p homelab-tests --test verify_live
```
