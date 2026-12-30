# SECTION 2: PLAN - Execution history and logs

## Required context
Constitution §4, §8; `platform-analysis.md` §2.1–§2.3; `threat-model.md`; Features 7, 8, 9.

## Architecture impact
```text
src/app/use_cases/query_history.rs     # HistoryQuery → Page<HistoryRow> (executions + gaps + changes merged by time)
src/app/use_cases/read_logs.rs         # LogRequest → LogLines via LogReader port
src/scheduler/traits.rs                # LogReader port
src/scheduler/linux/journal_logs.rs    # LogReader for systemd (INVOCATION_ID / _SYSTEMD_UNIT + time window) and cron/anacron (trusted fields + PID + time window)
src/ui/history.rs, src/ui/execution_detail.rs, src/ui/logs.rs
src/ui/explain.rs                      # pure ExitExplanation
src/ui/gtk/{history_page.rs, execution_detail.rs, logs_page.rs}
```

## Data model changes
- `HistoryRow::{Execution(TaskExecution), Gap(MonitoringGap), Change(TaskChange)}`
- `LogRequest::{Execution(ExecutionId), Recent { task: Option<TaskId>, limit }, Diagnostics { limit }}`
- `LogLines { lines: Vec<LogLine { at, text: SensitiveText-free String }>, truncated_before: usize }` / `LogUnavailable::{PermissionRequired(AccessHint), NoLongerRetained, NotSupported}`
- Store: `query_gaps(range)`, `query_changes(task, range)`.

## Interfaces
```rust
#[async_trait]
pub trait LogReader: Send + Sync {
    async fn lines_for(&self, exec: &TaskExecution, limit: usize) -> Result<LogLines, LogUnavailable>;
    async fn recent(&self, task: Option<&TaskId>, limit: usize) -> Result<LogLines, LogUnavailable>;
}
pub fn explain(exit: &Availability<ExitStatus>, result: &ExecutionResult, kind: SchedulerKind) -> Explanation;  // pure
```

## Platform sources and permissions
Linux: journal (same access as Feature 7). Reads run on the blocking pool with a 5-second timeout. Diagnostics: Crontray log directory.

## Dependencies
None new.

## Testing strategy
- Unit: `explain` tables; history row merging; view models.
- Contract: query_history with a real history log in a temp directory; `read_logs` with `FakeJournalSource`.
- Integration (`#[ignore]`): log lines for a real `systemd-run --user` run.
- Performance: page time with 20 000 executions (shares Feature 8 fixture).

## Security and performance constraints
- Log text is displayed with `set_text` only; it is not passed to logging, storage, or clipboard automation.
- Log text is held only by the viewer model; dropped on close.
- Pagination by keyset (event time, `id`), not OFFSET.

## Tasks

### Task 1: History query with gaps and changes
**What to build:** `query_history` merging executions, gaps, and changes; filters; keyset pagination.
**Files likely affected:** `src/app/use_cases/query_history.rs`, `src/history/index.rs`
**Contract scenarios:** CT-HIS-01, CT-HIS-02, CT-HIS-03, CT-HIS-04, CT-HIS-05, CT-HIS-14, CT-HIS-15, CT-HIS-16
**Dependencies:** Feature 8
- [ ] Write failing tests
- [ ] Implement
- [ ] Refactor

### Task 2: Execution detail and explanations
**What to build:** `explain`, `ExecutionDetailViewModel`.
**Files likely affected:** `src/ui/explain.rs`, `src/ui/execution_detail.rs`
**Contract scenarios:** CT-HIS-06, CT-HIS-07
**Dependencies:** Task 1
- [ ] Write failing tests
- [ ] Implement
- [ ] Refactor

### Task 3: Log reader for Linux
**What to build:** `LogReader` port and journal implementation; limits; unavailability reasons.
**Files likely affected:** `src/scheduler/traits.rs`, `src/scheduler/linux/journal_logs.rs`, `src/app/use_cases/read_logs.rs`
**Contract scenarios:** CT-HIS-08, CT-HIS-09, CT-HIS-10
**Dependencies:** Feature 7
- [ ] Write failing tests
- [ ] Implement
- [ ] Refactor

### Task 4: Logs page and diagnostics
**What to build:** Recent scheduler lines and diagnostics tail.
**Files likely affected:** `src/ui/logs.rs`, `src/ui/gtk/logs_page.rs`
**Contract scenarios:** CT-HIS-11
**Dependencies:** Task 3
- [ ] Write failing tests
- [ ] Implement
- [ ] Refactor

### Task 5: Pages, unsaved history, menu entries
**What to build:** GTK history/detail/log pages, "not saved" handling, tray menu entries for History and Logs.
**Files likely affected:** `src/ui/gtk/*`, `src/ui/history.rs`, `src/tray/menu.rs`
**Contract scenarios:** CT-HIS-12
**Dependencies:** Tasks 2, 4
- [ ] Write failing tests
- [ ] Implement
- [ ] Refactor; gates green

## Review checkpoint
Reviewed 2026-12-07: all assumptions below are answered.

## Assumptions to review
1. Assumption: The "Logs" menu entry opens a page with scheduler log lines (all tasks) and a separate Crontray diagnostics view — Impact: MEDIUM
   Assumption answer: Confirmed (2026-12-07).
2. Assumption: The log viewer shows at most 1 000 lines per request — Impact: LOW
   Assumption answer: Confirmed (2026-12-07).
3. Assumption: No history export and no deleting of individual records in this release — Impact: LOW
   Assumption answer: Confirmed (2026-12-07).
