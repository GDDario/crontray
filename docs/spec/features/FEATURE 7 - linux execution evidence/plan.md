# SECTION 2: PLAN - Linux execution evidence

## Required context
Constitution §4, `platform-analysis.md` §2.1–§2.3, `threat-model.md` (forged log line), ADRs 0004, 0005. Features 3, 4, 6 complete.

## Architecture impact
```text
src/scheduler/linux/systemd_runs.rs   # service lifecycle observer on SystemdBus (Feature 4 port)
src/scheduler/linux/journal.rs        # JournalSource port + libsystemd implementation (sd-journal)
src/scheduler/linux/journal_cron.rs   # pure: trusted entry → CronObservation (session open, start, session close, failure line)
src/scheduler/linux/journal_systemd.rs# pure: systemd unit records → service run observations (backfill)
src/scheduler/linux/cron_sessions.rs  # pure: links start and end records by cron session (REQ-LXE-015 to 017)
src/scheduler/linux/attribution.rs    # pure: cron observation + discovered tasks → Attribution
src/scheduler/linux/host_activity.rs  # logind PrepareForSleep + boot_id → HostActivity events
src/scheduler/linux/distro.rs         # os-release → distribution family → journal group hint
```
`JournalEvidenceSource` implements `EvidenceSource`; `SystemdRunObserver` is part of `SystemdTimerProvider.start_monitoring`. The cursor is saved with the observations it covers through `ExecutionStore::record` (in-memory until Feature 8).

## Data model changes
- `EvidenceRef::{JournalCursor(String), SystemdInvocation(String)}`
- `RunKey::{SystemdInvocation(String), CronSession { boot_id, session_pid, opened_at }, AnacronJob { boot_id, job_id, started_at }}`
- `TaskScope::OtherUser` observed-only tasks: `ScheduledTask` with `schedule.kind = Unknown`, `metadata = Cron(CronMeta { observed_only: true, .. })`.
- `CronMeta.batch_dir` for periodic directory batch runs; `ObservationCoverage` "not individually observable" for scripts.

## Interfaces
```rust
pub trait JournalSource: Send + Sync {
    fn open(&self) -> Result<JournalHandle, JournalError>;            // PermissionDenied | NotAvailable | Io
}
pub trait JournalHandle: Send {
    fn seek(&mut self, pos: SeekPos) -> Result<SeekOutcome, JournalError>;  // Cursor | Since(UtcTimestamp); Outcome::CursorLost
    fn next_entry(&mut self, fields: &[&str]) -> Result<Option<JournalFields>, JournalError>; // only requested fields; MESSAGE parsed then dropped
    fn wait(&mut self, timeout: Duration) -> Result<WaitOutcome, JournalError>;  // run on a dedicated blocking thread
}
pub fn parse_cron_entry(f: &JournalFields, flavor: CronFlavor) -> Option<CronObservation>;     // pure, trusted-origin check first
pub fn attribute(obs: &CronObservation, tasks: &[CronTaskIndex]) -> Attribution;               // pure
```
The journal reader runs on one dedicated OS thread (sd-journal is not `Send`-safe across awaits) and forwards observations through the engine queue.

## Platform sources and permissions
| Source | Access | Observation |
| --- | --- | --- |
| systemd service properties/signals (system + user bus) | unprivileged read | Event |
| System journal | needs journal reader group | Event (`sd_journal_wait`) |
| User journal | own user | Event |
| logind `PrepareForSleep` | unprivileged | Event |
| `/proc/sys/kernel/random/boot_id`, `/etc/os-release` | world-readable | read once |

Field filters for journal reads: `_SYSTEMD_UNIT`, `UNIT`, `USER_UNIT`, `INVOCATION_ID`, `_COMM`, `_UID`, `_PID`, `_AUDIT_SESSION`, `_BOOT_ID`, `__REALTIME_TIMESTAMP`, `JOB_RESULT`, `EXIT_STATUS`/`EXIT_CODE` [VERIFY], `MESSAGE_ID`, `MESSAGE` (parsed in place for cron/anacron, never retained).

## Dependencies
| Crate | Why |
| --- | --- |
| `systemd` (feature `journal`, links libsystemd) | Native sd-journal access with cursors and wait; no stable pure-Rust journal reader. Requires `libsystemd-dev` at build time. Parses untrusted data → threat model already covers it |

## Testing strategy
- Unit: `journal_cron` and `journal_systemd` from synthetic field fixtures (Debian and cronie variants; forged-entry fixtures); `attribution`; distro hint table.
- Contract: `FakeJournalSource` (scripted entries, cursor loss, permission denied) + `FakeSystemdBus` with run sequences, driving the real engine from Feature 6.
- `#[ignore]` integration on a real system: run `systemd-run --user --on-active=1s /bin/false` (test-only, user scope) and assert a failed execution with exit status 1 is observed.
- `@manual`: verify on Debian 13 and Fedora 43 with cron jobs and `-L` levels; record exact log wording in `platform-analysis.md`.

## Security and performance constraints
- Trusted-origin check precedes any `MESSAGE` parsing. Entries from root without `_COMM`, `_SYSTEMD_UNIT`, and `_AUDIT_SESSION` are parsed only to compare them with open cron sessions (REQ-LXE-016).
- `MESSAGE` text never leaves the parsing function; command text from it is fingerprinted and compared, then dropped.
- Journal thread idle cost: blocked in `sd_journal_wait`, zero wake-ups.
- Backfill of 7 days processes in the background at low priority; tray is shown before backfill completes.

## Tasks

### Task 1: systemd service lifecycle (live)
**What to build:** `SystemdRunObserver` mapping property changes/job signals to observations with invocation identity and result mapping.
**Files likely affected:** `src/scheduler/linux/systemd_runs.rs`, `tests/contract/lxe_contract.rs`
**Contract scenarios:** CT-LXE-01, CT-LXE-02, CT-LXE-03
**Dependencies:** Features 4, 6
- [ ] Write failing tests with `FakeSystemdBus`
- [ ] Implement
- [ ] Refactor; run the ignored real-system test

### Task 2: Journal reader port and implementation
**What to build:** `JournalSource`/`JournalHandle`, libsystemd binding, permission and absence detection, dedicated thread, event-driven wait.
**Files likely affected:** `src/scheduler/linux/journal.rs`
**Contract scenarios:** CT-LXE-14, CT-LXE-15, CT-LXE-18
**Dependencies:** Task 1
- [ ] Write failing tests with the fake; ignored test with the real journal
- [ ] Implement
- [ ] Refactor

### Task 3: Cron and anacron entry parsing with trusted origin
**What to build:** `journal_cron.rs` for Debian cron and cronie start/end/failure records and anacron start/terminate records; `cron_sessions.rs` to link them.
**Files likely affected:** `src/scheduler/linux/journal_cron.rs`, `src/scheduler/linux/cron_sessions.rs`, fixtures
**Contract scenarios:** CT-LXE-04, CT-LXE-05, CT-LXE-06, CT-LXE-10, CT-LXE-19, CT-LXE-20, CT-LXE-21
**Dependencies:** Task 2
- [ ] Write failing tests including forged entries
- [ ] Implement
- [ ] Refactor; manual wording verification recorded

### Task 4: Attribution, observed-only tasks, batch runs
**What to build:** `attribution.rs`; observed-only tasks; periodic batch attribution and coverage note.
**Files likely affected:** `src/scheduler/linux/attribution.rs`, `src/scheduler/linux/cron.rs`
**Contract scenarios:** CT-LXE-07, CT-LXE-08, CT-LXE-09, CT-LXE-11, CT-LXE-22
**Dependencies:** Task 3
- [ ] Write failing tests
- [ ] Implement
- [ ] Refactor

### Task 5: Backfill, cursors, gaps, privacy
**What to build:** systemd history from journal, cursor persistence port, 7-day first start, cursor-loss gap, message-body discard.
**Files likely affected:** `src/scheduler/linux/journal_systemd.rs`, `src/scheduler/linux/journal.rs`
**Contract scenarios:** CT-LXE-12, CT-LXE-13, CT-LXE-17
**Dependencies:** Task 4
- [ ] Write failing tests
- [ ] Implement
- [ ] Refactor

### Task 6: Computer activity
**What to build:** boot id and logind suspend/resume events.
**Files likely affected:** `src/scheduler/linux/host_activity.rs`
**Contract scenarios:** CT-LXE-16
**Dependencies:** Feature 6
- [ ] Write failing tests with a fake logind
- [ ] Implement
- [ ] Refactor; gates green

## Review checkpoint
Reviewed 2026-12-07. One MEDIUM assumption, added 2026-12-26, is open.

## Assumptions to review
1. Assumption: Cron runs seen in the journal for accounts whose crontab is unreadable create observed-only tasks — Impact: HIGH (reveals other users' job runs that the journal already exposes to the reader)
   Assumption answer: Confirmed (2026-12-07).
2. Assumption: The `systemd` crate (libsystemd) is used for journal access — Impact: MEDIUM (adds a C library build dependency)
   Assumption answer: Confirmed (2026-12-07).
3. Assumption: First start backfills 7 days of journal history — Impact: LOW
   Assumption answer: Confirmed (2026-12-07).
4. Assumption: A cron start record without origin data counts when root wrote it and it fits a cron session of the same account opened at most 2 seconds earlier; otherwise short jobs would be lost — Impact: MEDIUM [VERIFY on Debian 13 and Fedora 43]
   Assumption answer: Pending
