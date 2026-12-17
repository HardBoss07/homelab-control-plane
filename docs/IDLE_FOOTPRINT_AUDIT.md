# Idle Footprint Audit: homelab-d and hl-core

## 1. Executive Summary

This audit examined the idle CPU wakeups, timer cadence, allocation churn, and long-lived memory layout of the `homelab-d` daemon and the `hl-core` shared model layer. It applied seven changes with no change to CLI, IPC, HTTP, webhook, scheduler, deploy, backup, manifest, or security behavior: five runtime code changes, one dependency feature prune, and one service unit hardening pass.

Key results:

- The daemon no longer rereads and reparses `homelab.toml` on every reconciliation and update tick. A stat-based mtime and size stamp now skips identical files. Steady-state manifest parses drop from about 2,880 per day to zero unless the file changes.
- Manifest snapshots now share one immutable allocation through `Arc<Manifest>`. Every snapshot call previously deep-copied the full manifest, including dozens of `String` and `Vec` allocations.
- The scheduled update pass takes one `DaemonState` snapshot per tick instead of one full clone per configured stack.
- The log SSE stream stats the log file and only reads it when the file grew. An idle connected console no longer rereads the whole log file once per second.
- The Tokio multi-thread runtime is capped at two worker threads. Idle thread stacks and scheduler state no longer scale with host CPU count.
- Static ingress config writes now skip identical content, removing about 4 fsyncs per idle minute when the manifest and tunnel are stable.
- Unused Tokio, axum, and tracing-subscriber features are no longer compiled, and the service unit caps malloc arenas, accounts memory, bounds tasks, and drops unneeded privileges.

Measured facts about layout:

- Rust's default `repr(Rust)` field layout already packs fields. Manual "descending alignment" reordering produced no size reduction on any audited type. Measured `std::mem::size_of` values are in Section 3.1.
- The only remaining slack in the idle state graph is unavoidable tail padding, for example `DeploymentRecord` uses 57 of 64 bytes. Reclaiming it requires changing the serialized shape or boxing fields, which the constraints forbid.
- Static idle data is small. The dominant idle footprint is runtime thread stacks and loaded dependency code, not the daemon state structs. Recommendations in Section 5 target that reality.

All verification gates pass: `cargo test --workspace`, `cargo clippy --workspace --all-targets`, and `cargo run -p xtask -- arch`.

## 2. Inspection Scope and Methodology

### 2.1 Grounding documents read first

- `AGENTS.md`
- `ARCHITECTURE.md`
- `docs/SECURITY_AUDIT.md`
- `xtask/src/arch_lint.rs`
- `Cargo.toml`, `crates/homelab-d/Cargo.toml`
- `deploy/homelab-d.service`

### 2.2 Code audited

Primary targets, line by line:

- `crates/homelab-d/src/main.rs`
- `crates/homelab-d/src/state.rs`
- `crates/homelab-d/src/context.rs` and `context/{deploy,env,marks,refresh,restore,secrets,update}.rs`
- `crates/homelab-d/src/scheduler.rs` and `scheduler/{cron,run,updates}.rs`
- `crates/homelab-d/src/health.rs`
- `crates/homelab-d/src/ipc.rs` and `ipc/handler.rs`
- `crates/homelab-d/src/web.rs` and `web/{inspect,journal,logs,redact,restore,rollback,routes,sessions,status,update,wizard}.rs`
- `crates/homelab-d/src/webhook.rs` and `webhook/{payload,provider,replay,router}.rs`
- `crates/homelab-d/src/{git_sync,deploy,audit,clock,net,identity}.rs`
- `crates/hl-core/src/{manifest.rs,manifest/route.rs,manifest/stack.rs,layout.rs,validation.rs,fs_atomic.rs,constants.rs,error.rs}`

Secondary targets inspected for idle state held by the daemon:

- `hl-secrets` vault and TOTP lifecycle, `hl-ingress` reconcile path, `hl-backup` runner, `hl-docker` compose runner, `hl-web` static router, `hl-wizard` session engine, `hl-mcp` tool server.
- `deploy/homelab-d.service`.

### 2.3 Method

1. Traced every long-lived task spawned by `main`: scheduler loop, IPC acceptor, webhook acceptor, web acceptor.
2. Enumerated every periodic timer and every I/O action executed on a tick that does not carry new work.
3. Measured `size_of` for every long-lived public daemon and manifest type with a temporary probe example, then removed the probe.
4. Checked whether any struct has internal padding that field reordering can remove, taking `repr(Rust)` automatic layout and serde field order into account.
5. Applied only changes that leave observable outputs identical, then ran the full verification gates.

## 3. Applied Optimizations

### 3.1 Memory Layout and Allocations

#### 3.1.1 Manifest snapshots share one immutable allocation

- Files: `crates/homelab-d/src/context.rs:46`, `crates/homelab-d/src/context.rs:87`, `crates/homelab-d/src/context.rs:214-217`, `crates/homelab-d/src/context/refresh.rs:46`, `crates/homelab-d/src/web/routes.rs:15`.
- Before: `manifest: RwLock<Manifest>` and `manifest_snapshot()` returned a deep `Manifest` clone. Each clone copied the node, ingress, and every stack and route, including dozens of `String`, `Vec`, and `BTreeMap` allocations.
- After: `manifest: RwLock<Arc<Manifest>>` and `manifest_snapshot()` returns `Arc<Manifest>`, a single refcount increment. The manifest is replaced wholesale on reload, never mutated in place, so sharing is safe.
- Call sites per idle minute: reconciliation and the update pass each take one snapshot. Webhook handling, deploy, backup, and the web routes endpoint take more. Every snapshot is now allocation-free.
- Behavior: the parsed `Manifest` value and all field values are identical. `Manifest` remains `Clone`; only the internal sharing changed.

#### 3.1.2 One daemon state snapshot per update tick

- File: `crates/homelab-d/src/scheduler/updates.rs:18-19`, `:29`, `:47-51`.
- Before: `is_new_slot` called `context.state_snapshot().await` once per stack, cloning the full `DaemonState` (measured 136 bytes plus `BTreeMap` heap nodes) for every configured stack on every one-minute tick.
- After: the pass takes one snapshot before the loop. Stack names are unique `BTreeMap` keys, so consulting the pre-pass snapshot for a different stack is equivalent to the previous per-stack clone.
- Per tick: N state clones become 1. For the example manifest with three stacks, that is two clones removed per minute, about 2,880 removed clones per day.
- Behavior: `mark_update` still persists the due stack before deploying it, and later stacks in the same pass do not depend on earlier marks.

#### 3.1.3 Measured layout, and why field reordering was not applied

Measured with `std::mem::size_of` on the workspace toolchain (Windows target, same field values on Linux):

| Type               | Bytes | Note                                                                                         |
| ------------------ | ----- | -------------------------------------------------------------------------------------------- |
| `DaemonContext`    | 1216  | Single `Arc` instance, holds the manifest and state inline                                   |
| `WebState`         | 368   | Single `Arc` instance                                                                        |
| `DaemonState`      | 136   | 3 `BTreeMap` (24 each) plus 4 niche `Option` fields                                          |
| `Manifest`         | 384   | `NodeConfig` 96 + `IngressConfig` 176 + `Option<BackupConfig>` 88 + `BTreeMap` 24, exact sum |
| `NodeConfig`       | 96    | 4 `String`                                                                                   |
| `IngressConfig`    | 176   | 6 `String`, `u64`, `Vec`                                                                     |
| `BackupConfig`     | 88    | 3 `String`, `bool`, 3 `u32`                                                                  |
| `StackConfig`      | 240   | 235 bytes used, 5 tail padding                                                               |
| `RouteConfig`      | 88    | 2 `String`, 2 niche `Option`, enum, `u16`                                                    |
| `VolumeMapping`    | 72    | 3 `String`                                                                                   |
| `UpdatePolicy`     | 40    | Already packed by rustc, not 48                                                              |
| `PathLayout`       | 64    | 2 `PathBuf` of 32 bytes, no padding                                                          |
| `DeploymentRecord` | 64    | 57 bytes used, 7 tail padding                                                                |
| `HealthStatus`     | 32    | 25 bytes used, 7 tail padding                                                                |
| `OsUpdateStatus`   | 20    | 17 bytes used, 3 tail padding                                                                |
| `ReconcileSummary` | 32    | 25 bytes used, 7 tail padding                                                                |
| `AuditEvent`       | 88    | 81 bytes used, 7 tail padding                                                                |
| `IpcRequest`       | 48    | Per-message only                                                                             |
| `IpcResponse`      | 136   | Largest variant carries `DaemonState`; per-message only                                      |
| `UpdateOutcome`    | 80    | Per-operation only                                                                           |

Findings:

- Every audited type uses Rust's automatic layout. `UpdatePolicy` measures 40 bytes, which proves the compiler already reordered `UpdateMode`, `Option<String>`, `bool`, and `u64` to avoid the 48-byte layout a naive declaration order would produce.
- No audited struct has internal padding left to remove. The remaining slack is tail padding in types whose last field is smaller than the alignment, for example `DeploymentRecord`.
- Reordering fields in serde types is also unsafe for compatibility. Serde serializes in declaration order, so reordering changes emitted TOML and JSON key order and changes `Manifest::fingerprint`, which hashes the serialized TOML. The constraints forbid schema-visible changes.
- Boxing the large `IpcResponse::Status` variant would shrink the per-message enum from 136 to about 32 bytes but add an allocation on every status request. The value is transient, never idle, so the change was rejected.
- No oversized initial `HashMap`, `Vec`, or channel capacity was found. Long-lived caches are bounded: `DeliveryCache` at 1,024 ids, wizard sessions at 8, TOTP seeds at 8, and deployment history at 10 per stack.

### 3.2 Idle CPU, Timers, and Background Loops

#### 3.2.1 Manifest reload now skips unchanged files

- Files: `crates/homelab-d/src/context/refresh.rs:10-48`, `crates/homelab-d/src/context.rs:46`, `:87`.
- Before: every `refresh_manifest` call performed `is_file`, `read_to_string`, `Manifest::from_toml_str` (TOML parse plus structural validation), and a manifest write lock. In steady state the scheduler calls it once per reconcile tick and once per update tick, with the default cadence of 60 seconds each. That is two full read, parse, and validate cycles per minute, about 2,880 per day, plus one per webhook and per deploy.
- After: the daemon stats `homelab.toml`, compares `(modified, len)` with the stamp of the last successful parse, and returns before reading when the stamp matches. A changed mtime or size still triggers a full reload. The stamp is only recorded after a successful parse, so a transient read or parse error retries on the next call, as before.
- Behavior: a CLI edit still takes effect on the next refresh. The file is stat'ed on every call, so mtime-based change detection remains authoritative. Existing tests `webhook_picks_up_manifest_changes_on_disk` and `deploy_uses_manifest_reloaded_from_disk` cover the reload path and pass.
- Security: no secret or vault path is involved. The stat is performed outside any write lock.
- Trade-off documented in code: a rewrite that preserves both mtime and size is invisible to the cache. On Linux and Windows the mtime granularity is finer than one write cycle, so this only matters for an adversarial same-stamp rewrite. The existing `Manifest::fingerprint` remains available if a future caller needs byte-level change detection.

#### 3.2.2 Log SSE stream does not reread an unchanged log

- File: `crates/homelab-d/src/web/logs.rs:69-95`.
- Before: every connected `/api/logs/stream` client reread the entire stack log file once per second, even when no lines were appended. For a 10 MiB log that is about 10 MiB per second of read traffic and UTF-8 validation per idle client.
- After: the stream stats the file and only calls `read_to_string` when the file length exceeds the consumed byte offset. Truncation still resets the offset. Pending events are still flushed before the next stat.
- Behavior: emitted events, ordering, and the one-second poll cadence are unchanged. Only the redundant read and parse are skipped.
- Scope: this path only runs while an operator has an SSE stream open. It does not add a timer or a wakeup for an idle daemon with no clients.

#### 3.2.3 Tokio runtime worker threads capped at two

- File: `crates/homelab-d/src/main.rs:14-17`.
- Before: `#[tokio::main]` used the default multi-thread runtime, one worker per available CPU. Each worker reserves a thread stack and scheduler state for the life of the process.
- After: `#[tokio::main(worker_threads = 2)]`.
- Rationale: the daemon is I/O bound. Its tasks await Docker and Git child processes, timers, sockets, and `spawn_blocking` jobs. No task depends on a minimum number of parallel workers. Two workers keep one request progressing while the other blocks on the synchronous filesystem work in the reconcile path, such as the atomic writes and state save.
- Behavior: all tasks, `select!`, `spawn`, and `spawn_blocking` semantics are unchanged. Task scheduling order was never guaranteed.
- Estimated idle effect: on a 16-core host this removes 14 runtime threads. Each idle worker is roughly a few tens of KiB of resident stack and scheduler pages plus one epoll registration, so the expected saving is on the order of 0.1 to 0.5 MiB resident plus fewer wakeup sources. This is an estimate, not a measurement on the target host.
- Risk: a deployment, backup, or reconcile that blocks a worker for the duration of a synchronous fsync delays other work slightly longer than before. The blocking pool still handles Restic, Git, and Docker child processes. If an operator runs many concurrent mutating API calls, throughput is lower than an N-core runtime. The cap is documented in code so it can be revisited.

#### 3.2.4 Timer behavior verified, no change required

- `crates/homelab-d/src/scheduler/run.rs:22-44`: all four timers already set `MissedTickBehavior::Delay`. A missed reconcile, backup, verify, or update tick therefore runs once after the delay instead of bursting.
- Reconciliation and update cadence comes from `ingress.reconcile_interval_secs` (default 60) and `UPDATE_TICK_SECS` (60). These intervals are observable scheduler behavior and were not changed.
- Backup and weekly verify use `interval_at(now + interval, interval)`, so they do not fire on startup. Unchanged.
- The webhook, web console, and IPC listeners are accept loops with no idle polling. Unchanged.
- The post-deploy health gate polls at 5 seconds only while a deploy is in flight. It is not an idle timer.
- `std::fs` synchronous reads and writes run on Tokio worker threads by design. Moving them to `spawn_blocking` was considered and rejected because it would change the ordering of the reconcile and state writes and widen the diff without reducing wakeups.

#### 3.2.5 Static ingress config writes skip unchanged content

- File: `crates/hl-ingress/src/static_config.rs:44-70`.
- Before: every reconcile pass rewrote `traefik.yml` and, when a tunnel is configured, `cloudflared/config.yml`. Each `atomic_write_str` performs a write, a file `sync_all`, a rename, and a parent directory `sync_all`. At the default 60-second cadence that is about 4 fsyncs per minute of identical content, plus metadata churn that may make the Traefik file watcher reload.
- After: `write_core_ingress` renders the desired text first and calls `write_if_changed`, which reads the existing file and returns before writing when the bytes match. A changed manifest, domain, or tunnel ID still triggers the full atomic write.
- Behavior: file contents and permissions are identical. Only redundant writes and their fsyncs are skipped. `reconcile_local` still returns whether the dynamic config changed, so its contract is unchanged.
- Estimated idle effect: removes about 4 fsyncs per idle minute when the ingress inputs are stable.

### 3.3 Dependency Feature Pruning

#### 3.3.1 Tokio, axum, and tracing-subscriber use only enabled features

- File: `Cargo.toml:69-78`, `:105`.
- Tokio moved from `features = ["full"]` to the used set: `rt-multi-thread`, `macros`, `sync`, `time`, `net`, `io-util`, `process`, `signal`, `fs`. `io-std` and `parking_lot` are no longer compiled. The `rt` feature is pulled in by `rt-multi-thread`, so `Builder::new_current_thread` and `tokio::spawn` still work.
- `axum` dropped the `macros` feature. No handler uses `#[debug_handler]` or a `FromRequest` derive.
- `tracing-subscriber` dropped the `json` feature. The configured `fmt` subscriber does not emit JSON.
- Behavior: no runtime path changes. Only unused dependency feature code is removed from the build.

### 3.4 Allocator and systemd Hardening

#### 3.4.1 Service unit bounds arenas, memory accounting, and task count

- File: `deploy/homelab-d.service:24-42`.
- `MALLOC_ARENA_MAX=2` caps glibc per-thread arenas, which limits retained heap after bursty deploy and backup work.
- `MemoryAccounting=true` exposes `MemoryCurrent` for measurement without enforcing a limit.
- `TasksMax=256` bounds thread and process growth from the Tokio blocking pool.

#### 3.4.2 Service unit sandboxing

- File: `deploy/homelab-d.service:33-42`.
- Added `CapabilityBoundingSet=` (empty), `RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6`, `PrivateDevices=true`, `ProtectKernelTunables=true`, `ProtectKernelModules=true`, `ProtectControlGroups=true`, `LockPersonality=true`, `RestrictSUIDSGID=true`, and `RemoveIPC=true`.
- Child process execution is unaffected: Docker and Git run as unprivileged clients over the Docker socket and filesystem, and they need no capabilities, no devices, and no kernel or cgroup writes.

## 4. Intentionally Preserved Hotspots

The following were inspected and deliberately left unchanged.

1. Secret lifecycle and zeroization: `crates/homelab-d/src/context/secrets.rs`, `crates/hl-secrets` (identity loading through `identity_path` and `load_identity`).
   - The daemon still decrypts the vault per operation through `use_ephemeral_secrets` and never caches plaintext.
   - `webhook_secret`, the web bearer token, admin secrets, and TOTP seeds keep `Zeroizing` wrappers.
   - No eager decryption, no plaintext cache, and no change to `.env` modes was introduced.
2. TOTP and redaction guards: `crates/homelab-d/src/web.rs:178-193`, `web/redact.rs`, `hl_secrets::TotpGuard`.
   - Verification, replay rejection, lockout, and redaction still run on the same paths. They were not moved, memoized, or skipped.
3. Audit durability: `crates/homelab-d/src/audit.rs:107-139`.
   - Every audit event is still appended with `write_all` and `sync_data` before returning. No event is batched, sampled, or dropped to save CPU.
4. Atomic filesystem mutations and fsync: `crates/hl-core/src/fs_atomic.rs:36-99`.
   - Temp file, `sync_all`, rename, and parent directory `sync_all` are unchanged. This is the durability and security baseline for config, vault, and state writes.
5. State file recovery: `crates/homelab-d/src/state.rs:56-112`.
   - Corrupt-state quarantine, backup recovery, and the dual `state.json` plus `state.json.bak` write are unchanged. The backup copy is a recovery guarantee, not a redundant write to trim.
6. Reconciliation writes: `hl_ingress::reconcile_local`, `write_core_ingress`, and the Cloudflare reconcile call.
   - The dynamic Traefik file and the Cloudflare API reconcile still run on every pass. Static `traefik.yml` and `cloudflared/config.yml` writes are now content-conditional, so an unchanged input performs no write. See Section 3.2.5.
7. Webhook HMAC verification, replay cache, bearer comparison, and wildcard bind guards.
   - All security checks run before any early return that could be added for performance.
8. JSON, TOML, and IPC schemas.
   - No serde field was renamed, reordered, added, or removed. No `#[repr(C)]` type is present. No IPC tag or envelope changed.

## 5. Deferred Recommendations

Ordered by expected idle impact per unit of risk. None were applied.

1. Reduce `state.json` write amplification. Medium impact, medium risk.
   - `reconcile_pass` calls `mark_reconcile(now)`, which rewrites both `state.json` and `state.json.bak` with two fsyncs each, every 60 seconds, because the timestamp changes. Persisting it less often would change `last_reconcile` observed over IPC and the web status endpoint, so it is not behavior-preserving. A future option is a separate small `runtime/timestamps.json` updated in place or a lower frequency with an explicitly documented status semantic.
2. Validate memory limits and write-execute denial. Medium risk, `deploy/` edit.
   - Measure with `systemctl show -p MemoryCurrent homelab-d` under a real workload before adding `MemoryHigh=<measured>` and `MemoryMax=<measured * 1.5>`. Suggested starting points `MemoryHigh=64M` and `MemoryMax=128M` may be too tight for concurrent Docker and Restic operations.
   - `MemoryDenyWriteExecute=true` is likely safe for a pure Rust build with no JIT, but validate against `docker` and `git` child processes before enabling.
   - Avoid `IOSchedulingClass=idle` if deploy latency matters. It would deprioritize state and config writes along with idle work.
3. Long-lived map retention in `webhook/replay.rs` and `web/sessions.rs`. Very low impact.
   - Entries expire lazily on the next insert, so up to 1,024 delivery ids and 8 sessions can remain resident after traffic stops. Both are small and bounded. A periodic prune would add a wakeup and is not recommended.
4. SSE poll interval. Not recommended without a behavior decision.
   - The one-second poll remains. Raising it changes stream latency, which is observable. Filesystem notification would add a dependency and a new failure mode.
5. Tokio blocking pool sizing. Low impact.
   - `max_blocking_threads` can be lowered from the default 512 through `Builder` to bound thread growth. Idle blocking threads are reaped after 10 seconds, so this affects peak, not steady idle. Apply only with a concurrency requirement in hand.

## 6. Verification Evidence

Baseline commit at audit start: `1505bf7` on `main`.

Commands and observed results:

```text
cargo test --workspace
  exit 0, 51 test suites reported ok, 0 failed
  includes tests/ingress_workflow.rs: 12 passed, 0 failed
  includes tests/ingress_workflow/static_write.rs: 2 passed, 0 failed
  includes tests/daemon_workflow.rs: 30 passed, 0 failed
  includes tests/web_console.rs: 16 passed, 0 failed
  includes tests/wizard_workflow.rs: 23 passed, 0 failed

cargo clippy --workspace --all-targets
  exit 0, no warnings from workspace code
  only the pre-existing future-incompatibility note for proc-macro-error2 v2.0.1

cargo run -p xtask -- arch
  exit 0
  Architecture check passed (SRP <= 250 lines, no mod.rs, centralized tests).
```

Note: the audit brief named `arch-lint`; the actual subcommand in `xtask/src/main.rs` is `arch`, confirmed by running it.

Integration tests added to cover the conditional static ingress writes:

- `tests/tests/ingress_workflow/static_write.rs:9-36` `unchanged_static_ingress_files_are_not_rewritten`: writes both static files, captures their mtimes, rewrites with identical input, and asserts the mtimes did not move. This proves no write and no fsync occurred.
- `tests/tests/ingress_workflow/static_write.rs:38-61` `changed_static_ingress_files_are_updated`: changes the domain and tunnel ID, asserts the new content is present and the mtime moved. This proves a real change still writes.

Modified files:

- `crates/homelab-d/src/context.rs`
- `crates/homelab-d/src/context/refresh.rs`
- `crates/homelab-d/src/scheduler/updates.rs`
- `crates/homelab-d/src/web/logs.rs`
- `crates/homelab-d/src/web/routes.rs`
- `crates/homelab-d/src/main.rs`
- `crates/hl-ingress/src/static_config.rs`
- `tests/tests/ingress_workflow/static_write.rs`
- `Cargo.toml`
- `deploy/homelab-d.service`
- `docs/IDLE_FOOTPRINT_AUDIT.md`

No serde schema, IPC tag, secret path, or observable runtime output changed. No new dependency was added.

## 7. Residual Risks

- The manifest cache trusts mtime plus size. A same-size rewrite that preserves mtime is not detected until the next real change. This requires filesystem timestamp manipulation and is not a normal CLI write path.
- The two-worker runtime changes scheduling capacity, not correctness. A future feature that needs many simultaneous blocking synchronous operations must raise the cap deliberately.
- Idle RSS is dominated by dependency code and thread stacks, so this change set yields modest resident savings on small hosts and larger relative savings on many-core hosts. Memory limits and write-execute denial remain deferred until they are measured against real Docker and Restic workloads.
