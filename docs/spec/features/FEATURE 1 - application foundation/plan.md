# SECTION 2: PLAN - Application foundation

## Required context
Read `docs/spec/project/constitution.md`, `architecture.md`, `conventions.md`, `threat-model.md`, and ADRs 0001, 0002, 0003 (single instance), 0005. This feature's `spec.md` and `contract.md` are the source of truth.

## Architecture impact
Creates the crate and these modules only:

```text
src/main.rs            # args, tracing init, app::run(), exit codes
src/lib.rs             # crate lints, module declarations
src/app/mod.rs         # composition root + lifecycle (run/shutdown)
src/app/paths.rs       # AppPaths: resolve + ensure owner-only, file checks
src/app/instance.rs    # single instance: lock file + activation
src/app/settings.rs    # Settings, SettingsStore (load/save atomic, preserve unknown keys)
src/app/state.rs       # AppState with `warnings: Vec<AppWarning>` (other fields added later)
src/app/events.rs      # AppCommand::{Exit, Activate}
src/core/clock.rs      # Clock trait, SystemClock, FixedClock (test)
src/core/ids.rs        # IdGenerator trait, UuidV7Generator, SequentialIdGenerator (test)
src/core/logging.rs    # tracing subscriber: rolling file + stderr, level resolution
tests/architecture.rs
tests/contract_coverage.rs
tests/logging_hygiene.rs
.github/workflows/ci.yml
deny.toml
```

`src/core/` is a small shared kernel (no I/O in `clock`/`ids` traits) and is added to `architecture.md` §3 in Task 1.

Single instance: right after ensuring the Crontray directory, startup takes an exclusive OS file lock on `~/.crontray/crontray.lock` (`File::try_lock` [VERIFY: MSRV and network home directories]) and holds it until the process ends. The operating system releases it after a crash. The file stays empty and is never deleted. When the lock is held by another process, the new one prints that Crontray is already running, calls `Activate` on the D-Bus session name `io.github.gddario.Crontray`, and exits with status 0. That call reaches the running instance only when both share a session bus; otherwise there is nothing to bring forward (Feature 5 adds a small window for that message). The lock owner registers the D-Bus name through zbus here and through `GtkApplication` from Feature 5 on (ADR 0003); CT-FND-02, CT-FND-03, and CT-FND-19 stay green.

## Data model changes
- `AppWarning { kind: AppWarningKind, subject: WarningSubject }` where `AppWarningKind ∈ {PermissionsTooBroad, PermissionsNotRepairable, UnsafeFile, SettingsUnreadable, SettingsInvalid, LogDirUnwritable, InvalidLogLevelOverride}`.
- `Settings { log_level: LogLevel, ..defaults }` + `extra: toml::Table` for unknown keys.
- No history log writer (Feature 8). There is no database in any feature.

## Interfaces
- `app::run(args: Args) -> Result<ExitCode, StartupError>`
- `AppPaths::resolve(env: &dyn EnvSource) -> Result<AppPaths, StartupError>` — `home/.crontray`, home from `$HOME`, else the account database (`getpwuid_r`), on Windows the profile folder; no XDG lookup and no path crate [VERIFY: `std::env::home_dir` behavior on the MSRV]; `AppPaths::ensure_private(&self) -> Vec<AppWarning>`; `AppPaths::check_file(&self, file: AppFile) -> Result<Option<AppWarning>, UnsafeFile>`
- `SettingsStore::load(&self) -> (Settings, Option<AppWarning>)`; `SettingsStore::save(&self, &Settings) -> Result<(), SettingsError>`
- `InstanceLock::acquire(&AppPaths) -> Result<InstanceLock, InstanceError>` — `InstanceError::{AlreadyRunning, Unavailable}`
- `trait Clock: Send + Sync { fn now(&self) -> UtcTimestamp; }`
- `trait IdGenerator: Send + Sync { fn new_execution_id(&self) -> ExecutionId; fn new_gap_id(&self) -> GapId; }` (types live in Features 2 and 6; here a `Uuid7` newtype placeholder in `core::ids`)
- `StartupError` variants: `NoUsableDataLocation`, `NotADirectory { path }` (`~/.crontray` is a regular file), `RuntimeInit`, `InstanceCheck`.

## Platform sources and permissions
Linux only in this feature: session bus (single instance), `chmod`/`stat` via `std::os::unix::fs`. Windows equivalents are stubs behind `cfg` that return `Unsupported` until Feature 14.

## Dependencies
| Crate | Why |
| --- | --- |
| `tokio` (rt-multi-thread, macros, sync, time, signal) | Async runtime mandated by the brief |
| `tracing`, `tracing-subscriber`, `tracing-appender` | Structured logging mandated by the brief; appender gives rotation |
| `thiserror` | Typed errors (conventions §7) |
| `anyhow` | `main.rs` only |
| `serde`, `toml` | Settings file (ADR 0002) |
| `jiff` | `UtcTimestamp` (ADR 0006) |
| `uuid` (v7) | Execution ids |
| `zbus` (linux) | Single instance name on the session bus |
| dev: `tempfile`, `proptest` | Test isolation, property tests |

`tracing-appender` rotates by time, not size; size bound (15 MiB total: 3 files × 5 MiB) implemented by a small custom `MakeWriter` instead of another crate.

## Testing strategy
- Unit: paths, permissions (in `tempfile` dirs), settings load/save, level precedence, clock/id fakes.
- Contract (`tests/contract/fnd_contract.rs`): single instance with a private D-Bus daemon (`dbus-daemon --session --print-address`) — `#[ignore]` if `dbus-daemon` is not installed; shutdown timing with an in-process run.
- Static tests: architecture, contract coverage, logging hygiene parse source files with `syn`.
- Manual: none.

## Security and performance constraints
- Directory creation uses `DirBuilder::mode(0o700)`; files opened with `OpenOptions::mode(0o600)` and `O_NOFOLLOW`, except for the settings file, whose link is followed when the user owns the target. Owner, type, and mode are read from the open handle, not from the path. Windows owner and ACL checks arrive with Feature 14.
- Exit: stop intake, let the store make one last save attempt (Feature 8), and end at a 3-second deadline even if a write is blocked. Until Feature 8, a test store stands in for the history log.
- Atomic save: temp file in the same directory, `fsync`, `rename`, `fsync` dir.
- Startup to "instance ready" ≤ 300 ms without UI.

## Tasks

### Task 1: Crate skeleton and CI
**What to build:** `Cargo.toml` (edition 2024, rust-version, lints), `lib.rs`/`main.rs`, empty `app` module, `deny.toml`, GitHub Actions workflow running the four gates; add `src/core/` to `architecture.md` §3.
**Files likely affected:** `Cargo.toml`, `src/main.rs`, `src/lib.rs`, `deny.toml`, `.github/workflows/ci.yml`, `docs/spec/project/architecture.md`
**Contract scenarios:** CT-FND-01, CT-FND-17
**Dependencies:** none
- [ ] Write `ct_fnd_01_library_and_binary_build` (asserts the library exposes `app::run` and the binary target exists) and confirm it fails
- [ ] Create the crate and make it pass
- [ ] Add CI workflow and `deny.toml`; confirm a deliberate clippy warning fails CI locally (`act` or manual run), then remove it

### Task 2: Guard tests (architecture, contract coverage, logging hygiene)
**What to build:** The three static tests with fixtures that prove they detect violations.
**Files likely affected:** `tests/architecture.rs`, `tests/contract_coverage.rs`, `tests/logging_hygiene.rs`, `tests/fixtures/guards/*`
**Contract scenarios:** CT-FND-09, CT-FND-15, CT-FND-16, CT-FND-29, CT-FND-30, CT-FND-31
**Dependencies:** Task 1
- [ ] Write failing tests that run each guard against a violating fixture tree and expect a reported violation
- [ ] Implement the guards (parse with `syn`; contracts parsed by regex on `@CT-` tags, plans by their `**Contract scenarios:**` lines and checklist items)
- [ ] Run guards against the real tree; refactor

### Task 3: Clock and id providers
**What to build:** `Clock`, `IdGenerator`, system and test implementations.
**Files likely affected:** `src/core/clock.rs`, `src/core/ids.rs`
**Contract scenarios:** CT-FND-14
**Dependencies:** Task 1
- [ ] Write failing `ct_fnd_14_*` tests (fixed clock returns the configured instant; sequential ids are ordered and deterministic; system ids are UUIDv7)
- [ ] Implement
- [ ] Refactor

### Task 4: Paths and private directories
**What to build:** `AppPaths` resolve/ensure with permission repair and warnings; file checks before use.
**Files likely affected:** `src/app/paths.rs`, `src/app/state.rs`
**Contract scenarios:** CT-FND-05, CT-FND-06, CT-FND-21, CT-FND-22, CT-FND-23
**Dependencies:** Task 1
- [ ] Write failing tests in temp dirs (missing → created 0700; 0755 owned → 0700 + warning; not owned → untouched + warning)
- [ ] Implement
- [ ] Refactor

### Task 5: Settings file
**What to build:** `SettingsStore` load/save semantics.
**Files likely affected:** `src/app/settings.rs`
**Contract scenarios:** CT-FND-11, CT-FND-12, CT-FND-13, CT-FND-24
**Dependencies:** Task 4
- [ ] Write failing tests (missing → defaults; invalid → defaults + warning + file unchanged; save preserves unknown keys and is atomic)
- [ ] Implement
- [ ] Refactor

### Task 6: Logging
**What to build:** Subscriber with size-bounded rotation, level precedence, stderr when a TTY.
**Files likely affected:** `src/core/logging.rs`, `src/main.rs`
**Contract scenarios:** CT-FND-08, CT-FND-25
**Dependencies:** Tasks 4, 5
- [ ] Write failing tests (rotation keeps ≤ 3 files ≤ 5 MiB, ≤ 15 MiB total; env override wins; invalid override → warning)
- [ ] Implement
- [ ] Refactor

### Task 7: Lifecycle, single instance, shutdown, startup failure
**What to build:** `app::run`, signal handling, Exit command, single-instance lock and activation, saving and reporting at exit.
**Files likely affected:** `src/app/mod.rs`, `src/app/instance.rs`, `src/app/events.rs`, `src/main.rs`, `tests/contract/fnd_contract.rs`
**Contract scenarios:** CT-FND-02, CT-FND-03, CT-FND-10, CT-FND-18, CT-FND-19, CT-FND-20, CT-FND-26, CT-FND-27, CT-FND-28
**Dependencies:** Tasks 3–6
- [ ] Write failing contract tests (private buses for single instance; Exit completes < 3 s; no data location → non-zero exit + stderr message)
- [ ] Implement
- [ ] Refactor; all gates green

## Review checkpoint
Application id, log size bound, and symlinked settings rule confirmed on 2026-11-30; one instance per user confirmed on 2026-12-24; contract check limited to finished tasks confirmed on 2026-12-26.

## Assumptions to review
1. Assumption: Application id is `io.github.gddario.Crontray` — Impact: HIGH (appears in D-Bus names, desktop files, and later installers; changing it after release breaks single instance and autostart)
   Assumption answer: Confirmed (2026-11-30).
2. Assumption: Single instance is per graphical session, not per user across sessions — Impact: MEDIUM
   Assumption answer: Confirmed (2026-11-30). Superseded (2026-12-24) by assumption 5.
3. Assumption: Logs rotate at 5 files × 5 MiB using a small custom size-based writer — Impact: LOW
   Assumption answer: Changed (2026-11-30): at most 15 MiB in total, as 3 files of at most 5 MiB; custom size-based writer kept.
4. Assumption: A symlinked settings file is followed only when its target is owned by the user and is never replaced — Impact: LOW
   Assumption answer: Confirmed (2026-11-30).
5. Assumption: Only one Crontray runs per user; a second copy, also from another graphical session, reports that Crontray is already running and closes; a lock held for the whole life of the process decides, without takeover — Impact: HIGH
   Assumption answer: Confirmed (2026-12-24). Replaces assumption 2.
6. Assumption: The contract coverage check requires a test only for scenarios whose plan tasks are complete, so that the gate can pass before the last feature — Impact: HIGH
   Assumption answer: Confirmed (2026-12-26).
