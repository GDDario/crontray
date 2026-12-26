# SECTION 2: PLAN - Linux systemd timer discovery

## Required context
Constitution, `architecture.md`, `conventions.md`, `platform-analysis.md` §2.3, `threat-model.md`, ADRs 0004, 0005. Features 1 and 2 complete.

## Architecture impact
```text
src/scheduler/linux/systemd.rs          # SystemdTimerProvider (one instance per bus: System, User)
src/scheduler/linux/systemd_bus.rs      # SystemdBus port + zbus implementation (proxies for Manager, Unit, Timer, Service)
src/scheduler/linux/systemd_map.rs      # pure: property maps → ScheduledTask (no I/O)
```
`SystemdBus` is a port so mapping and provider logic run against a fake bus in tests. Feature 7 reuses the same port for service properties and signals. The bus client also answers the `ServiceState` port used by Feature 3 (cron daemon running state).

## Data model changes
- `SystemdMeta { bus: System|User, timer_unit, triggered_unit, calendar: Vec<String>, monotonic: Vec<MonotonicTrigger>, persistent: bool, accuracy: Duration, randomized_delay: Duration, unit_file_state: UnitFileState, active_state: ActiveState, load_state: LoadState, transient: bool }`
- `AttentionReason::{TriggeredUnitNotFound, UnitLoadFailed(LoadErrorKind)}`
- `DisabledReason::{Masked, Inactive}`

## Interfaces
```rust
#[async_trait]
pub trait SystemdBus: Send + Sync {
    async fn list_timers(&self) -> Result<Vec<TimerSnapshot>, BusError>;          // ListUnitsByPatterns + ListUnitFilesByPatterns, GetAll per timer + triggered service
    async fn subscribe(&self) -> Result<BoxStream<'static, ManagerSignal>, BusError>; // UnitNew/Removed, UnitFilesChanged, Reloading, PropertiesChanged
    async fn is_systemd_running(&self) -> bool;                                    // /run/systemd/system exists
}
pub fn map_timer(snapshot: &TimerSnapshot, scope: &TaskScope) -> ScheduledTask;   // pure
```
`TimerSnapshot` carries a reading of the wall clock and of `CLOCK_MONOTONIC`, taken together with the properties. A monotonic next elapse becomes `wall + (next − monotonic)`, as `systemctl list-timers` does.

## Platform sources and permissions
| Source | Access | Observation |
| --- | --- | --- |
| System bus `org.freedesktop.systemd1` | read allowed to all users [VERIFY Debian, Fedora, Arch] | Event (signals after `Subscribe`) |
| Session bus `org.freedesktop.systemd1` (user manager) | own user | Event |
| logind `PrepareForSleep` on the system bus | unprivileged | Event; after a resume, next runs from monotonic triggers are recalculated. Feature 7 reuses this subscription |
| Other users' managers | not reachable | Unavailable(NotSupported) |
No polling.

## Dependencies
| Crate | Why |
| --- | --- |
| `zbus` (tokio feature) | D-Bus, mandated by the brief; already present from Feature 1 |
| `futures-util` | Stream combinators for signals |
| `rustix` (time) | Reads `CLOCK_MONOTONIC`, which the standard library does not expose as a value; safe API, no `unsafe` of our own; [VERIFY] already in the tree through `zbus` |

## Testing strategy
- Unit: `systemd_map.rs` from recorded property fixtures (`tests/fixtures/linux/systemd/*.json`, synthetic but shaped like `busctl --json` output).
- Contract: `SystemdTimerProvider` with `FakeSystemdBus` (scripted snapshots and signals, controllable disconnect).
- `#[ignore]` integration: against the real system bus; asserts each listed timer appears in `systemctl list-timers --all` output count and next elapse values are equal (tolerance 1 s). This test MAY call `systemctl` because it is test-only.

## Security and performance constraints
- `ExecStart` is read only to build `SensitiveText`; `Environment`/`EnvironmentFiles` → names only (files: path only, never read).
- All bus calls have a 5 s timeout; signal stream backpressure → resync.
- Discovery of 300 timers ≤ 1 s; zero periodic wakeups.

## Tasks

### Task 1: Property mapping
**What to build:** `systemd_map.rs` (identity, name, schedule notation, times, enabled state, attention reasons, account, sensitive command, env names).
**Files likely affected:** `src/scheduler/linux/systemd_map.rs`, fixtures
**Contract scenarios:** CT-SYD-05, CT-SYD-06, CT-SYD-08, CT-SYD-09, CT-SYD-10, CT-SYD-14, CT-SYD-17, CT-SYD-18, CT-SYD-20
**Dependencies:** Feature 2
- [ ] Write failing tests from fixtures
- [ ] Implement
- [ ] Refactor

### Task 2: Bus port and zbus implementation
**What to build:** `SystemdBus` trait, zbus proxies, batched `GetAll`, timeouts.
**Files likely affected:** `src/scheduler/linux/systemd_bus.rs`
**Contract scenarios:** CT-SYD-01, CT-SYD-02 (via ignored integration test)
**Dependencies:** Task 1
- [ ] Write the ignored integration test and confirm it fails (no implementation)
- [ ] Implement; run against the real bus on XFCE dev machine
- [ ] Refactor

### Task 3: Provider discovery for system and user managers
**What to build:** `SystemdTimerProvider` for both buses, unavailable user bus handling, not-installed detection, capability report.
**Files likely affected:** `src/scheduler/linux/systemd.rs`, `src/scheduler/linux/mod.rs`, `tests/contract/syd_contract.rs`
**Contract scenarios:** CT-SYD-01, CT-SYD-02, CT-SYD-03, CT-SYD-04, CT-SYD-15, CT-SYD-16
**Dependencies:** Task 2
- [ ] Write failing contract tests with `FakeSystemdBus`
- [ ] Implement
- [ ] Refactor

### Task 4: Change notifications and reconnection
**What to build:** Signal handling, 500 ms coalescing, reconnect backoff, resync, recalculation after a resume.
**Files likely affected:** `src/scheduler/linux/systemd.rs`
**Contract scenarios:** CT-SYD-11, CT-SYD-12, CT-SYD-13, CT-SYD-19
**Dependencies:** Task 3
- [ ] Write failing contract tests with paused Tokio time
- [ ] Implement
- [ ] Refactor; gates green

## Review checkpoint
Reviewed 2026-12-07. One LOW assumption, added 2026-12-26, is open.

## Assumptions to review
1. Assumption: Reading timer and service properties on the system bus needs no extra permission on Debian/Ubuntu, Fedora, and Arch — Impact: HIGH (if false, systemd monitoring degrades for unprivileged users) [VERIFY in Task 2]
   Assumption answer: Accepted (2026-12-07); the fact itself is still to be verified on real systems during implementation.
2. Assumption: System services without a configured user are shown as running as "root" — Impact: MEDIUM
   Assumption answer: Confirmed (2026-12-07).
3. Assumption: Installed-but-not-loaded timer unit files are listed (as inactive/disabled) — Impact: LOW
   Assumption answer: Confirmed (2026-12-07).
4. Assumption: Next runs converted from monotonic triggers are marked approximate, because suspending the computer moves them — Impact: LOW
   Assumption answer: Pending
