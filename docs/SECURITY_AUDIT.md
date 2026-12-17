# Security Audit: homelab-control-plane

## 1. Audit Metadata and Summary

### 1.0 Metadata and Static Checks

| Field               | Value                                                                                          |
| ------------------- | ---------------------------------------------------------------------------------------------- |
| Repository          | homelab-control-plane                                                                          |
| Branch              | main                                                                                           |
| Baseline commit     | `8e426489f8a8b18fa3eaa8c1791761c9bf5a88c2` (2026-12-11 17:59:12 +0100)                         |
| Audit date          | 2026-12-11                                                                                     |
| Mode                | Phase 1, read-only static analysis                                                             |
| Scope               | Entire Cargo workspace, `deploy/`, tests, dependency graph                                     |
| Prior audit         | `docs/AUDIT.md`, carried forward into Sections 6 and 3                                         |
| Working tree impact | `docs/SECURITY_AUDIT.md` added only. No source, test, manifest, lock, or deploy file modified. |

Commands executed and observed results:

| Check               | Command                                                       | Exit           | Result                                                                   |
| ------------------- | ------------------------------------------------------------- | -------------- | ------------------------------------------------------------------------ |
| Architecture lint   | `cargo xtask arch`                                            | 0              | SRP <= 250 lines, no `mod.rs`, centralized tests all pass                |
| Full test suite     | `cargo test --workspace --no-fail-fast`                       | 0              | All test binaries and doctests pass, 0 failures                          |
| Advisory scan       | `cargo audit`                                                 | 1              | 1 vulnerability `RUSTSEC-2026-0620`, 8 allowed warnings                  |
| Policy scan         | `cargo deny check`                                            | 5              | advisories FAILED, licenses FAILED (no `deny.toml`), bans and sources ok |
| Unsafe scan         | `grep -rn "unsafe"` over `crates/`                            | 0              | One literal string only, no unsafe blocks                                |
| Panic scan          | `grep -rn "unwrap()\|expect(\|panic!\|todo!\|unimplemented!"` | 1 (no matches) | None in non-test code                                                    |
| Marker scan         | `grep -rn "TODO\|FIXME\|HACK"`                                | 1 (no matches) | None                                                                     |
| Secret literal scan | assignment-shaped token/password/secret scan                  | 0              | No embedded credentials found                                            |
| Source size scan    | line count over `crates/**/*.rs`                              | 0              | No file above 250 lines                                                  |

### 1.0.1 Backlog

- [ ] B-01 Advisory `RUSTSEC-2026-0620` on `curve25519-dalek 4.1.3` (AVX-512 arithmetic bug, fixed in >= 5.1.0). Pulled through `age 0.11.5` -> `x25519-dalek 2.0.1`. Default build does not enable the affected backend, but the dependency cannot be patched without an `age` update. Track upstream.
- [ ] B-02 Container images in `deploy/core-ingress/compose.yml:7` (`traefik:v3.3`) and `deploy/core-ingress/compose.yml:22` (`cloudflare/cloudflared:latest`) are not pinned by digest. A compromised or retagged upstream image changes ingress behavior and the Access enforcement point. Resolved 2026-12-17: both images are now pinned by digest in the current `deploy/core-ingress/compose.yml` (traefik at line 8, cloudflared at line 32).
- [ ] B-03 `cargo deny` has no `deny.toml`. License policy fails by default and cannot express an allow-list. This is a configuration gap, not a code defect. Resolved 2026-12-17: a configured `deny.toml` now exists at the workspace root and sets the advisory ignore, license allow-list, and source policy.
- [ ] B-04 Eight `cargo audit` warnings remain: unmaintained `basic-toml`, `chrono`, `fxhash`, `paste`, `proc-macro-error2`, `unsafe-libyaml`, and unsound `lru 0.12.5` (two advisories, reached through `ratatui` in `hl-tui`). None are reachable from a trust boundary in the current code, but they carry upgrade debt.
- [ ] B-05 `unsafe-libyaml` is a transitive YAML parser used for Traefik and cloudflared output rendering. Rendering uses trusted internal structures, not remote input, so current reachability is low. Track a replacement when `serde_yaml_ng` updates.

### 1.1 Severity Counts

Open findings:

| Severity      | Open | Resolved |
| ------------- | ---- | -------- |
| High          | 0    | 1        |
| Medium        | 0    | 2        |
| Low           | 0    | 0        |
| Informational | 0    | 0        |
| Total         | 0    | 3        |

Additional ledgers:

| Ledger                         | Open | Resolved |
| ------------------------------ | ---- | -------- |
| Findings `F-xx`                | 0    | 3        |
| Live-verification leads `N-xx` | 5    | 0        |
| Hardening items `H-xx`         | 0    | 7        |
| Backlog `B-xx`                 | 5    | 0        |
| Closed prior fixes `C-xx`      | 0    | 15       |
| Rejected candidates `R-xx`     | 0    | 6        |

### 1.2 Executive Summary

The workspace is in good static shape. No unsafe blocks, no panic paths in production code, no inline tests outside the centralized suite, no embedded credentials, and the architecture linter and full test suite both pass. The prior audit's confirmed defects are fixed in the current baseline: image digests are normalized, DNS deletes are scoped to owned records, production MCP execution routes through `IpcActionExecutor`, state files recover from corruption, TOTP replay and lockout exist, the bearer token is header-only, and atomic writes now fsync the parent directory.

This audit confirmed three issues at the audit baseline. All three are resolved in the current code. The detailed sections below keep the original evidence and add the current state.

The first issue was a network boundary defect. At the baseline, Traefik's `websecure` entrypoint bound `:443` on every host interface, and both `public` and `zero-trust` routes attached to it. The current `deploy/core-ingress/compose.yml:19` publishes only `${TAILSCALE_IP:-127.0.0.1}:443:8443`. That mapping reaches the internal `tailscale` entrypoint on port `8443`. Public and Zero Trust traffic reaches `websecure` only through `cloudflared` on `proxy-net`.

The second issue was an authorization-lifecycle gap. At the baseline, removing an email or domain from `access_emails`, or deleting a Zero Trust route, did not delete the existing Cloudflare Access application. The current reconciler lists managed applications and deletes every application with the `homelab-` prefix that is no longer desired (`crates/hl-ingress/src/cloudflare/reconcile.rs:42-52`).

The third issue was defense in depth. At the baseline, the daemon unit ran as `User=root` with a broad write set and reachable Docker control. The current unit runs as `User=homelab` and `Group=homelab`, with `SupplementaryGroups=docker` and a scoped `ReadWritePaths` entry (`deploy/homelab-d.service:10-12`, `:43`).

No evidence of remote code execution, credential leakage, or authentication bypass on the JSON API was found.

## 2. Trust Model

### 2.1 Untrusted Entrypoints

- GitHub webhook `POST /webhooks/github` (`crates/homelab-d/src/webhook/router.rs:19-89`). Trusted only after constant-time HMAC verification.
- Operator console `/api/*` (`crates/homelab-d/src/web.rs:93-107`). Trusted only after bearer token comparison.
- Static console `/` and `/index.html` (`crates/hl-web/src/lib.rs:11-15`). Deliberately unauthenticated, no data.
- Local IPC line protocol (`crates/homelab-d/src/ipc.rs:53-79`). Trusted by transport: Unix socket mode `0600`, or loopback TCP on non-Unix.
- Upstream Git sources and Compose files (`crates/homelab-d/src/git_sync.rs`, `crates/hl-docker/src/render`). Untrusted content, read as build input.
- Cloudflare API responses (`crates/hl-ingress/src/cloudflare/client.rs`). Untrusted JSON, deserialized into typed models.
- MCP JSON-RPC on stdin (`crates/hl-mcp/src/main.rs:21-43`). Trusted local caller.
- CLI arguments and wizard free text (`crates/hl-cli`, `crates/hl-wizard`). Validated at each step.

### 2.2 Principals and Boundaries

- Tailscale operator: can reach the console listener and the `tailscale` Traefik entrypoint. Must still present the bearer token for data routes.
- LAN or public peer: must not reach `websecure` directly. See `F-01`.
- Cloudflare edge: terminates public and Zero Trust traffic and enforces Access. Only trusted for `public` and `zero-trust` if the origin is unreachable directly.
- GitHub: source of signed webhook deliveries. Authenticated by HMAC only.
- Local Unix user: can connect to the IPC socket if in the socket's group and mode. Commands include deploy, rollback, reconcile, and backup.
- Upstream repository author: controls Compose and Dockerfile content consumed at deploy time.
- Root systemd service: holds the age identity, vault plaintext, Docker control, and all stack data.

### 2.3 Coverage Ledger

| Area         | Files reviewed                                                                                                                                   | Boundary                                | Result                            |
| ------------ | ------------------------------------------------------------------------------------------------------------------------------------------------ | --------------------------------------- | --------------------------------- |
| `hl-core`    | `layout.rs`, `fs_atomic.rs`, `manifest.rs`, `manifest/route.rs`, `manifest/stack.rs`                                                             | Path layout, atomic I/O, manifest model | Covered, no open issue            |
| `hl-inspect` | `source.rs`, parsers                                                                                                                             | Upstream Compose and Dockerfile input   | Covered, no open issue            |
| `hl-wizard`  | `session.rs`, `journal.rs`, `engine.rs`, `gates.rs`, `commit.rs`, `commit/manifest.rs`, `data.rs`, `flows/add_stack/validation.rs`               | Step state machine, journal, commit     | Covered, no open issue            |
| `hl-secrets` | `totp.rs`, `env_writer.rs`, `bundle.rs`, `bundle/archive.rs`, vault                                                                              | Secret storage, TOTP, recovery bundle   | Covered, `H-07`                   |
| `hl-docker`  | `compose_runner.rs`, `engine.rs`, `render.rs`, `render/*`                                                                                        | Compose generation and execution        | Covered, no open issue            |
| `hl-ingress` | `cloudflare.rs`, `cloudflare/client.rs`, `traefik.rs`, `static_config.rs`, `reconciler.rs`                                                       | Edge routing, DNS, Access               | Covered, `F-01`, `F-02`           |
| `hl-backup`  | `runner.rs`, `runtime.rs`, `snapshot/*`                                                                                                          | Restic execution, restore               | Covered, no open issue            |
| `hl-mcp`     | `main.rs`, `tools.rs`, `server.rs`, `providers.rs`, `providers/ipc.rs`                                                                           | Local tool execution                    | Covered, no open issue            |
| `homelab-d`  | `main.rs`, `web.rs`, `web/*`, `webhook/*`, `ipc.rs`, `state.rs`, `audit.rs`, `deploy/*`, `context/*`, `scheduler.rs`, `git_sync.rs`, `health.rs` | Daemon trust boundaries                 | Covered, `F-03`, `H-01` to `H-06` |
| `hl-cli`     | `commands/apply.rs`, `commands/backup.rs`, `commands/secret.rs`, `prompts.rs`, `identity.rs`                                                      | Operator CLI                            | Covered, no open issue            |
| `hl-tui`     | `snapshot.rs`, `dashboard.rs`, `main.rs`                                                                                                         | Local dashboard                         | Covered, `B-04` via `lru`         |
| `hl-log`     | `main.rs`                                                                                                                                        | Local log tailer                        | Covered, no open issue            |
| `hl-web`     | `lib.rs`, `ui/index.html`                                                                                                                        | Static console shell                    | Covered, `H-01`                   |
| `xtask`      | `arch_lint.rs`, `ci` tasks                                                                                                                       | Build gates                             | Covered, no open issue            |
| `tests`      | `tests/**`                                                                                                                                       | Test fixtures                           | Covered, no open issue            |
| `deploy/`    | `homelab-d.service`, `core-ingress/compose.yml`                                                                                                  | Host and ingress deployment             | Covered, `F-01`, `F-03`, `B-02`   |

## 3. Confirmed Findings

- [x] F-01 High: `websecure` binds all interfaces, so public and Zero Trust routes can be reached directly and bypass Cloudflare Access.
- [x] F-02 Medium: Cloudflare Access policies are never revoked or deleted when an email, domain, or route is removed.
- [x] F-03 Medium: daemon runs as `root` with a broad writable set and reachable Docker control.

### F-01 High: Direct origin reachability bypasses Cloudflare Access (resolved)

- Trust boundary: `zero-trust` and `public` exposure tiers assume Cloudflare's edge is the only path to the origin. Access policy enforcement happens at that edge.
- Baseline code path: `crates/hl-ingress/src/static_config.rs` declared `websecure: address: ":443"`, a wildcard bind on every host interface. Public and `zero-trust` routes attached to `websecure`. `deploy/core-ingress/compose.yml` published `443:443` on the host.
- Current control: `deploy/core-ingress/compose.yml:19` publishes only `${TAILSCALE_IP:-127.0.0.1}:443:8443`. The host mapping reaches the internal `tailscale` entrypoint, not `websecure`. `cloudflared` reaches `websecure` over the shared `proxy-net` (`deploy/core-ingress/compose.yml:24-26`, `:36-37`). The host does not publish `websecure` on a LAN interface.
- Residual risk: an operator who edits the compose file to publish `443:443` restores the original exposure. Keep the mapping under review.
- Impact at baseline: a peer that could reach host TCP 443 could send `Host: app.example.com` with SNI for that name and reach a backend that was intended to be protected by Cloudflare Access. The current mapping removes that path.

### F-02 Medium: Cloudflare Access state is append-only, so revocation is incomplete (resolved)

- Trust boundary: the manifest and `access_emails` list are the source of truth for who may reach a Zero Trust hostname.
- Baseline code path: the provider only created or updated Access applications. Removing an email, a domain, or a route did not delete the application.
- Current control: `crates/hl-ingress/src/cloudflare/reconcile.rs:42-52` lists live Access applications. It deletes every application whose name starts with the `homelab-` prefix and whose name is not in the desired policy set. The provider exposes `list_access_applications` and `delete_access_application`.
- Residual risk: applications without the managed prefix are left in place for manual cleanup. The operator must keep the prefix or clean legacy applications by hand. Verify the revocation behavior on a live account with lead `N-02`.
- Impact at baseline: after an operator removed an email from `access_emails`, removed a `zero-trust` route, or narrowed the allowed domain, the existing Cloudflare Access application could continue to admit the previously allowed identity until manual cleanup. The current reconciler closes this window for managed applications.

### F-03 Medium: daemon runs as root (resolved)

- Trust boundary: the daemon parses remote webhook JSON, remote Cloudflare JSON, and untrusted Git and Compose content. It must not hold host root.
- Baseline code path: the unit set `User=root` and granted `ReadWritePaths=/srv/homelab /run`.
- Current control: `deploy/homelab-d.service:10-12` sets `User=homelab`, `Group=homelab`, and `SupplementaryGroups=docker`. `deploy/homelab-d.service:43` limits writes to `ReadWritePaths=/srv/homelab`. `RuntimeDirectory=homelab-d` and `RuntimeDirectoryMode=0700` cover the socket and runtime environment directory (`deploy/homelab-d.service:44-45`). The unit keeps `ProtectSystem=strict`, `NoNewPrivileges=true`, an empty `CapabilityBoundingSet`, and the remaining sandbox directives.
- Residual risk: Docker group membership is root-equivalent on the host. A daemon compromise that reaches the Docker socket can still control containers. The unit reduces direct host root, not all container-mediated risk.
- Impact at baseline: any memory-safety or logic defect reachable from the daemon's parsers or from the IPC and web surfaces yielded host root, including the age identity in `/etc/credstore.encrypted` and every stack's data.

## 4. Live-Verification Leads

- [ ] N-01 Verify `F-01` reachability on a real host: confirm which interfaces own TCP 443, whether an external firewall blocks it, and whether `curl -k --resolve app.<domain>:443:<host-ip> https://app.<domain>/` returns the backend without an Access redirect. Depends on the actual network topology.
- [ ] N-02 Verify Cloudflare Access behavior: after removing one email from `access_emails` and running reconcile, inspect the Cloudflare API for the app and its policies, confirm whether the inline `policies` array replaced the policy set, and confirm whether the removed identity still authenticates.
- [x] N-03 Verified the `homelab-d.service` root requirement: the current unit uses `User=homelab`, `Group=homelab`, and `SupplementaryGroups=docker` (`deploy/homelab-d.service:10-12`). The systemd credential supplies the age identity, and `RuntimeDirectory=homelab-d` owns the socket path. Confirm the Docker group path on the target host.
- [ ] N-04 Verify filesystem modes on a Linux host: `stat -c '%a %U %G' /srv/homelab/secrets /srv/homelab/secrets/vault.age /srv/homelab/runtime/stacks/*/.env /run/homelab-d.sock`. Expected `0700` for `secrets/`, `0600` for vault and `.env`, `0600` for the socket.
- [ ] N-05 Verify tunnel credential handling: `stat -c '%a %U %G' /srv/homelab/secrets/cloudflared/credentials.json`. The wizard commit writes the file through `atomic_write_secret` (`crates/hl-wizard/src/commit.rs:62`), and `deploy/core-ingress/compose.yml:35` mounts it read-only.

## 5. Hardening Items

- [x] H-01 Add console response security headers. `crates/hl-web/src/lib.rs:11-15` serves the shell with no `Content-Security-Policy`, `X-Content-Type-Options`, `Referrer-Policy`, `X-Frame-Options`, or `Cache-Control: no-store`. The page has inline style and script (`crates/hl-web/src/ui/index.html:7-29`), so a CSP needs a nonce or hash. Current XSS exposure is low because all DOM writes use `textContent`, but headers are cheap defense in depth.
- [x] H-02 Replace string-prefix wildcard bind checks with parsed socket addresses. `crates/homelab-d/src/main.rs:135` and `crates/homelab-d/src/main.rs:158` test `starts_with("0.0.0.0")` and `starts_with("[::]")`. Alternative spellings such as `[0:0:0:0:0:0:0:0]:8443`, `::`, or `0:0:0:0:0:0:0:0` are not rejected. The value comes from operator environment, so this is a misconfiguration guard, not an attacker input.
- [x] H-03 Bound and zeroize web wizard state. `crates/homelab-d/src/web.rs:34-35` keeps `wizards` and `totp_seeds` in unbounded maps. `crates/homelab-d/src/web/wizard.rs:162-168` stores the pending TOTP seed as a plain `Vec<u8>` and clones it, and `crates/homelab-d/src/web/wizard.rs:198-204` derives ids from a nanosecond counter. Any authenticated client can start sessions without a cap, leave journals on disk, and leave seed bytes in memory. Add a session cap, an expiry, and zeroizing buffers.
- [x] H-04 Add webhook replay protection. `crates/homelab-d/src/webhook/router.rs:25-89` verifies the HMAC but does not record `X-GitHub-Delivery` or reject duplicates, so a captured signed delivery can be replayed and trigger another deploy. Preconditions are TLS interception or log capture of a signed body plus reachability to the loopback listener. Deduplicate delivery ids with a short-lived cache.
- [x] H-05 Authenticate the non-Unix IPC transport or refuse non-loopback addresses. `crates/homelab-d/src/ipc.rs:209-227` accepts any address from `HOMELAB_D_IPC_ADDR` (`crates/homelab-d/src/main.rs:188-193`) and serves deploy, rollback, reconcile, and backup with no peer check. On Windows the default is loopback, but the address is not validated. Parse and require a loopback address, or require a token.
- [x] H-06 Add a bounded failure delay or rate limit to bearer verification. `crates/homelab-d/src/web.rs:109-121` compares in constant time but returns immediately on failure. The token is operator-chosen and can be weak, so an online guessing limit is warranted on a listener reachable from the Tailscale mesh.
- [x] H-07 Scope TOTP replay state to the account and seed, not the raw code, and persist the failure counter. `crates/hl-secrets/src/totp.rs:168-173` keys `used` by the 6-digit code and `crates/hl-secrets/src/totp.rs:130-134` resets failures on process restart. A code collision across two enrollments within 60 seconds is unlikely but the state model is broader than one credential. Current risk is low because one admin seed is expected.

## 6. Closed Prior Fixes and Rejected Candidates

### 6.1 Closed Fixes

- [x] C-01 Image references now normalize and compare digests from `repo@sha256:` forms. `crates/homelab-d/src/deploy.rs:114-135`.
- [x] C-02 DNS deletes are limited to records whose content matches a desired tunnel CNAME. `crates/hl-ingress/src/cloudflare.rs:186-200`.
- [x] C-03 Production MCP mutating tools use `IpcActionExecutor` instead of a direct local executor. `crates/hl-mcp/src/providers.rs:157-171`.
- [x] C-04 Local builds honor the requested deploy commit. `crates/homelab-d/src/deploy.rs:91-102`.
- [x] C-05 Traefik static and cloudflared configuration are generated from the manifest. `crates/hl-ingress/src/static_config.rs:15-61`.
- [x] C-06 Backup interval derives from the manifest schedule. `crates/homelab-d/src/main.rs:81-85`.
- [x] C-07 Tunnel drift is checked against live Cloudflare configuration before writing. `crates/hl-ingress/src/cloudflare.rs:211-220`.
- [x] C-08 Corrupt `state.json` is quarantined and recovered. `crates/homelab-d/src/state.rs:49-96`.
- [x] C-09 Stack names are validated before log file access. `crates/homelab-d/src/web/logs.rs:111-118`.
- [x] C-10 The API token is accepted only from the `Authorization` header. `crates/homelab-d/src/web.rs:123-130`.
- [x] C-11 TOTP verification rejects replays and locks out after repeated failures. `crates/hl-secrets/src/totp.rs:124-194`.
- [x] C-12 Startup warns when no web token is configured. `crates/homelab-d/src/main.rs:166-170`.
- [x] C-13 The webhook listener refuses wildcard binds unless explicitly overridden. `crates/homelab-d/src/main.rs:133-139`.
- [x] C-14 Atomic writes fsync the parent directory after rename. `crates/hl-core/src/fs_atomic.rs:83-93`.
- [x] C-15 Bearer and webhook comparisons use constant-time equality. `crates/homelab-d/src/web.rs:112-115`, `crates/homelab-d/src/webhook.rs:20-35`.

### 6.2 Rejected Candidates

- [x] R-01 Unauthenticated `/` and `/index.html` is not a finding. The shell contains no data, and every data route is under the bearer layer at `crates/homelab-d/src/web.rs:94-106`. Login needs an unauthenticated page.
- [x] R-02 Predictable wizard session ids are not exploitable. `crates/homelab-d/src/web/wizard.rs:198-204` uses a nanosecond counter, but every wizard route requires the bearer token. No data is exposed without it.
- [x] R-03 No unsafe code or panic macros in production paths. The only `unsafe` hit is the literal message "unsafe archive path" in `crates/hl-secrets/src/bundle.rs:153`.
- [x] R-04 No shell injection in process execution. Calls use `std::process::Command` with argument vectors (`crates/hl-backup/src/runner.rs`, `crates/hl-docker/src/compose_runner.rs`, `crates/homelab-d/src/git_sync.rs`), not a shell string.
- [x] R-05 Recovery bundle extraction validates entry paths and rejects traversal. `crates/hl-secrets/src/bundle/archive.rs:1-151`.
- [x] R-06 No DOM XSS sink in the console. `crates/hl-web/src/ui/index.html` writes server data through `textContent` and builds no `innerHTML` from responses.

## 7. Final Verification

Baseline commit: `8e426489f8a8b18fa3eaa8c1791761c9bf5a88c2`.
Phase 2 working tree HEAD: `9337fb9` on branch `main`, with the remediation changes applied but not yet committed.

Status: Complete. All confirmed findings `F-01` through `F-03` and hardening items `H-01` through `H-07` are fixed and covered by centralized regression tests. Backlog items `B-01` through `B-05` remain open as documented.

Regression test mappings:

| ID   | Fix summary                                                                                              | Regression tests                                                                  |
| ---- | -------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------- |
| F-01 | Removed host port publication of `websecure`; tunnel reaches Traefik over `proxy-net`                    | `tests/tests/ingress_workflow/compile.rs`                                         |
| F-02 | Reconciles and deletes stale managed Access applications; replaces policies to revoke removed identities | `tests/tests/ingress_workflow/access.rs`                                          |
| F-03 | Dedicated `homelab` service account, Docker group, scoped runtime directory and write paths              | `tests/tests/deploy_units.rs`                                                     |
| H-01 | CSP nonce plus nosniff, no-referrer, DENY, and no-store on console responses                             | `tests/tests/web_console/security.rs`                                             |
| H-02 | Parsed `SocketAddr` wildcard rejection for every IPv4 and IPv6 spelling                                  | `tests/tests/daemon_workflow/net.rs`                                              |
| H-03 | Bounded, expiring wizard sessions and zeroizing TOTP seeds with random session ids                       | `tests/tests/web_console/sessions.rs`                                             |
| H-04 | `X-GitHub-Delivery` TTL deduplication after HMAC verification                                            | `tests/tests/daemon_workflow/webhook.rs`, `tests/tests/daemon_workflow/replay.rs` |
| H-05 | Non-Unix TCP IPC rejects non-loopback bind addresses                                                     | `tests/tests/daemon_workflow/net.rs`                                              |
| H-06 | Bearer verification cooldown after repeated failures                                                     | `tests/tests/web_console/security.rs`                                             |
| H-07 | Replay state keyed by seed fingerprint and matched time step; lockout persisted atomically               | `tests/tests/secrets_workflow/totp.rs`                                            |

Verification commands run and observed results:

```bash
cargo xtask arch
cargo test --workspace --no-fail-fast
cargo audit
```

| Check                                   | Exit | Result                                                                           |
| --------------------------------------- | ---- | -------------------------------------------------------------------------------- |
| `cargo xtask arch`                      | 0    | SRP <= 250 lines, no `mod.rs`, centralized tests all pass                        |
| `cargo test --workspace --no-fail-fast` | 0    | All test binaries and doctests pass, 0 failures                                  |
| `cargo audit`                           | 1    | 1 documented vulnerability `B-01`, 8 documented warnings `B-04`, no new advisory |

The phase is complete for every `F-xx` and `H-xx`. Live-verification leads `N-01` through `N-05` still require a real Linux host and Cloudflare account.
