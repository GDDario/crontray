# SECTION 2: PLAN - Dashboard and task views

## Required context
Constitution, `architecture.md` §4.4, `conventions.md` §10, Features 5, 6, 8.

## Architecture impact
```text
src/app/use_cases/load_dashboard.rs   # DashboardSummary from AppState + ExecutionStore period counts
src/app/use_cases/acknowledge.rs
src/ui/dashboard.rs                   # DashboardViewModel
src/ui/tasks.rs                       # TaskListViewModel: filters, search, sort, views All/Running/Failed
src/ui/task_detail.rs                 # TaskDetailViewModel incl. reveal timer
src/ui/filters.rs                     # pure TaskFilter, FrequencyClass
src/ui/gtk/{dashboard_page.rs, tasks_page.rs, task_detail.rs, banner.rs}
```
GTK lists use `gtk::ListView` with `gio::ListStore` and diffing so updates keep scroll and selection.

## Data model changes
- `DashboardSummary { totals, running, period: Period, period_counts: Availability<PeriodCounts>, attention, last_execution: Availability<(TaskId, UtcTimestamp)>, next_execution: Availability<(TaskId, NextRun)>, limitations: Vec<Limitation> }`
- `TaskFilter { kinds, accounts, statuses, frequencies, last_results, search: String }`
- `FrequencyClass` enum per REQ-DSH-006.
- `ExecutionStore::count_by_result(period) -> PeriodCounts` (served from the history log's in-memory index).

## Interfaces
```rust
pub fn classify_frequency(schedule: &Schedule) -> FrequencyClass;          // pure
pub fn apply(filter: &TaskFilter, tasks: &[TaskRow]) -> Vec<TaskRowRef>;   // pure
impl TaskDetailViewModel { pub fn reveal_command(&mut self, now: UtcTimestamp); pub fn tick(&mut self, now: UtcTimestamp); }
AppCommand::Acknowledge(ExecutionId), AppCommand::SetDashboardPeriod(Period)
```

## Platform sources and permissions
None.

## Dependencies
None new (`insta` dev-dependency for view-model snapshots).

## Testing strategy
- Unit: view models from fixture `AppState`s; `classify_frequency`; `apply` filter (incl. property: filter result ⊆ tasks and every result matches all criteria); reveal timer with fixed clock.
- Contract: dashboard use case with a real history log in a temp directory; acknowledgement end-to-end through the engine to tray status.
- Performance: filter benchmark over 2 000 tasks.
- Manual: keyboard-only walk-through and screen reader (Orca) labels on XFCE.

## Security and performance constraints
- Revealed command text lives only in the detail view model; never in `AppState`, logs, or clipboard.
- Elapsed-time ticking runs only while the Running view is visible.

## Tasks

### Task 1: Dashboard summary
**What to build:** `load_dashboard` use case, period counts query, limitations.
**Files likely affected:** `src/app/use_cases/load_dashboard.rs`, `src/history/index.rs`
**Contract scenarios:** CT-DSH-01, CT-DSH-03, CT-DSH-04, CT-DSH-18
**Dependencies:** Features 6, 8
- [ ] Write failing tests
- [ ] Implement
- [ ] Refactor

### Task 2: Filters, search, frequency, sorting
**What to build:** `filters.rs`, `TaskListViewModel` with views and sorting.
**Files likely affected:** `src/ui/filters.rs`, `src/ui/tasks.rs`
**Contract scenarios:** CT-DSH-05, CT-DSH-06, CT-DSH-07, CT-DSH-15, CT-DSH-16
**Dependencies:** Task 1
- [ ] Write failing tests
- [ ] Implement
- [ ] Refactor

### Task 3: Running and Failed views, acknowledgement
**What to build:** Views, elapsed ticking, Acknowledge command end-to-end.
**Files likely affected:** `src/ui/tasks.rs`, `src/app/use_cases/acknowledge.rs`, `tests/contract/dsh_contract.rs`
**Contract scenarios:** CT-DSH-08, CT-DSH-09, CT-DSH-10
**Dependencies:** Task 2
- [ ] Write failing tests
- [ ] Implement
- [ ] Refactor

### Task 4: Task detail and reveal
**What to build:** `TaskDetailViewModel`, coverage display, recent executions, reveal with timeout.
**Files likely affected:** `src/ui/task_detail.rs`
**Contract scenarios:** CT-DSH-11, CT-DSH-12, CT-DSH-13
**Dependencies:** Task 2
- [ ] Write failing tests
- [ ] Implement
- [ ] Refactor

### Task 5: GTK pages and live updates
**What to build:** Dashboard, task, and detail pages; banner; diff-based list updates; keyboard and accessibility; tray menu entries for Dashboard/Running/Failed appear.
**Files likely affected:** `src/ui/gtk/*`, `src/tray/menu.rs`
**Contract scenarios:** CT-DSH-14, CT-DSH-17
**Dependencies:** Tasks 3, 4
- [ ] Write failing contract test for live update preserving filter/selection (view-model level)
- [ ] Implement pages
- [ ] Manual keyboard/screen-reader check on XFCE; gates green

## Review checkpoint
Reviewed 2026-12-07. One LOW assumption, added 2026-12-26, is open.

## Assumptions to review
1. Assumption: Dashboard period defaults to the last 24 hours (choices 24 h / 7 d / 30 d) — Impact: LOW
   Assumption answer: Confirmed (2026-12-07).
2. Assumption: Revealed commands auto-hide after 60 seconds or when the detail closes; no copy action — Impact: MEDIUM
   Assumption answer: Confirmed (2026-12-07).
3. Assumption: Frequency is classified from the schedule definition (cron sampled over one week) — Impact: LOW
   Assumption answer: Confirmed (2026-12-07). Changed (2026-12-26): a week has at most one match of a monthly or yearly job, so the sample is the next 50 matches within 5 years.
4. Assumption: The interval classes of the spec, for example that a job run twice a week counts as weekly — Impact: LOW
   Assumption answer: Pending
