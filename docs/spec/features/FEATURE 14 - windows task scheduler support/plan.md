# SECTION 2: PLAN - Windows Task Scheduler support

## Required context
All project documents; `platform-analysis.md` §3; ADRs 0001, 0002, 0005. ADR 0007 for the Windows UI layer.

**Order changed on 2026-12-31, at the user's request:** Windows is made to work before the Linux features. The shared parts it needs from Features 2, 5, and 6 are built with it; the plans of those features say which. What needs a later feature stays open here: event channel evidence (Task 4), and toasts and start at login (Task 6). There is no history log yet (Feature 8), so runs and acknowledged failures are forgotten on exit.

## Architecture impact
```text
src/scheduler/windows/mod.rs
src/scheduler/windows/com.rs              # thread owning ITaskService; request/response channel
src/scheduler/windows/task_scheduler.rs   # TaskSchedulerProvider (discovery, fallback polling)
src/scheduler/windows/fallback.rs         # pure: difference of two looks → observations
src/scheduler/windows/task_map.rs         # pure: task facts → ScheduledTask; trigger rendering
src/scheduler/windows/result_codes.rs     # pure TaskResultCode table
src/scheduler/windows/event_log.rs        # channel status; later EvtSubscribe/EvtQuery, bookmarks → observations
src/scheduler/windows/event_map.rs        # pure: event XML fields → observations
src/tray/windows.rs                       # Shell_NotifyIconW binding of MenuModel/IconSpec
src/notifications/windows.rs              # toast notifier
src/app/autostart.rs                      # HKCU Run entry (cfg windows)
src/ui/gtk/                               # shared with Linux (ADR 0007)
src/app/paths/windows.rs                  # per-user directory, private access lists, file checks
src/app/instance/windows.rs               # lock file + named pipe for activation
src/app/lifecycle/windows.rs              # Ctrl+C, close, sign-out and shutdown
src/app/alert/windows.rs                  # message box for a failure to start without a console
```
ADR 0007 decides the window layer: GTK4 for windows, native tray and notifications.

The activation pipe is named after the user's SID and a hash of the Crontray directory, and only that user may open it. The lock and the Crontray directory are held open, so Windows refuses to delete or rename them while Crontray runs.

## Data model changes
- `WinMeta { path, folder, author, principal: Principal { account, logon_type, run_level }, triggers: Vec<TriggerInfo>, actions: Vec<ActionInfo>, hidden: bool, missed_runs: u32, last_result: Availability<TaskResultCode> }`
- `EvidenceRef::EventRecord { channel, record_id }`; `RunKey::TaskInstance(Guid)`.

## Interfaces
```rust
pub trait TaskSchedulerApi: Send + Sync {   // implemented by the COM STA thread; faked in tests
    fn list(&self) -> Result<TaskTree, ApiError>;                // folders + tasks + whether each runs + access errors
}
pub trait EventChannel: Send + Sync {
    fn status(&self) -> ChannelStatus;                           // Enabled | Disabled | AccessDenied | Missing
    fn subscribe(&self, from: Option<Bookmark>) -> Result<EventStream, ApiError>;   // Task 4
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
| `gtk4` | Window (ADR 0007) |
| `jiff` with its bundled time zones | Windows has no time zone database that can be read |
| `quick-xml` (Task 4) | Parse event XML (untrusted input; size-bounded) |

## Testing strategy
- Unit (run on all OSes): `task_map`, `result_codes`, `event_map`, trigger rendering — from fixture structs and event XML fixtures.
- Contract: provider with `FakeTaskSchedulerApi` and `FakeEventChannel`.
- Integration (`#[ignore]`, Windows CI runner): register a user task with `schtasks`-free COM calls in the test only, run it, observe completion — test-only creation in the test user's own folder and cleanup.
- Manual: Windows 10 22H2 and Windows 11 24H2 — tray, toast, history disabled/enabled.

## Security and performance constraints
- COM runs on a dedicated thread; a request that is not answered within 60 s is given up.
- Definition XML read only to extract fields, never stored.
- Event XML parsing bounded to 64 KiB per event.

## Tasks

### Task 1: ADR 0007 and Windows build
**What to build:** ADR 0007; Windows target compiles, with GTK loaded late; CI job for `x86_64-pc-windows-msvc`.
**Files likely affected:** `docs/adr/0007-*.md`, `Cargo.toml`, `build.rs`, CI
**Contract scenarios:** none (prerequisite)
**Dependencies:** Feature 1
- [x] Write ADR 0007
- [ ] Add Windows CI job running clippy and tests (written; not run yet)
- [ ] Confirm the Linux gates still pass

### Task 2: Mapping and result codes
**What to build:** `task_map.rs`, `result_codes.rs`.
**Files likely affected:** `src/scheduler/windows/task_map.rs`, `src/scheduler/windows/result_codes.rs`
**Contract scenarios:** CT-WIN-03, CT-WIN-04, CT-WIN-14, CT-WIN-15
**Dependencies:** Task 1
- [x] Write tests
- [x] Implement
- [x] Refactor

### Task 3: COM discovery and access errors
**What to build:** STA thread, folder walk, hidden tasks, unreadable reporting.
**Files likely affected:** `src/scheduler/windows/com.rs`, `src/scheduler/windows/task_scheduler.rs`
**Contract scenarios:** CT-WIN-01, CT-WIN-02
**Dependencies:** Task 2
- [x] Write contract tests with the fake API
- [x] Implement; run integration test on Windows
- [x] Refactor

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
**Contract scenarios:** CT-WIN-07, CT-WIN-08, CT-WIN-09, CT-WIN-16
**Dependencies:** Task 3
- [x] Write tests
- [x] Implement
- [x] Refactor

### Task 6: Tray, toasts, storage, autostart
**What to build:** Windows tray binding (done), toast notifier with activation, per-user ACLs including the file checks of REQ-FND-016 (done), HKCU Run entry, UI per ADR 0007 (task list and About done).
**Files likely affected:** `src/tray/windows.rs`, `src/notifications/windows.rs`, `src/app/paths.rs`, `src/app/autostart.rs`
**Contract scenarios:** CT-WIN-10, CT-WIN-11, CT-WIN-12, CT-WIN-13
**Dependencies:** Task 5
- [ ] Write failing tests (ACL check, autostart value) and manual checklist
- [ ] Implement
- [ ] Manual verification on Windows 10 and 11; gates green on all targets

### Task 7: Start, second launch, and exit
**What to build:** Private Crontray directory, instance lock, activation through a named pipe, exit on console and session events.
**Files likely affected:** `src/app/paths/windows.rs`, `src/app/instance/windows.rs`, `src/app/lifecycle/windows.rs`, `tests/contract/win_contract.rs`
**Contract scenarios:** CT-WIN-17, CT-WIN-18
**Dependencies:** Task 1
- [x] Write contract tests that start the real program
- [x] Implement
- [x] Refactor

## Review checkpoint
Reviewed 2026-12-07: assumptions 1–5 are answered.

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

## Verification log
| Date | Environment | Result |
| --- | --- | --- |
| 2026-12-31 | Windows 11, release build, GTK 4.24.2 | Tray icon thread, menu, task list with the real tasks (as many as PowerShell lists), second launch, closing the window, and Exit work. Start: 0.1 s of processor time, 21 MB. Idle: about 0.3 % of one core. Window: visible after 0.8 s, about 150 MB, not returned on close. Marking a failure as seen works in a test of the real widgets. Not checked: how the icon looks in the taskbar, sign-out and shutdown, Windows 10 |
