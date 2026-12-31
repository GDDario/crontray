# SECTION 2: PLAN - Application foundation

## Required context
Read `docs/spec/project/constitution.md`, `architecture.md`, `conventions.md`, `threat-model.md`, and ADRs 0001, 0002, 0003 (single instance), 0005. This feature's `spec.md` and `contract.md` are the source of truth.

## Architecture impact
Creates the crate and these modules only:

```text
src/main.rs            # calls app::run() and returns its exit code
src/lib.rs             # crate lints, module declarations
src/app/mod.rs         # composition root + startup order
src/app/lifecycle.rs   # runtime, background work, signals, shutdown budget
src/app/diagnostics.rs # diagnostic log setup: file, level, warnings
src/app/paths.rs       # AppPaths: resolve + ensure owner-only, file checks
src/app/instance.rs    # single instance: lock file + activation
src/app/settings.rs    # Settings, SettingsStore (load/save atomic, preserve unknown keys)
src/app/state.rs       # AppState with `warnings: Vec<AppWarning>` (other fields added later)
src/app/events.rs      # AppCommand::{Exit, Activate}
src/core/clock.rs      # Clock trait, SystemClock, FixedClock (test)
src/core/ids.rs        # IdGenerator trait, UuidV7Generator, SequentialIdGenerator (test)
src/core/logging.rs    # tracing subscriber: size-bounded rotation + stderr, level resolution
build.rs               # tells the tests whether dbus-daemon is installed; links GTK on Windows (ADR 0007)
tests/architecture.rs
tests/contract_coverage.rs
tests/logging_hygiene.rs
.github/workflows/ci.yml
deny.toml
```

`src/core/` is a small shared kernel (no I/O in `clock`/`ids` traits) and is added to `architecture.md` §3 in Task 1.

Single instance: right after ensuring the Crontray directory, startup takes an exclusive OS file lock on `~/.crontray/crontray.lock` (`File::try_lock`, available on the MSRV 1.89 [VERIFY: network home directories]) and holds it until the process ends. The operating system releases it after a crash. The file stays empty and Crontray never deletes it. An unusable directory or lock file stops startup. While it runs, Crontray watches the Crontray directory with inotify (no periodic wake-ups), checking once more after the watch and the lock exist so that no change is missed: when the entry `crontray.lock` is no longer the file it holds, it takes the lock again on the one that is there; when the directory itself was deleted or moved, or the lock cannot be taken, it shuts down as for Exit but with a nonzero status, and without the save attempt when another process holds the lock. If inotify is not available, for example because the user's limit of instances (often 128) is reached, the same check runs every second instead. Poll justification (constitution §10): two instances must not run, the system offers no other notification then, and the check is two `stat` calls. If neither can run, startup stops. When the lock is held by another process, the new one prints that Crontray is already running, calls `Activate` on the D-Bus session name `io.github.gddario.Crontray`, and exits with status 0. That call reaches the running instance only when both share a session bus; otherwise there is nothing to bring forward (Feature 5 adds a small window for that message). The lock owner registers the D-Bus name through zbus here and through `GtkApplication` from Feature 5 on (ADR 0003); CT-FND-02, CT-FND-03, and CT-FND-19 stay green.

## Data model changes
- `AppWarning { kind: AppWarningKind, subject: WarningSubject }` where `AppWarningKind ∈ {PermissionsTooBroad, PermissionsNotRepairable, UnsafeFile, SettingsUnreadable, SettingsInvalid, LogDirUnwritable, InvalidLogLevelOverride, LockFileLost}`.
- `Settings { log_level: LogLevel }`. Unknown keys are not held in memory: a save reads the current file again and changes only the keys it knows, so keys added since the load survive too. `LogLevel` lives in `core::logging`, because `app` depends on `core` and never the reverse.
- `AppWarning.subject` is a typed `WarningSubject` (Crontray directory, log directory, one `AppFile`, log level override), not a path.
- No history log writer (Feature 8). There is no database in any feature.

## Interfaces
- `app::run() -> ExitCode` (there are no arguments yet). `app::launch(env, history, started) -> u8` is the same with injected parts: tests use it, and `started` receives `AppHandle { commands, state, background }`.
- `trait WaitingHistory: Send + Sync { fn close(&self, deadline: Instant) -> Result<(), Unsaved>; }` — the port Feature 8 implements for the last save attempt.
- Shutdown budget, counted from the request: 500 ms for background work to stop before it is aborted, 1 s for the save attempt, 100 ms to say why it closed or that history was not saved, 1 s to flush the log; the rest of the 3 s is margin.
- `AppPaths::resolve(env: &dyn EnvSource) -> Result<AppPaths, StartupError>` — `home/.crontray`, home from `$HOME`, else the account database (`getpwuid_r`), on Windows the profile folder; no XDG lookup and no path crate. `std::env::home_dir` is not used, because it accepts an empty `$HOME`.
- `AppPaths::ensure_private(&self) -> Result<(PrivateDirs, Vec<AppWarning>), StartupError>`. `PrivateDirs::open(&self, file: AppFile, access: FileAccess) -> Result<OpenedFile, OpenError>` is the only way to open a Crontray file, and checks it on its open handle. An unusable log directory makes `open` return `OpenError::DirectoryUnusable`; an unusable Crontray directory stops startup.
- `SettingsStore::load(&self) -> (Settings, Vec<AppWarning>)` (a file can be both too broad and invalid); `SettingsStore::save(&self, &Settings) -> Result<(), SettingsError>`, which refuses to replace a file it cannot read or understand
- `InstanceLock::acquire(&PrivateDirs) -> Result<InstanceLock, InstanceError>` — `AlreadyRunning` carries the lock file's warning, which the second launch reports; every other failure becomes `StartupError::InstanceCheck`, which names the path and the reason on standard error and only its kind in the diagnostic log
- `trait Clock: Send + Sync { fn now(&self) -> UtcTimestamp; }`
- `trait IdGenerator: Send + Sync { fn new_execution_id(&self) -> ExecutionId; fn new_gap_id(&self) -> GapId; }` (types live in Features 2 and 6; here a `Uuid7` newtype placeholder in `core::ids`)
- `StartupError` variants: `NoUsableDataLocation`, `NotADirectory { path }` (`~/.crontray` is not a directory), `Unsupported` (stubs of other operating systems), `RuntimeInit`, `InstanceCheck`.

## Platform sources and permissions
Linux only in this feature: session bus (single instance), ownership and permissions through `nix`, relative to open directory handles. Windows equivalents are stubs behind `cfg` that return `Unsupported` until Feature 14.

## Dependencies
| Crate | Why |
| --- | --- |
| `tokio` (rt-multi-thread, macros, sync, time, signal) | Async runtime mandated by the brief |
| `tracing`, `tracing-subscriber`, `tracing-appender` | Structured logging mandated by the brief; appender gives rotation |
| `thiserror` | Typed errors (conventions §7) |
| `serde`, `toml` | Settings file (ADR 0002) |
| `jiff` | `UtcTimestamp` (ADR 0006). The standard library does not offer a UTC timestamp type with RFC 3339 parsing. Maintained, with an MIT license option. |
| `uuid` (v7) | Generates UUIDv7 identifiers, which the standard library does not provide. Maintained, with an MIT license option. |
| `zbus` (linux) | Single instance name on the session bus |
| `nix` (Linux, `fs`, `inotify` and `user`) | Safe wrappers for account database lookup, Linux file operations and file notifications that the standard library does not expose, including descriptor-relative operations. Maintained and MIT-licensed. |
| dev: `tempfile` | Test isolation |
| dev: `nix` (`signal`) | Sends real termination signals to the processes under test |
| dev: `syn`, `regex`, `proc-macro2` | Parse Rust syntax and match contract tags in repository source files. The standard library has neither a Rust AST parser nor a regex engine, and `proc-macro2` exposes source locations for log macro tokens outside procedural macros. All three crates are maintained and offer MIT licensing. |

Linux build prerequisites of this feature: only the Rust toolchain. GTK and systemd libraries arrive with the features that use them. `dbus-daemon` is needed only to run the tests that use a private session bus; without it they are ignored.

`tracing-appender` rotates by time, not size; the size bound (15 MiB total: 3 files × 5 MiB) is a small custom writer instead of another crate. `tracing-appender` provides the background thread that writes it. Events of dependencies are not logged at any level, because their texts are outside Crontray's control (REQ-FND-006).

## Testing strategy
- Unit: paths, permissions (in `tempfile` dirs), settings load/save, level precedence, clock/id fakes.
- Contract (`tests/contract/fnd_contract.rs`): single instance with a private D-Bus daemon (`dbus-daemon --session --print-address`) — `#[ignore]` if `dbus-daemon` is not installed; shutdown timing with an in-process run.
- Static tests: architecture, contract coverage, logging hygiene parse source files with `syn`.
- Manual: CT-FND-17 in GitHub Actions, with a local lint failure reproduction in Task 1.

## Security and performance constraints
- Directory creation uses `DirBuilder::mode(0o700)`; files opened with `OpenOptions::mode(0o600)` and `O_NOFOLLOW`, except for the settings file, whose link is followed when the user owns the target. Owner, type, and mode are read from the open handle, not from the path. Windows owner and ACL checks arrive with Feature 14.
- Exit: stop intake, let the store make one last save attempt (Feature 8), and end at a 3-second deadline even if a write is blocked. Until Feature 8, a test store stands in for the history log.
- Atomic save: temp file in the same directory, `fsync`, `rename`, `fsync` dir.
- Startup to "instance ready" ≤ 300 ms without UI.

## Tasks

### Task 1: Crate skeleton and CI
**What to build:** `Cargo.toml` (edition 2024, rust-version, lints), `lib.rs`/`main.rs`, empty `app` module, `deny.toml`, GitHub Actions workflow running the four gates and a check with the minimum Rust version; add `src/core/` to `architecture.md` §3.
**Files likely affected:** `Cargo.toml`, `src/main.rs`, `src/lib.rs`, `deny.toml`, `.github/workflows/ci.yml`, `docs/spec/project/architecture.md`
**Contract scenarios:** CT-FND-01, CT-FND-17
**Dependencies:** none
- [x] Write `ct_fnd_01_library_and_binary_build` (asserts the library exposes `app::run` and the binary target exists) and confirm it fails
- [x] Create the crate and make it pass
- [x] Add CI workflow and `deny.toml`; confirm a deliberate clippy warning fails CI locally (`act` or manual run), then remove it

### Task 2: Guard tests (architecture, contract coverage, logging hygiene)
**What to build:** The three static tests with fixtures that prove they detect violations.
**Files likely affected:** `tests/architecture.rs`, `tests/contract_coverage.rs`, `tests/logging_hygiene.rs`, `tests/fixtures/guards/*`
**Contract scenarios:** CT-FND-09, CT-FND-15, CT-FND-16, CT-FND-29, CT-FND-30, CT-FND-31
**Dependencies:** Task 1
- [x] Write failing tests that run each guard against a violating fixture tree and expect a reported violation
- [x] Implement the guards (parse with `syn`; contracts parsed by regex on `@CT-` tags, plans by their `**Contract scenarios:**` lines and checklist items)
- [x] Run guards against the real tree; refactor

### Task 3: Clock and id providers
**What to build:** `Clock`, `IdGenerator`, system and test implementations.
**Files likely affected:** `src/core/clock.rs`, `src/core/ids.rs`
**Contract scenarios:** CT-FND-14
**Dependencies:** Task 1
- [x] Write failing `ct_fnd_14_*` tests (fixed clock returns the configured instant; sequential ids are ordered and deterministic; system ids are UUIDv7)
- [x] Implement
- [x] Refactor

### Task 4: Paths and private directories
**What to build:** `AppPaths` resolve/ensure with permission repair and warnings; file checks before use.
**Files likely affected:** `src/app/paths.rs`, `src/app/state.rs`
**Contract scenarios:** CT-FND-05, CT-FND-21, CT-FND-22, CT-FND-23
**Dependencies:** Task 1
- [x] Write failing tests in temp dirs (missing → created 0700; 0755 owned → 0700 + warning; not owned → untouched + warning)
- [x] Implement
- [x] Refactor

### Task 5: Settings file
**What to build:** `SettingsStore` load/save semantics.
**Files likely affected:** `src/app/settings.rs`
**Contract scenarios:** CT-FND-11, CT-FND-12, CT-FND-13, CT-FND-24
**Dependencies:** Task 4
- [x] Write failing tests (missing → defaults; invalid → defaults + warning + file unchanged; save preserves unknown keys and is atomic)
- [x] Implement
- [x] Refactor

### Task 6: Logging
**What to build:** Subscriber with size-bounded rotation, level precedence, stderr when a TTY.
**Files likely affected:** `src/core/logging.rs`, `src/main.rs`
**Contract scenarios:** CT-FND-08, CT-FND-25
**Dependencies:** Tasks 4, 5
- [x] Write failing tests (rotation keeps ≤ 3 files ≤ 5 MiB, ≤ 15 MiB total; env override wins; invalid override → warning)
- [x] Implement
- [x] Refactor

### Task 7: Lifecycle, single instance, shutdown, startup failure
**What to build:** `app::run`, signal handling, Exit command, single-instance lock and activation, saving and reporting at exit.
**Files likely affected:** `src/app/mod.rs`, `src/app/instance.rs`, `src/app/events.rs`, `src/main.rs`, `tests/contract/fnd_contract.rs`
**Contract scenarios:** CT-FND-02, CT-FND-03, CT-FND-10, CT-FND-18, CT-FND-19, CT-FND-20, CT-FND-26, CT-FND-27, CT-FND-28
**Dependencies:** Tasks 3–6
- [x] Write failing contract tests (private buses for single instance; Exit completes < 3 s; no data location → non-zero exit + stderr message)
- [x] Implement
- [x] Refactor; all gates green

### Task 8: No Crontray without its lock
**What to build:** Startup stops when the lock cannot be held; a lost lock file is taken again or Crontray closes; saving through a linked settings file is bound to its scenario.
**Files likely affected:** `Cargo.toml` (`nix` feature `inotify`), `src/app/instance.rs`, `src/app/instance/*`, `src/app/paths.rs`, `src/app/paths/*`, `src/app/lifecycle.rs`, `src/app/mod.rs`, `src/app/state.rs`, `src/app/settings.rs`, `tests/contract/fnd_contract.rs`
**Contract scenarios:** CT-FND-32, CT-FND-33, CT-FND-34, CT-FND-35, CT-FND-36, CT-FND-37
**Dependencies:** Task 7
- [x] Write failing tests for each scenario
- [x] Implement
- [x] Refactor; all gates green

## Review checkpoint
Application id, log size bound, and symlinked settings rule confirmed on 2026-11-30; one instance per user confirmed on 2026-12-24; contract check limited to finished tasks confirmed on 2026-12-26; saving through a linked settings file and no start without the lock decided on 2026-12-29.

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
7. Assumption: Saving a linked settings file writes to the link's target, outside the Crontray directory — Impact: MEDIUM
   Assumption answer: Confirmed (2026-12-29).
8. Assumption: Crontray starts, with a warning, when its lock file cannot be used, although two copies could then run — Impact: HIGH
   Assumption answer: Rejected (2026-12-29): Crontray never runs without the lock, and the user is told of the failure. This also covers an unusable Crontray directory and a lock file deleted while Crontray runs.
9. Assumption: Failed writes of the diagnostic log and failed background tasks are shown to the user only once there is a window — Impact: MEDIUM
   Assumption answer: Confirmed (2026-12-29); REQ-PRM-011 in Feature 12.

## Open verification

- REQ-FND-014 scopes exclusivity to the OS user. The implementation scopes the file lock to the resolved Crontray directory. Sessions of one user that supply different absolute `HOME` values resolve different lock files. Decide which home governs the lock, or specify another place for the per-user lock while keeping the existing storage rules.
- CT-FND-35 requires skipping the final history write if another instance took the replacement lock. Shutdown checks the loss events it has received before it starts saving. A filesystem change can still be detected after a save begins. Full write exclusivity across lock replacement needs to be resolved with the per-user lock decision and the history write port.
- CT-FND-36 permits an owned settings target outside the Crontray directory. Confirm whether to support external directories where another user can replace entries during save. Exclusive temporary file creation covers existing names, while publishing and cleanup still operate on directory entries.
