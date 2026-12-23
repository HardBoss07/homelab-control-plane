# Code Review Audit: Issues Found

## Overview & Scope

These eight diff parts introduce:

- `hl-cli wipe` (planner, executor, path guards, host operations, report rendering, and tests)
- Fail-closed Cloudflare Access (`access_emails` wizard step, journal resume compatibility, internal console proxy on `172.17.0.1:8443`, and `deploy/homelab-d.service` wiring)
- `ufw` / Restic readiness helpers (`crates/hl-cli/src/firewall.rs`)
- Shared vendored preset catalog, secret specs, and safe password generation (`crates/hl-inspect/src/presets/`)
- ACME file ownership repair (`crates/hl-core/src/layout/acme.rs` and `tests/tests/core_acme.rs`)
- Bind-mount validation and pre-creation (`crates/hl-docker/src/bind_mounts.rs` and `tests/tests/docker_bind_mounts.rs`)
- Modularized web console UI (`core.js`, `wizard-data.js`, `panels.js`, `styles.css`) and parity endpoints (`apply`, `lifecycle`, `stacks`, `secrets`, `doctor`, `plan`, `backup`, `presets`, `structured`, `wizard/pending`)
- Updated `verify-live`, `restore-drill.sh`, `example.homelab.toml`, documentation, and integration test suites

### Coverage Status

All previously missing files from the `parts 1-5` snapshot have now been reviewed in `parts 5-8`, including:

- `crates/hl-inspect/src/presets/builtin/secrets.rs` (complete)
- `crates/hl-web/src/ui/wizard-data.js`
- `crates/hl-web/src/ui/core.js`
- `crates/hl-web/src/ui/panels.js`
- `crates/hl-cli/src/commands/doctor/probe.rs`
- `crates/hl-cli/src/firewall.rs`
- `crates/hl-cli/src/wipe/exec.rs`
- `crates/hl-cli/src/wipe/model.rs`
- `crates/hl-docker/src/bind_mounts.rs`
- `crates/homelab-d/src/web/{apply,lifecycle,stacks,structured}.rs`

---

## High Severity Issues

### 1. Symlink-following privilege escalation & silent chown failure in ACME repair

- [x] **Status:** Fixed: `crates/hl-core/src/layout/acme.rs`; `cargo test -p homelab-tests --test core_acme` passed (5 passed)

- **File:** `crates/hl-core/src/layout/acme.rs`
- **Functions:** `ensure_acme_file`, `repair_acme_file`
- **Issues:**
  - Uses `fs::metadata` (which follows symlinks) before calling `chown` and `set_permissions` when running as root, creating a symlink-following escalation risk.
  - Silently returns `Ok(())` without chowning if `user_uid_gid(HOMELAB_USER)` returns `None`.
  - Reports `"owned by root"` for any non-root `PermissionDenied` failure, even when the file is owned by a different non-`homelab` user.
- **Recommended Fix:**
  - Replace `fs::metadata(&path)` with `fs::symlink_metadata(&path)` in `ensure_acme_file`. If the path is a symlink, return a clear error without calling `chown` or `set_permissions`.
  - In `repair_acme_file`, return an error if `meta.uid() == 0` and `user_uid_gid(HOMELAB_USER)` returns `None`.
  - Only emit `"is owned by root"` when `meta.uid() == 0`; otherwise include the actual UID or generic ownership wording.

### 2. Interrupted wizard journal deleted on rejected resume & mutex held across disk I/O

- [x] **Status:** Fixed: `crates/homelab-d/src/web/wizard/pending.rs`, `crates/homelab-d/src/web/sessions.rs`; `cargo check -p homelab-d` passed

- **File:** `crates/homelab-d/src/web/wizard/pending.rs`
- **Function:** `resume`
- **Issues:**
  - When `state.wizards.lock().await.insert(...)` returns `Err(engine)` (session cap reached, returning `429`), it calls `engine.discard()?`, permanently deleting the interrupted transaction journal from disk on a rejected resume request.
  - In Rust 2024 edition, the `MutexGuard` from `if let` remains held across that blocking disk I/O.
  - Does not guard against resuming a session ID that is already active in memory.
- **Recommended Fix:**
  - Do not call `engine.discard()?` when the session cap is hit (`429`); leave the journal intact on disk so the operator can retry later.
  - Drop the `state.wizards` mutex guard before any blocking filesystem call or return.
  - Reject resuming a session ID that is already active in `state.wizards` with `409 Conflict`.

### 3. Real UID vs. effective UID mismatch & duplicated parser

- [x] **Status:** Fixed: `crates/hl-core/src/host.rs`, `crates/hl-cli/src/commands/wipe.rs`; `cargo check -p hl-cli` passed

- **Files:** `crates/hl-core/src/host.rs` (`process_is_root`), `crates/hl-cli/src/commands/wipe.rs` (`effective_uid_is_root`)
- **Issues:**
  - `process_is_root()` checks `.nth(1)` (real UID) on `/proc/self/status`'s `Uid:` line.
  - `effective_uid_is_root()` duplicates the parser and checks `.nth(2)` (effective UID).
  - Privilege checks such as `chown` in `acme.rs` require effective UID (`nth(2)`).
- **Recommended Fix:**
  - Fix `hl_core::host::process_is_root()` to inspect the effective UID (`split_whitespace().nth(2)`).
  - Remove the duplicate `effective_uid_is_root()` from `wipe.rs` and reuse `hl_core::host::process_is_root()`.

### 4. Contradictory `access_emails` documentation & wizard prompt

- [x] **Status:** Fixed: `crates/hl-cli/src/wizard/init.rs`, `docs/STARTUP.md`; `cargo check -p hl-cli` passed and wording verified with grep

- **Files:** `crates/hl-cli/src/wizard/init.rs` (`AccessEmails`), `docs/STARTUP.md` (Step 10)
- **Issues:**
  - Both still state that skipping `access_emails` allows any account on the node domain to reach `control.<domain>`.
  - This directly contradicts the new fail-closed behavior implemented in `hl-ingress`, `cloudflare/client/access.rs`, `manifest.rs`, `scheduler.rs`, `example.homelab.toml`, `verify-live.sh`, and `access_fail_closed.rs`, where an empty list creates no Access policy and denies every request.
- **Recommended Fix:**
  - Update both the wizard warning and `docs/STARTUP.md` Section 4 Step 10 to clearly state that an empty `access_emails` list fails closed and denies all requests to `control.<domain>` until emails are configured.

### 5. Unsafe secret rotation placeholder & TOTP window burned on invalid requests

- [x] **Status:** Fixed: `crates/hl-web/src/ui/index.html`, `crates/homelab-d/src/web/secrets.rs`, `tests/tests/web_console/parity_secrets.rs`; `cargo test -p homelab-tests --test web_console parity` passed (8 passed)

- **Files:** `crates/hl-web/src/ui/index.html` (`view-secrets` Rotate form), `crates/homelab-d/src/web/secrets.rs` (`rotate`)
- **Issues:**
  - The Rotate form placeholder suggests `CF_API_TOKEN`, even though `POST /api/secrets/rotate` overwrites the stored key with a random generated password and never returns it. Using it on `CF_API_TOKEN` breaks Cloudflare ingress; using it on `WEB_API_TOKEN` locks out the operator.
  - On the server, `rotate()` calls `verify_totp()` before validating `key` and `scope`, burning a valid 6-digit TOTP window on typos or invalid inputs.
- **Recommended Fix:**
  - Replace `placeholder="CF_API_TOKEN"` with a safe generatable secret example (e.g., `NEXTCLOUD_ADMIN_PASSWORD` or `DB_PASSWORD`) and add a warning that rotation generates a random replacement value and never returns it.
  - Validate `body.key` and resolve `scope` **before** calling `verify_totp(&state, code).await?`. Add a regression test in `tests/tests/web_console/parity.rs`.

### 6. Command injection via `sh -c` with unescaped user-supplied Restic path

- [x] **Status:** Fixed: `crates/hl-cli/src/firewall.rs`, `tests/tests/cli_workflow/firewall.rs`; `cargo test -p homelab-tests --test cli_workflow firewall` passed (9 passed)

- **File:** `crates/hl-cli/src/firewall.rs`
- **Functions:** `create_dir`, `run_sh`, `prepare_commands`, `prepare_restic`
- **Issues:**
  - `prepare_commands(path)` interpolates the user-entered Restic repository path directly into shell command strings (`install -d -m 0700 {path}`, `chown homelab:homelab {path}`).
  - When running as root, `create_dir(path)` passes those unescaped strings to `Command::new("sh").args(["-c", command])`.
  - A repository path containing spaces or shell metacharacters (e.g., `/backups/$(...)`, backticks, or `;`) executes arbitrary commands as root during `hl-cli init`.
- **Recommended Fix:**
  - Execute `install` and `chown` directly with `Command::new("install").args(["-d", "-m", "0700", path])` and `Command::new("chown").args(["homelab:homelab", path])` (or use `std::fs::create_dir_all` + `set_permissions` + `chown`), never `sh -c`.
  - Quote the path in `prepare_commands()` when printing manual `sudo` instructions for non-root users.

---

## Medium Severity Issues

### 7. Loose `ufw` rule parsing accepts wrong direction, protocol, interface, and IP prefixes

- [x] **Status:** Fixed: `crates/hl-cli/src/firewall/ufw.rs`, `tests/tests/cli_workflow/firewall.rs`; `cargo test -p homelab-tests --test cli_workflow firewall` passed (14 passed)

- **File:** `crates/hl-cli/src/firewall/ufw.rs`
- **Functions:** `is_allow`, `mentions_port`, `console_allowed`, `webhook_allowed`, `internal_console_allowed`
- **Issues:**
  - `console_allowed()` accepts a Docker-bridge-only rule (`172.17.0.1 8443 ALLOW 172.16.0.0/12`), silently dropping the `tailscale0` rule from `missing_rules()`.
  - `is_allow()` matches `ALLOW OUT`.
  - `mentions_port()` ignores `/udp` vs `/tcp`.
  - `.contains(BRIDGE_GATEWAY)` matches prefixes like `172.17.0.10`.
- **Recommended Fix:**
  - Parse rule lines properly so `is_allow` matches only inbound allow (`ALLOW` / `ALLOW IN`), `mentions_port` verifies TCP (`<port>` or `<port>/tcp`), address matching uses whole tokens, and `console_allowed` requires `tailscale0` or an unrestricted non-bridge allow on `8443/tcp`.
  - Add unit tests in `tests/tests/cli_workflow/firewall.rs` covering each edge case.

### 8. Prefix-based container matching excludes unrelated containers during wipe

- [x] **Status:** Fixed: `crates/hl-cli/src/wipe/plan.rs`, `tests/tests/wipe_workflow/plan.rs`; `cargo test -p homelab-tests --test wipe_workflow plan` passed (6 passed)

- **File:** `crates/hl-cli/src/wipe/plan.rs`
- **Function:** `is_tracked_container`
- **Issues:**
  - Filters `proxy-net` attachments using `name.strip_prefix(&stack.project)` followed by `-` or `_`.
  - An unrelated container named `app-other` or `web_debug` gets excluded as if it belonged to stack `app` or `web`.
- **Recommended Fix:**
  - Match exact container names (trimming any leading `/`) against `stack.containers`, which is already populated from Compose project labels in `discovery.rs`.

### 9. Compose override precedence inversion, missing-file fallback, ignored volumes, and missing `TAILSCALE_IP`

- [x] **Status:** Fixed: `crates/hl-cli/src/wipe/host.rs` (preserved config-file order, filtered missing files, volume fallback, verified `deploy/core-ingress/compose.yml` interpolation and passed `TAILSCALE_IP`); `cargo check -p hl-cli` and `cargo test -p homelab-tests --test wipe_workflow` passed (12 passed)

- **File:** `crates/hl-cli/src/wipe/host.rs`
- **Functions:** `managed_projects`, `compose_down`, `remove_project_containers`
- **Issues:**
  - Stores Compose config files in a `BTreeSet<PathBuf>`, sorting `compose.override.yml` before `compose.yml` (`'o' < 'y'`) and inverting override precedence.
  - Only falls back to `remove_project_containers()` when `stack.files.is_empty()`, rather than when referenced files are missing on disk.
  - Ignores `remove_volumes` in the `remove_project_containers()` fallback.
  - Runs `docker compose down` without setting `TAILSCALE_IP` in the environment (unlike `docs/OPERATIONS.md` Section 3.2).
- **Recommended Fix:**
  - Preserve original Compose file ordering from `com.docker.compose.project.config_files` (deduplicate without alphabetical sorting).
  - Filter `stack.files` to existing files on disk; fall back if none exist.
  - When `remove_volumes` is true in the fallback, remove volumes labeled `com.docker.compose.project={project}` (or return a clear error).
  - Verify `deploy/core-ingress/compose.yml` and pass `TAILSCALE_IP` in the command environment if required during teardown.

### 10. Incomplete `/api/doctor` checks & wrong HTTP status for `JoinError`

- [x] **Status:** Fixed: `crates/homelab-d/src/web/doctor.rs`, `crates/hl-web/src/ui/index.html`; mapped `JoinError` via `DaemonError::Task` to 500 and chose the scoped documentation path (host-filesystem + vault checks only, with UI/doc wording updated); `cargo test -p homelab-tests --test web_console parity::doctor` passed (1 passed)

- **File:** `crates/homelab-d/src/web/doctor.rs`
- **Issues:**
  - Claims to mirror `hl-cli doctor` but only runs 3 checks (`root layout`, `identity key`, `vault decryption`), omitting `daemon binary`, loopback `/healthz`, `internal console guard`, and `webhook reachability`.
  - Maps a `spawn_blocking` `JoinError` to `400 Bad Request` instead of `500` via `DaemonError::Task`.
- **Recommended Fix:**
  - Map `JoinError` to `ApiError::from(DaemonError::Task(error.to_string()))` (`500`).
  - Either align the check list with `hl-cli doctor` or update the doc comment and UI description to accurately state that it runs host-filesystem and vault checks only.

### 11. Unserialized vault mutations, unnecessary plaintext clones, and sync vault decryption on async thread

- [x] **Status:** Fixed: `crates/homelab-d/src/web.rs`, `crates/homelab-d/src/web/secrets.rs`, `crates/homelab-d/src/web/plan.rs`, `crates/homelab-d/src/web/wizard.rs` (serialized vault mutations with `WebState.vault_lock`, moved `Zeroizing<String>` without extra clones and rejected whitespace-only values, moved plan vault decryption into `spawn_blocking` without cloning vault); `cargo test -p homelab-tests --test web_console` passed (65 passed)

- **Files:** `crates/homelab-d/src/web/secrets.rs` (`set`, `rotate`), `crates/homelab-d/src/web/plan.rs` (`build`)
- **Issues:**
  - Concurrent `load_vault`/`save_vault` calls in `secrets.rs` lack visible serialization, risking a lost-update race.
  - `set()` clones plaintext `body.value: Option<String>` instead of moving a `Zeroizing<String>`, and permits whitespace-only values.
  - `plan.rs` calls `with_vault_value(VaultData::clone)` synchronously on the async handler thread instead of inside `spawn_blocking`, and clones admin secrets it never uses.
- **Recommended Fix:**
  - Serialize vault read-modify-write mutations using an existing vault/context lock.
  - Wrap `body.value` in `Zeroizing<String>` and avoid extra plaintext clones.
  - Move vault decryption inside `spawn_blocking` in `plan.rs` and avoid cloning unused admin secrets.

### 12. False-positive `PASS` in `L1-BACKUP-DROPIN`

- [x] **Status:** Fixed: `scripts/verify-live.sh` (missing drop-in now reports `SKIP` with vault-inspection caveat); `bash -n scripts/verify-live.sh` passed (shellcheck not installed)

- **File:** `scripts/verify-live.sh`
- **Check:** `L1-BACKUP-DROPIN`
- **Issues:**
  - Reports `PASS "no drop-in needed (remote repository or managed-root path)"` whenever `[backup]` is enabled and `restic-path.conf` is absent, even though the script cannot verify whether the vault-stored repository is a local path outside `/srv/homelab`.
- **Recommended Fix:**
  - Change that branch to `SKIP` (or unverified) with a clear note explaining why it cannot be verified without inspecting the vault.

### 13. Missing save confirmation for `GITHUB_WEBHOOK_SECRET`

- [x] **Status:** Fixed: `crates/hl-cli/src/wizard/init.rs` (added save-confirmation prompt matching `WEB_API_TOKEN`; kept `docs/STARTUP.md` Step 9 wording accurate); `cargo check -p hl-cli` passed

- **File:** `crates/hl-cli/src/wizard/init.rs` (`AdminCredentials`)
- **Issues:**
  - Displays `GITHUB_WEBHOOK_SECRET` via `prompt.message(...)` without asking for save confirmation, contradicting `docs/STARTUP.md` Section 4 Step 9 (`"shown once, confirm to save"`).
- **Recommended Fix:**
  - Either add a save-confirmation prompt for `GITHUB_WEBHOOK_SECRET` matching `WEB_API_TOKEN`, or adjust Step 9's wording in `docs/STARTUP.md`.

### 14. Missing `ensure_bind_mount_dirs` in `/api/lifecycle` `start`/`restart` & symlink-following `exists()` check

- [x] **Status:** Fixed: `crates/homelab-d/src/web/lifecycle.rs`, `crates/hl-docker/src/bind_mounts.rs`, `tests/tests/docker_bind_mounts.rs`; `cargo test -p homelab-tests --test docker_bind_mounts` passed (8 passed) and `cargo check -p homelab-d` passed

- **Files:** `crates/homelab-d/src/web/lifecycle.rs`, `crates/hl-docker/src/bind_mounts.rs`
- **Issues:**
  - `lifecycle::start` and `lifecycle::restart` invoke `hl_docker::run_compose` directly without calling `ensure_bind_mount_dirs`, unlike `DockerDeployer::deploy` and `hl-cli apply`.
  - In `bind_mounts.rs`, `ensure_bind_mount_dirs` does not reject a symlink leaf inside `data_dir` pointing to an existing directory outside `data_dir` if `longest_existing_ancestor` returns the symlink path whose `canonicalize()` differs (note: it checks `canonicalize()` for `longest_existing_ancestor`, which catches it, _but_ `if target.exists()` returns `false` for a dangling symlink, causing `create_dir_all` to fail or behave unexpectedly on dangling symlinks).
  - Also in `bind_mounts.rs`, `ensure_bind_mount_dirs` silently ignores `user_uid_gid` returning `None` even when running as root.
- **Recommended Fix:**
  - Call `hl_docker::ensure_bind_mount_dirs` before `Up` in `lifecycle::start`.
  - In `bind_mounts.rs`, use `symlink_metadata` when checking if a target already exists so dangling symlinks are handled explicitly.

### 15. `remove()` in `stacks.rs` checks `verify_totp` before verifying the stack exists

- [x] **Status:** Fixed: `crates/homelab-d/src/web/stacks.rs`; `cargo test -p homelab-tests --test web_console parity::stack` passed (2 passed)

- **File:** `crates/homelab-d/src/web/stacks.rs`
- **Function:** `remove`
- **Issues:**
  - Calls `verify_totp(&state, &body.code).await?` before looking up `stack` in `manifest.stacks`.
  - Passing a nonexistent stack name burns a valid 6-digit TOTP window before returning `UnknownStack`.
- **Recommended Fix:**
  - Look up `manifest.stacks.get(&stack)` **before** calling `verify_totp(&state, &body.code).await?`.

### 16. `probe::exchange` uses `read_to_string` without bounding response size or disabling keep-alive

- [x] **Status:** Fixed: `crates/hl-cli/src/commands/doctor/probe.rs` (bounded reads via `stream.take(MAX_PROBE_BYTES)`; confirmed all callers in `checks.rs` and `webhook_test.rs` send `Connection: close`); `cargo check -p hl-cli` passed

- **File:** `crates/hl-cli/src/commands/doctor/probe.rs`
- **Function:** `exchange`
- **Issues:**
  - Reads the full HTTP response until EOF using `stream.read_to_string(&mut response)`.
  - If the remote endpoint keeps the connection open (HTTP/1.1 keep-alive without `Connection: close`) or sends a large body, `doctor` either hangs until the 3-second read timeout or allocates unbounded memory.
- **Recommended Fix:**
  - Use `stream.take(MAX_PROBE_BYTES).read_to_string(...)` and ensure callers always send `Connection: close` (or stop reading after the status line/headers when only `status_code` is needed).

---

## Low Severity / Consistency Issues

### 17. Direct `stdin().is_terminal()` call instead of prompt helper

- [x] **Status:** Fixed: `crates/hl-cli/src/service_activation.rs` (uses `prompt.is_interactive()` and removed unused `IsTerminal` import); `cargo check -p hl-cli` passed

- **File:** `crates/hl-cli/src/service_activation.rs`
- **Issue:** Uses `std::io::stdin().is_terminal()` directly instead of `prompt.is_interactive()` added in `prompts.rs`.

### 18. Duplicated `actor_header()` across 5 web handlers

- [x] **Status:** Fixed: `crates/homelab-d/src/web.rs`, `crates/homelab-d/src/web/{apply,backup,lifecycle,secrets,stacks}.rs`, `tests/tests/web_console/parity_secrets.rs` (shared `actor_header()` strips control characters, caps at 64 characters, falls back to `web`, and is reused by all five handlers; the deferred `/api/backup` TOTP gate and backup serialization lock were added by WEB-10, see `prompts/web_gaps_notes.txt`); `cargo test -p homelab-tests --test web_console parity` passed (9 passed)

- **Files:** `crates/homelab-d/src/web/{apply,backup,lifecycle,secrets,stacks}.rs`
- **Issues:**
  - `actor_header()` is duplicated verbatim in `apply.rs`, `lifecycle.rs`, `stacks.rs`, `backup.rs`, and `secrets.rs`, with no length capping or control-character stripping.
  - `POST /api/backup` lacks a TOTP check (unlike `hl-mcp`'s `trigger_backup` documented in `README.md`) and has no visible concurrency lock around `staging/` purge.
- **Recommended Fix:** Extract `actor_header()` into a shared helper in `crates/homelab-d/src/web.rs` that strips control characters and caps length (e.g., 64 chars). Confirm separately before adding TOTP to `/api/backup`. Done by WEB-10: `/api/backup` now requires a current 6-digit TOTP code in the JSON body and shares one in-process lock with the scheduler backup pass and the update pre-backup.

### 19. Inconsistent HTTP status mappings in `api_error.rs`

- [x] **Status:** Fixed: `crates/homelab-d/src/web/api_error.rs`, `tests/tests/web_console/parity_secrets.rs` (mapped `SecretsError::MissingKey` to `400 missing_credential`, `DockerError::InvalidStack` and `BindMountRejected` to `400 validation_failed`, and delegated `DaemonError` Docker/Secrets variants through the same mappings); `cargo test -p homelab-tests --test web_console parity` passed (10 passed)

- **File:** `crates/homelab-d/src/web/api_error.rs`
- **Issues:**
  - `From<hl_secrets::SecretsError>` maps `MissingKey` to `500` (while `From<DaemonError>` maps it to `400 missing_credential`).
  - `From<hl_docker::DockerError>` maps `InvalidStack` and `BindMountRejected` to `500` instead of `400`.

### 20. Stale doc comment on `presets.rs`

- [x] **Status:** Fixed: `crates/homelab-d/src/web/presets.rs` (corrected endpoint to `POST /api/presets/password` and "validated" wording); `cargo check -p homelab-d` passed

- **File:** `crates/homelab-d/src/web/presets.rs`
- **Issue:** Doc comment says `POST /api/password` while `router.rs` mounts `/api/presets/password`.

### 21. Empty/whitespace env var not handled in `default_internal_addr()`

- [x] **Status:** Fixed: `crates/hl-cli/src/commands/doctor/checks.rs`, `tests/tests/cli_workflow/doctor.rs` (trims `HOMELAB_WEB_INTERNAL_ADDR` and falls back to `DEFAULT_INTERNAL_ADDR` when empty/whitespace); `cargo test -p homelab-tests --test cli_workflow doctor::default_internal_addr_falls_back_for_blank_override` passed (1 passed)

- **File:** `crates/hl-cli/src/commands/doctor/checks.rs`
- **Issue:** `default_internal_addr()` does not fall back to `DEFAULT_INTERNAL_ADDR` when `HOMELAB_WEB_INTERNAL_ADDR` is set to an empty or whitespace-only string.

### 22. Missing `/run/homelab-d` path in wipe documentation

- [x] **Status:** Fixed: `docs/OPERATIONS.md` (Section 3.8 Item 4 now lists `/run/homelab-d` alongside the root state directories); grep verified the updated wording

- **File:** `docs/OPERATIONS.md` (Section 3.8, Item 4)
- **Issue:** Omits `/run/homelab-d` from the deleted paths list even though `wipe/discovery.rs` deletes `RUNTIME_STATE_DIR`.

### 23. Minor Web UI JS bugs

- [x] **Status:** Fixed: `crates/hl-web/src/ui/{wizard.js,app.js,stacks.js,core.js,panels.js}`, `tests/tests/web_console/security_ui.rs` (named `VOLUME_SPEC_PARTS` constant, failure styling for `needs_cloudflare`, guarded missing `hlCore`, cleared `field-error` on retry/input, reset `streamController` in `finally`); all UI scripts passed `node --check` and `cargo test -p homelab-tests --test web_console security_ui::console_scripts_apply_ui_regression_fixes` passed (1 passed)

- **Files:** `crates/hl-web/src/ui/{wizard.js,app.js,stacks.js,core.js,panels.js}`
- **Issues:**
  - `wizard.js`: Replaces `VOLUME_SPEC_PARTS` with literal `3` and passes `true` (success styling) for the `needs_cloudflare` notice.
  - `app.js`: Calls `hl.notify(...)` without guarding against `window.hlCore` being undefined.
  - `stacks.js`: Adds `field-error` in `generatePassword()` without removing it on valid retry.
  - `core.js`: `confirmDialog()` adds `field-error` on validation failure without clearing it on subsequent valid input or retry.
  - `panels.js`: `streamLogs()` does not reset `streamController = null` in a `finally` block when the stream ends naturally or throws.

### 24. Dangling symlink edge case & `chown -R` in `install.sh`

- [x] **Status:** Fixed: `scripts/install.sh`, `tests/tests/deploy_units.rs` (guarded ACME creation with `[ ! -e ] && [ ! -L ]`, normalized trailing slashes in `--root` before building `ACME_FILE`, and replaced recursive root `chown -R` with `find ... -path "$ACME_FILE" -prune -o -exec chown -h homelab:homelab {} +` so `find` never dereferences symlinks); `bash -n scripts/install.sh` and `cargo test -p homelab-tests --test deploy_units` passed (6 passed; shellcheck not installed)

- **File:** `scripts/install.sh`
- **Issues:**
  - `[ ! -e "$ACME_FILE" ]` returns false for dangling symlinks (should be `[ ! -e "$ACME_FILE" ] && [ ! -L "$ACME_FILE" ]`).
  - The preceding `chown -R homelab:homelab "$ROOT"` still touches ownership of an existing `acme.json`.

### 25. `structured_errors` middleware checks `starts_with("application/json")` case-sensitively

- [x] **Status:** Fixed: `crates/homelab-d/src/web/structured.rs`, `tests/tests/web_console/parity.rs` (`is_json` trims and lowercases the content type before matching); `cargo test -p homelab-tests --test web_console parity::structured_error_content_type_matching_is_case_insensitive` passed (1 passed)

- **File:** `crates/homelab-d/src/web/structured.rs`
- **Function:** `is_json`
- **Issue:** Checks `value.starts_with("application/json")` without trimming or lowercasing, so a `Content-Type: Application/JSON` response would be re-wrapped as plain text.

### 26. `restore-drill.sh` ignores `HOMELAB_WEB_INTERNAL_ADDR` fallback & `core_acme.rs` unused import

- [x] **Status:** Fixed: `scripts/restore-drill.sh`, `tests/tests/deploy_units.rs`, `tests/tests/core_acme.rs` (honored `HOMELAB_WEB_INTERNAL_ADDR` default, tracked readiness and failed fast on daemon exit/30-second timeout, switched `mode_of` to `PermissionsExt` and removed unused `MetadataExt`); `bash -n scripts/restore-drill.sh`, `cargo test -p homelab-tests --test core_acme` (5 passed), and `cargo test -p homelab-tests --test deploy_units restore_drill_script_is_valid` (1 passed) passed (shellcheck not installed)

- **Files:** `scripts/restore-drill.sh`, `tests/tests/core_acme.rs`
- **Issues:**
  - `scripts/restore-drill.sh` polls `HEALTH_ADDR` for readiness up to 30 seconds but proceeds even if the loop times out without failing fast.
  - `tests/tests/core_acme.rs` imports `std::os::unix::fs::MetadataExt` without using it.

---

## Resolved Historical Baseline Finding

The following finding comes from the retired read-only audit baseline that preceded this document. It is preserved here so the resolution record is not lost when the baseline document was replaced by the numbered format above. Line references are refreshed against the current tree.

**C3. MCP mutating tools are no-ops that report success and write audit events (resolved)**
At the audit baseline, the mutating tools used a passive executor. `McpServer::new` now wires `IpcActionExecutor` (`crates/hl-mcp/src/providers/ipc.rs`), which sends deploy and backup requests to `homelab-d` over IPC (`crates/hl-mcp/src/server.rs`, `IpcActionExecutor::from_env()`). `PassiveActionExecutor` remains for tests and offline diagnostics only (`crates/hl-mcp/src/providers.rs`, documented as default for tests and production wiring using `IpcActionExecutor`).
`crates/hl-mcp/src/providers.rs` defines `PassiveActionExecutor`, whose `reconcile` and `backup` return "requested" strings without touching the host.
`crates/hl-mcp/src/actions.rs` verifies TOTP, writes `AuditKind::TotpAction`, calls the wired executor, and returns `"verified": true` with an outcome string.
An operator or AI client sees success and an audit trail for an operation that never ran at the baseline. This contradicted the Phase 9 "TOTP-gated action tools" checklist from the retired `PLAN.md` scratchpad, which has since been implemented and retired.
