# Homelab Control Plane - Findings & Issue Report

- **Host / Node:** `m4tt3oserver` (Tailscale `100.72.232.96`)
- **Control Plane Root:** `/srv/homelab`
- **Live Stack Baseline:** Forgejo `17.0.5` on `tailscale` (healthy at install page; `sqlite3` at `/data/gitea/gitea.db`, self-registration disabled); Nextcloud live and pinned to `nextcloud:35.0.4@sha256:...`; Docker Compose `v5.7.0`
- **Sources:** Consolidated backlog, earlier triage summary, live server checks, attached source bundle (`hl-source-bundle_2.txt`), and five wizard JS modules (`data-fields.js`, `form.js`, `session.js`, `special.js`, `volumes.js`)
- **Scope Note:** This audit only covers the attached bundle (`hl-source-bundle_2.txt`), the five attached wizard JS files, and targeted live checks. Crates and assets outside that snapshot (such as `hl-ingress`, `hl-docker`, `hl-mcp`, `hl-tui`, `hl-ipc`, `hl-inspect`, and full `scripts/install.sh`) were not audited end-to-end here.
- **Style Basis:** Prior `FINDINGS.md` layout used as structural style guide only (no stale findings carried over)

---

## Executive Summary

This document merges the overlapping items from the earlier triage summary, the consolidated backlog, and the follow-up audit of the five wizard JS modules into **46 deduplicated findings** (**1 Critical, 8 High, 15 Medium, 22 Low/Operational/Documentation**; **1 Open, 45 Resolved**). Replacing the prior `FINDINGS.md` with this file resolves **F-40**. Documenting the `tailscale`-tier name resolution steps resolves **F-39** on the documentation side; the live DNS or hosts change and the Forgejo install remain pending. Documenting the CLI vs. Web TOTP split in `docs/OPERATIONS.md` Section 6.6 resolves **F-41**. Setting `input.required` and `aria-required` on required preset secret inputs in `special.js` resolves **F-42** locally; live browser verification on `m4tt3oserver` remains pending. Adding descriptive `aria-label` attributes to every volume mapping row control in `volumes.js` resolves the `volumes.js` sub-item of **F-43** locally; the `form.js` label associations were already fixed in `form-fields.js`, and live browser verification on `m4tt3oserver` remains pending. Adding `min="1"` and `max="65535"` bounds to `published_port` and locking the port only when a discovered port exists in `form.js` resolves the `published_port` sub-item of **F-44** locally; the `tunnel-setup` mode-switch state leak was already fixed by the earlier mode-select rework, and live browser verification on `m4tt3oserver` remains pending. Adding an early return in `handleStepSubmit()` in `session.js` when `state.currentStep` is null resolves the `currentStep` guard sub-item of **F-45** locally; the `#wizard-back` and `#load-pending` guards were already fixed by the busy-state rework, and live browser verification on `m4tt3oserver` remains pending. Building a per-row shallow copy of the shared candidate list in `serviceControl()` in `volumes.js` resolves **F-46** locally; live browser verification on `m4tt3oserver` remains pending.

The highest-risk operational issues center on backup execution identity and permissions (`homelab-d` vs. `root` `hl-cli` runs), ephemeral `.env` lifecycle mismatches during `docker compose exec` and `docker compose down`, a destructive recursive `chown` in `scripts/install.sh`, missing manifest cache refresh on web wizard commit, volume editor data corruption, and the write-once mismatch between `secrets.js` and `secrets.rs`.

| Severity / Category                 | Count  | IDs                                           |
| ----------------------------------- | ------ | --------------------------------------------- |
| Critical                            | 1      | F-01 (Resolved)                               |
| High (incl. Operational / High)     | 8      | F-02 - F-09 (F-02 - F-09 Resolved)            |
| Medium (incl. Operational / Medium) | 15     | F-10 - F-24 (F-10 - F-23 Resolved; F-24 Open) |
| Low / Operational / Documentation   | 22     | F-25 - F-46 (F-25 - F-46 Resolved)            |
| **Total**                           | **46** | **F-01 - F-46**                               |

---

## Findings

### F-01 [Critical] Backup runner cannot read restricted app data

- **Status:** Resolved (pending live verification)
- **Affected:** `homelab-d` systemd unit, `crates/hl-backup/src/snapshot.rs`
- **Evidence:**
  - `homelab-d` runs as `User=homelab` (`999:987`) with an empty `CapabilityBoundingSet=` and `NoNewPrivileges=true`.
  - Running `sudo -u homelab timeout 30 hl-cli backup` fails with `permission denied` on `/srv/homelab/data/forgejo/data/git/.ssh` (`0700 1000:1000`), `/srv/homelab/data/forgejo/data/ssh` (`0700 root:root`), and `/srv/homelab/data/nextcloud/var-www-html/data` (`0770 33:33`).
  - `/srv/homelab/data/nextcloud/var-www-html/config/config.php` (`0640 33:33`) is similarly unreadable.
  - `run_checked` treats exit code `3` (partial read failure) as a hard error.
- **Impact:** Scheduled and `homelab`-user backups fail against live Forgejo and Nextcloud data directories.
- **Remediation:** Do not `chown` app data or ignore exit code `3`. Pick one consistent execution identity:
  1. Run every `restic` subcommand (`init`, `backup`, `forget`, `prune`, `check`, `snapshots`, `restore`) inside a pinned short-lived container mounting `/srv/homelab/data:ro` and `/srv/homelab/staging:ro`; or
  2. Grant `CAP_DAC_READ_SEARCH` in both `CapabilityBoundingSet` and `AmbientCapabilities` on `homelab-d` and route all manual backups through the daemon.
  - _Option 2 caveat:_ `sudo -u homelab hl-cli backup` does **not** inherit `homelab-d`'s ambient `CAP_DAC_READ_SEARCH`, so manual backups under Option 2 must go through `POST /api/backup` / the web UI (or a new daemon IPC endpoint).
- **Verification:** Backups complete cleanly without `permission denied` errors or `root`-owned Restic artifacts (see F-09).
- **Resolution (local):** `deploy/homelab-d.service` now sets `CapabilityBoundingSet=CAP_DAC_READ_SEARCH` and `AmbientCapabilities=CAP_DAC_READ_SEARCH` while keeping `User=homelab` and `NoNewPrivileges=true`; `crates/hl-backup/src/snapshot.rs` exit code `3` handling is unchanged. `docs/STARTUP.md`, `docs/OPERATIONS.md`, and `crates/hl-cli/src/cli.rs` now route manual backups through the daemon. `cargo test -p hl-backup -p homelab-d`, `cargo clippy -p hl-backup -p homelab-d --all-targets -- -D warnings`, `cargo check --workspace`, and `cargo test -p homelab-tests --test deploy_units` passed. Live verification on `m4tt3oserver` still requires installing the unit, `systemctl daemon-reload`, restarting `homelab-d`, confirming `CapEff`/`CapAmb` include `CAP_DAC_READ_SEARCH`, and running a daemon backup.

### F-02 [High] Backup pre-hook deletes `env_file` targets before `docker compose exec`

- **Status:** Resolved (pending live verification)
- **Affected:** `crates/hl-backup/src/snapshot/hook.rs`
- **Evidence:**
  - `consume_stack_env(layout, stack_name)?` reads and immediately deletes `/run/homelab-d/env/<stack>/*.env`.
  - The `database_hook_service` branch then discards `merged` and invokes `docker compose --project-name <stack> -f .../compose.yml exec -T ...` while `compose.yml` still references those exact `env_file:` paths (live host runs Docker Compose `v5.7.0`).
  - _Live check note:_ `sudo -u homelab timeout 30 hl-cli backup` reached `restic` and failed on `permission denied` rather than failing earlier in a pre-hook. That does not disprove F-02 (either no pre-hook ran or Compose `v5.7.0` tolerated missing `env_file:` entries), so keep this Open until tested directly against a stack with both `env_file:` and `database_hook_service`.
- **Impact:** Database backup pre-hooks can fail under Compose `v5.7.0` because required `env_file:` entries are already unlinked before `exec` runs.
- **Remediation:** Keep a `StackEnvGuard` alive across `docker compose exec` instead of unlinking `.env` files beforehand, or pass `required: false` / verify how Compose `v5.7.0` handles missing `env_file:` entries on `exec`.
- **Verification:** Pre-hook `docker compose exec` succeeds against a stack with both `env_file:` and `database_hook_service`, with `/run/homelab-d/env` empty at rest and cleaned up immediately afterward.
- **Resolution (local):** `crates/hl-backup/src/snapshot/hook.rs` now reads stack `.env` files without unlinking them for `database_hook_service` hooks, leaving the caller's `StackEnvGuard` alive across `docker compose exec` and still consuming and removing env files for shell hooks; `tests/tests/backup_hook_env.rs` covers success, failure, and shell cleanup. `cargo test -p homelab-tests --test backup_hook_env --test backup_env --test backup_hook_credentials` passed. Live verification on Docker Compose `v5.7.0` against a stack with `env_file:` and `database_hook_service` remains pending on `m4tt3oserver`.

### F-03 [High] `stop` and `remove` run `docker compose down` without materializing `.env` files

- **Status:** Resolved (pending live verification)
- **Affected:** `crates/homelab-d/src/web/lifecycle.rs`, `crates/homelab-d/src/web/stacks.rs`
- **Evidence:**
  - `lifecycle.rs` only sets `needs_env = true` for `Up` and `Restart`.
  - `stacks::remove` invokes `ComposeAction::Down` without a `StackEnvGuard`.
  - With ephemeral secrets keeping `/run/homelab-d/env` empty at rest, `stop` and `remove` can fail on Docker Compose `v5.7.0` if `compose.yml` declares `env_file:` without `required: false` (same failure class as F-02).
- **Impact:** Stopping or removing stacks via the web console can fail when Compose validates referenced `env_file:` paths.
- **Remediation:** Materialize `StackEnvGuard` for `Down` as well, or confirm Compose `v5.7.0` tolerates missing `env_file:` entries and mark them `required: false` where appropriate.
- **Verification:** `stop` and `remove` succeed with `/run/homelab-d/env` empty before and after execution.
- **Resolution (local):** `crates/homelab-d/src/web/lifecycle.rs` includes `Down` in `needs_env` and shares `materialize_env_guard` with `crates/homelab-d/src/web/stacks.rs`, which now holds a `StackEnvGuard` across `compose down` and drops it on success and error; `tests/tests/web_console/lifecycle_stop.rs`, `tests/tests/web_console/stack_remove_env.rs`, and updated `tests/tests/web_console/stacks.rs` cover both paths. `cargo test -p homelab-tests --test web_console` passed (183 tests). Live Compose `v5.7.0` `stop`/`remove` verification remains pending on `m4tt3oserver`.

### F-04 [High] Recursive `chown` in `scripts/install.sh` breaks live app ownership

- **Status:** Resolved (pending live verification)
- **Affected:** `scripts/install.sh`
- **Evidence:** `find "$ROOT" -path "$ACME_FILE" -prune -o -exec chown -h homelab:homelab {} +` overwrites ownership across all of `/srv/homelab/data/*` if re-run on a populated host.
- **Impact:** Breaks Forgejo (`1000:1000` and `0:0`), Nextcloud (`33:33`), and MariaDB (`999:999`) ownership on re-runs.
- **Remediation:** Exclude `/srv/homelab/data` (except `data/core-ingress/letsencrypt`) and scope recursive `chown` strictly to control-plane directories.
- **Verification:** Re-running `scripts/install.sh` on a populated host leaves app data UID/GID ownership unchanged.
- **Resolution (local):** `scripts/install.sh` now prunes all of `data/*` except the `data/core-ingress/letsencrypt` traversal path while keeping the ACME file excluded, and `tests/tests/deploy_units.rs` asserts the guards. `bash -n scripts/install.sh`, a temporary tree find dry run confirming app data is skipped, and `cargo test -p homelab-tests --test deploy_units` passed. Live re-run verification on `m4tt3oserver` remains pending.

### F-05 [High] Web wizard commit never refreshes daemon manifest cache and drops session early

- **Status:** Resolved (pending live verification)
- **Affected:** `crates/homelab-d/src/web/wizard/commit.rs` (contrast with `crates/homelab-d/src/web/stacks.rs`)
- **Evidence:**
  - After `engine.commit(&identity)`, `commit()` never calls `state.context.refresh_manifest().await`, unlike `stacks::remove`.
  - `state.wizards.lock().await.remove(&id)` drops the session before `load_identity()` and `engine.commit()`.
- **Impact:**
  - Newly committed stacks remain invisible to `GET /api/stacks`, `POST /api/stacks/{stack}/start`, `POST /api/backup`, and `POST /api/secrets/set` until another handler refreshes the cache or `homelab-d` restarts.
  - Any failure during `load_identity()` or `engine.commit()` loses the session (cannot be retried) and leaves `totp_seeds` and `admin_secrets` in memory.
- **Remediation:** Call `state.context.refresh_manifest().await` after commit, validate/load identity before removing the session (or handle cleanup on error), and remove `totp_seeds` and `admin_secrets` on every exit path.
- **Verification:** A newly committed stack appears immediately in `GET /api/stacks` without restarting `homelab-d`, and a simulated `load_identity()` failure preserves retryability or cleans up sensitive in-memory maps.
- **Resolution (local):** `crates/homelab-d/src/web/wizard/commit.rs` clones the session engine for retry-safe commits, loads the identity before removing the session, refreshes the manifest after successful commit, and cleans `totp_seeds` and `admin_secrets` on success, discard, and init-gate rejection; `crates/hl-wizard/src/engine.rs` derives `Clone`, and `crates/homelab-d/src/web.rs` exposes test-only session secret counts and seeding. `tests/tests/web_console/wizard_commit.rs` and `tests/tests/web_console/wizard_commit_cleanup.rs` cover immediate `GET /api/stacks` visibility, identity-failure retry, commit cleanup, and discarded init cleanup. `cargo test -p homelab-d`, `cargo test -p hl-wizard`, `cargo test -p homelab-tests --test web_console` (187 tests), `cargo clippy -p homelab-d -p hl-wizard -p hl-web --all-targets -- -D warnings`, and `cargo check --workspace` passed. Live web console verification on `m4tt3oserver` remains pending.

### F-06 [High] Volume editor promotes Nextcloud placeholder rows into real submitted data

- **Status:** Resolved (pending live verification)
- **Affected:** `crates/hl-web/src/ui/js/features/wizard/volumes.js`, `crates/hl-web/src/ui/js/features/wizard/data-fields.js`, `crates/hl-web/src/ui/js/features/wizard/form.js`
- **Evidence:**
  - `volumes.js` sets `initialText = (existing && existing.value) || spec.value || spec.placeholder || ""`.
  - `form.js` clears `fields` before calling `renderVolumeMapping`, and `data-fields.js` sets only `placeholder` (no `value`).
  - Because `fields.replaceChildren()` runs before `renderVolumeMapping`, `existing` is always `null`, so user-entered rows cannot survive a re-render either.
- **Impact:** Every stack starts with two real Nextcloud mapping rows populated, and `collectServices()` injects `nextcloud` and `nextcloud_db` into the service dropdown.
- **Remediation:** Remove `|| spec.placeholder` from `initialText` so non-prefilled stacks start empty (or load preset-specific default volumes explicitly).
- **Verification:** Opening the volume editor for a non-Nextcloud stack shows zero pre-populated rows and only services belonging to that stack.
- **Resolution (local):** `crates/hl-web/src/ui/js/wizard/volumes.js` no longer reads `spec.placeholder`, starts non-preset stacks with zero rows, and prefills rows only from structured preset `persistent_paths` when present; placeholder hint text remains unchanged. `tests/js/volumes.test.mjs` covers empty non-preset rendering and structured preset rows, and `tests/tests/web_console/wizard_ux.rs` guards against placeholder promotion. `node --test tests/js/*.test.mjs`, `node --check crates/hl-web/src/ui/js/wizard/volumes.js`, and `cargo test -p homelab-tests --test web_console` passed. Live browser verification on `m4tt3oserver` remains pending.

### F-07 [High] Volume editor silently shifts `gid` into `uid` and emits partial empty rows

- **Status:** Resolved (pending live verification)
- **Affected:** `crates/hl-web/src/ui/js/wizard/volumes.js`, `crates/hl-web/src/ui/js/wizard/collect.js`
- **Evidence:**
  - `serializeRow()` runs `COLUMNS.map((column) => values[column]).filter(Boolean).join(" ")`.
  - Leaving `uid` empty while setting `gid` compacts the row into 4 tokens, placing `gid` into the `uid` column; the same shifting occurs if `service`, `container_path`, or `host_subpath` is blank.
  - Clicking "Add mapping" with a candidate `<select>` immediately emits a stray single-token `"<service>"` line in the hidden textarea even when no paths are filled.
- **Impact:** Silent volume specification corruption (wrong ownership IDs or malformed lines submitted to backend).
- **Remediation:** Validate required columns (`service`, `container_path`, `host_subpath`), reject `gid` without `uid`, and stop using `.filter(Boolean)` to compact positional fields.
- **Verification:** Incomplete rows and `gid`-only rows fail validation instead of shifting columns or emitting partial lines.
- **Resolution (local):** `volumes.js` now serializes populated rows strictly by position for 3, 4, or 5 columns, omits blank added rows from the hidden textarea, and exposes `validate(container, hl)`; `collect.js` runs it on step submit and accepts the 4-column uid form. `tests/js/volumes.test.mjs` covers blank add rows, gid-without-uid rejection, partial-row errors, and 3/4/5-column serialization. `node --test tests/js/*.test.mjs`, `node --check` on modified JS, `cargo test -p homelab-tests --test web_console`, `cargo clippy -p hl-cli --all-targets -- -D warnings`, and `cargo check --workspace` passed. Live browser submit verification on `m4tt3oserver` remains pending.

### F-08 [High] `secrets.js` overwrite dialog contradicts write-once backend

- **Status:** Resolved (pending live verification)
- **Affected:** `crates/homelab-d/src/web/secrets.rs`, `crates/hl-web/src/ui/js/features/secrets.js`
- **Evidence:**
  - `POST /api/secrets/set` (`secrets::set`) is strictly write-once and returns HTTP `409` (`code: "key_exists"`, `"secret key '<key>' already exists; rotate it instead of overwriting"`), explaining the `409` observed at `20:07:09 UTC`.
  - `POST /api/secrets/rotate` ignores `body.value` and always generates a 32-char value via `hl_wizard::generate_secret(32)`.
  - The confirmation dialog in `secrets.js` falsely states `"Overwrite secret ... This replaces the stored value. The current value cannot be recovered."`
  - No API or UI path currently exists to replace an existing external secret (e.g., `CF_API_TOKEN`) with a user-supplied value.
- **Impact:** Operators are misled into thinking `set` overwrites existing keys and have no supported path to update externally issued credentials.
- **Remediation:** Update the `set` confirmation dialog to match write-once semantics (or add an explicit overwrite/update mode accepting a user-supplied value on `rotate` or a new endpoint), and handle `409 key_exists` cleanly in the UI. Also add `"key_exists"` guidance (see F-12).
- **Verification:** UI copy matches backend semantics, and external secret replacement either works end-to-end or clearly instructs operators on the supported workflow.
- **Resolution (local):** `secrets.js` confirmation now says "Store secret" and states write-once HTTP `409` behavior without overwrite claims; `409 key_exists` responses show an "Secret key already exists" banner telling operators the value was not overwritten, to use Rotate for daemon-generated secrets, and that replacing an existing key with a user-supplied external value is not supported by this endpoint. `secrets.rs` write-once behavior was left untouched. `tests/js/secrets.test.mjs` verifies the confirmation copy and mocked `409 key_exists` feedback; `node --test tests/js/*.test.mjs` and `node --check` passed. Replacing existing externally issued credentials such as `CF_API_TOKEN` with a user-supplied value remains unsupported until a dedicated API/update mode is approved. Live browser `409` UX verification on `m4tt3oserver` remains pending.

### F-09 [Operational / High] `root` `hl-cli` runs split backup, runtime, and data ownership

- **Status:** Resolved (pending live verification)
- **Affected:** `hl-cli`, `/srv/homelab/backups/restic/`, `/srv/homelab/runtime/stacks/{forgejo,nextcloud}/`, `/srv/homelab/data/nextcloud`
- **Evidence:**
  - Running `sudo hl-cli backup` on `m4tt3oserver` left four `0400 root:root` files inside `/srv/homelab/backups/restic/` (at `20:22 UTC`).
  - Running `hl-cli` as `root` left `compose.yml.previous` owned by `root:root` in `/srv/homelab/runtime/stacks/{forgejo,nextcloud}/` (at `20:28 UTC`).
  - _Disk state already restored:_ `sudo chown homelab:homelab` was run on those six files, and `sudo find /srv/homelab/backups/restic /srv/homelab/staging /srv/homelab/runtime -not -user homelab -ls` returned empty.
  - _Remaining issue:_ `/srv/homelab/data/nextcloud` is still owned by `root:root` (while `/srv/homelab/data/forgejo` is `homelab:homelab`), and mutating `hl-cli` subcommands lack root guards / a single enforced backup identity.
- **Impact:** Split ownership prevents the `homelab` daemon from reading or rotating repository/runtime files written as `root`.
- **Remediation:** Audit all mutating `hl-cli` subcommands for root guards (matching `ensure_not_root` in `add.rs`) and enforce a single backup execution identity (see F-01).
- **Verification:** Mutating `hl-cli` commands either refuse unexpected `root` execution or maintain consistent ownership across `/srv/homelab/backups/restic/` and `/srv/homelab/runtime/stacks/`.
- **Resolution (local):** Added `crates/hl-cli/src/root_guard.rs` with pure `check_not_root_uid(uid)` and shared `ensure_not_root`; `lib.rs` now guards `add`, `resume`, `discard`, `apply`, `rollback`, `restore-bundle`, `secret set`, `secret rotate`, and `backup` (with F-01 daemon `POST /api/backup` / web console guidance in the refusal). Read-only commands (`status`, `plan`, `doctor`, `secret list`, `export-bundle`) and intentionally root-run commands (`init`, `bootstrap`, `wipe`) stay exempt; `add.rs` keeps a wrapper around the shared guard. `tests/tests/cli_workflow/root_guard.rs` covers `uid == 0` rejection, non-zero acceptance, guarded command classification, and backup guidance; `cargo test -p hl-cli`, `cargo test -p homelab-tests --test cli_workflow` (126 tests), `cargo clippy -p hl-cli --all-targets -- -D warnings`, and `cargo check --workspace` passed. On disk, the four Restic files (`20:22 UTC`) and two `compose.yml.previous` files (`20:28 UTC`) were already restored to `homelab:homelab`; pending live checks on `m4tt3oserver` are inspecting top-level `/srv/homelab/data/nextcloud` ownership and confirming `sudo hl-cli <mutating-cmd>` refuses to run.

### F-10 [Medium] 5xx error details are silently discarded from server-side logs

- **Status:** Resolved (pending live verification)
- **Affected:** `crates/homelab-d/src/web/api_error.rs`, `crates/homelab-d/src/web/request_log.rs`, `crates/homelab-d/src/web/backup.rs`
- **Evidence:**
  - `ApiError::from(...)` for `DaemonError`, `BackupError` (`hl_backup::BackupError`), `DockerError`, `SecretsError`, and `StorageError` puts the error message into the JSON response body without emitting `tracing::error!`.
  - `request_log.rs` logs only `method`, `path`, `status`, `duration_ms`, and `error_category`.
  - This explains why journald showed no stderr detail for the two `POST /api/backup` `500` responses.
- **Impact:** Operators cannot diagnose backend `500` failures from journald alone.
- **Remediation:** Emit `tracing::error!` (with redacted message and error code) whenever returning a 5xx response, and consider adding a request/correlation ID to tie HTTP responses to journald entries.
- **Verification:** Triggering a 5xx failure logs a structured `ERROR` entry with the redacted failure detail and error code in journald.
- **Resolution (local):** `crates/homelab-d/src/web/api_error.rs` now emits one structured `tracing::error!` event from `ApiError::into_response` for every 5xx response with `status`, `error_code`, `request_id`, and the unified redacted message, while 4xx responses stay below `ERROR`; `crates/homelab-d/src/web/request_log.rs` scopes a request ID per request, adds an `x-request-id` response header, and includes it in request logs. Added `tests/tests/web_console/api_error_logging.rs` and passed `cargo test -p homelab-d`, `cargo test -p homelab-tests --test web_console` (193 tests), `cargo clippy -p homelab-d --all-targets -- -D warnings`, and `cargo check --workspace`. Live verification on `m4tt3oserver` remains pending: trigger a 5xx (for example `POST /api/backup`), inspect `journalctl -u homelab-d` for the `error_code`, `request_id`, and redacted message, and compare with the response `x-request-id` header.

### F-11 [Medium] Secret redaction inconsistency in error responses

- **Status:** Resolved (pending live verification)
- **Affected:** `crates/homelab-d/src/web/api_error.rs`, `guidance.rs`
- **Evidence:**
  - `IntoResponse` runs `redact_opaque_ids(&self.message)` on `"detail"`, while `"error"` returns the raw unredacted `self.message`.
  - `redact_opaque_ids` masks any 32+ ASCII hex run, which redacts legitimate SHA-256 digests and Restic pack/snapshot IDs while leaving non-hex secret formats (base64, `age1...`) untouched.
- **Impact:** Inconsistent response redaction leaks unredacted text via `"error"`, obscures diagnostic IDs, and misses common non-hex secret encodings.
- **Remediation:** Redact `"error"` with the same helper as `"detail"`, and refine redaction rules if hex IDs should be preserved or non-hex keys caught.
- **Verification:** Both `"error"` and `"detail"` run through the same redaction function, and test cases cover SHA-256/Restic IDs plus base64 and `age1...` strings.
- **Resolution (local):** Added `crates/homelab-d/src/web/api_error/redaction.rs` and removed `redact_opaque_ids` from `guidance.rs`; `ApiError::into_response` now computes one redacted message used for both `"error"` and `"detail"` and for the F-10 server log. Redaction masks bare 32+ hex runs, `AGE-SECRET-KEY-...`, `age1...`, high-entropy base64-like tokens, and armored age blocks while preserving context-qualified `sha256:<hex>`, Restic `data/<2hex>/<64hex>`, `index/<hex>`, `snapshots/<hex>`, `snapshot <hex>`, and `pack <hex>` diagnostics. `tests/tests/web_console/api_error.rs` covers identical fields, secret formats, and diagnostic preservation; local tests and clippy passed. Live verification on `m4tt3oserver` remains pending to confirm error bodies redact secrets while retaining diagnostic IDs.

### F-12 [Medium] Missing `guidance()` arms and overly broad status mappings

- **Status:** Resolved (pending live verification)
- **Affected:** `crates/homelab-d/src/web/api_error.rs`, `crates/homelab-d/src/web/api_error/guidance.rs`, `crates/homelab-d/src/web/stacks.rs`
- **Evidence:**
  - `"key_exists"` (`409`) and `"key_not_found"` (`404`) emitted by `secrets.rs` have no match arms in `guidance.rs`, falling back to generic `409`/`404` guidance.
  - `BackupError` always maps to `500` and `WizardError` always maps to `400`, even when the failure class is opposite (e.g., internal I/O failure during wizard commit).
  - `stacks::list` maps `hl_inspect::preset_catalog` read errors (a server-side problem) to `400 Bad Request` and runs filesystem I/O directly on the async executor.
- **Impact:** Unhelpful fallback guidance and misclassified HTTP status codes obscure client vs. server faults and block the async runtime during catalog reads.
- **Remediation:** Add `guidance()` arms for `"key_exists"` and `"key_not_found"`, map error variants by failure class rather than enum type alone, return `500` for `preset_catalog` read errors, and offload filesystem reads off the async executor.
- **Verification:** Error responses for `key_exists`/`key_not_found` return specific guidance, and internal I/O errors map to 5xx.
- **Resolution (local):** `crates/homelab-d/src/web/api_error/guidance.rs` now returns specific write-once guidance for `key_exists` and `key_not_found`; `crates/homelab-d/src/web/api_error/mapping.rs` classifies `BackupError`, `WizardError`, and nested `Core`/`Secrets`/`Ingress`/`Inspect` variants by failure class (validation/conflict -> 4xx, I/O/internal/subprocess -> 5xx) and `DaemonError::Backup` delegates to that mapping; `crates/homelab-d/src/web/stacks.rs` offloads `preset_catalog` to `spawn_blocking` and maps catalog read errors to `500`. `tests/tests/web_console/api_error.rs` covers guidance and mappings, `tests/tests/web_console/error_mapping.rs` now expects `500` for unreadable wizard journals, and `tests/tests/web_console/api_error.rs` covers `stacks::list` catalog failure returning `500`; local tests, clippy, and workspace check passed. Live verification on `m4tt3oserver` remains pending to confirm real `409 key_exists` and `404 key_not_found` responses show the specific guidance.

### F-13 [Medium] Backup cron schedule runs as a 24h interval from daemon start

- **Status:** Resolved (local verification)
- **Affected:** `crates/homelab-d/src/scheduler/run.rs`, `crates/homelab-d/src/scheduler/cron.rs`
- **Evidence:** `0 3 * * *` is resolved to `seconds=86400` and passed to `interval_at(now + 86400s, 86400s)` rather than firing at `03:00 UTC` via `scheduler/cron.rs`.
- **Impact:** Every daemon restart shifts the daily backup window forward relative to startup time instead of running at `03:00 UTC`.
- **Remediation:** Compute the next matching cron timestamp on each loop iteration instead of using a fixed interval relative to startup time.
- **Verification:** Scheduled backup ticks align to the configured cron wall-clock time (`03:00 UTC`) regardless of daemon start time.
- **Resolution (local):** `crates/homelab-d/src/scheduler/cron.rs` now exposes `next_due_after`, and `crates/homelab-d/src/scheduler/run.rs` computes the next backup deadline from the manifest cron schedule on startup and after every backup tick instead of fixing a 24-hour interval from daemon start. `tests/tests/remediation.rs` covers UTC slot alignment (`02:59:30Z`, exact slot, later same day, next-day advance); offline workspace tests passed.

### F-14 [Medium] Obsolete flat env paths in `scripts/verify-live.sh`

- **Status:** Resolved (local verification)
- **Affected:** `scripts/verify-live.sh` (`L1-ENV-forgejo`, `L1-ENV-nextcloud`), `crates/hl-secrets/src/service_env.rs`
- **Evidence:** `scripts/verify-live.sh` checks `/run/homelab-d/env/<stack>.env`, whereas `service_env.rs` and the live compose files use per-service paths (`/run/homelab-d/env/<stack>/<service>.env`) and `.use_ephemeral_secrets()` keeps `/run/homelab-d/env` empty at rest.
- **Impact:** Live verification reports false results against an obsolete path layout.
- **Remediation:** Update `L1-ENV-*` checks to match the per-service layout and verify that `/run/homelab-d/env` has mode `0700` with no stale plaintext `.env` files left behind at rest.
- **Verification:** `scripts/verify-live.sh` validates `/run/homelab-d/env` mode `0700` and emptiness at rest.
- **Resolution (local):** `scripts/verify-live.sh` replaces the obsolete flat `<stack>.env` checks with an `L1-ENV-DIR` mode `0700` check and per-stack scans for stale plaintext `*.env` files anywhere under the runtime env directory without reading their contents. `tests/tests/verify_live.rs` fixtures and stubs cover nested stale `.env` rejection and non-`0700` directory rejection; verify-live tests passed locally.

### F-15 [Medium] "All services" log snapshot ignores timestamps across stacks

- **Status:** Resolved (local verification)
- **Affected:** `crates/homelab-d/src/web/logs/snapshot.rs`
- **Evidence:** When `stack` is omitted, `collect()` reverses the sorted stack list and stops as soon as `entries.len() == keep`. Prepending with `push_front` orders entries by stack name rather than timestamp.
- **Impact:** A single active stack late in the alphabet can hide every earlier stack, and returned entries are not ordered chronologically.
- **Remediation:** Merge entries from all stack log files by timestamp before applying `keep` and setting `truncated`.
- **Verification:** With two active stacks, an "All services" snapshot interleaves entries chronologically and respects `keep` across all stacks.
- **Resolution (local):** `crates/homelab-d/src/web/logs/snapshot.rs` now collects bounded per-stack tails, merges them with a stable chronological sort, then applies the global `keep` cap and computes `truncated` from both per-stack and global drops. `tests/tests/web_console/log_query.rs` verifies chronological interleaving and global truncation across stacks; tests passed locally.

### F-16 [Medium] Log snapshot and stream inconsistencies

- **Status:** Resolved (local verification)
- **Affected:** `crates/homelab-d/src/web/logs.rs`, `snapshot.rs`, `stream.rs`, `crates/hl-web/src/ui/js/features/logs.js`, `logs-panel.js`
- **Evidence:**
  - `snapshot.rs` truncates oversized lines (`> 64 KiB`) inside `Scanner::process` before `process_line` runs, contradicting its own comment about redacting full lines before truncation.
  - `stream.rs` uses a different line cap (`256 KiB`) and drops oversized lines completely instead of keeping trailing bytes.
  - `stream.rs` emits `"{ts} [{severity}] {message}"` (omitting `stack` and `container`), while `logs-panel.js` formats snapshots as `"{ts} {stack} {severity} {message}"`.
  - `stream.rs` builds `Redactor::from_context` once when opening the SSE stream, so secrets added or rotated while the stream stays open are not redacted until reconnect.
  - `stream.rs` `TailReader::poll` silently collapses missing files, metadata errors, seek errors, and read errors into empty output.
  - `logs.rs` silently falls back to `Severity::Info` for unrecognized `level` query values instead of returning `400`.
  - `logs.js` throws `new Error(response.status + " " + response.statusText)` on non-2xx `/api/logs/stream` responses instead of using `hl.parseErrorBody` / the 6-key JSON schema.
- **Impact:** Inconsistent log formatting, truncation/redaction blind spots (especially during live secret rotation), silent tail failures, and degraded error parsing.
- **Remediation:** Align line limits and redaction ordering across `snapshot.rs` and `stream.rs`, include `stack` in SSE payloads (or unify formatting), refresh the redactor when secrets change, log/surface `TailReader::poll` errors, reject unknown `level` values with `400`, and parse non-2xx stream errors with `hl.parseErrorBody`.
- **Verification:** Snapshot and stream outputs match format, cap, and redaction behavior, and invalid `level` returns HTTP `400`.
- **Resolution (local):** Shared `shape.rs` helpers redact full lines before applying the 64 KiB trailing-byte cap, and stream/snapshot now format `timestamp stack [container] severity message`. Stream snapshots refresh the redactor through `RedactorCache` when vault metadata changes, surface `TailReader` errors through `tracing::warn!`, reject unknown `level` values with structured HTTP `400`, and parse non-2xx stream responses through `hl.parseErrorBody` and the six-key schema. `logs-panel.js` includes the container column. New and updated tests cover shared line caps, trailing bytes, redaction across reads and rotation, chronological snapshots, invalid levels, and JS error parsing; all local tests passed.

### F-17 [Medium] Wizard commit, back, and guard UX defects

- **Status:** Resolved (local verification)
- **Affected:** `crates/hl-web/src/ui/js/features/wizard/session.js`, `form.js`
- **Evidence:**
  - `form.js` states `"Commit the session to apply it."` even though `POST /api/wizard/{id}/commit` only writes the vault and manifest and does not deploy containers.
  - `session.js` `commitSession()` dumps raw JSON to `#wizard-output` and unconditionally shows `"Session committed."` even when `value.warnings` is non-empty.
  - `session.js` `guarded()` invokes `refreshPending()` without `await` inside `startSession`, `abortSession`, and `commitSession`; any `#wizard-pending button` nodes replaced mid-flight fall outside the captured `buttons` NodeList.
  - `session.js` `reset()` never clears or hides `#wizard-debug` or `#wizard-debug-json`.
  - `session.js` `stepBack()` calls `clearStepErrors()` only after success rather than before the request.
- **Impact:** Misleading deploy wording, hidden commit warnings, unguarded pending-session buttons during async transitions, and stale debug/error output.
- **Remediation:** Update copy to reflect vault/manifest commit only, render formatted warnings when `value.warnings` is non-empty, `await refreshPending()` before releasing/re-capturing guards, clear/hide `#wizard-debug` and `#wizard-debug-json` in `reset()` (do **not** clear `#wizard-output` inside `reset()`, since `abortSession()` and `commitSession()` print their final output right before calling `reset()`), and call `clearStepErrors()` before sending the `stepBack()` request.
- **Verification:** Warnings appear prominently on commit, `reset()` clears debug panels while preserving final commit/abort output, and pending buttons stay disabled until refresh settles.
- **Resolution (local):** `form.js` now describes writing the vault and manifest only. `session.js` renders explicit commit warnings without dumping raw JSON, reports warning counts in the toast, awaits `refreshPending()` in start/abort/commit so guards cover refresh, clears and hides the debug panels in `reset()` without clearing `#wizard-output`, and clears step errors before `stepBack()` sends its request. `tests/js/wizard.test.mjs` and `tests/tests/web_console/wizard_ux.rs` cover these behaviors; Node and Rust tests passed locally.

### F-18 [Medium] Rotate key helper race condition

- **Status:** Resolved (pending live verification)
- **Affected:** `crates/hl-web/src/ui/js/features/secrets.js`
- **Evidence:** `refreshAll()` fires `loadSecrets()` and `loadStackNames()` concurrently. `loadStackNames()` calls `renderStackOptions()`, which replaces `<select>` options without calling `refreshKeyHelper()`.
- **Impact:** If `loadSecrets()` resolves first, the rotate key helper dropdown stays empty until the user manually changes the stack dropdown.
- **Remediation:** Call `refreshKeyHelper()` at the end of `loadStackNames()` (after `renderStackOptions()`).
- **Verification:** Rotate key helper populates deterministically regardless of fetch completion order.
- **Resolution (local):** `loadStackNames()` now calls `refreshKeyHelper()` immediately after `renderStackOptions()`, and `renderInventory()` still refreshes the helper when secrets resolve last. `tests/js/secrets.test.mjs` covers both fetch completion orders; `node --test tests/js/*.test.mjs` (24 passed) and `node --check` passed. Live check on `m4tt3oserver` still requires opening the Secrets tab and confirming the rotate key helper populates without manually changing the stack dropdown.

### F-19 [Medium] Stack lifecycle buttons lack live state and misplace `.stack-actions`

- **Status:** Resolved (pending live verification)
- **Affected:** `crates/hl-web/src/ui/js/features/stacks.js`, `stacks-actions.js`, `crates/hl-web/src/ui/css/components.css`, `crates/homelab-d/src/web/stacks.rs`, `lifecycle.rs`
- **Evidence:**
  - `stacks.js` applies class `stack-actions` (`display: inline-flex`) directly onto the `<td>` instead of an inner `<div>` as `components.css` specifies, risking misaligned cell borders and height.
  - `runStackAction()` only shows a toast and never calls `refreshStacks()`, and `GET /api/stacks` returns no live container state (`running`/`stopped`/`healthy`).
  - `restart` invokes `docker compose restart`, which does not reload updated `env_file` values or recreate containers; `up` or `apply` is required after rotating secrets.
  - _Interaction with F-37:_ Calling `refreshStacks()` inside `runStackAction()` will also fire the noisy `"N stack(s) listed."` info toast (F-37) right after the action toast unless F-37 is fixed or `refreshStacks()` supports a silent refresh mode.
- **Impact:** Nothing changes visually in the row after clicking Start/Stop/Restart, table cell borders/height can break, and operators may assume `restart` reloads rotated secrets.
- **Remediation:** Move `.stack-actions` onto an inner `<div>` inside the `<td>`, call a silent `refreshStacks()` in `runStackAction()`, expose live container state on `GET /api/stacks`, and clarify (in UI or docs) that secret rotation requires `up`/`apply` rather than `restart`.
- **Verification:** Table cell borders align cleanly, and row status updates visibly after lifecycle actions without spamming a redundant info toast.
- **Resolution (local):** `stacks.js` now places `.stack-actions` on an inner `<div>`, renders a live `status` badge column (added safely after existing columns), and supports `refreshAll({ silent: true })`; `stacks-actions.js` refreshes silently after successful lifecycle actions and adds a restart title explaining it does not reload rotated secrets or updated `env_file` values and to use Start (up) or Apply to recreate containers; `crates/hl-web/src/ui/index.html` repeats that clarification. `crates/homelab-d/src/web/stacks.rs` adds the `status` field via `crates/homelab-d/src/health/state.rs`, which reuses Docker Compose `ps` and `docker inspect` in `spawn_blocking` and degrades to `"unknown"` on any failure. `tests/tests/web_console/stacks_status.rs`, `tests/js/stacks.test.mjs`, and `tests/js/stacks-actions.test.mjs` pass, along with `cargo test -p homelab-tests --test web_console` (202 passed), clippy, and workspace check. Live checks on `m4tt3oserver` still require confirming table cell alignment, `GET /api/stacks` live status values, Start/Stop/Restart row refresh, and the restart tooltip text.

### F-20 [Medium] Async cancellation releases `vault_guard` while `spawn_blocking` keeps writing

- **Status:** Resolved (local verification)
- **Affected:** `crates/homelab-d/src/web/secrets.rs`, `crates/homelab-d/src/web/stacks.rs`, `crates/homelab-d/src/web/wizard/commit.rs`
- **Evidence:** `vault_guard` is held around `tokio::task::spawn_blocking(...).await`.
- **Impact:** If the HTTP request future is cancelled or dropped mid-call, `vault_guard` unlocks immediately while the blocking thread continues writing the vault or manifest, risking concurrent writes.
- **Remediation:** Move lock ownership (`Arc<Mutex>` owned guard) inside the blocking task, or execute mutations inside a non-cancellable spawned task.
- **Verification:** Cancelling a client request mid-mutation does not allow a second writer to acquire the lock until the blocking write finishes.
- **Resolution (local):** `crates/homelab-d/src/web.rs` stores `vault_lock` as `Arc<tokio::sync::Mutex<()>>`, and the set/rotate handlers in `secrets.rs`, both manifest removal and ingress finalize writes in `stacks.rs`, and `wizard/commit.rs` now acquire `lock_owned()` and move the owned guard into each `spawn_blocking` closure so cancellation cannot unlock early. `tests/tests/web_console/vault_lock_cancel.rs` verifies an aborted request keeps a second acquirer blocked until the blocking task finishes; local tests, clippy, and workspace check passed. No live-only check is required beyond deploying the updated daemon.

### F-21 [Medium] Audit log gaps on wizard commit and failed backups

- **Status:** Resolved (pending live verification)
- **Affected:** `crates/homelab-d/src/web/wizard/commit.rs`, `crates/homelab-d/src/web/backup.rs`
- **Evidence:** `wizard::commit` appends no audit event (and captures no `actor_header`), and `backup::run` only audits successes, not failed runs.
- **Impact:** Incomplete audit trail for state-changing commits and failing backups.
- **Remediation:** Capture `actor_header` and append an audit event in `wizard::commit`, and audit failed backup runs in `backup::run`.
- **Verification:** Both wizard commits and failed web backups emit structured audit events.
- **Resolution (local):** Added `AuditKind::WizardCommit` in `crates/hl-ipc/src/audit.rs` and a matching journal filter option in `crates/hl-web/src/ui/index.html`; `wizard/commit.rs` now captures `actor_header` and appends a `wizard-commit` event with actor, stack name, and warning count after manifest refresh. `backup/run` now audits failed runs as `backup` events with the actor and redacted error message via `ApiError::redacted_message()`. Added `tests/tests/web_console/audit_coverage.rs` covering both paths; `cargo test -p hl-ipc -p homelab-d`, `cargo test -p homelab-tests --test web_console` (204 passed), clippy, workspace check, and `cargo xtask arch` passed. Live verification on `m4tt3oserver` remains pending to inspect journald/events.jsonl after a wizard commit and a failed backup.

### F-22 [Medium] `stacks::remove` leaves vault secrets and risks partial state

- **Status:** Resolved (pending live verification)
- **Affected:** `crates/homelab-d/src/web/stacks.rs`
- **Evidence:**
  - `remove()` stops containers before re-reading and validating the updated manifest.
  - It removes only `.env` files, leaving stack keys inside the vault and intentionally leaving `/srv/homelab/data/<stack>` and `/srv/homelab/runtime/stacks/<stack>` intact without explaining that in the UI confirmation modal.
  - CLI writers do not share `state.vault_lock`, leaving a narrow TOCTOU window.
- **Impact:** A post-`down` validation failure leaves containers stopped while the stack remains configured, and operators may misinterpret what Remove deletes.
- **Remediation:** Re-read and validate the updated manifest before stopping containers, explicitly explain retained data/runtime/vault state in the Remove confirmation modal, and document or coordinate locking with CLI writers.
- **Verification:** Confirmation modal states what is retained, and manifest validation failures abort before running `compose down`.
- **Resolution (local):** `stacks.rs` now refreshes and validates the manifest with the stack removed before materializing env or running `compose down` and repeats the validated refresh before writing after stop; `stacks-actions.js` removal confirmation states that `data/<stack>`, `runtime/stacks/<stack>`, and vault secret keys are retained; `docs/STARTUP.md` documents retained state and the CLI writer lock caveat. Added `tests/tests/web_console/stacks.rs` pre-stop validation failure coverage and `tests/js/stacks-actions.test.mjs` confirmation copy coverage. `node --test tests/js/*.test.mjs` (25 passed), `cargo test -p homelab-tests --test web_console` (205 passed), clippy, workspace check, and `cargo xtask arch` passed. Live browser confirmation and removal checks remain pending on `m4tt3oserver`.

### F-23 [Medium] `verify_cloudflare` runs before checking wizard session

- **Status:** Resolved (local verification)
- **Affected:** `crates/homelab-d/src/web/wizard/step.rs`
- **Evidence:**
  - Submitting `CloudflareCredentials` triggers a live Cloudflare `verify_zone()` network call even if `session_id` is expired, missing, or belongs to a different flow.
  - If Phase 3 rejects the event after tunnel creation, the freshly created tunnel is orphaned (warning logged only).
- **Impact:** Unnecessary external API calls on invalid sessions and potential orphaned Cloudflare tunnels on late rejection.
- **Remediation:** Validate `session_id` and flow state before calling `verify_zone()`, and clean up (or surface operator recovery instructions for) tunnels created before a Phase 3 rejection.
- **Verification:** Invalid `session_id` requests fail immediately with zero outbound Cloudflare calls.
- **Resolution (local):** `step.rs` now validates session existence, matching flow, and current `CloudflareSetup` step before calling `verify_cloudflare()`. Phase 3 rejections after tunnel creation now both log a warning and append operator recovery instructions naming the orphaned tunnel to the HTTP error message via `ApiError::append_message()`. Added `tunnel_setup_cloudflare.rs` coverage for missing session, wrong flow, and wrong step all returning before Cloudflare verification; `cargo test -p homelab-d`, `cargo test -p homelab-tests --test web_console` (206 passed), clippy, workspace check, and `cargo xtask arch` passed.

### F-24 [Operational / Medium] Accidental host UID/GID `999` collision on MariaDB data

- **Status:** Open
- **Affected:** `/srv/homelab/data/nextcloud/var-lib-mysql`
- **Evidence:** MariaDB data is readable by `homelab` only because container UID `999` collides with host `homelab` (`999`), and GID `999` collides with `systemd-journal` (subdirectories are `0700`, top-level files are `0660`).
- **Impact:** Backups cannot safely rely on this accidental collision, and `systemd-journal` group overlap widens host read/write exposure.
- **Remediation:** Do not rely on the UID/GID `999` collision for backups. Evaluate `user:` / UID remapping or explicit backup isolation.
- **Verification:** Backup mechanism works independently of host UID `999`, and host group access to `var-lib-mysql` is reviewed.
- **Docs note:** Mitigation and the live `m4tt3oserver` verification checklist are documented in `docs/OPERATIONS.md` Section 6.7 (MariaDB UID/GID 999 Collision). Status stays Open until the live server checks are run.

### F-25 [Low] Dead `"Deploy"` button reference in wizard hint

- **Status:** Resolved (local verification)
- **Evidence:** `data-fields.js` `auto_deploy` hint tells users to `"run Deploy from the Stacks panel, which asks for a current TOTP code"`, but `stacks.js` / `stacks-actions.js` only implement `start`, `stop`, `restart`, `update`, and `remove`.
- **Remediation:** Update hint text to reference the actual available action(s).
- **Resolution (local):** `crates/hl-web/src/ui/js/wizard/data-fields.js` now tells operators to use Start on the stack row or run Apply from the Apply panel after review. Added `tests/tests/web_console/wizard_copy.rs` (registered in `web_console.rs`) asserting the new copy and absence of the removed Deploy reference. `node --test tests/js/*.test.mjs` (25 passed), `node --check`, `cargo test -p homelab-tests --test web_console --offline wizard_copy`, clippy, workspace check, and `cargo xtask arch` passed.

### F-26 [Low] Dead toggle condition in `form.js`

- **Status:** Resolved (local verification)
- **Evidence:** `form.classList.toggle("hidden", !state.currentStep && specs.length > 0)` is always `false` when `!state.currentStep` because `data.FIELDS[null]` is `undefined` (`specs` is `[]`).
- **Remediation:** Remove the dead condition or fix it to match the intended visibility logic.
- **Resolution (local):** Split the shared field builders into `crates/hl-web/src/ui/js/wizard/form-fields.js` (registered in `assets.rs` and `index.html`) to bring `form.js` under the 250-line cap, and changed its visibility toggle to `form.classList.toggle("hidden", !state.currentStep)`. Added `tests/js/form.test.mjs` covering the visibility condition; `node --test tests/js/*.test.mjs` (26 passed), `node --check`, `cargo test -p homelab-tests --test web_console --offline wizard_ux`, clippy, workspace check, and `cargo xtask arch` passed.

### F-27 [Low] Stepping back to `service-selection` loses non-preset selections

- **Status:** Resolved (local verification)
- **Evidence:** `checksField()` in `form.js` only pre-checks `presetServices`, ignoring `state.selectedServices`.
- **Remediation:** Restore checked state from `state.selectedServices` when populated.
- **Resolution (local):** `checksField()` now in `form-fields.js` uses `state.selectedServices` when non-empty and falls back to preset service defaults otherwise. Added `tests/js/form.test.mjs` coverage for restored manual selections and preset fallback; `node --test tests/js/*.test.mjs` (27 passed), `node --check`, workspace check, and `cargo xtask arch` passed.

### F-28 [Low] Password input missing `autocomplete="new-password"`

- **Status:** Resolved (local verification)
- **Evidence:** Unlike `special.js`, `textInput()` in `form.js` sets no `autocomplete` attribute on password fields.
- **Remediation:** Set `autocomplete="new-password"` on password inputs in `form.js`.
- **Resolution (local):** `textInput()` in `crates/hl-web/src/ui/js/wizard/form.js` now sets `input.autocomplete = "new-password"` for password fields. Added a `tests/js/form.test.mjs` regression assertion; `node --test tests/js/*.test.mjs` (28 passed), `node --check`, workspace check, and `cargo xtask arch` passed.

### F-29 [Low] Hint renders above password inputs

- **Status:** Resolved (local verification)
- **Evidence:** `renderSecretField()` in `special.js` appends `.hint` before creating `.password-input-row` and moving `input` inside it, placing the hint above the input instead of below it.
- **Remediation:** Append `.hint` after `.password-input-row`.
- **Resolution (local):** `renderSecretField()` in `crates/hl-web/src/ui/js/wizard/special.js` now appends `.hint` after the password input row. Added `tests/js/special.test.mjs` asserting hint ordering; `node --test tests/js/*.test.mjs` (29 passed), `node --check`, workspace check, and `cargo xtask arch` passed.

### F-30 [Low] Non-password generatable fields lack flex row and place `Generate` below `.hint`

- **Status:** Resolved (local verification)
- **Evidence:** In `special.js`, when `input.type !== "password"` and `spec.generatable` is true, `wrapper.appendChild(generateButton(...))` runs _after_ appending `.hint`, placing the button physically beneath the hint text rather than beside the input.
- **Remediation:** Wrap the input and `Generate` button in a consistent flex row container above `.hint`.
- **Resolution (local):** `renderSecretField()` in `crates/hl-web/src/ui/js/wizard/special.js` now wraps non-password generatable inputs and their Generate button in `.password-input-row` above the hint. Added `tests/js/special.test.mjs` coverage asserting the row contains input and Generate in order before the hint; `node --test tests/js/*.test.mjs` (30 passed), `node --check`, workspace check, and `cargo xtask arch` passed.

### F-31 [Low] Accessibility mismatch on required asterisk

- **Status:** Resolved (local verification)
- **Evidence:** `renderSecretField()` in `special.js` appends `<span class="req">*</span>` without `aria-hidden="true"`, unlike `form.js`.
- **Remediation:** Add `aria-hidden="true"` to the asterisk span in `special.js`.
- **Resolution (local):** `renderSecretField()` in `crates/hl-web/src/ui/js/wizard/special.js` now sets `aria-hidden="true"` on the required marker span. Added `tests/js/special.test.mjs` assertion; `node --test tests/js/*.test.mjs` (31 passed), `node --check`, workspace check, and `cargo xtask arch` passed.

### F-32 [Low] Backup hook hint contradicts auto-fill behavior

- **Status:** Resolved (local verification)
- **Evidence:** `data-fields.js` says `"a button above fills this field with it"`, while `form.js` calls `prefillBackupHook()` unconditionally on render whenever the input is blank, making the button useful only after clearing it manually.
- **Remediation:** Align the hint copy with auto-fill behavior or restrict prefilling to explicit button click.
- **Resolution (local):** `crates/hl-web/src/ui/js/wizard/data-fields.js` now states that a recommended preset hook is filled automatically and the button restores it after editing. Added `tests/tests/web_console/wizard_copy.rs` coverage; `node --test tests/js/*.test.mjs` (31 passed), `node --check`, `cargo test -p homelab-tests --test web_console --offline wizard_copy`, clippy, workspace check, and `cargo xtask arch` passed.

### F-33 [Low] Stale textarea wording in `volume-mapping` hint

- **Status:** Resolved (local verification)
- **Evidence:** `data-fields.js` hint says `"One mapping per line: ..."` even though `volumes.js` replaces the textarea with a row editor.
- **Remediation:** Update hint wording to match the row editor UI.
- **Resolution (local):** The `volume-mapping` hint in `crates/hl-web/src/ui/js/wizard/data-fields.js` now describes the row editor fields (service, container path, host subpath, optional uid/gid). Added `tests/tests/web_console/wizard_copy.rs` coverage; `node --test tests/js/*.test.mjs` (31 passed), `node --check`, `cargo test -p homelab-tests --test web_console --offline wizard_copy`, clippy, workspace check, and `cargo xtask arch` passed.

### F-34 [Low] Whitespace and `uid`/`gid`/space-path validation gaps

- **Status:** Resolved (local verification)
- **Evidence:**
  - `secrets.js` checks `if (!value)` without `.trim()`, letting whitespace-only values hit server `400`.
  - `volumes.js` sets `inputMode="numeric"` on `uid`/`gid` without integer validation and uses `split(/\s+/)`, which breaks paths containing spaces.
- **Remediation:** Trim before checking emptiness in `secrets.js`; validate integer `uid`/`gid` and handle spaces in paths (or reject them explicitly with clear feedback) in `volumes.js`.
- **Resolution (local):** `secrets.js` now rejects whitespace-only values with `value.trim()` before calling the API while preserving the submitted value otherwise. `volumes.js` validation now rejects whitespace in service/path columns with an explicit message and requires `uid`/`gid` to be whole numbers in `0..=4294967295`. Added `tests/js/secrets.test.mjs` whitespace coverage and `tests/js/volumes-validation.test.mjs` edge-case coverage; `node --test tests/js/*.test.mjs` (33 passed), `node --check`, workspace check, and `cargo xtask arch` passed.

### F-35 [Low] Secrets clear, sign-out scrub, and inventory lifecycle defects

- **Status:** Resolved (local verification)
- **Affected:** `crates/hl-web/src/ui/js/auth/auth.js`, `crates/hl-web/src/ui/js/features/secrets.js`, `crates/homelab-d/src/web/secrets.rs`, `stacks.js`
- **Evidence:**
  - `SESSION_SENSITIVE_INPUT_IDS` in `auth.js` omits `#password-output` (where `stacks.js` writes generated passwords); verify whether `hlAuthScrub.clear()` handles it (see Unverified Items).
  - `secrets.js` `clear()` does not empty `#secrets-list` or `#secrets-output` directly (relies on `hlAuthScrub.clear()`).
  - `window.hlSecrets` is reassigned from a factory function to `{ clear }` after init, so calling `clear()` before init would fail.
  - `secrets.rs` `list()` calls `hl_secrets::with_vault` without acquiring `state.vault_lock`.
  - `secrets.rs` `rotate()` audit message says `"run apply to rematerialize .env files"`, misstating the ephemeral `.env` lifecycle.
- **Remediation:** Add `#password-output` to `SESSION_SENSITIVE_INPUT_IDS`, clear `#secrets-list`/`#secrets-output` directly in `secrets.js` `clear()`, keep `window.hlSecrets.clear` safe prior to init, acquire `state.vault_lock` in `secrets.rs` `list()`, and update the `rotate()` audit message.
- **Resolution (local):** Added `password-output` to `SESSION_SENSITIVE_INPUT_IDS` in `auth.js`; `secrets.js` now has a top-level DOM scrub attached as `window.hlSecrets.clear` before init and called directly from the initialized `clear()` to empty `#secrets-list` and `#secrets-output`; `secrets.rs` `list()` now holds `state.vault_lock` across the blocking vault read; and the rotate audit message now says to restart or redeploy affected stacks to materialize the scoped `.env`. Added `tests/js/secrets-clear.test.mjs` and `tests/tests/web_console/secret_lifecycle.rs` (registered in `web_console.rs`); `node --test tests/js/*.test.mjs` (36 passed), `node --check`, full `web_console` test suite (211 passed), clippy, workspace check, and `cargo xtask arch` passed.

### F-36 [Low] Fragile TOTP error substring match

- **Status:** Resolved (local verification)
- **Evidence:** `isRejectedTotp()` in `session.js` matches the exact string `"TOTP verification failed: invalid TOTP code"` and `code === "invalid_request"` instead of a dedicated backend error code (e.g., `"invalid_totp"`).
- **Remediation:** Emit a dedicated backend error code (such as `"invalid_totp"`) and match on `code` in `session.js`.
- **Resolution (local):** `crates/homelab-d/src/web/api_error/mapping.rs` now emits the dedicated `"invalid_totp"` error code for invalid TOTP validation failures, and `isRejectedTotp()` in `crates/hl-web/src/ui/js/wizard/session.js` matches on `error.code === "invalid_totp"` instead of the exact message substring; `tests/js/wizard.test.mjs` pins the code-based contract. Verification passed: `cargo test -p homelab-d --offline`, `cargo test -p homelab-tests --test web_console --offline` (213 passed), `cargo clippy -p homelab-d --all-targets -- -D warnings`, `cargo xtask arch`, `node --check crates/hl-web/src/ui/js/wizard/session.js`, and `node --test tests/js/*.test.mjs` (72 passed).

### F-37 [Low] API client, table layout, toast, and minor UI defects

- **Status:** Resolved (local; pending live verification on m4tt3oserver)
- **Affected:** `api.js`, `logs-panel.js`, `stacks.js`, `components.css`, `session.js`, `logs/inventory.rs`, `secrets.js`
- **Evidence:**
  - `api.js` `buildInit()` checks `init.headers["Content-Type"]` case-sensitively, and `parseResponseBody()` silently turns invalid 2xx JSON into `{}`.
  - `logs-panel.js` `loadSnapshot()` does not return the `hl.withBusy(...)` promise.
  - `stacks.js` does not wrap its tables in `<div class="table-scroll">` (unlike `routes.js`), and `components.css` targets `#view-stacks .data-table td:nth-child(3)` and `#presets-table .data-table td:nth-child(2)` by hardcoded column index.
  - `stacks.js` `generatePassword()` lacks a client-side `hl.isAuthenticated()` guard, and tab refreshes emit repetitive info toasts (`"N stack(s) listed."`, `"N preset(s) listed."`, `"Routes loaded."`, `"Secret key names listed."`).
  - `session.js` `abortSession()` prints raw JSON to `#wizard-output`.
  - `logs/inventory.rs` only lists stacks that already have `.log` files, hiding newly configured stacks from the dropdown.
  - `secrets.js` hardcodes `"NEXTCLOUD_ADMIN_PASSWORD"` as the admin rotate placeholder example.
- **Remediation:** Address each minor cleanup independently alongside related module edits (see Unverified Items for verifying HTML `.table-scroll` wrappers).
- **Resolution (local):** All sub-items are fixed locally, including the final one: `secrets.js` now uses the generic `"SECRET_KEY_NAME"` example for the admin rotate Key placeholder instead of `"NEXTCLOUD_ADMIN_PASSWORD"`, and `tests/js/secrets.test.mjs` pins the generic placeholder. Verified: `node --test tests/js/*.test.mjs` (50 passed), `node --check` on `secrets.js`. Live browser verification on `m4tt3oserver` remains pending.

### F-38 [Low] Cloudflare key hint consistency

- **Status:** Resolved (local)
- **Affected:** `data-fields.js`, `validate.js`, `crates/homelab-d/src/web/wizard/step.rs`
- **Evidence:**
  - `cloudflare-setup` in `data-fields.js` asks for 3 keys (`CF_API_TOKEN`, `CF_ACCOUNT_ID`, `CF_ZONE_ID`).
  - `cloudflare-credentials` in `data-fields.js` asked for 4 keys (adding `CF_TUNNEL_ID`), and `CF_REQUIRED_KEYS` in `validate.js` enforced the same 4 keys on the client.
  - `verify_cloudflare()` in `step.rs` checks only `CF_API_TOKEN`, `CF_ACCOUNT_ID`, and `CF_ZONE_ID`; `into_event()` passes the submitted secrets through with `verified: true` and does not require `CF_TUNNEL_ID`.
- **Remediation:** Confirm `into_event()` matches `data-fields.js` (see Unverified Items) and align the required keys and hint text across both steps.
- **Resolution (local):** `CF_TUNNEL_ID` is not required by the credential step; it is optional here and is collected later by the separate `tunnel-setup` step. The `cloudflare-credentials` placeholder and hint in `data-fields.js` now list only `CF_API_TOKEN`, `CF_ACCOUNT_ID`, and `CF_ZONE_ID`, and `CF_REQUIRED_KEYS` in `validate.js` now enforces exactly those three keys so the client mirror matches `verify_cloudflare()`. Added `tests/js/cloudflare-keys.test.mjs` to pin the three-key contract. Verified: `node --test tests/js/*.test.mjs` (47 passed), `node --check` on both modules, `cargo test -p homelab-d --offline`, `cargo test -p homelab-tests --test web_console --offline` (212 passed, including `web_cloudflare_setup_requires_three_keys_not_tunnel_id`), `cargo clippy -p homelab-d --all-targets -- -D warnings`, `cargo check --workspace --offline`, and `cargo xtask arch`.

### F-39 [Operational / Low] Tailscale-only DNS discoverability for `forgejo.m4tt3o.dev`

- **Status:** Resolved (docs; pending live DNS/hosts and Forgejo install on m4tt3oserver)
- **Affected:** Tailscale / DNS config, wizard/console UX
- **Evidence:** Routing and isolation work as designed (`HTTP 200` on `100.72.232.96:443`, `404` on `websecure`), but `NXDOMAIN` occurs because no Tailscale Split DNS or Cloudflare record exists for `forgejo.m4tt3o.dev`.
- **Remediation:** Add a private DNS record or Windows hosts entry and complete Forgejo's initial install wizard, or have the console/wizard display the required `hosts` / DNS instruction after adding a `tailscale`-tier stack.
- **Resolution (docs):** `docs/STARTUP.md` Section 6.1 now documents how to reach `tailscale`-tier stacks without Split DNS or Cloudflare records: a per-device hosts entry mapping `<tailscale-ip> <subdomain>.<root-domain>` on Windows and Linux, or tailnet-wide Tailscale Split DNS with a nameserver and an address record for `forgejo.m4tt3o.dev`. The `tailscale` exposure-tier bullet in Section 6 cross-references the new section. Documentation only; no Rust, JS, CSS, HTML, or shell code changed. Live steps remain pending on `m4tt3oserver`: apply the hosts entry or Split DNS nameserver and record, then complete the Forgejo initial install wizard. A console or wizard hint that prints the resolution instruction after a `tailscale`-tier add remains a separate code task outside this change.

### F-40 [Documentation / Low] Stale `FINDINGS.md` artifact

- **Status:** Resolved (by replacing `FINDINGS.md` with this report)
- **Evidence:** The prior `FINDINGS.md` predated current live state (Forgejo `17.0.5` on `tailscale` healthy at install page; Nextcloud live and pinned to `nextcloud:35.0.4@sha256:...`).
- **Remediation:** Replaced with this compiled report.

### F-41 [Documentation / Low] CLI vs. Web TOTP parity undocumented

- **Status:** Resolved (local)
- **Affected:** `crates/homelab-d/src/web/backup.rs`, `hl-cli backup`
- **Evidence:** `hl-cli backup` is prompt-free by design, while web `POST /api/backup` requires a 6-digit TOTP code (matching `hl-cli backup export` and admin secret mutations); this does not change CLI behavior.
- **Remediation:** Document this split clearly if intentional, or align CLI and web TOTP requirements.
- **Resolution (local):** The split is intentional, so it is now documented instead of aligned. `docs/OPERATIONS.md` Section 6.6 "Operator TOTP Requirements (CLI vs. Web)" lists every operation that requires a current 6-digit TOTP code (`hl-cli export-bundle`, `hl-cli bootstrap`, `hl-cli restore-bundle`, `hl-cli secret set`/`rotate` in Admin scope, web `POST /api/backup`, web admin-scope `POST /api/secrets/set` and `/rotate`, web stack update, rollback, restore, and remove) and every prompt-free operation (`hl-cli backup`, `hl-cli secret list`, web secret inventory and snapshot listing), with source references verified against `crates/hl-cli/src/commands/backup.rs`, `crates/hl-cli/src/commands/secret.rs`, `crates/hl-cli/src/commands/restore.rs`, `crates/homelab-d/src/web/backup.rs`, `crates/homelab-d/src/web/secrets.rs`, and `crates/homelab-d/src/web.rs`. Sections 1.1 and 3.1 cross-reference the new section. Documentation only; no Rust, JS, CSS, HTML, or shell code changed.

### F-42 [Low] `special.js` omits `input.required = true` on required preset secrets

- **Status:** Resolved (local; pending live verification on m4tt3oserver)
- **Affected:** `crates/hl-web/src/ui/js/features/wizard/special.js`
- **Evidence:** `renderSecretField()` draws the red `*` marker when `spec.required` is true, but `secretInput()` never sets `input.required = true` (or `aria-required`). In contrast, `form.js` explicitly enforces `required = true` on its text, select, and textarea controls.
- **Remediation:** Set `input.required = true` (when `spec.required` is true) in `secretInput()` so native constraint validation matches the visual marker and `form.js`.
- **Resolution (local):** `secretInput()` in `crates/hl-web/src/ui/js/wizard/special.js` now sets `input.required = true` and `input.setAttribute("aria-required", "true")` when `spec.required` is true, so native constraint validation matches the visual `*` marker and `form.js`. Added a targeted test in `tests/js/special.test.mjs` confirming required preset secrets set both attributes while optional secrets set neither; `node --test tests/js/*.test.mjs` (51 passed) and `node --check crates/hl-web/src/ui/js/wizard/special.js` passed. Live browser verification on `m4tt3oserver` remains pending.

### F-43 [Low] Missing `<label>` associations across `form.js` and `volumes.js`

- **Status:** Resolved (local; pending live verification on m4tt3oserver)
- **Affected:** `crates/hl-web/src/ui/js/features/wizard/form.js`, `crates/hl-web/src/ui/js/features/wizard/volumes.js`
- **Evidence:**
  - Unlike `special.js` (which sets `label.htmlFor = input.id`), `form.js`'s `appendLabel()` sets no `htmlFor`, and `linesField`/`selectField`/`textInput`/checkbox controls have no `id` (and are not wrapped in `<label>`).
  - `checksField` also lacks `<fieldset>`/`<legend>` or `aria-required` despite `spec.required: true`.
  - In `volumes.js`, `.volume-head` headers are plain `<span>` elements and row controls have no `<label>` or `aria-label` (only the Remove button does).
- **Remediation:** Assign stable `id` + `htmlFor` pairs in `form.js`, wrap `checksField` in `<fieldset>`/`<legend>`, and add `aria-label` attributes (or proper column associations) to row inputs in `volumes.js`.
- **Resolution (local):** The `form.js` sub-items were already fixed in `crates/hl-web/src/ui/js/wizard/form-fields.js`: `appendLabel()` links labels via `htmlFor` to stable `wizard-field-<name>` ids on text, select, lines, and checkbox controls, and `checksField()` renders a `fieldset`/`legend` with `aria-required` for required check groups. The `volumes.js` sub-item is now fixed: `serviceControl()` and `buildRow()` set descriptive `aria-label` attributes on every row control (service, container_path, host_subpath, uid, gid), so screen readers announce each column without relying on the `.volume-head` header spans. Added a targeted test in `tests/js/volumes.test.mjs` asserting all row controls carry non-empty `aria-label` values; `node --test tests/js/*.test.mjs` (54 passed) and `node --check crates/hl-web/src/ui/js/wizard/volumes.js` passed. Live browser verification on `m4tt3oserver` remains pending.

### F-44 [Low] `tunnel-setup` mode switching state leak and `published_port` edge case

- **Status:** Resolved (local; pending live verification on m4tt3oserver)
- **Affected:** `crates/hl-web/src/ui/js/features/wizard/form.js`, `crates/hl-web/src/ui/js/features/wizard/data-fields.js`
- **Evidence:**
  - In `attachTunnelModeSelect()`, if `GET /api/wizard/<id>/tunnels` fails when switching to `reuse`, `modeSelect.value` stays `"reuse"` while `tunnel_id` remains a text `<input>`. Switching back to `create` or `manual` builds a fresh bare `<input type="text" data-name="tunnel_id">`, and all four `tunnel-setup` fields stay visible regardless of selected `mode`.
  - For a preset stack with no discovered ports, `input.readOnly = Boolean(state.presetName)` combined with `spec.required: true` renders an uneditable, empty required `published_port` field. `published_port` also sets no `min`/`max` (`1`-`65535`).
- **Remediation:** Revert or clearly indicate failure state on `tunnel-setup` fetch error, preserve attributes / toggle field visibility by `mode`, only set `readOnly` on `published_port` when a port was actually discovered, and add `min="1"` / `max="65535"`.
- **Resolution (local):** The `tunnel-setup` sub-item was already fixed by the earlier mode-select rework: `attachTunnelModeSelect()` in `crates/hl-web/src/ui/js/wizard/form.js` reverts the mode select on a failed reuse fetch, ignores stale responses via a request counter, swaps the tunnel id control between select and input while preserving id, `aria-label`, and `dataset.name`, and toggles field visibility per mode; `tests/js/tunnel-mode.test.mjs` covers all of those behaviors. The `published_port` sub-item is now fixed: `textInput()` in `crates/hl-web/src/ui/js/wizard/form.js` sets `min="1"` and `max="65535"` attributes on the port field, matching `validatePort()` in `validate.js`, and sets `input.readOnly` to `true` only when `state.presetName` is set and a discovered port value actually exists, so a preset stack with no discovered ports keeps the required field editable. Added targeted tests in `tests/js/form.test.mjs` covering the min/max bounds, preset lock with a discovered port, and preset with no discovered ports staying editable; `node --test tests/js/*.test.mjs` (63 passed) and `node --check crates/hl-web/src/ui/js/wizard/form.js` passed. Live browser verification on `m4tt3oserver` remains pending.

### F-45 [Low] `#wizard-back` enabled without session, `#load-pending` unguarded, and missing `currentStep` guard

- **Status:** Resolved (local; pending live verification on m4tt3oserver)
- **Affected:** `crates/hl-web/src/ui/js/features/wizard/session.js`
- **Evidence:**
  - Only `abortButton` and `commitButton` are disabled when `!state.sessionId`; `#wizard-back` stays clickable and hits `requireSession()`.
  - `guarded()` excludes `#load-pending`, so clicking it mid-flight can replace `#wizard-pending button` nodes during an active request.
  - `handleStepSubmit()` does not guard `if (!state.currentStep) return;` before calling `collect()`.
- **Remediation:** Disable `#wizard-back` when `!state.sessionId`, include `#load-pending` in `guarded()` (or disable it while busy), and return early in `handleStepSubmit()` when `!state.currentStep`.
- **Resolution (local):** The `#wizard-back` and `#load-pending` sub-items were already fixed by the busy-state rework: `session.js` disables `#wizard-back` at startup and in `reset()` until a session starts, and the `guarded()` selector now includes `#load-pending`, so the button disables while any wizard action is in flight. The `currentStep` sub-item is now fixed: `handleStepSubmit()` returns early when `!state.currentStep`, before `collect()` runs, so a stale submit event on a completed session no longer builds or posts a step payload. Added a targeted test in `tests/js/wizard.test.mjs` driving the form submit listener with a complete session and asserting `collect()` never runs and no step request is posted; `node --test tests/js/*.test.mjs` (65 passed) and `node --check crates/hl-web/src/ui/js/wizard/session.js` passed. Live browser verification on `m4tt3oserver` remains pending.

### F-46 [Low] `volumes.js` `serviceControl()` mutates the shared `candidates` array

- **Status:** Resolved (local; pending live verification on m4tt3oserver)
- **Affected:** `crates/hl-web/src/ui/js/features/wizard/volumes.js`
- **Evidence:** `if (value && !candidates.includes(value)) candidates.push(value);` modifies `candidates` in place, leaking an unknown service name from one row into subsequent rows' dropdowns and future `"Add mapping"` rows.
- **Remediation:** Build a shallow copy (`const options = value && !candidates.includes(value) ? [...candidates, value] : candidates;`) per row instead of mutating `candidates`.
- **Resolution (local):** `serviceControl()` now builds a per-row shallow copy of the shared candidate list (`const options = candidates.slice();`) and appends an out-of-list service value to that copy, so the select-building loop iterates `options` and never mutates the shared `candidates` array. `collectServices()` already folds every initial-row service into the candidate list, so the mutating branch is defensive in the current flow, but the copy hardens it against future regressions. Added a targeted test in `tests/js/volumes.test.mjs` asserting an out-of-list service value stays in its own row select and does not leak into subsequently added rows, plus a source-level guard pinning the non-mutating copy; `node --test tests/js/*.test.mjs` (66 passed) and `node --check crates/hl-web/src/ui/js/wizard/volumes.js` passed. Live browser verification on `m4tt3oserver` remains pending.

---

## Verified Healthy Components

- **Installed binaries:** `/usr/local/bin/{hl-cli,homelab-d}` match `target/release/` byte-for-byte.
- **Stack button wiring & middleware order:** All five lifecycle buttons (`start`, `stop`, `restart`, `update`, `remove`) are wired properly, and Axum middleware order in `crates/homelab-d/src/web/router.rs` is correct (`log_http_requests` outermost, `structured_errors` middle, `authorize` innermost).
- **Tailscale routing isolation:** `forgejo.m4tt3o.dev` returns `HTTP 200` on `100.72.232.96:443` and `404` on `websecure`.
- **Safe DOM construction in wizard JS:** None of the five inspected wizard JS files use `innerHTML`; DOM construction consistently goes through `hl.el()`, `textContent`, `createTextNode()`, and `replaceChildren()`.
- **Live stack baseline:** Forgejo `17.0.5` is healthy at its install page on `tailscale` (`sqlite3` at `/data/gitea/gitea.db`, self-registration disabled); Nextcloud is live and pinned to `nextcloud:35.0.4@sha256:...`.

---

## Unverified Items & Pre-Fix Audit Checks

- **`hlAuthScrub.clear()` and in-memory wizard secrets (related to F-35):** Confirm `hlAuthScrub.clear()` clears `#password-output`, `#secrets-list`, `#secrets-output`, and `#wizard-fields` (which hold generated `secret_key`, `otpauth_uri`, `web_api_token`, and `github_webhook_secret`) on sign-out and session timeout. Also verify whether `window.hlWizardState.details` is cleared, since `session.js` registers no sign-out/clear callback (only `hl.registerRefresher("onboarding", refreshPending)`).
- **Wizard `describe()` secret echoing:** Inspect `describe()` in `crates/homelab-d/src/web/wizard/` to confirm it never echoes secret fields back into `value.details` for `cloudflare-setup`, `cloudflare-credentials`, `tunnel-setup`, or `scoped-secrets`, since `isSecretStep()` in `form.js` only suppresses `#wizard-debug-json` for `totp-enrollment`, `master-key-backup`, and `admin-credentials`.
- **`env_guard.rs` and HTML wrappers (related to F-02, F-03, F-37):** Inspect `crates/hl-secrets/src/env_guard.rs` to confirm `Drop` behavior and error logging when unlinking ephemeral `.env` directories, and verify whether `#stacks-table` and `#presets-table` wrappers in HTML include `.table-scroll`.
- **`into_event` for `CF_TUNNEL_ID` (related to F-38):** Resolved. `verify_cloudflare()` in `crates/homelab-d/src/web/wizard/step.rs` requires only `CF_API_TOKEN`, `CF_ACCOUNT_ID`, and `CF_ZONE_ID`, and `into_event()` passes the submitted secrets through with `verified: true` without requiring `CF_TUNNEL_ID`. `CF_TUNNEL_ID` is optional on `cloudflare-credentials` and is collected later by the separate `tunnel-setup` step, so the `data-fields.js` hints and `validate.js` required-key list now match the backend contract.
- **Six uninspected wizard JS modules:** Referenced by the five attached wizard JS files, but not included in the inspected snapshot:
  - `crates/hl-web/src/ui/js/features/wizard/data.js` (creates `window.hlWizardData`)
  - `crates/hl-web/src/ui/js/features/wizard/source.js` (verify `state.presetName` is cleared when stepping back from a preset to git/image)
  - `crates/hl-web/src/ui/js/features/wizard/collect.js` (verify how `volumes`, `scoped-secrets`, and `selectedServices` are collected and validated)
  - `crates/hl-web/src/ui/js/features/wizard/pending.js` (verify whether resuming an interrupted `add-stack` session restores `state.presetName` and `state.selectedServices`)
  - `crates/hl-web/src/ui/js/features/wizard/field-controls.js` (password visibility/copy controls)
  - `crates/hl-web/src/ui/js/features/wizard/password.js` (client-side secret generator entropy/source, e.g., `crypto.getRandomValues` vs. `Math.random`)

---

## Deduplication & Revision Notes

- **F-01 - F-41 baseline:** Retains the prior merge of the triage summary and consolidated backlog (including `F-05` manifest refresh/early session drop, `F-03` missing `.env` materialization on `down`, `F-10`/`F-11` split for 5xx logging and redaction, `F-08` write-once `secrets.js` vs. `F-12` `guidance.rs`, `F-15` `push_front` ordering, `F-19` `.stack-actions`, `F-22` retention notes, `F-35` `#password-output` scrub, and `F-41` TOTP parity).
- **Corrections applied:**
  - Updated **F-09** to reflect that the four Restic files and two `compose.yml.previous` files were already `chown`ed back to `homelab:homelab`.
  - Added the `CAP_DAC_READ_SEARCH` inheritance caveat to **F-01** Option 2 and the live-check note to **F-02**.
  - Moved `stepBack()` `clearStepErrors()` timing from **F-37** into **F-17** and noted not to clear `#wizard-output` inside `reset()`.
  - Cross-referenced the **F-19** / **F-37** toast interaction.
  - Added the `cloudflare-setup` (3 keys) vs. `cloudflare-credentials` (4 keys) comparison to **F-38**.
  - Marked **F-40** as `Resolved` and added Forgejo `17.0.5` details to the header baseline.
- **New findings added:** **F-42** (`special.js` missing `input.required`), **F-43** (label/`aria-label` associations across `form.js` and `volumes.js`), **F-44** (`tunnel-setup` mode switching + `published_port` edge case), **F-45** (`#wizard-back` / `#load-pending` / `currentStep` guard gaps), and **F-46** (`volumes.js` shared `candidates` mutation).
