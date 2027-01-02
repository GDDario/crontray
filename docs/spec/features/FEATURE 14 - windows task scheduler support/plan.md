# SECTION 2: PLAN - Windows Task Scheduler support

## Required context
All project documents; `platform-analysis.md` §3; ADRs 0001, 0002, 0005. ADR 0007 for the Windows UI layer. ADR 0008 for turning on task history.

**Order changed on 2026-12-31, at the user's request:** Windows is made to work before the Linux features. The shared parts it needs from Features 2, 5, and 6 are built with it; the plans of those features say which. The policy and the texts of notifications come from Feature 11. There is no history log yet (Feature 8), so runs and acknowledged failures are forgotten on exit.

## Architecture impact
```text
src/scheduler/windows/mod.rs
src/scheduler/windows/com.rs              # thread owning ITaskService; request/response channel
src/scheduler/windows/task_scheduler.rs   # TaskSchedulerProvider (discovery, fallback polling)
src/scheduler/windows/fallback.rs         # pure: difference of two looks → observations
src/scheduler/windows/task_map.rs         # pure: task facts → ScheduledTask; trigger rendering
src/scheduler/windows/result_codes.rs     # pure TaskResultCode table
src/scheduler/windows/event_log.rs        # channel status; EvtSubscribe on a thread of its own → EventFacts
src/scheduler/windows/event_map.rs        # pure: EventFacts → observations, run by run
src/tray/windows.rs                       # Shell_NotifyIconW binding of MenuModel/IconSpec
src/notifications/windows.rs              # toast notifier
src/admin/{mod,windows}.rs                # the one elevated action: TaskHistorySwitch (ADR 0008)
src/app/autostart.rs, autostart/windows.rs # start at login; HKCU Run entry
src/app/options.rs                        # task history and start at login, as chosen in the tray menu
src/app/notify.rs                         # shows the candidates that the policy lets through
packaging/windows/                        # Inno Setup script, packaging script, test of the setup program
src/ui/gtk/                               # shared with Linux (ADR 0007)
src/app/paths/windows.rs                  # per-user directory, private access lists, file checks
src/app/instance/windows.rs               # lock file + named pipe for activation
src/app/lifecycle/windows.rs              # Ctrl+C, close, sign-out and shutdown
src/app/alert/windows.rs                  # message box for a failure to start without a console
```
ADR 0007 decides the window layer: GTK4 for windows, native tray and notifications.

**Two ways to see runs.** While the channel is on, runs come from its events. The tasks are then looked at 2 s after an event of a run, at most every 30 s, because the next run and the last result change with it; 1 s after a definition changed, at most every 5 s; and every 5 minutes, which also notices that the channel was turned off. While it is off or cannot be read, the tasks are looked at every 30 s, and each look asks whether the channel is on. Refresh asks at once. A channel that is on but cannot be read is tried again after 5 minutes.

**Catching up.** At the start, the events of the last 7 days are read first, then the tasks are looked at, then the events are reported as backfill. The last run that Task Scheduler keeps is added only for a task whose last run is in no event. After an interruption, reading goes on after the last event.

The activation pipe is named after the user's SID and a hash of the Crontray directory, and only that user may open it. The lock and the Crontray directory are held open, so Windows refuses to delete or rename them while Crontray runs.

## Data model changes
- `WinMeta { path, folder, author, principal: Principal { account, logon_type, run_level }, triggers: Vec<TriggerInfo>, actions: Vec<ActionInfo>, hidden: bool, missed_runs: u32, last_result: Availability<TaskResultCode> }`
- `EvidenceRef::EventRecord(u64)`; `RunKey::Named` with the instance, `RunKey::Record(u64)` for a run that a single event tells of without naming it.
- `AccessHint { text, remedy: Option<Remedy> }`, where `Remedy::TaskHistory` is what the menu offers to do.

## Interfaces
```rust
pub trait TaskSchedulerApi: Send + Sync {   // implemented by the COM STA thread; faked in tests
    fn list(&self) -> Result<TaskTree, ApiError>;                // folders + tasks + whether each runs + access errors
}
pub trait EventChannel: Send + Sync {
    fn status(&self) -> ChannelStatus;                           // Enabled | Disabled | AccessDenied | Missing
    fn subscribe(&self, last: Option<Bookmark>) -> Result<EventStream, ChannelStatus>;
}
impl RunTracker { pub fn read(&mut self, event: &EventFacts, origin: Origin) -> Vec<ExecutionObservation>; }   // pure
pub trait TaskHistorySwitch: Send + Sync { fn is_elevated(&self) -> bool; fn turn_on(&self) -> Result<(), SwitchError>; }
pub trait Autostart: Send + Sync { fn is_on(&self) -> Result<bool, AutostartError>; fn set(&self, on: bool) -> Result<(), AutostartError>; }
pub fn interpret(code: u32) -> TaskResultCode;                            // pure
```

## Platform sources and permissions
| Source | Access | Observation |
| --- | --- | --- |
| Task Scheduler COM | standard user; some folders denied | Poll: every 30 s in the fallback; after events and every 5 minutes otherwise |
| `Microsoft-Windows-TaskScheduler/Operational` | read for interactive users; disabled by default on many systems; turned on by an administrator | Event |
Poll justification: without the operational channel Task Scheduler offers no change notification for runs, and no event tells that a next run or the channel itself changed.

## Dependencies
| Crate | Why |
| --- | --- |
| `windows` (TaskScheduler, Com, EventLog, Registry, Shell, UI_Notifications features) | Native APIs mandated by the brief |
| `gtk4` | Window (ADR 0007) |
| `jiff` with its bundled time zones | Windows has no time zone database that can be read |

## Testing strategy
- Unit (run on all OSes): `task_map`, `result_codes`, `event_map`, trigger rendering — from fixture structs; the sequences of events are those of a real Windows.
- Contract: provider with `FakeTaskSchedulerApi` and `FakeEventChannel`.
- Integration (`#[ignore]`, Windows CI runner): `tests/contract/win_events.rs` turns on task history both ways, registers tasks in a folder of its own, runs them, and compares what is observed live and after a restart. It does nothing unless `CRONTRAY_TEST_CHANGES_SYSTEM` is set.
- Setup program (Windows CI runner): `packaging/windows/test-setup.ps1` installs, runs and removes Crontray in both ways.
- Manual: Windows 10 22H2 and Windows 11 24H2 — tray, toast, history disabled/enabled.

## Security and performance constraints
- COM runs on a dedicated thread; a request that is not answered within 60 s is given up.
- Definition XML read only to extract fields, never stored.
- Windows renders only the values that are used, so no event XML is parsed. An event that needs more than 64 KiB is left out. At most 50 000 events of the past are kept until they are processed.
- `wevtutil.exe` is run by absolute path with constant arguments (ADR 0008).

## Tasks

### Task 1: ADR 0007 and Windows build
**What to build:** ADR 0007; Windows target compiles, with GTK loaded late; CI job for `x86_64-pc-windows-msvc`.
**Files likely affected:** `docs/adr/0007-*.md`, `Cargo.toml`, `build.rs`, CI
**Contract scenarios:** none (prerequisite)
**Dependencies:** Feature 1
- [x] Write ADR 0007
- [x] Add Windows CI job running clippy and tests
- [x] Confirm the Linux gates still pass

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
**What to build:** Channel status, subscription, bookmarks, event mapping, instance correlation, backfill, endings, and the change between events and fallback.
**Files likely affected:** `src/scheduler/windows/event_log.rs`, `src/scheduler/windows/event_map.rs`, `src/scheduler/windows/task_scheduler.rs`, `src/monitor/reducer.rs`
**Contract scenarios:** CT-WIN-05, CT-WIN-06, CT-WIN-20, CT-WIN-24, CT-WIN-25
**Dependencies:** Task 3
- [x] Write failing tests
- [x] Implement
- [x] Refactor

### Task 5: Fallback mode and missed runs
**What to build:** 30 s polling of running/last-run, disclosure, missed-run counter.
**Files likely affected:** `src/scheduler/windows/task_scheduler.rs`
**Contract scenarios:** CT-WIN-07, CT-WIN-08, CT-WIN-09, CT-WIN-16
**Dependencies:** Task 3
- [x] Write tests
- [x] Implement
- [x] Refactor

### Task 6: Tray, toasts, storage, autostart
**What to build:** Windows tray binding, toast notifier with activation, per-user ACLs including the file checks of REQ-FND-016, HKCU Run entry, UI per ADR 0007 (task list and About).
**Files likely affected:** `src/tray/windows.rs`, `src/notifications/windows.rs`, `src/app/paths.rs`, `src/app/autostart.rs`
**Contract scenarios:** CT-WIN-10, CT-WIN-11, CT-WIN-12, CT-WIN-13
**Dependencies:** Task 5
- [x] Write failing tests (ACL check, autostart value)
- [x] Implement
- [ ] Manual verification on Windows 10 and 11: CT-WIN-10 and CT-WIN-11. Blocked: needs a Windows 10 computer, and a Windows 11 one that shows notifications (see the verification log)

### Task 7: Start, second launch, and exit
**What to build:** Private Crontray directory, instance lock, activation through a named pipe, exit on console and session events.
**Files likely affected:** `src/app/paths/windows.rs`, `src/app/instance/windows.rs`, `src/app/lifecycle/windows.rs`, `tests/contract/win_contract.rs`
**Contract scenarios:** CT-WIN-17, CT-WIN-18
**Dependencies:** Task 1
- [x] Write contract tests that start the real program
- [x] Implement
- [x] Refactor

### Task 8: Turning on task history
**What to build:** ADR 0008, the switch behind a port, the menu entry, turning it on when started as administrator, and a guard that no other code elevates.
**Files likely affected:** `src/admin/`, `src/app/options.rs`, `src/tray/menu.rs`, `tests/architecture.rs`
**Contract scenarios:** CT-WIN-19, CT-WIN-21, CT-WIN-22
**Dependencies:** Task 4
- [x] Write failing tests
- [x] Implement
- [x] Refactor

### Task 9: Setup program
**What to build:** Inno Setup script with both ways to install, packaging of the GTK libraries with their licenses, and a test of it in CI.
**Files likely affected:** `packaging/windows/`, `.github/workflows/ci.yml`
**Contract scenarios:** CT-WIN-23
**Dependencies:** Tasks 6, 8
- [x] Write the test script
- [x] Implement
- [ ] Manual verification of both ways on Windows 11, with the prompt of Windows. Blocked: only a person can answer the prompt (see the verification log)

## Review checkpoint
Reviewed 2026-12-07: assumptions 1–5 are answered.

## Assumptions to review
1. Assumption: The window layer on Windows reuses GTK4 while tray and notifications are native (ADR 0007) — Impact: HIGH
   Assumption answer: Confirmed (2026-12-07).
2. Assumption: Without the operational event channel, running tasks and last run/result are checked every 30 seconds — Impact: HIGH
   Assumption answer: Confirmed (2026-12-07).
3. Assumption: Standard users can read the TaskScheduler/Operational channel when it is enabled — Impact: HIGH [VERIFY]
   Assumption answer: Accepted (2026-12-07); verified on 2027-01-01 from the access list of the channel.
4. Assumption: Left click on the Windows tray icon opens the menu, as on Linux — Impact: LOW
   Assumption answer: Confirmed (2026-12-07).
5. Assumption: Enabling of the event channel is detected on Refresh or within 5 minutes — Impact: LOW
   Assumption answer: Confirmed (2026-12-07).

6. Assumption: Crontray offers to turn on task history, and does it by itself when started as administrator — Impact: HIGH
   Assumption answer: Confirmed (2027-01-01) by the project owner (ADR 0008).

## Verification log
| Date | Environment | Result |
| --- | --- | --- |
| 2026-12-31 | Windows 11, release build, GTK 4.24.2 | Tray icon thread, menu, task list with the real tasks (as many as PowerShell lists), second launch, closing the window, and Exit work. Start: 0.1 s of processor time, 21 MB. Idle: about 0.3 % of one core. Window: visible after 0.8 s, about 150 MB, not returned on close. Marking a failure as seen works in a test of the real widgets. Not checked: how the icon looks in the taskbar, sign-out and shutdown, Windows 10 |
| 2027-01-01 | Windows 11, release build, setup program for the current user | Installing, running with only the packed libraries, start at login, and removing while Crontray runs work. The menu offers task history and start at login. Windows accepts notifications, but they are turned off on this computer, so none was seen or clicked. Not checked: the prompt of Windows, the setup for all users, Windows 10 |
| 2027-01-01 | CI, `windows-latest`, as administrator | With a real Task Scheduler: turning on task history, and the runs of test tasks read from its events (`tests/contract/win_events.rs`). The setup program installs, starts and removes Crontray both ways; for all users it turns on task history (`packaging/windows/test-setup.ps1`) |
