# SECTION 2: PLAN - Windows Task Scheduler support

## Required context
All project documents; `platform-analysis.md` §3; ADRs 0001, 0002, 0005. Features 1–13 complete on Linux. A new ADR is required before Task 1 for the Windows UI layer.

## Architecture impact
```text
src/scheduler/windows/mod.rs
src/scheduler/windows/com.rs              # STA thread owning ITaskService; request/response channel
src/scheduler/windows/task_scheduler.rs   # TaskSchedulerProvider (discovery, fallback polling)
src/scheduler/windows/task_map.rs         # pure: task facts → ScheduledTask; trigger rendering
src/scheduler/windows/result_codes.rs     # pure TaskResultCode table
src/scheduler/windows/event_log.rs        # EvtSubscribe/EvtQuery, bookmarks → observations
src/scheduler/windows/event_map.rs        # pure: event XML fields → observations
src/tray/windows.rs                       # Shell_NotifyIconW binding of MenuModel/IconSpec
src/notifications/windows.rs              # toast notifier
src/app/autostart.rs                      # HKCU Run entry (cfg windows)
src/ui/<toolkit>/                         # per ADR 0007
```
**ADR 0007 (to write in Task 1): Windows window layer.** Options: (a) GTK4 on Windows (reuses `ui/gtk`, less native), (b) native Win32/WinUI views over the same view models, (c) a cross-platform toolkit. Decided 2026-12-07: (a) GTK4 for windows, with native tray and notifications, to keep one view layer; revisit if look-and-feel is unacceptable.

## Data model changes
- `WinMeta { path, folder, author, principal: Principal { account, logon_type, run_level }, triggers: Vec<TriggerInfo>, actions: Vec<ActionInfo>, hidden: bool, missed_runs: u32, last_result: Availability<TaskResultCode> }`
- `EvidenceRef::EventRecord { channel, record_id }`; `RunKey::TaskInstance(Guid)`.

## Interfaces
```rust
pub trait TaskSchedulerApi: Send + Sync {   // implemented by the COM STA thread; faked in tests
    fn list(&self) -> Result<TaskTree, ApiError>;                // folders + tasks + access errors
    fn running(&self) -> Result<Vec<RunningInstance>, ApiError>;
}
pub trait EventChannel: Send + Sync {
    fn status(&self) -> ChannelStatus;                           // Enabled | Disabled | AccessDenied | Missing
    fn subscribe(&self, from: Option<Bookmark>) -> Result<EventStream, ApiError>;
}
pub fn map_event(fields: &EventFields) -> Option<ExecutionObservation>;   // pure
pub fn interpret(code: u32) -> TaskResultCode;                            // pure
```

## Platform sources and permissions
| Source | Access | Observation |
| --- | --- | --- |
| Task Scheduler COM | standard user; some folders denied | Poll (30 s) only in fallback; discovery refresh on events 106/140/141/142 when channel enabled |
| `Microsoft-Windows-TaskScheduler/Operational` | read for users [VERIFY]; disabled by default on many systems | Event |
Poll justification: without the operational channel Task Scheduler offers no change notification for runs.

## Dependencies
| Crate | Why |
| --- | --- |
| `windows` (TaskScheduler, Com, EventLog, Shell, UI_Notifications features) | Native APIs mandated by the brief |
| `quick-xml` | Parse event XML (untrusted input; size-bounded) |

## Testing strategy
- Unit (run on all OSes): `task_map`, `result_codes`, `event_map`, trigger rendering — from fixture structs and event XML fixtures.
- Contract: provider with `FakeTaskSchedulerApi` and `FakeEventChannel`.
- Integration (`#[ignore]`, Windows CI runner): register a user task with `schtasks`-free COM calls in the test only, run it, observe completion — test-only creation in the test user's own folder and cleanup.
- Manual: Windows 10 22H2 and Windows 11 24H2 — tray, toast, history disabled/enabled.

## Security and performance constraints
- COM initialised as STA on a dedicated thread; all calls with timeouts via cancellation of the request.
- Definition XML read only to extract fields, never stored.
- Event XML parsing bounded to 64 KiB per event.

## Tasks

### Task 1: ADR 0007 and Windows build
**What to build:** ADR 0007; Windows target compiles; CI job for `x86_64-pc-windows-msvc`.
**Files likely affected:** `docs/adr/0007-*.md`, `Cargo.toml`, CI
**Contract scenarios:** none (prerequisite)
**Dependencies:** Features 1–13
- [ ] Write ADR 0007 and get it accepted
- [ ] Add Windows CI job running fmt/clippy/test
- [ ] Confirm the Linux gates still pass

### Task 2: Mapping and result codes
**What to build:** `task_map.rs`, `result_codes.rs`.
**Files likely affected:** `src/scheduler/windows/task_map.rs`, `src/scheduler/windows/result_codes.rs`
**Contract scenarios:** CT-WIN-03, CT-WIN-04, CT-WIN-14
**Dependencies:** Task 1
- [ ] Write failing tests
- [ ] Implement
- [ ] Refactor

### Task 3: COM discovery and access errors
**What to build:** STA thread, folder walk, hidden tasks, unreadable reporting.
**Files likely affected:** `src/scheduler/windows/com.rs`, `src/scheduler/windows/task_scheduler.rs`
**Contract scenarios:** CT-WIN-01, CT-WIN-02
**Dependencies:** Task 2
- [ ] Write failing contract tests with the fake API
- [ ] Implement; run integration test on Windows
- [ ] Refactor

### Task 4: Event channel evidence
**What to build:** Channel status, subscription, bookmarks, event mapping, instance correlation, backfill.
**Files likely affected:** `src/scheduler/windows/event_log.rs`, `src/scheduler/windows/event_map.rs`
**Contract scenarios:** CT-WIN-05, CT-WIN-06
**Dependencies:** Task 3
- [ ] Write failing tests
- [ ] Implement
- [ ] Refactor

### Task 5: Fallback mode and missed runs
**What to build:** 30 s polling of running/last-run, disclosure, missed-run counter.
**Files likely affected:** `src/scheduler/windows/task_scheduler.rs`
**Contract scenarios:** CT-WIN-07, CT-WIN-08, CT-WIN-09
**Dependencies:** Task 3
- [ ] Write failing tests
- [ ] Implement
- [ ] Refactor

### Task 6: Tray, toasts, storage, autostart
**What to build:** Windows tray binding, toast notifier with activation, per-user ACLs including the file checks of REQ-FND-016, HKCU Run entry, UI per ADR 0007.
**Files likely affected:** `src/tray/windows.rs`, `src/notifications/windows.rs`, `src/app/paths.rs`, `src/app/autostart.rs`
**Contract scenarios:** CT-WIN-10, CT-WIN-11, CT-WIN-12, CT-WIN-13
**Dependencies:** Task 5
- [ ] Write failing tests (ACL check, autostart value) and manual checklist
- [ ] Implement
- [ ] Manual verification on Windows 10 and 11; gates green on all targets

## Review checkpoint
Reviewed 2026-12-07: all assumptions below are answered.

## Assumptions to review
1. Assumption: The window layer on Windows reuses GTK4 while tray and notifications are native (ADR 0007) — Impact: HIGH
   Assumption answer: Confirmed (2026-12-07).
2. Assumption: Without the operational event channel, running tasks and last run/result are checked every 30 seconds — Impact: HIGH
   Assumption answer: Confirmed (2026-12-07).
3. Assumption: Standard users can read the TaskScheduler/Operational channel when it is enabled — Impact: HIGH [VERIFY]
   Assumption answer: Accepted (2026-12-07); the fact itself is still to be verified on real systems during implementation.
4. Assumption: Left click on the Windows tray icon opens the menu, as on Linux — Impact: LOW
   Assumption answer: Confirmed (2026-12-07).
5. Assumption: Enabling of the event channel is detected on Refresh or within 5 minutes — Impact: LOW
   Assumption answer: Confirmed (2026-12-07).
