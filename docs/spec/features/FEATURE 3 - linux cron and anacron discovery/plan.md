# SECTION 2: PLAN - Linux cron and anacron discovery

## Required context
Constitution, `architecture.md`, `conventions.md` (§8 polling, §14 sensitive data), `platform-analysis.md` §2.1–§2.2, `threat-model.md`, ADRs 0004, 0005, 0006. Features 1 and 2 complete.

## Architecture impact
New adapter modules under `src/scheduler/linux/` (all `cfg(target_os = "linux")`):

```text
cron_syntax.rs     # pure: schedule grammar → CronSchedule; next_after(Zoned) → NextRun
crontab.rs         # pure: file bytes + format (System|User) → Vec<ParsedLine>
periodic.rs        # pure: runner resolution from parsed crontab + anacrontab + dir listing
anacron.rs         # pure parser for anacrontab + spool date; AnacronProvider (I/O)
cron.rs            # CronProvider (I/O): reads files, invokes crontab tool, watches, emits events
fs_source.rs       # FileSystem port (read_bounded, list_dir, metadata, watch) + real impl
cron_flavor.rs     # detects Debian cron vs cronie (binary path + package hints) → naming rules, CRON_TZ support
```

The adapters receive a `FileSystem` port and a `CommandRunner` port (allow-listed) from the composition root so every behavior is testable on fixture trees. Daemon running state comes from a tiny `ServiceState` port; on systemd hosts it is answered by the Feature 4 D-Bus client, otherwise "unknown" (no attention marking when the state is unknown).

## Data model changes
- `CronMeta { source_file, line_number, format: System|User, runner: Option<Runner>, flavor: Debian|Cronie|Unknown, ignored_reason: Option<IgnoreReason> }`
- `AnacronMeta { period: AnacronPeriod (Days(n) | Monthly | Weekly | Daily), delay_minutes, job_identifier, last_run_date: Availability<Date> }`
- `AttentionReason::SchedulerNotRunning`, `AttentionReason::NoRunnerFound`.
- `NextRun { at, approximate }` from Feature 2 is used; `UnknownScheduleReason { Invalid(field), Unsupported(construct), NeverMatches }`.

## Interfaces
```rust
pub fn parse_schedule(fields: &str) -> Result<CronSchedule, ScheduleError>;
impl CronSchedule { pub fn next_after(&self, from: &Zoned) -> Option<NextRun>; }
pub fn parse_crontab(bytes: &[u8], format: CrontabFormat, limits: Limits) -> ParsedCrontab;
pub fn resolve_runners(system: &ParsedCrontab, anacrontab: Option<&ParsedAnacrontab>) -> RunnerMap;
pub trait FileSystem: Send + Sync { fn read_bounded(&self, p: &Path, max: u64) -> io::Result<ReadOutcome>; fn list(&self, p:&Path) -> io::Result<Vec<DirEntryInfo>>; fn watch(&self, paths: &[PathBuf]) -> io::Result<WatchStream>; }
pub trait CommandRunner: Send + Sync { async fn run(&self, cmd: AllowedCommand) -> Result<BoundedOutput, RunError>; }   // AllowedCommand::OwnCrontab only in this feature
```

## Platform sources and permissions
| Source | Access | Observation |
| --- | --- | --- |
| `/etc/crontab`, `/etc/cron.d/*`, `/etc/cron.{hourly,daily,weekly,monthly}/` | world-readable | inotify (Event) |
| `/etc/anacrontab`, `/var/spool/anacron/*` | world-readable [VERIFY] | inotify (Event) |
| `/var/spool/cron/crontabs/*` (Debian), `/var/spool/cron/*` (cronie) | usually unreadable | Unavailable(PermissionRequired, hint: `Administrator`; Crontray cannot use it and does not recommend running as root, Feature 12) |
| Own crontab | `/usr/bin/crontab -l` (absolute path, no shell, no args besides `-l`, 5 s timeout, 1 MiB output cap, `LC_ALL=C`, cleared environment) | Poll at the Feature 13 interval (default 60 s) — no readable file to watch |

Poll justification (constitution §10): the spool directory is not readable or watchable by the user, and cron offers no notification. The default of 60 s, and the minimum setting of 30 s, keep idle wakeups within the budget.

## Dependencies
| Crate | Why |
| --- | --- |
| `notify` (inotify backend) | File-system events |

No cron-expression crate (ADR 0006).

## Testing strategy
- Unit, fixture-driven: `tests/fixtures/linux/cron/{debian,fedora,arch}/…` mirror `/etc` trees (synthetic content).
- Property tests: parser never panics, never exceeds limits; `next_after` result always matches the schedule and is strictly after `from`.
- Fuzz target (`cargo fuzz`, not a gate): `parse_crontab`.
- Contract tests with a fake `FileSystem` (in-memory tree + scripted watch events) and fake `CommandRunner`.
- `#[ignore]` integration test reads the real `/etc` and asserts only invariants (no panic, every file accounted for as task/ignored/unreadable).

## Security and performance constraints
- Command text is wrapped in `SensitiveText` at parse time; stdin text after `%` is appended to it.
- `CommandRunner` refuses anything but `AllowedCommand` variants; output parsed as bytes, invalid UTF-8 lines reported as invalid.
- Discovery of 500 entries ≤ 200 ms; re-discovery limited to the changed file.

## Tasks

### Task 1: Schedule grammar and next run
**What to build:** `cron_syntax.rs` with full Vixie grammar, macros, DOM/DOW rule, next_after with zones and DST approximation.
**Files likely affected:** `src/scheduler/linux/cron_syntax.rs`
**Contract scenarios:** CT-CRN-13, CT-CRN-14, CT-CRN-15, CT-CRN-17, CT-CRN-18, CT-CRN-19
**Dependencies:** Feature 2
- [ ] Write failing tests for each scenario plus property tests
- [ ] Implement parser and matcher
- [ ] Refactor; benchmark next_after (≤ 50 µs typical)

### Task 2: Crontab file parsing with limits
**What to build:** `crontab.rs` for system and user formats, environment lines, `%` handling, limits, per-line errors.
**Files likely affected:** `src/scheduler/linux/crontab.rs`, fixtures
**Contract scenarios:** CT-CRN-01, CT-CRN-16, CT-CRN-20, CT-CRN-21, CT-CRN-23, CT-CRN-30
**Dependencies:** Task 1
- [ ] Write failing tests
- [ ] Implement
- [ ] Refactor

### Task 3: Flavor detection and drop-in naming rules
**What to build:** `cron_flavor.rs`; drop-in discovery with ignored files reported.
**Files likely affected:** `src/scheduler/linux/cron_flavor.rs`, `src/scheduler/linux/cron.rs`
**Contract scenarios:** CT-CRN-02, CT-CRN-03, CT-CRN-26
**Dependencies:** Task 2
- [ ] Write failing tests ([VERIFY] Debian and cronie naming rules on real systems and record in `platform-analysis.md`)
- [ ] Implement
- [ ] Refactor

### Task 4: Anacron and periodic directories
**What to build:** `anacron.rs`, `periodic.rs` runner resolution, script tasks with skip reasons.
**Files likely affected:** `src/scheduler/linux/anacron.rs`, `src/scheduler/linux/periodic.rs`
**Contract scenarios:** CT-CRN-08, CT-CRN-09, CT-CRN-10, CT-CRN-11, CT-CRN-12
**Dependencies:** Task 2
- [ ] Write failing tests on Debian-like and Fedora-like fixture trees
- [ ] Implement
- [ ] Refactor

### Task 5: Own and other users' crontabs, symlinks
**What to build:** `CommandRunner` with `AllowedCommand::OwnCrontab`; spool reading; unreadable reporting; symlink policy.
**Files likely affected:** `src/scheduler/linux/cron.rs`, `src/scheduler/linux/fs_source.rs`, `src/core/command.rs`
**Contract scenarios:** CT-CRN-04, CT-CRN-05, CT-CRN-06, CT-CRN-07, CT-CRN-22
**Dependencies:** Task 3
- [ ] Write failing tests
- [ ] Implement
- [ ] Refactor

### Task 6: Provider, capabilities, change detection
**What to build:** `CronProvider`/`AnacronProvider` implementing `SchedulerProvider`; watches; own-crontab poll at the configured interval; daemon state; capability report.
**Files likely affected:** `src/scheduler/linux/cron.rs`, `src/scheduler/linux/anacron.rs`, `src/scheduler/linux/mod.rs`, `tests/contract/crn_contract.rs`
**Contract scenarios:** CT-CRN-24, CT-CRN-25, CT-CRN-27, CT-CRN-28, CT-CRN-29
**Dependencies:** Tasks 4, 5
- [ ] Write failing contract tests with fake file system and paused Tokio time
- [ ] Implement
- [ ] Refactor; run the ignored real-system test on Debian/Ubuntu and Fedora; gates green

## Review checkpoint
The 1 MiB / 64 KiB limits, the 60-second own-crontab poll, and leaving out commented-out entries were confirmed on 2026-12-01; keeping program names was confirmed on 2026-12-26. One LOW assumption is open.

## Assumptions to review
1. Assumption: The user's own crontab is polled every 60 seconds through `/usr/bin/crontab -l` because no event source exists — Impact: HIGH (only way to see personal crontabs unprivileged; uses a helper binary)
   Assumption answer: Confirmed (2026-12-01). The 60 seconds are the default of the interval setting in Feature 13.
2. Assumption: When the cron service state cannot be determined, tasks are not marked "scheduler not running" — Impact: MEDIUM
   Assumption answer: Confirmed (2026-12-01).
3. Assumption: Commented-out cron entries are not listed as (disabled) tasks — Impact: MEDIUM
   Assumption answer: Confirmed (2026-12-01).
4. Assumption: File limits are 1 MiB per crontab and 64 KiB per line — Impact: LOW
   Assumption answer: Confirmed (2026-12-01): keep these numbers.
5. Assumption: Task name is derived from the program base name plus file context — Impact: LOW
   Assumption answer: Confirmed (2026-12-01).
6. Assumption: A schedule that matches nothing within 5 years reports next run unavailable ("never matches") — Impact: LOW
   Assumption answer: Confirmed (2026-12-01).
7. Assumption: The program name of a cron job is shown and may be stored in the history log as the task's name; its path and arguments may not — Impact: MEDIUM
   Assumption answer: Confirmed (2026-12-26).
8. Assumption: A program name with unusual characters or more than 64 characters is replaced with "cron job" — Impact: LOW
   Assumption answer: Pending
