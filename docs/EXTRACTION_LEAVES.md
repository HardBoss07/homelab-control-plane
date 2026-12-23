# Extraction Leaves Audit (homelab-control-plane)

**Metadata:** Read-only audit of the workspace across all 14 crates (including `crates/hl-web/src/ui/`). Rule sources verified on disk: `AGENTS.md`, `ARCHITECTURE.md`, `Cargo.toml`, `xtask/src/arch_lint.rs`. Excluded by audit scope: `tests/`, `scripts/`, `deploy/`, and existing `docs/*.md`.

**Key Architectural Rules:**

- Every Rust source file must stay at or below 250 lines (`xtask/src/arch_lint.rs:6` `MAX_SOURCE_LINES`, enforced at lines 73-79).
- `mod.rs` is forbidden everywhere; use modern module paths (`src/foo.rs` + `src/foo/bar.rs`) (`AGENTS.md` section 3.2, `arch_lint.rs:63-68`).
- No `#[cfg(test)]` inside source files; all tests live in root `tests/tests/` (`arch_lint.rs:81-86`).
- Library crates must define typed `thiserror` error enums; binaries may use `anyhow::Result` at the top level (`AGENTS.md` section 3.4).
- `.unwrap()`, `.expect()`, and `panic!()` are forbidden in non-test code (`AGENTS.md` section 3.4, workspace lints in `Cargo.toml:49-54`).
- Atomic filesystem mutations only: write `<target>.tmp`, `File::sync_all`, then `std::fs::rename` (`AGENTS.md` section 3.5).
- Never hardcode `/srv/homelab`; resolve through `hl_core::PathLayout` (`AGENTS.md` section 3.6).
- Secret hygiene: never log secrets, use `zeroize::Zeroizing`, `.env` files mode `0600`, secrets dir `0700` (`AGENTS.md` section 3.7).
- Crate layering (`Cargo.toml` workspace members, `ARCHITECTURE.md` section 8): library crates (`hl-core`, `hl-inspect`, `hl-wizard`, `hl-secrets`, `hl-docker`, `hl-ingress`, `hl-backup`, `hl-ipc`, `hl-web`) hold shared logic; `homelab-d`, `hl-cli`, `hl-tui`, `hl-log`, and `hl-mcp` are executables/transport layers. Shared logic must not depend on binaries; `hl-core` is the natural dependency root.
- `hl-wizard` must be decoupled from terminal I/O so the same state machine powers `hl-cli`, `hl-tui`, and the web UI (`AGENTS.md` section 4.3).

**Categories:**

- `SHARED-DUP` (22): Logic duplicated across crates that belongs in an existing shared crate with no dependency cycle.
- `IN-FILE-REFACTOR` (1): In-crate helper consolidation inside a single file (no submodule split needed).
- `SUBMODULE` (0): No file-split candidates survived (`arch_lint` already keeps files under 250 lines).
- `NEW-CRATE` (0): No new crate candidates survived; every extraction fits an existing crate.

---

## Findings (23 Unique Entries)

### LEAF-001: Consolidate the five env-key validators into `hl-core::validation`

- **Category:** SHARED-DUP
- **Priority:** P2
- **Source:**
  - `crates/hl-inspect/src/env_parser.rs:185-191` (`is_valid_key`)
  - `crates/hl-inspect/src/compose_scanner.rs:61-67` (`is_env_key`)
  - `crates/hl-secrets/src/env_writer.rs:140-151` (`validate_env_key`)
  - `crates/hl-wizard/src/flows/add_stack/validation.rs:132-138` (`is_env_key`, called from `validate_secrets` at lines 116-130)
  - `crates/hl-cli/src/util.rs:14-20` (`pub fn valid_secret_key`, called from `crates/hl-cli/src/wizard/add.rs:171` and `crates/hl-cli/src/commands/secret.rs:32`)
- **Target:** New submodule `crates/hl-core/src/validation/env_key.rs` (matching the existing `cidr.rs` pattern), re-exported from `crates/hl-core/src/validation.rs` and `crates/hl-core/src/lib.rs`. Do **not** append directly to `crates/hl-core/src/validation.rs`, which is already 247 lines against the 250-line `MAX_SOURCE_LINES` cap.
- **Evidence:** Five equivalent copies of the same env-key rule (first char ASCII alphabetic or `_`, rest ASCII alphanumeric or `_`) span four crates. Only minor cosmetic differences exist (predicate order swapped in `is_some_and`). The inspector, wizard, CLI, and secrets writer must agree on acceptable keys so drift cannot let onboarding collect a key that `materialize_stack_env` later rejects with `InvalidEnvKey`.
- **Action:** Add `pub fn is_valid_env_key(key: &str) -> bool` in `crates/hl-core/src/validation/env_key.rs` and re-export it from `hl-core`. Replace all five helper bodies with calls to it, keeping the `SecretsError::InvalidEnvKey` wrapper in `hl-secrets`. Add `hl-core.workspace = true` to `crates/hl-inspect/Cargo.toml` `[dependencies]`; `hl-secrets`, `hl-wizard`, and `hl-cli` already depend on `hl-core`.
- **Rule / Risk Check:** `hl-core` is the designated shared root and depends on none of these crates, so no cycle is introduced. Confirm against the root `tests/` env-template parsing and `.env` materialization tests. Run `cargo xtask ci`.

### LEAF-002: Centralize subdomain-to-hostname construction in `hl-core::RouteConfig`

- **Category:** SHARED-DUP
- **Priority:** P2
- **Source:**
  - `crates/hl-ingress/src/traefik.rs:183-189` (`build_rule` host construction)
  - `crates/hl-ingress/src/cloudflare.rs:178-185` (`full_hostname`)
  - `crates/hl-tui/src/snapshot.rs:84-90` (`domain_for`)
  - `crates/hl-mcp/src/tools.rs:100-104` (inline in `inspect_routes`)
- **Target:** `crates/hl-core/src/manifest/route.rs` (new `RouteConfig::hostname(&self, domain: &str) -> String` method, mirroring `IngressConfig::admin_hostname` at `crates/hl-core/src/manifest.rs:71-72`).
- **Evidence:** Four copies of the same rule (trim subdomain, if it contains a dot use it as-is else `format!("{subdomain}.{domain}")`) live in four crates with subtly different edge handling: the two `hl-ingress` copies treat an empty subdomain as a valid full host, while `hl-tui` and `hl-mcp` fall back to the bare domain when the subdomain is empty. The Traefik `Host()` rule and Cloudflare CNAME target for one route must be identical strings, so drift silently breaks routing for public and Zero Trust stacks.
- **Action:** Add `pub fn hostname(&self, domain: &str) -> String` to `RouteConfig` in `crates/hl-core/src/manifest/route.rs` that trims the subdomain, returns `subdomain.to_owned()` when it contains a `.`, else `format!("{subdomain}.{}", domain.trim())`, and returns the trimmed domain when the subdomain is empty (note: `hl-core` validation at `manifest.rs:211-217` already rejects empty subdomains for non-internal routes, so the empty fallback can be dropped in the same change). Replace all four call sites and delete the local helpers.
- **Rule / Risk Check:** `hl-ingress`, `hl-tui`, and `hl-mcp` all already depend on `hl-core` (`crates/hl-ingress/Cargo.toml:16`, `crates/hl-tui/Cargo.toml:17`, `crates/hl-mcp/Cargo.toml:20`). No cycle. Verify against root `tests/` Traefik and Cloudflare plan tests.

### LEAF-003: Unify the Compose filename candidate list on `hl_inspect::find_compose_file`

- **Category:** SHARED-DUP
- **Priority:** P1
- **Source:**
  - `crates/hl-inspect/src/compose_parser.rs:11-16` (`COMPOSE_FILENAMES`)
  - `crates/hl-docker/src/render/yaml.rs:94-99` (inline array in `source_compose_file`)
  - `crates/hl-backup/src/runtime.rs:112-117` (inline array in `ComposeBootstrapper::boot`)
- **Target:** `hl_inspect::find_compose_file` (already public and re-exported at `crates/hl-inspect/src/lib.rs:12`).
- **Evidence:** Three copies of the four candidate Compose filenames have already drifted: `hl-inspect` and `hl-backup` check `docker-compose.yml` first, while `hl-docker` checks `compose.yml` first. Onboarding (`hl-inspect::find_compose_file`) and deployment (`hl-docker::source_compose_file`, used by `choose_strategy` at `crates/hl-docker/src/render.rs:39-45` and the compose runner) can therefore select different files for a repository shipping both names, silently generating an override for the wrong Compose document.
- **Action:** In `crates/hl-docker/src/render/yaml.rs`, replace the inline array in `source_compose_file` with `hl_inspect::find_compose_file(&dir)` (`hl-docker` already depends on `hl-inspect`, `crates/hl-docker/Cargo.toml:20`). In `crates/hl-backup/src/runtime.rs`, replace the inline array with `hl_inspect::find_compose_file(&source_dir)` and add `hl-inspect.workspace = true` to `crates/hl-backup/Cargo.toml`. Confirm precedence order (`docker-compose.yml` first vs `compose.yml` first) before landing.
- **Rule / Risk Check:** `hl-inspect` is a pure leaf with no workspace dependencies (`crates/hl-inspect/Cargo.toml:11-16`), so adding it to `hl-backup` cannot form a cycle. **Resolved (`[uncertain]`):** `docker-compose.yml` beats `compose.yml`; the priority order lives in `hl_inspect::COMPOSE_FILENAMES` and every consumer honors it through `find_compose_file`. Run `cargo xtask ci` and check root `tests/` compose discovery fixtures.

### LEAF-004: Reuse `DatabaseEngine::from_image` instead of the local copy in `hl-backup`

- **Category:** SHARED-DUP
- **Priority:** P3
- **Source:**
  - `crates/hl-backup/src/runtime.rs:151-170` (`is_database_stack` + `hl_inspect_engine`)
  - `crates/hl-inspect/src/model.rs:30-46` (`DatabaseEngine::from_image`)
- **Target:** `hl_inspect::DatabaseEngine::from_image` (re-exported at `crates/hl-inspect/src/lib.rs:24`).
- **Evidence:** `hl_inspect_engine` reimplements the exact image-reference parsing (split on `@`, then `/`, then `:`) and the same four engine prefixes (`postgres`, `mysql`, `mariadb`, `redis`) as the inspector, down to the function name. Restore boot order (`dependency_order`, `runtime.rs:37-49`) would silently diverge from onboarding engine detection if either copy changes.
- **Action:** After `LEAF-003` adds the `hl-inspect` dependency to `hl-backup`, replace `hl_inspect_engine` with `hl_inspect::DatabaseEngine::from_image(image).is_some()` inside `is_database_stack` and delete the local function.
- **Rule / Risk Check:** Same dependency analysis as `LEAF-003`; no cycle. Two copies only, so P3.

### LEAF-005: Single-source the TOTP issuer and account constants in `hl-secrets` _(merged with former LEAF-018)_

- **Category:** SHARED-DUP
- **Priority:** P2
- **Source:**
  - `TOTP_ACCOUNT = "admin"` (6 copies): `crates/hl-secrets/src/bundle.rs:22` (private), `crates/hl-wizard/src/lib.rs:34` (pub), `crates/hl-cli/src/wizard.rs:18` (pub; consumed at `crates/hl-cli/src/wizard/init.rs:61,62,74` and `crates/hl-cli/src/commands/secret.rs:101-102`), `crates/hl-mcp/src/identity.rs:9`, and inline literals at `crates/homelab-d/src/web.rs:175` and `crates/homelab-d/src/web/wizard.rs:124`.
  - `TOTP_ISSUER = "Homelab Control Plane"` (4 copies): `crates/hl-secrets/src/bundle.rs:21` (private), `crates/hl-wizard/src/lib.rs:32` (pub), `crates/hl-cli/src/wizard.rs:16` (pub), and inline fallback at `crates/homelab-d/src/web/wizard.rs:123`.
- **Target:** `crates/hl-secrets/src/totp.rs` next to `TotpSeed`; add `pub const DEFAULT_TOTP_ISSUER: &str = "Homelab Control Plane";` and `pub const DEFAULT_TOTP_ACCOUNT: &str = "admin";` (or keep the `TOTP_ISSUER`/`TOTP_ACCOUNT` names) and re-export from `crates/hl-secrets/src/lib.rs`.
- **Evidence:** Six copies of `"admin"` and four of `"Homelab Control Plane"` coexist with three issuer policies: the constant (`hl-wizard/src/flows/init.rs:107-112`, `hl-cli/src/wizard/init.rs:61-62,74`, `hl-secrets/src/bundle.rs:37,65`), `manifest.node.name` (`hl-mcp/src/identity.rs:13-15,46`, `homelab-d/src/web.rs:173-174`), and session `node_name` with constant fallback (`homelab-d/src/web/wizard.rs:120-124`). Verified against `totp-rs` 5.7.2 (`Cargo.lock:3386-3389`; `generate`/`check` in `src/lib.rs:450,505`) and `crates/hl-secrets/src/totp.rs:115-139`: codes derive from the secret alone, so label mismatches do not break verification, but authenticator apps show inconsistent issuer/account labels across entry points.
- **Action:** Expose the two constants in `hl-secrets` and re-export them. Replace the private constants in `bundle.rs`, keep `crates/hl-wizard/src/lib.rs:32-34` as re-exports to avoid breaking downstream imports, remove the duplicates in `crates/hl-cli/src/wizard.rs` (importing from `hl_secrets` in `wizard/init.rs` and `commands/secret.rs`), replace the literals at `crates/homelab-d/src/web.rs:175` and `crates/homelab-d/src/web/wizard.rs:123-124`, and source `hl-mcp`'s account from the shared constant. Run `cargo xtask ci` and the root `tests/` TOTP enrollment fixtures.
- **Rule / Risk Check:** `hl-wizard`, `hl-cli`, `homelab-d`, and `hl-mcp` all already depend on `hl-secrets`, which depends only on `hl-core`; no cycle. **Open item (`[uncertain]`):** decide the canonical issuer policy (constant vs `manifest.node.name`) before wiring `hl-mcp` and `homelab-d`.
- **Resolution (Run 2 of 3):** Added `hl_secrets::canonical_totp_issuer(node_name: Option<&str>) -> &str` in `crates/hl-secrets/src/totp.rs` and re-exported it from `crates/hl-secrets/src/lib.rs`. The helper returns the trimmed node name when non-empty and falls back to `TOTP_ISSUER` otherwise. Wired `hl-mcp::identity::totp_issuer`, `homelab-d/src/web.rs`, `homelab-d/src/web/wizard.rs`, and `hl-cli/src/wizard/init.rs` to the helper; manifest-less callers (`hl-secrets/src/bundle.rs`, `hl-cli/src/commands/secret.rs`, `hl-wizard/src/flows/init.rs`) keep `TOTP_ISSUER`. Regression test `canonical_totp_issuer_trims_and_falls_back_with_verification_parity` in `tests/tests/secrets_workflow/totp.rs` covers trimmed node names, empty/whitespace/absent fallback, and cross-label RFC 6238 verification parity.

### LEAF-006: Move the `{stack}.env` runtime path contract onto `PathLayout`

- **Category:** SHARED-DUP
- **Priority:** P3
- **Source:**
  - `crates/hl-docker/src/render/yaml.rs:12-13` (`pub fn env_file_path`, the only named helper)
  - Inline `layout.runtime_env_dir().join(format!("{stack}.env"))` copies: `crates/hl-secrets/src/env_writer.rs:43,65`, `crates/hl-log/src/lib.rs:20` (`existing_runtime_env`), `crates/hl-backup/src/snapshot.rs:187`, `crates/hl-cli/src/commands/plan.rs:188`.
- **Target:** `hl_core::PathLayout` in `crates/hl-core/src/layout.rs` (add `pub fn stack_env_file(&self, stack: &str) -> PathBuf` next to `runtime_env_dir` at line 39); keep `hl_docker::env_file_path` as a thin delegate.
- **Evidence:** Six sites encode the same writer/reader contract: `hl-secrets` writes it, `hl-docker` passes it to `docker compose --env-file`, `hl-backup` snapshots it, `hl-log` tails with it, and `hl-cli` plans against it. Any future naming change must land in all six places or callers fail silently.
- **Action:** Add `stack_env_file(&self, stack: &str) -> PathBuf { self.runtime_env_dir().join(format!("{stack}.env")) }` to `PathLayout`, replace the five inline expressions, and delegate `hl_docker::env_file_path` to it. Run `cargo xtask ci`.
- **Rule / Risk Check:** All five consuming crates already depend on `hl-core`. No cycle.

### LEAF-007: Centralize the manifest read-and-parse wiring in `hl-core`

- **Category:** SHARED-DUP
- **Priority:** P3
- **Source:**
  - Six strict copies of `read_to_string(layout.manifest_path())` + `Manifest::from_toml_str`: `crates/hl-log/src/main.rs:91-96`, `crates/hl-cli/src/util.rs:43-52`, `crates/hl-wizard/src/commit.rs:83-90`, `crates/homelab-d/src/main.rs:25-32`, `crates/hl-tui/src/snapshot.rs:73-79`, `crates/hl-mcp/src/server.rs:60-64`.
  - Two lenient variants (leave distinct or call `.ok()`): `crates/hl-docker/src/render/preset_env.rs:13-17,20-26` (falls back to defaults) and `crates/homelab-d/src/context/refresh.rs:32-47` (stamp-gated, returns `false`).
- **Target:** `crates/hl-core/src/manifest.rs` (new `pub fn load_manifest(layout: &PathLayout) -> CoreResult<Manifest>` next to `Manifest::from_toml_str` at line 108).
- **Evidence:** Six strict copies repeat the same 4-6 lines of fs-read + parse wiring with different error wrappers, while the two lenient sites swallow errors silently. Schema changes require lockstep edits across all six strict sites.
- **Action:** Add `load_manifest` to `crates/hl-core/src/manifest.rs`. Replace the six strict sites, mapping `CoreError` into each local error type (`anyhow` context in `hl-log`/`hl-cli`/`homelab-d`, `WizardError` in `hl-wizard`, `TuiError` in `hl-tui`, `McpError` in `hl-mcp`). Leave the two lenient variants as-is unless switching to `load_manifest(...).ok()`. Run `cargo xtask ci`.
- **Rule / Risk Check:** All consumers already depend on `hl-core`. No new dependencies or cycles.

### LEAF-008: Unify the two divergent secret redaction engines in `hl-secrets`

- **Category:** SHARED-DUP
- **Priority:** P2
- **Source:**
  - `crates/hl-mcp/src/redact.rs` (134 lines: thin wrapper over the unified `hl_secrets::Redactor` engine with opt-in age patterns, env-file loader `load_env_files` at lines 61-87 scanning `*.env` files under `layout.runtime_env_dir()`, identity and vault loading at lines 105-125, and secret file loading at lines 127-133)
  - `crates/homelab-d/src/web/redact.rs` (45 lines: thin wrapper over the unified `hl_secrets::Redactor` engine with sensitive-assignment masking, `from_context` at lines 15-27 collecting vault secrets, and `collect` with `Zeroizing` storage at lines 34-45)
- **Target:** New module `crates/hl-secrets/src/redact.rs`, re-exported from `crates/hl-secrets/src/lib.rs`.
- **Evidence:** Both engines duplicate the `[REDACTED]` marker (`hl-mcp/src/redact.rs:11`, `homelab-d/src/web/redact.rs:9`), `MIN_REDACTABLE_SECRET_LEN` filter, dedup, reverse-length sort, and literal replacement loop. Drift has already occurred three ways: (1) `homelab-d` uses `Zeroizing<String>` per `AGENTS.md` rule 7 while `hl-mcp` keeps plain `String`; (2) `hl-mcp`'s `load_env_files` read `<root>/runtime/stacks/<stack>/.env`, which had no writer in the workspace (real scoped env files live at `/run/homelab-d/env/<stack>.env`), so stack env secrets were never registered for MCP redaction; a follow-up fix changed the loader to scan `*.env` files under `layout.runtime_env_dir()` (`crates/hl-mcp/src/redact.rs:61-87`); (3) only `hl-mcp` has age pattern masks and only `homelab-d` has sensitive-assignment masking.
- **Action:** Create `crates/hl-secrets/src/redact.rs` with the unified engine: `REDACTED` constant, `add_secret` with min-length filter/dedup/reverse-length sort/`Zeroizing` storage, literal `redact`, `redact_value` JSON walker, and opt-in constructors for age patterns and `SENSITIVE` assignment masking. Convert `hl-mcp` to use it and either fix its env loader to read `layout.runtime_env_dir()` `*.env` files or remove it if vault + identity/totp cover all secrets. Convert `homelab-d/src/web/redact.rs` to use it while keeping `DaemonContext::with_vault_value` wiring. Run `cargo xtask ci`.
- **Rule / Risk Check:** Both crates already depend on `hl-secrets`; `hl-secrets` gains only `regex` (already a workspace dep). No cycle. **Open item (closed at completion):** the loader was fixed rather than deleted; it now scans `*.env` files under `layout.runtime_env_dir()` (`crates/hl-mcp/src/redact.rs:61-87`). Deployed-host confirmation of the fixed loader remains deferred (lead `N-06`).

### LEAF-009: Replace the local entrypoint mapping in `hl-mcp` with `hl_ingress::entrypoint_for`

- **Category:** SHARED-DUP
- **Priority:** P2
- **Source:**
  - `crates/hl-ingress/src/traefik.rs:162-168` (`pub const fn entrypoint_for`, re-exported at `crates/hl-ingress/src/lib.rs:24`)
  - `crates/hl-mcp/src/tools.rs:226-231` (local `entrypoint`)
- **Target:** `hl_ingress::entrypoint_for`.
- **Evidence:** The two copies have already diverged. `hl-ingress` maps `Exposure::Internal` to `""` and skips internal routes before routing (`traefik.rs:59-61`), matching the Traefik static config which defines only `websecure` and `tailscale` (`crates/hl-ingress/src/static_config.rs:16-21`). `hl-mcp` maps `Exposure::Internal` to `"internal"`, telling MCP clients about a nonexistent entrypoint.
- **Action:** Add `hl-ingress.workspace = true` to `crates/hl-mcp/Cargo.toml` and replace the local `entrypoint` call at `crates/hl-mcp/src/tools.rs:113` with `hl_ingress::entrypoint_for(route.exposure)`. If `""` is awkward in tool output, translate it to a display label at the JSON boundary only. Run `cargo xtask ci` and update root `tests/` fixtures for `inspect_routes`.
- **Rule / Risk Check:** Acyclic (`hl-ingress` depends only on `hl-core`, `reqwest`, `async-trait`, serde, `zeroize`, `rand`). Note that adding `hl-ingress` pulls `reqwest` into `hl-mcp`; alternatively, if you want to keep `hl-mcp` lighter, consider moving `entrypoint_for` onto `Exposure` in `hl-core`.

### LEAF-010: Consolidate stack-name validation on `hl_core::validation::validate_stack_name`

- **Category:** SHARED-DUP
- **Priority:** P3
- **Source:**
  - `crates/hl-core/src/manifest.rs:157-162` (`is_valid_stack_name`: character set only)
  - `crates/hl-core/src/validation.rs:28-43` (`validate_stack_name`: 1-63 chars + same character set, used by `validate_stack` at `manifest.rs:164-170`)
  - `crates/hl-wizard/src/flows/add_stack/validation.rs:11-30` (`require_stack_name`: trim, character set, plus first-char must be lowercase letter or digit)
- **Target:** `hl_core::validation::validate_stack_name`.
- **Evidence:** Three different notions of a valid stack name exist. The character-set predicate is copy-pasted between `manifest.rs` and `validation.rs`. The wizard rejects names beginning with `-` or `_`, whereas manifest validation accepts them, so `hl-cli add` refuses names that a hand-edited manifest allows.
- **Action:** Make `validate_stack_name` the single policy. Delegate `is_valid_stack_name` to it or remove the bool variant (check callers `crates/hl-mcp/src/providers.rs:91` and `crates/hl-mcp/src/providers/docker.rs:143`). Replace `require_stack_name` in `hl-wizard` with a call to `hl_core::validate_stack_name`, keeping the friendly error message. Run `cargo xtask ci`.
- **Rule / Risk Check:** No cycle; all consumers depend on `hl-core`. **Resolved (`[uncertain]`):** The first-character rule (no leading `-`/`_`) belongs in `validate_stack_name` as the single policy; `is_valid_stack_name` and the wizard gate both delegate to it.

### LEAF-011: Converge master/age identity path and load copies on `hl_secrets::load_identity` _(merged with former LEAF-020)_

- **Category:** SHARED-DUP
- **Priority:** P2
- **Source:**
  - Canonical unused helper: `crates/hl-secrets/src/scoped.rs:12-34` (`CREDENTIAL_NAME = "age-identity"`, credential-first `identity_path`, `Zeroizing` `load_identity`, re-exported at `crates/hl-secrets/src/lib.rs:17`; only internal caller is `with_vault` at `scoped.rs:41`).
  - `crates/homelab-d/src/identity.rs:11-42` (duplicates `CREDENTIAL_NAME` at line 12, identical systemd-aware `resolve_identity_path` + `Zeroizing` `load_identity`; called from `web.rs:167` and `web/wizard.rs:82,195`).
  - `crates/hl-cli/src/identity.rs:9-11,28-37` (plain `secrets/identity.key`, no credential fallback, plain `String` read; also owns `save_identity` and `identity_exists`).
  - `crates/hl-mcp/src/identity.rs:18-22` (plain path, plain `String` read).
  - `crates/hl-mcp/src/redact.rs:139-141` (inline `layout.secrets_dir().join("identity.key")`).
- **Target:** Existing public `hl_secrets::identity_path` and `hl_secrets::load_identity` (`crates/hl-secrets/src/lib.rs:17`).
- **Evidence:** Five sites resolve `secrets/identity.key` with two divergences: (1) `hl-secrets` and `homelab-d` prefer `$CREDENTIALS_DIRECTORY/age-identity` (systemd `LoadCredentialEncrypted`), while `hl-cli` and `hl-mcp` read only the plain file, so on a credential-provisioned host, `hl-cli doctor`, `hl-mcp` TOTP gating, and the redactor silently diverge from the daemon; (2) `hl-secrets` and `homelab-d` wrap the identity in `Zeroizing` per `AGENTS.md` rule 7, while `hl-cli` and `hl-mcp` use plain `String`.
- **Action:**
  - In `homelab-d`: rewire `src/web.rs:167` and `src/web/wizard.rs:82,195` to `hl_secrets::identity_path`/`load_identity` (`DaemonError::Secrets` already exists at `crates/homelab-d/src/error.rs:32`) and delete `CREDENTIAL_NAME`/`credential_path_from_env`/`resolve_identity_path` in `crates/homelab-d/src/identity.rs:12-42`.
  - In `hl-cli`: keep `save_identity` and `identity_exists` (writes must stay targeted at `secrets/identity.key`), and delegate `load_identity`/`identity_path` to `hl_secrets` while preserving the `"Run hl-cli init first"` error context.
  - In `hl-mcp`: delegate `src/identity.rs:18-22` to `hl_secrets::load_identity` and replace the inline path at `src/redact.rs:139-141` with `hl_secrets::identity_path`.
  - Run `cargo xtask ci` and verify root `tests/` fixtures that write `secrets/identity.key`.
- **Rule / Risk Check:** `homelab-d`, `hl-cli`, and `hl-mcp` already depend on `hl-secrets` (`hl-secrets` depends only on `hl-core`). No cycle. **Open items (`[uncertain]`):** (a) confirm systemd `CREDENTIALS_DIRECTORY` behavior on a live deployment before removing local resolvers; (b) decide whether `hl-cli` and `hl-mcp` should honor systemd credentials.

### LEAF-012: Resolve Cloudflare tunnel id via manifest key and share the core-ingress finalize sequence

- **Category:** SHARED-DUP
- **Priority:** P2
- **Source:**
  - Hardcoded fallback + 3-call finalize sequence: `crates/hl-cli/src/commands/init.rs:58-63`, `crates/hl-cli/src/commands/apply.rs:78-82`, `crates/hl-cli/src/commands/backup.rs:132-137` (`vault.admin_value("CF_TUNNEL_ID").or_else(|| vault.admin_value("cf_tunnel_id"))` followed by `hl_ingress::write_core_ingress`, `hl_ingress::write_dynamic`, and `hl_secrets::materialize_cf_dns_token` in varying orders).
  - Call sites already honoring `manifest.ingress.cf_tunnel_id_key`: `crates/hl-cli/src/commands/plan/dns.rs:25` and `crates/homelab-d/src/context/secrets.rs:13-31` (declared/uppercase/lowercase `lookup_admin`; `crates/homelab-d/src/scheduler.rs:110-113` consumes the snapshot and needs no change).
- **Target:** `hl-ingress` (already owns `write_core_ingress` at `crates/hl-ingress/src/static_config.rs:49` and `write_dynamic`). Add `pub fn tunnel_id(manifest: &Manifest, vault: &hl_secrets::VaultData) -> Option<String>` and `pub fn finalize_core_ingress(layout: &PathLayout, manifest: &Manifest, vault: &hl_secrets::VaultData) -> IngressResult<()>`.
- **Evidence:** The hardcoded fallback bypasses `Manifest::ingress.cf_tunnel_id_key` (`crates/hl-core/src/manifest.rs:37`), so operators who customize the key name get a working `hl-cli plan` but a missing tunnel id in `init`, `apply`, and `bootstrap`. The three finalize copies already differ in call order.
- **Action:** Add `hl-secrets.workspace = true` to `crates/hl-ingress/Cargo.toml`. Implement `tunnel_id` (absorbing the declared/uppercase/lowercase lookup from `homelab-d/src/context/secrets.rs:13-31`) and `finalize_core_ingress`. Replace the three `hl-cli` finalize sequences and route `plan/dns.rs:25` and `context/secrets.rs` through `tunnel_id`. Run `cargo xtask ci`.
- **Rule / Risk Check:** Acyclic (`hl-secrets` depends only on `hl-core`). **Resolved (`[uncertain]`):** The lowercase `cf_tunnel_id` fallback is intentional legacy support. It stays with a comment in the shared `hl_ingress::tunnel_id` lookup (declared, uppercase, then lowercase spelling).

### LEAF-013: Share the "load vault or default" loader in `hl-secrets`

- **Category:** SHARED-DUP
- **Priority:** P3
- **Source:** Six copies of `if layout.vault_path().is_file() { hl_secrets::load_vault(layout, identity) } else { VaultData::new() }`: `crates/hl-cli/src/commands/add.rs:56-63`, `crates/hl-cli/src/commands/session.rs:139-146`, `crates/hl-cli/src/commands/secret.rs:129-135`, `crates/hl-cli/src/commands/apply.rs:94-98`, `crates/hl-cli/src/commands/plan.rs:138-144`, and `crates/hl-wizard/src/commit.rs:75-81` (`load_or_new_vault`).
- **Target:** `crates/hl-secrets/src/vault.rs` (`pub fn load_vault_or_default(layout: &PathLayout, identity: &VaultIdentity) -> SecretsResult<VaultData>`), re-exported from `crates/hl-secrets/src/lib.rs:21-24`.
- **Evidence:** All six copies behave identically today but have forked into four stylistic variants. (Two `homelab-d` sites, `context/secrets.rs:48-57` and `context/env.rs:15-16`, are different contracts and must not be merged.)
- **Action:** Add and re-export `load_vault_or_default` in `hl-secrets`, then replace the six call sites. Run `cargo xtask ci`.
- **Rule / Risk Check:** No new dependencies or cycles (`hl-cli` and `hl-wizard` already depend on `hl-secrets`).

### LEAF-014: Extract the Restic repository validator into `hl-core::validation` and enforce it in `hl-wizard`

- **Category:** SHARED-DUP
- **Priority:** P2
- **Source:**
  - `crates/hl-cli/src/util.rs:24-40` (`valid_restic_repository`, consumed only at `crates/hl-cli/src/wizard/init.rs:109`).
  - Unvalidated web/state-machine path: `crates/hl-wizard/src/flows/init.rs:132-134`, `crates/homelab-d/src/web/wizard/step.rs:54`, `crates/homelab-d/src/web/wizard/step/event.rs:34-40`.
  - Storage & use: `crates/hl-wizard/src/commit.rs:33-34` (`RESTIC_REPOSITORY`), `crates/hl-backup/src/snapshot.rs:120`.
- **Target:** New submodule `crates/hl-core/src/validation/restic.rs` (matching `cidr.rs`; do **not** append to `crates/hl-core/src/validation.rs`, which is already 247 lines against the 250-line cap), re-exported from `hl-core`.
- **Evidence:** Only the CLI transport enforces the Restic backend allowlist and local-path rules. The web wizard can commit `ftp://host/repo` or `C:\repo`, which the CLI rejects, persisting invalid backup config until `restic` fails at backup time. Both `hl-cli/src/wizard/init.rs:105-107` and `hl-wizard/src/flows/init.rs:132-134` also duplicate trim-and-empty handling.
- **Action:** Move `BACKENDS` (`hl-cli/src/util.rs:29`) and path-prefix logic into `hl_core::validation::validate_restic_repository(&str) -> CoreResult<()>`. Call it in `crates/hl-wizard/src/flows/init.rs` after trimming (mapping to `WizardError::Validation`). Delegate `hl-cli/src/util.rs::valid_restic_repository` to it to preserve the CLI retry prompt UX. Run `cargo xtask ci`.
- **Rule / Risk Check:** `hl-cli`, `hl-wizard`, and `homelab-d` already depend on `hl-core`. No cycle. Keep the eight backends aligned with Restic's supported remotes.

### LEAF-015: Consolidate the web console port `8443` into `hl-core::constants`

- **Category:** SHARED-DUP
- **Priority:** P3
- **Source:** Seven literal occurrences across three crates: `crates/hl-ingress/src/traefik.rs:26` (`TAILSCALE_INTERNAL_PORT`), `crates/hl-cli/src/service_activation.rs:224`, `crates/hl-cli/src/service_activation/health.rs:7` (`WEB_CONSOLE_PORT`), `crates/hl-cli/src/commands/doctor/checks.rs:12` (`DEFAULT_HEALTH_ADDR`), `crates/hl-cli/src/cli.rs:62` (clap `default_value`), `crates/homelab-d/src/main.rs:12` (`DEFAULT_WEB_ADDR`), and `crates/homelab-d/src/main.rs:13` (`WEB_CONSOLE_PORT`).
- **Target:** `crates/hl-core/src/constants.rs` (`pub const WEB_CONSOLE_PORT: u16 = 8443;`), re-exported from `crates/hl-core/src/lib.rs` (aligned with `LEAF-024` and `LEAF-017` rather than `manifest.rs`).
- **Evidence:** One port bound by the daemon, routed by Traefik, and probed/printed by the CLI is repeated seven times. Renumbering the daemon port without updating every site causes silent readiness failures.
- **Action:** Add `WEB_CONSOLE_PORT` to `crates/hl-core/src/constants.rs`, re-export it, and replace all seven sites (composing address strings via `format!("127.0.0.1:{WEB_CONSOLE_PORT}")` or paired constants; aliasing `TAILSCALE_INTERNAL_PORT` in `hl-ingress`). Run `cargo xtask ci`.
- **Rule / Risk Check:** All three crates already depend on `hl-core`. No cycle.

### LEAF-016: Build the admin webhook URL through `IngressConfig::admin_hostname`

- **Category:** SHARED-DUP
- **Priority:** P3
- **Source:** `crates/hl-cli/src/service_activation.rs:228-229` (raw `https://{admin_subdomain}.{domain}/webhooks/github`) vs existing `IngressConfig::admin_hostname` at `crates/hl-core/src/manifest.rs:71-73` (used by `crates/hl-ingress/src/traefik.rs:94` and `crates/hl-ingress/src/cloudflare/admin.rs:15`).
- **Target:** Existing `IngressConfig::admin_hostname` in `hl-core`.
- **Evidence:** `admin_subdomain` has no validator, so a hand-edited manifest with `admin_subdomain = ""` prints `https://.{domain}/webhooks/github` while Traefik and Cloudflare route `control.{domain}` via `resolved_admin_subdomain`. `manifest.node.domain` is also untrimmed at this site.
- **Action:** Replace the format at `crates/hl-cli/src/service_activation.rs:228-229` with `manifest.ingress.admin_hostname(&manifest.node.domain)`. Run `cargo xtask ci`.
- **Rule / Risk Check:** No new dependencies or cycles.

### LEAF-017: Single-source the Cloudflare, webhook, and web-token vault key names _(includes Unit 20 addendum)_

- **Category:** SHARED-DUP
- **Priority:** P3
- **Source:**
  - **Cloudflare keys** (manifest fields `cf_api_token_key`, `cf_account_id_key`, `cf_zone_id_key`, `cf_tunnel_id_key` at `crates/hl-core/src/manifest.rs:34-37`; honored by readers `homelab-d/src/context/secrets.rs:15-18` and `hl-cli/src/commands/plan/dns.rs:25,46-48`): hardcoded by writers at `crates/hl-cli/src/wizard/tunnel.rs:18,25,100`, `crates/hl-wizard/src/gates.rs:10-15` (`REQUIRED_CLOUDFLARE_KEYS`), `crates/hl-wizard/src/flows/init.rs:55`, `crates/hl-wizard/src/commit/manifest.rs:36-38`, `crates/hl-secrets/src/env_writer.rs:54`, and `crates/homelab-d/src/web/wizard/step.rs:152-155`.
  - **`GITHUB_WEBHOOK_SECRET` (6 occurrences, 5 files, 3 crates):** `crates/homelab-d/src/webhook/provider.rs:62`, `crates/homelab-d/src/context/secrets.rs:61` (with lowercase variant), `crates/hl-wizard/src/flows/init.rs:126`, `crates/hl-cli/src/wizard/init.rs:98,100`, and `crates/hl-cli/src/commands/doctor/webhook_test.rs:9` (`SECRET_KEY`).
  - **`WEB_API_TOKEN` (4 files, 3 crates):** `crates/homelab-d/src/web.rs:75`, `crates/homelab-d/src/main.rs:123` (log message), `crates/hl-wizard/src/flows/init.rs:126-128`, and `crates/hl-cli/src/wizard/init.rs:87-95`.
- **Target:** `crates/hl-core/src/constants.rs` (`DEFAULT_CF_API_TOKEN_KEY` and three siblings, `GITHUB_WEBHOOK_SECRET_KEY`, `WEB_API_TOKEN_KEY`), re-exported from `crates/hl-core/src/lib.rs`. (Alternatively `hl-secrets` if you prefer keeping vault key-name constants beside `CREDENTIAL_NAME` in `scoped.rs`.)
- **Evidence:** Customizing `cf_api_token_key` in a hand-edited `homelab.toml` causes readers to miss the key that writers stored under the literal. `GITHUB_WEBHOOK_SECRET` and `WEB_API_TOKEN` have no manifest fields, so rename drift silently disables webhook auth (`with_secret_bytes` falls back to empty bytes) or the web token.
- **Action:** Define all six constants in `crates/hl-core/src/constants.rs` and point all listed sites at them. For the Cloudflare fields, either wire writers to honor the manifest keys or drop the fields in favor of the constants. Run `cargo xtask ci`.
- **Rule / Risk Check:** No cycles; every consumer depends on `hl-core`. **Resolved (`[uncertain]`):** The `cf_*_key` manifest fields are intentionally customizable and stay; declared key names now drive every runtime lookup and the defaults live in `hl-core::constants`.

### LEAF-019: Share the `docker compose` argv prefix builder on `ComposeInvocation`

- **Category:** SHARED-DUP
- **Priority:** P3
- **Source:**
  - Canonical: `ComposeInvocation::args` at `crates/hl-docker/src/compose_runner.rs:49-70`.
  - `homelab-d` manual rebuilds: `crates/homelab-d/src/health.rs:47-60` (prefix + `ps -q`), `crates/homelab-d/src/deploy/docker.rs:36-52` (`compose_args` with arbitrary tail).
  - Log-family variants (reversed `--env-file` / `-f` order): `crates/hl-log/src/main.rs:138-147` and `crates/hl-mcp/src/providers/docker.rs:148-160`.
- **Target:** `crates/hl-docker/src/compose_runner.rs` (split `args(action)` into `args_prefix()` plus action suffix).
- **Evidence:** Four to five sites rebuild the same three-flag prefix. The log-family copies already diverge in flag order. Future required flags added to `ComposeInvocation` would be silently omitted by manual rebuilds.
- **Action:** Add `pub fn args_prefix(&self) -> Vec<String>` to `ComposeInvocation`, compose `args` from it, and replace the two `homelab-d` copies. Leave `hl-log` and `hl-mcp` decoupled for now to avoid pulling `hl-docker`/`bollard` into those lightweight binaries. Run `cargo xtask ci`.
- **Rule / Risk Check:** `homelab-d` already depends on `hl-docker` (`crates/homelab-d/Cargo.toml:22`). No cycle.

### LEAF-021: Share wizard source inspection and Git checkout between `hl-cli` and the web console

- **Category:** SHARED-DUP
- **Priority:** P2
- **Source:**
  - `crates/hl-cli/src/wizard/source.rs` (`inspected` lines 10-43, `ensure_git_checkout` lines 46-69, `has_source_file` lines 71-81)
  - `crates/homelab-d/src/web/inspect.rs` (`inspect` lines 12-46, `checkout` lines 53-75, `has_source_file` lines 77-87)
- **Target:** New module `crates/hl-wizard/src/source.rs`, re-exported from `crates/hl-wizard/src/lib.rs`.
- **Evidence:** Both onboarding surfaces run the same ~60-line flow (cache check, branch on `SourceType`, shallow clone, `inspect_directory`), differing only in error type. `has_source_file` is byte-identical across both files (four Compose names plus `Dockerfile`, distinct from `LEAF-003`'s Compose-only lookup).
- **Action:** Move `inspected`, `ensure_git_checkout`, and `has_source_file` into `crates/hl-wizard/src/source.rs` returning `WizardResult` (`homelab-d` already implements `From<WizardError> for ApiError` at `crates/homelab-d/src/web.rs:221-225`; `hl-cli` wraps in `anyhow::Error`). Delete both local copies. Keep `has_source_file`'s candidate list local to the new module because it includes `Dockerfile`. Document that `hl-wizard` spawns `git`, consistent with its existing journal/transaction I/O. Run `cargo xtask ci`.
- **Rule / Risk Check:** Both `hl-cli` and `homelab-d` already depend on `hl-wizard`, which depends only on `hl-core`, `hl-inspect`, and `hl-secrets`. No cycle.

### LEAF-022: Make `.env` escape and unescape a single tested pair in `hl-secrets`

- **Category:** SHARED-DUP
- **Priority:** P2
- **Source:**
  - Writer: `crates/hl-secrets/src/env_writer.rs:114-138` (`escape_env_value`, with `render_pairs` at lines 100-110 and `needs_quoting` at lines 153-159)
  - Reader mirror: `crates/hl-backup/src/snapshot/env_parse.rs:55-63` (`parse_value`) and `65-88` (`unescape`)
- **Target:** `crates/hl-secrets/src/env_writer.rs` (`pub fn unescape_env_value(value: &str) -> String`), re-exported from `crates/hl-secrets/src/lib.rs`.
- **Evidence:** Both files share the exact six escape pairs (`\n`, `\r`, `\t`, `\\`, `\"`, `\$`) and single-quote rules, but have no compile-time coupling. `hl-backup` feeds parsed values into restic pre-hook env (`crates/hl-backup/src/snapshot.rs:191`), so an escape-table change in `hl-secrets` silently corrupts backup credentials or paths.
- **Action:** Add `unescape_env_value` as the inverse of `escape_env_value` in `hl-secrets`, re-export it, and replace `hl-backup`'s `unescape` body with a call to it (keeping `parse_env`/`parse_line`/`parse_value`/`PROTECTED_KEYS` local). Add a round-trip test under `tests/tests/`. Run `cargo xtask ci`.
- **Rule / Risk Check:** `hl-backup` already depends on `hl-secrets` (`crates/hl-backup/Cargo.toml:16`). No cycle.

### LEAF-023: Share the guarded rollback commit-checkout on a new `hl-core::git` module

- **Category:** SHARED-DUP
- **Priority:** P2
- **Source:**
  - `crates/homelab-d/src/git_sync.rs` (`checkout` lines 45-78, `is_object_id` lines 80-82, `run_git` lines 84-103)
  - `crates/hl-cli/src/commands/apply/rollback.rs` (`checkout_commit` lines 120-137, `validate_commit` lines 139-148, `is_object_id` lines 150-152, `run_git` lines 154-170)
- **Target:** New module `crates/hl-core/src/git.rs`, re-exported from `crates/hl-core/src/lib.rs` (not `validation.rs`, which is already 247 lines).
- **Evidence:** Both rollback paths run the same guarded sequence: trim, reject empty/whitespace/flag-like revisions with identical error messages, build `{commit}^{commit}`, run `git rev-parse --verify --end-of-options`, verify `is_object_id` (byte-identical), and run `git checkout --force --detach <oid>`. Weakening one copy would leave the matching rollback path exposed to argument injection.
- **Action:** Add `validate_revision(&str) -> CoreResult<&str>` and `is_object_id(&str) -> bool` to `crates/hl-core/src/git.rs` and re-export both. Rewire `git_sync.rs::checkout` and `rollback.rs::checkout_commit` to use them and delete local copies. Keep `run_git` local in each crate so `hl-core` stays process-free. Run `cargo xtask ci`.
- **Rule / Risk Check:** Both crates already depend on `hl-core`. No new dependencies or cycles.

### LEAF-024: Single-source the `proxy-net` Docker network name on `hl-core::constants`

- **Category:** SHARED-DUP
- **Priority:** P3
- **Source:**
  - `crates/hl-docker/src/render/yaml.rs:8` (`pub const PROXY_NETWORK: &str = "proxy-net"`, re-exported at `hl-docker/src/lib.rs:12`, used by `engine.rs:70` and `standalone.rs:47`)
  - `crates/hl-wizard/src/commit/manifest.rs:11` (`const DEFAULT_PROXY_NETWORK`)
  - `crates/hl-cli/src/host_checks.rs:31,110,156` (hardcoded literals)
- **Target:** `crates/hl-core/src/constants.rs` (`pub const PROXY_NETWORK: &str = "proxy-net";`), re-exported from `crates/hl-core/src/lib.rs`.
- **Evidence:** The network name is hardcoded across three crates while `NodeConfig.proxy_network` (`crates/hl-core/src/manifest.rs:24`, written by `hl-wizard` and shipped in `example.homelab.toml:10`) is never read anywhere, so custom manifest values are silently ignored.
- **Action:** Define `PROXY_NETWORK` in `hl-core::constants`, re-export it, and update `hl-docker` (keeping its re-export for API compatibility), `hl-wizard`, and `hl-cli`. Separately decide whether to wire up `NodeConfig.proxy_network` or remove it. Run `cargo xtask ci`.
- **Rule / Risk Check:** All three crates already depend on `hl-core`. No cycle. **Resolved (`[uncertain]`):** `NodeConfig.proxy_network` stays (shipped in `example.homelab.toml` and test fixtures); `PROXY_NETWORK` in `hl-core::constants` is the single default, and wiring manifest overrides into renderers was completed in Run 2 of 3.
- **Resolution (Run 2 of 3):** Added `manifest_proxy_network(layout)` in `crates/hl-docker/src/render/preset_env.rs` to read `NodeConfig.proxy_network` from disk and fall back to `PROXY_NETWORK` when absent, unparseable, or blank. Parameterized `proxy_network_mapping(name)` in `crates/hl-docker/src/render/yaml.rs` and wired `standalone.rs` and `override_gen.rs` to the manifest value. Switched `hl-cli` `apply.rs`, `backup.rs`, and `apply/rollback.rs` call sites to `ensure_proxy_network(&manifest.node.proxy_network)`; `host_checks.rs` remains the pre-manifest preflight default on `PROXY_NETWORK`. Confirmed `hl-ingress` has zero proxy-network references. Regression test `manifest_proxy_network_override_reaches_rendered_compose` in `tests/tests/docker_render_zero_touch/proxy_network.rs` asserts a non-default `custom-net` manifest value reaches both override and standalone Compose output. `LEAF-008` and `LEAF-011` remain deferred.

### LEAF-025: Unify the three admin-key lookup variants in `homelab-d/src/context/secrets.rs`

- **Category:** IN-FILE-REFACTOR _(reclassified from `SUBMODULE`: stays inside one 148-line file)_
- **Priority:** P3
- **Source:** `crates/homelab-d/src/context/secrets.rs` (`lookup_admin` lines 26-31: declared/uppercase/lowercase; `with_secret_bytes` lines 80-84: declared/lowercase; `with_webhook_secret_bytes` line 61: explicit pair; `admin_secret` lines 90-92: exact only) plus manual fallback at `crates/homelab-d/src/web.rs:75-78`.
- **Target:** One private helper inside `crates/homelab-d/src/context/secrets.rs`.
- **Evidence:** Three different case-variant sets coexist in one module, forcing `web.rs:75-78` to manually chain `admin_secret("WEB_API_TOKEN")` and `admin_secret("web_api_token")`.
- **Action:** Add one private case-tolerant helper (declared → uppercase → lowercase) in `context/secrets.rs`, route `lookup_admin`, `with_secret_bytes`, and `admin_secret` through it, and delete the `or_else` chain at `web.rs:75-78`. Leave `hl_secrets::with_admin_secret` (`crates/hl-secrets/src/scoped.rs:47-59`) exact. Run `cargo xtask ci`.
- **Rule / Risk Check:** In-crate refactor in `homelab-d` only; file is 148 lines, well under the 250-line cap.

---

## Minor Cleanup Checklist (Non-Extraction)

- [x] Remove dead constant `SIGNATURE_HEADER` at `crates/homelab-d/src/webhook.rs:18` (zero references repo-wide; duplicates `crates/homelab-d/src/webhook/provider.rs:29`). Done as queue item CLEANUP-01.
- [x] Revisit `crates/hl-cli/src/commands/plan.rs:76`, which swallowed serialization errors via `unwrap_or_default()` into an empty string. Resolved: `plan::render` now returns `Result<String>` and propagates `serde_json` serialization errors; `run` and the `plan_workflow` test call sites propagate `?`. Verified with `cargo check -p hl-cli` and `cargo test -p homelab-tests --test plan_workflow` (4 passed).
- [x] Parity gap (non-extraction): `crates/hl-mcp/src/server.rs:55` used in-memory `TotpGuard::default()`, whereas `crates/homelab-d/src/web.rs:88` and `crates/hl-cli/src/commands/secret.rs:98` use persisted `TotpGuard::load`. Resolved: `McpServer::new` now calls `TotpGuard::load(&layout)`, sharing `runtime/totp_guard.toml` with the daemon and CLI. New test `observability_mcp::totp::failed_attempts_persist_lockout_across_servers` verifies a restarted server honors the persisted lockout. Verified with `cargo check -p hl-mcp` and `cargo test -p homelab-tests --test observability_mcp` (18 passed).
- [x] Parity gap (non-extraction): `backup_credentials_now` used `.ok()` (silent `None`) at `crates/homelab-d/src/context/secrets.rs:136`, while `hl-cli` raises named errors at `crates/hl-cli/src/commands/backup.rs:152,155`. Resolved: `backup_credentials_now` returns `None` only when the backup policy is disabled; an enabled policy with a missing or blank vault key returns `DaemonError::Backup(BackupError::MissingCredential(...))` naming the key. New tests in `daemon_workflow::backup_credentials` cover the named error and the disabled-policy `None` contract. Verified with `cargo check -p homelab-d`, `cargo test -p homelab-tests --test daemon_workflow` (36 passed), and `cargo test -p homelab-tests --test disaster_recovery` (3 passed).

## Resolved Non-Candidates (Unit 20 Cross-Crate Pass)

- `new_session_id`: two distinct schemes (`{prefix}-{now_unix}-{pid}` in `hl-cli/src/util.rs:8-10` vs `web-{random hex}` in `homelab-d/src/web/wizard.rs:204-207`).
- `host_path` vs `path_string`: different separator contracts (Compose forward slashes in `hl-docker/src/render/yaml.rs:30-32` vs native separators for restic in `hl-backup/src/snapshot.rs:181-183`).
- `cpu_percent`: different input domains (`bollard` `Stats` counters in `hl-docker/src/engine.rs:191` vs formatted `%` strings in `hl-mcp/src/providers/docker/parse.rs:33-35`).
- `now_unix`: `homelab-d/src/clock.rs:5` already re-exports `hl_ipc::now_unix`.
- `TotpGuard`/`TotpSeed`, `SecretValues`/`wrap_secrets`, and `Severity::parse`: already canonical shared types.
- `hl-cli` webhook HMAC signer (`commands/doctor/webhook_test.rs:56-64`) vs `homelab-d` verifier (`webhook.rs:30-52`): complementary, not duplicates.
- `compose_file` (`hl-log/src/main.rs:162-169`, `hl-mcp/src/providers/docker.rs:209-216`): 2 byte-identical 8-line copies, below threshold.
- Tunnel credentials JSON validation (`hl-cli/src/wizard/tunnel.rs:111-117` vs `hl-wizard/src/flows/init.rs:77-89`): 2 copies with UX vs authoritative roles, below threshold.
- `generate_secret` (`hl-wizard/src/gates.rs:65-69` vs `hl-inspect/src/compose_scanner.rs:71-79`): 2 copies, no external caller of the `hl-inspect` export.
- `ContainerMetrics` mirror in `hl-tui/src/dashboard.rs:10-16`: deliberate documented subset of `hl-docker::ContainerMetrics` (avoiding `hl-docker` dep); prefer an `hl-ipc` DTO if `hl-tui` ever wires live metrics.
- Cron parsers: 2 distinct functions (`hl-core/src/validation.rs:132-194` validates, `homelab-d/src/scheduler/cron.rs:41-136` matches); no third parser exists.
- CGNAT range constants: RFC 6598 fixes the range; copies are under threshold.
- `numeric_or_named_uid`, `shell_quote`, `write_if_changed`, `strip_ansi`, `--since` parser, `human_bytes`, `base64_encode`, `Prompt`/`TerminalPrompt`, `host_subpath`, `core-ingress-cloudflared-1`: single-copy.

---

## Summary

**Audit Coverage:** All 20 scan units (14 crates including `hl-web/src/ui/`, plus cross-crate pass) completed; none skipped.

### Totals (Deduplicated)

- **Unique entries:** 23 (`LEAF-001`-`LEAF-017`, `LEAF-019`, `LEAF-021`-`LEAF-025`; former `LEAF-018` merged into `LEAF-005`, former `LEAF-020` merged into `LEAF-011`, and all three addenda folded into `LEAF-001` and `LEAF-017`).
- **By category:** `SHARED-DUP`: 22 | `IN-FILE-REFACTOR`: 1 (`LEAF-025`) | `SUBMODULE`: 0 | `NEW-CRATE`: 0.
- **By priority:**
  - **P1 (1):** `LEAF-003`
  - **P2 (11):** `LEAF-001`, `LEAF-002`, `LEAF-005`, `LEAF-008`, `LEAF-009`, `LEAF-011`, `LEAF-012`, `LEAF-014`, `LEAF-021`, `LEAF-022`, `LEAF-023` _(11 total P2 entries)_
  - **P3 (11):** `LEAF-004`, `LEAF-006`, `LEAF-007`, `LEAF-010`, `LEAF-013`, `LEAF-015`, `LEAF-016`, `LEAF-017`, `LEAF-019`, `LEAF-024`, `LEAF-025`

### Recommended Execution Batches

1. **Behavior & Security Fixes:** `LEAF-003` (P1, confirm filename precedence), `LEAF-023` (P2, `hl-core/src/git.rs`), `LEAF-014` (P2, `hl-core/src/validation/restic.rs`), `LEAF-009` (P2, `entrypoint_for`).
2. **Identity, Env & Redaction (`hl-secrets`):** `LEAF-022` (P2), `LEAF-011` (P2, after `CREDENTIALS_DIRECTORY` check), `LEAF-005` (P2, after issuer policy call), `LEAF-013` (P3), `LEAF-008` (P2, after dead-loader canary check).
3. **Pure `hl-core` Dedup & Constants:** `LEAF-001` (P2, `hl-core/src/validation/env_key.rs`), `LEAF-002` (P2) + `LEAF-016` (P3), `LEAF-006` (P3), `LEAF-007` (P3), `LEAF-010` (P3), and `LEAF-015` + `LEAF-017` + `LEAF-024` (P3, together in `hl-core/src/constants.rs`).
4. **Remaining Wiring & Cleanup:** `LEAF-012` (P2) + `LEAF-025` (P3), `LEAF-019` (P3), `LEAF-021` (P2), `LEAF-004` (P3, after `LEAF-003`), plus dead `SIGNATURE_HEADER` removal.

### Open Decisions & `[uncertain]` Items (9)

- `LEAF-003`: RESOLVED. `docker-compose.yml` beats `compose.yml` in `hl-docker` rendering; both discovery paths route through `hl_inspect::find_compose_file`.
- `LEAF-005`: RESOLVED. `hl_secrets::canonical_totp_issuer` uses the trimmed node name and falls back to `TOTP_ISSUER`. Callers without a manifest keep `TOTP_ISSUER`.
- `LEAF-008`: The dead env-file loader was fixed, not deleted; it now scans `*.env` files under `runtime_env_dir()`. Remaining check: deployed-host canary confirming stack env secrets redact on the live path (lead `N-06`).
- `LEAF-010`: RESOLVED. First-character rule (forbid leading `-`/`_`) moved into `validate_stack_name` as the single policy; zero test fixtures used leading `-`/`_` stack names.
- `LEAF-011` (a): Confirm systemd `CREDENTIALS_DIRECTORY` behavior on a live host before removing local resolvers.
- `LEAF-011` (b): Decide whether `hl-cli` and `hl-mcp` should honor systemd credentials.
- `LEAF-012`: RESOLVED. The lowercase `cf_tunnel_id` fallback is intentional legacy support and stays, now centralized with a comment in `hl_ingress::tunnel_id` (declared, uppercase, then lowercase spelling).
- `LEAF-017`: RESOLVED. The `cf_*_key` manifest fields are intentionally customizable and stay. Declared key names now drive `hl_ingress::tunnel_id` and the finalize sequence; all defaults come from the six constants in `hl-core::constants`.
- `LEAF-024`: RESOLVED. `NodeConfig.proxy_network` stays (shipped in `example.homelab.toml` and test fixtures). `PROXY_NETWORK` is the single default in `hl-core::constants`, and the renderers read the manifest value through `manifest_proxy_network`.

### Verification

Run `cargo xtask ci` after every batch per `AGENTS.md` section 5. Changes touching `hl-backup`, `hl-secrets`, or `hl-core` must also pass the deterministic wipe-and-restore integration test.

---

## Implementation Progress

- [x] LEAF-003: Unified Compose discovery on `hl_inspect::find_compose_file` in `hl-docker/src/render/yaml.rs` + `hl-backup/src/runtime.rs` (added `hl-inspect` dep); `cargo check` + docker_render + disaster_recovery pass. Precedence now `docker-compose.yml` first in hl-docker.
- [x] LEAF-023: New `crates/hl-core/src/git.rs` (`validate_revision`, `is_object_id`) + rewired `homelab-d/src/git_sync.rs` and `hl-cli/src/commands/apply/rollback.rs`; daemon_workflow + cli_workflow suites pass (34 + 39).
- [x] LEAF-014: New `crates/hl-core/src/validation/restic.rs` (`validate_restic_repository`); delegated `hl-cli/src/util.rs` and enforced in `hl-wizard/src/flows/init.rs`; cli_workflow + wizard_workflow pass (39 + 14).
- [x] LEAF-009: `hl-mcp` now uses `hl_ingress::entrypoint_for` (added `hl-ingress` dep); local `entrypoint` mapping deleted; observability_mcp suite passes (17). Behavior change: internal routes report `traefik_entrypoint: ""` instead of `"internal"`.
- [x] LEAF-022: `unescape_env_value` added to `hl-secrets::env_writer` and re-exported; `hl-backup` `unescape` now delegates to it; round-trip test passes in secrets_workflow (19) + backup_env (2).
- [x] LEAF-011: Converged identity loading on `hl_secrets::identity_path`/`load_identity` (absorbs LEAF-020): deleted `homelab-d/src/identity.rs`, rewired `web.rs` + `web/wizard.rs`; `hl-cli` delegates loads but keeps plain-path `save_identity`/`identity_exists`; `hl-mcp` identity + redact path delegate. Four suites pass (39+34+17+28). Behavior change: `hl-cli`/`hl-mcp` now honor `$CREDENTIALS_DIRECTORY`; live systemd credential verification deferred.
- [x] LEAF-005: `TOTP_ISSUER`/`TOTP_ACCOUNT` defined once in `hl-secrets::totp` and re-exported (absorbs LEAF-018); `bundle.rs` private copies deleted; `hl-wizard`, `hl-cli::wizard`, `hl-mcp::identity` now re-export; `homelab-d` web literals replaced. Per-caller issuer policies preserved (`manifest.node.name` / session node name); canonical issuer policy was deferred here and resolved in Run 2 of 3. Five suites pass (19+14+39+28+17).
- [x] LEAF-013: `load_vault_or_default` added to `hl-secrets::vault` and re-exported; rewired all 6 load-or-default sites (`hl-cli` add/session/secret/apply/plan + `hl-wizard` commit). cli_workflow + wizard_workflow + secrets_workflow + plan_workflow pass (39+2+19+14). Post-review fix: the `hl-cli` add/session/plan helpers restore the pre-identity guard (`if !layout.vault_path().is_file() { return Ok(VaultData::new()); }`) so a missing vault short-circuits to the default vault before any identity load. The original claim that every caller already had the identity in scope was inaccurate: the `secret` command and `hl-wizard` commit genuinely need it unconditionally (TOTP gate and vault re-encryption), `apply` loads it inline for the vault only, and the three guarded helpers no longer require it when the vault is absent. A new plan_workflow test pins the lazy behavior.
- [x] LEAF-008: Unified redaction engine in `hl-secrets::redact` (`Zeroizing` storage, opt-in age patterns + SENSITIVE assignment masking, `redact_value` JSON walker) with `hl-mcp` and `homelab-d` rewired to thin wrappers preserving their public APIs. `load_env_files` stayed as-is at completion; a later fix replaced its `runtime_stacks_dir()` scan with `*.env` files under `layout.runtime_env_dir()` (`crates/hl-mcp/src/redact.rs:61-87`, covered by `tests/tests/observability_mcp/redaction.rs`); deployed-host canary confirmation remains DEFERRED (lead `N-06`). observability_mcp + web_console + secrets_workflow pass (17+19+28).
- [x] LEAF-001: `is_valid_env_key` in `hl-core::validation::env_key` + rewire 5 sites (cron block moved to `validation/cron.rs` first to stay under the line cap; `validation.rs` now 168 lines). validation + inspect_workflow + secrets_workflow + wizard_workflow + cli_workflow pass.
- [x] LEAF-002: `RouteConfig::hostname` in `hl-core` (trim, dot passthrough, empty-subdomain bare-domain fallback for internal routes) + rewire 4 sites; `full_hostname` and `domain_for` deleted. ingress_workflow + ingress_config + observability_mcp pass.
- [x] LEAF-016: Admin webhook URL via `IngressConfig::admin_hostname` in `hl-cli` `print_summary` (fixes the empty-`admin_subdomain` and untrimmed-domain drift). cli_workflow passes (39).
- [x] LEAF-006: `PathLayout::stack_env_file` added to `hl-core::layout`; `hl_docker::env_file_path` now a thin delegate; 5 inline `{stack}.env` copies rewired in `hl-secrets`, `hl-log`, `hl-backup`, `hl-cli`. docker_render + secrets_workflow + backup_env + plan_workflow + core_workflow + observability_mcp pass.
- [x] LEAF-007: `load_manifest` in `hl-core::manifest` (re-exported at crate root) replaces 6 strict fs-read+parse copies; `WizardError`/`McpError` map via `#[from] CoreError`, `hl-tui` keeps `ManifestRead`/`ManifestParse` split, anyhow sites keep init/load hints. Lenient variants left as-is. core_workflow + manifest_validation + wizard_workflow + cli_workflow + daemon_workflow + observability_mcp pass (110 tests).
- [x] LEAF-010: Consolidate stack-name validation on `hl_core::validation`. First-character rule (no leading `-`/`_`) MOVED INTO `validate_stack_name` (zero test fixtures affected); `is_valid_stack_name` now delegates to it; wizard `require_stack_name` delegates with its friendly message kept. validation + manifest_validation + wizard_workflow + observability_mcp + daemon_workflow + web_console + cli_workflow pass (138 tests).
- [x] LEAF-015: `WEB_CONSOLE_PORT` in `hl-core::constants` (re-exported at crate root) replaces all 7 `8443` literals. `TAILSCALE_INTERNAL_PORT` aliases it in `hl-ingress`; `DEFAULT_HEALTH_ADDR` const became `default_health_addr()` composed via `format!` (clap `default_value_t` calls it); `homelab-d` local consts deleted. Only literal left is the source of truth. cli_workflow + ingress_workflow + remediation + deploy_units + daemon_workflow + web_console pass (125 tests).
- [x] LEAF-017: Six key-name constants (`DEFAULT_CF_API_TOKEN_KEY`, `DEFAULT_CF_ACCOUNT_ID_KEY`, `DEFAULT_CF_ZONE_ID_KEY`, `DEFAULT_CF_TUNNEL_ID_KEY`, `GITHUB_WEBHOOK_SECRET_KEY`, `WEB_API_TOKEN_KEY`) defined in `hl-core::constants`, re-exported at crate root, and every writer/reader literal rewired (16 files: `hl-cli` tunnel/init/apply/init/backup/webhook_test, `hl-wizard` gates/init/commit/commit-manifest, `hl-secrets` env_writer, `homelab-d` provider/context-secrets/step/web/main). Manifest `cf_*_key` fields kept; wizard writers emit the constants so manifest and vault stay aligned. All six literals now exist only as constant definitions. cli_workflow + wizard_workflow + daemon_workflow + web_console + secrets_workflow + ingress_workflow + backup_env + plan_workflow + deploy_units + remediation + manifest_validation pass (165 tests).
- [x] LEAF-024: `PROXY_NETWORK` defined in `hl-core::constants` (re-exported at crate root). `hl-docker::render::yaml::PROXY_NETWORK` is now a const alias (crate-root re-export preserved); `hl-wizard` local `DEFAULT_PROXY_NETWORK` deleted in favor of the import; `hl-cli::host_checks` probe/create/missing paths use the constant (`missing()` now returns owned strings so the fix command can be composed). `NodeConfig.proxy_network` field KEPT (shipped in `example.homelab.toml` and test fixtures); wiring it into renderers was deferred here and completed in Run 2 of 3. docker_render + docker_render_zero_touch + wizard_workflow + cli_workflow + manifest_validation + daemon_workflow pass (103 tests).
- [x] LEAF-004: Local `hl_inspect_engine` in `hl-backup::runtime` deleted; `is_database_stack` now delegates to `hl_inspect::DatabaseEngine::from_image(image).is_some()` (same four engine prefixes, identical split logic). backup_env + disaster_recovery pass (2+3).
- [x] LEAF-012: `tunnel_id` + `finalize_core_ingress` added in new `hl-ingress/src/finalize.rs` (re-exported at crate root; `hl-secrets` dep added, `IngressError::Secrets` variant added). `hl-cli` init/apply/backup finalize sequences replaced with the single shared call; `plan/dns.rs` and `homelab-d::context::cloudflare_runtime` route the tunnel lookup through `tunnel_id`. Also fixed the deferred `backup.rs` bootstrap path: `service_activation::activate` now seals `plain_identity_path` instead of the credential-preferring `identity_path`. cli_workflow + plan_workflow + disaster_recovery + daemon_workflow + ingress_workflow + ingress_config + web_console pass (126 tests); clippy clean on touched crates.
- [x] LEAF-025: `lookup_admin` in `homelab-d/src/context/secrets.rs` is now the single case-tolerant helper (declared, uppercase, lowercase); `with_secret_bytes` (was declared/lowercase) and `admin_secret` (was exact-only) route through it. The manual `or_else` lowercase chain in `web.rs::WebState::new` is deleted since `admin_secret(WEB_API_TOKEN_KEY)` now covers the `web_api_token` spelling. `hl_secrets::with_admin_secret` left exact as required. daemon_workflow + ingress_workflow + remediation + secrets_workflow + web_console pass (100 tests); clippy clean.
- [x] LEAF-019: `ComposeInvocation::args_prefix()` added in `hl-docker/src/compose_runner.rs`; `args(action)` now composes from it. `homelab-d/src/health.rs` (`docker_health`) and `homelab-d/src/deploy/docker.rs` (`compose_args`) both delegate to `args_prefix()` instead of rebuilding the three-flag prefix. `hl-log` and `hl-mcp` left decoupled as specified (their `--env-file`/`-f` order divergence untouched). cli_workflow + daemon_workflow + deploy_units + docker_render + docker_render_zero_touch + health_gate pass (91 tests); clippy clean.
- [x] LEAF-021: Shared `inspected`, `ensure_git_checkout`, and private `has_source_file` now live in new `hl-wizard/src/source.rs` (module declared and functions re-exported from `lib.rs`; `WizardError::Inspect(#[from] hl_inspect::InspectError)` added for transparent inspection errors). Both local copies deleted: `hl-cli/src/wizard/source.rs` (callers `wizard/add.rs` and `wizard/add/volumes.rs` now call `hl_wizard::inspected`) and `homelab-d/src/web/inspect.rs` (callers `web/wizard.rs` and `web/wizard/step/event.rs` likewise; `From<WizardError> for ApiError` carries the errors). Module doc notes that `hl-wizard` spawns `git`, consistent with its journal I/O. cli_workflow + daemon_workflow + web_console + wizard_workflow pass (115 tests); clippy clean.
- [x] CLEANUP-01: Dead `SIGNATURE_HEADER` constant and its doc comment removed from `homelab-d/src/webhook.rs` (zero references repo-wide; the live per-provider header comes from `webhook/provider.rs::signature_header`). daemon_workflow passes (34 tests); clippy clean.

> **Progress Checkpoint:** Done: 24/24 | Next: none (queue complete, final gate passed)

---

## Implementation Summary

All 24 Implementation Progress queue items are complete. Final gates passed: `cargo xtask ci` exited 0 and `cargo test -p homelab-tests --test disaster_recovery` passed 3 tests. All changes remain unstaged.

### Single sources of truth

**`hl-core`:**

- Constants: six Cloudflare, webhook, and web key names (`LEAF-017`), `WEB_CONSOLE_PORT` (`LEAF-015`), and `PROXY_NETWORK` (`LEAF-024`). The literals now exist only as definitions.
- Shared logic: `is_valid_env_key` (`LEAF-001`), `validate_restic_repository` (`LEAF-014`), `validate_revision` and `is_object_id` (`LEAF-023`), stack-name rules in `validate_stack_name` (`LEAF-010`), `RouteConfig::hostname` (`LEAF-002`), `PathLayout::stack_env_file` (`LEAF-006`), and `load_manifest` (`LEAF-007`).

**`hl-secrets`:**

- Unified redaction engine in `redact.rs` (`LEAF-008`), `load_vault_or_default` (`LEAF-013`), canonical `TOTP_ISSUER` and `TOTP_ACCOUNT` (`LEAF-005`, absorbing `LEAF-018`), shared `unescape_env_value` (`LEAF-022`), and identity loading via `identity_path` and `load_identity` (`LEAF-011`, absorbing `LEAF-020`).

**Cross-crate deduplication:**

- Compose discovery through `hl_inspect::find_compose_file` (`LEAF-003`), database engine detection through `hl_inspect::DatabaseEngine` (`LEAF-004`), MCP entrypoint mapping through `hl_ingress::entrypoint_for` (`LEAF-009`), admin webhook hostname through `IngressConfig::admin_hostname` (`LEAF-016`), core-ingress finalize through `hl_ingress::finalize_core_ingress` and `tunnel_id` (`LEAF-012`), Compose argv prefix through `ComposeInvocation::args_prefix` (`LEAF-019`), wizard source inspection and Git checkout through `hl_wizard::source` (`LEAF-021`), and case-tolerant admin key lookup in `homelab-d` (`LEAF-025`).

**Cleanup:**

- Dead `SIGNATURE_HEADER` removed (`CLEANUP-01`). Pre-flight fixes: `bundle.rs` import, `secrets_workflow/env.rs` formatting, and `plain_identity_path` in `hl-cli::identity`.

### Kept by scope lock

- Manifest `cf_*_key` fields and the `NodeConfig.proxy_network` field stay; both are intentionally customizable.
- The `restore_core_ingress` wrapper stays for the disaster recovery suite.
- `hl-log` and `hl-mcp` Compose argv builders stay decoupled per the `LEAF-019` spec.
- `hl_secrets::with_admin_secret` stays exact per the `LEAF-025` spec.

### Deferred follow-ups (documented, not queue items)

- `LEAF-008`: Deployed-host canary confirming the fixed `hl-mcp` env-file loader (`*.env` files under `runtime_env_dir()`) redacts stack env secrets on the live path. The loader was fixed, not deleted (lead `N-06`).
- `LEAF-011`: Live-host verification of systemd `CREDENTIALS_DIRECTORY` behavior, including whether `hl-cli` and `hl-mcp` should honor it.
- Minor cleanup notes: resolved in the post-extraction parity pass below.

### Verification

- Per item: `cargo check` or `cargo clippy` with `-D warnings` on touched crates, plus matching `homelab-tests` suites. All green. `cargo fmt --all -- --check` clean after every batch.
- Mid-run gates after `LEAF-008` and `LEAF-024`: `cargo xtask ci` exited 0.
- Final gate after `CLEANUP-01`: `cargo xtask ci` exited 0 and the `disaster_recovery` suite passed 3 tests.
- The `proc-macro-error2` future-incompatibility warning is expected and does not fail CI.

### Follow-up Parity Fixes (Post-Extraction)

- `hl-cli` `plan::render` now returns `Result<String>` and propagates `serde_json` serialization errors instead of `unwrap_or_default()`. `plan_workflow` passes (4 tests).
- `hl-mcp` `McpServer::new` now loads the shared persisted `TotpGuard::load(&layout)` state at `runtime/totp_guard.toml`. New test `observability_mcp::totp::failed_attempts_persist_lockout_across_servers`; `observability_mcp` passes (18 tests).
- `homelab-d` `backup_credentials_now` now returns a named `BackupError::MissingCredential` error when an enabled backup policy has a missing or blank vault key, and returns `None` only when the policy is disabled. New tests in `daemon_workflow::backup_credentials`; `daemon_workflow` passes (36 tests) and `disaster_recovery` passes (3 tests).
- `hl-cli` `run_apply` now skips identity loading when `vault.age` is absent through the local `load_vault` guard, matching `add`, `session`, and `plan`. New test `plan_workflow::apply_runs_without_vault_or_identity`; `plan_workflow` passes (4 tests).
- Living docs (`ARCHITECTURE.md`, `AGENTS.md`, `README.md`, `docs/IDLE_FOOTPRINT_AUDIT.md`, `docs/SECURITY_AUDIT.md`) aligned with the extracted single sources of truth, actual workspace dependency edges, removed files and constants, and extraction behavior changes.
- Still deferred: `LEAF-008` live-host canary for the `hl-mcp` env-file loader and `LEAF-011` live systemd `CREDENTIALS_DIRECTORY` verification. `LEAF-005` canonical TOTP issuer policy and `LEAF-024` `NodeConfig.proxy_network` renderer wiring were completed in Run 2 of 3.
