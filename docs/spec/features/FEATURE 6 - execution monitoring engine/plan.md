# SECTION 2: PLAN - Execution monitoring engine

## Required context
Constitution §4 and §10, `architecture.md` §6–§7, ADR 0004, `platform-analysis.md` §4. Features 2 and 5 complete (status derivation extends `monitor/status.rs`).

## Architecture impact
```text
src/monitor/reducer.rs    # pure decision function
src/monitor/state.rs      # MonitorState: tasks, executions in progress, recent concluded, gaps, host activity, acks
src/monitor/status.rs     # task status (REQ-MON-003) + OverallStatus (Feature 5)
src/monitor/missed.rs     # pure expected-run + missed inference
src/monitor/coverage.rs   # pure observation coverage per task
src/monitor/engine.rs     # async: supervises providers/sources, queues, timers, applies effects
src/app/events.rs         # AppCommand::{PauseMonitoring, ResumeMonitoring, Acknowledge(ExecutionId)}
```
Effects are applied by the engine through ports: `ExecutionStore` (Feature 8; an in-memory implementation is provided here), `NotificationSink` (Feature 11; a recording sink here), and the `watch::Sender<AppState>`.

## Data model changes
- `SchedulerEvent` gains `HostActivity(Boot|Suspend|Resume, at)`, `EvidenceAvailability(source, Support)`, `QueueOverflow(kind)`.
- `ExecutionObservation { kind: Triggered|Started|Finished { exit, scheduler_result }|Missed|Skipped(reason), task_ref: Attribution, run_key: Option<RunKey>, at: UtcTimestamp, evidence: Evidence, observed_live: bool }`
- `MonitoringGap { id: GapId, scope: All|Integration(kind)|Source(EvidenceSourceKind)|History, from, to: Option<_>, cause: NotRunning|Paused|SourceUnavailable|Overflow|CursorLost|NotSaved|DamagedLine|Edited, task: Option<TaskId> }`
- `TaskChange { task_id, at, change: Added|Removed|Changed(BTreeSet<ChangedAspect>) }`
- `Acknowledgement { execution_id, at }`
- `ObservationCoverage { triggered, running, completed, exit_status, confirmed_success: Support }`
- `Effect::{RecordExecution, RecordTaskChange, RecordGap, RecordAck, NotifyCandidate(Candidate), ScheduleCheck(at, TaskId), Publish}`
- `EngineInput` gains `HistoryReread(RestoredState)` (Feature 8, after an edit): it replaces concluded executions, acknowledgements, and gaps, and derives the task statuses again. Executions in progress stay, and nothing is a notification candidate.
- The record effects of one intake batch go to the store together with the source position the batch leads to (Feature 8). After a queue overflow, the gap is recorded before any later position of that integration.

## Interfaces
```rust
pub fn reduce(state: &MonitorState, event: EngineInput, now: UtcTimestamp) -> (MonitorState, Vec<Effect>);
pub fn expected_runs(task: &ScheduledTask, window: TimeRange) -> ExpectedRuns;   // uses NextRun data from the task / schedule matcher
pub struct Engine { pub fn spawn(deps: EngineDeps, cancel: CancellationToken) -> EngineHandle; }
pub struct EngineDeps { providers, evidence_sources, store: Arc<dyn ExecutionStore>, notify: Arc<dyn NotificationSink>, clock, ids, state_tx }
```
Queues: bounded `mpsc` (capacity 1024) per integration; overflow detected with `try_send` failure.

## Platform sources and permissions
None directly. Host activity events come from platform adapters (Feature 7 on Linux).

## Dependencies
None new.

## Testing strategy
- Reducer and pure modules: unit tests per scenario, `proptest` for invariants (no success without evidence, lifecycle monotonic, determinism by replaying the same sequence twice).
- Engine: contract tests with `MockProvider`, paused Tokio time, recording sinks.
- Scenario text in the contract maps 1:1 to event scripts in `tests/contract/mon_contract.rs`.

## Security and performance constraints
- Reducer handles 10 000 observations/s on the reference machine (benchmark, not a gate).
- The engine state keeps the latest 50 concluded executions per task; the full retained history is held by the history log's in-memory index (Feature 8).

## Built with Feature 14
On 2026-12-31 the reducer, the task status, and a first engine were built for Windows, with tests for CT-MON-01 to CT-MON-05, CT-MON-10, CT-MON-11, CT-MON-13, CT-MON-14, CT-MON-18, CT-MON-25, and CT-MON-28. The checklists stay open. Still missing: inferred misses, gaps, interruptions, pause, history, and notification candidates.

## Tasks

### Task 1: Lifecycle and merging
**What to build:** Reducer handling of triggered/started/finished, run keys, 2 s tolerance, duplicates, reordering.
**Files likely affected:** `src/monitor/reducer.rs`, `src/monitor/state.rs`
**Contract scenarios:** CT-MON-01, CT-MON-02, CT-MON-03, CT-MON-04, CT-MON-11
**Dependencies:** Feature 2
- [ ] Write failing tests (including determinism property)
- [ ] Implement
- [ ] Refactor

### Task 2: Task status and acknowledgement
**What to build:** REQ-MON-003 derivation; acknowledgement.
**Files likely affected:** `src/monitor/status.rs`, `src/monitor/reducer.rs`
**Contract scenarios:** CT-MON-05, CT-MON-18, CT-MON-25, CT-MON-28
**Dependencies:** Task 1
- [ ] Write failing tests
- [ ] Implement
- [ ] Refactor; CT-TRY-01/02 still green

### Task 3: Missed-run inference
**What to build:** expected runs, gaps, host activity, catch-up rules, one-shot checks.
**Files likely affected:** `src/monitor/missed.rs`, `src/monitor/reducer.rs`
**Contract scenarios:** CT-MON-06, CT-MON-07, CT-MON-08, CT-MON-09, CT-MON-10, CT-MON-22, CT-MON-26, CT-MON-27
**Dependencies:** Task 2
- [ ] Write failing tests
- [ ] Implement
- [ ] Refactor

### Task 4: Interruptions, changes, resync, coverage
**What to build:** Monitoring-interrupted resolution, task change records, resync diff, observation coverage.
**Files likely affected:** `src/monitor/reducer.rs`, `src/monitor/coverage.rs`
**Contract scenarios:** CT-MON-12, CT-MON-13, CT-MON-14, CT-MON-15
**Dependencies:** Task 3
- [ ] Write failing tests
- [ ] Implement
- [ ] Refactor

### Task 5: Engine runtime
**What to build:** Supervision, backoff, queues and overflow, publication coalescing, pause/resume, notification candidates.
**Files likely affected:** `src/monitor/engine.rs`, `src/app/mod.rs`, `tests/contract/mon_contract.rs`
**Contract scenarios:** CT-MON-16, CT-MON-17, CT-MON-19, CT-MON-20, CT-MON-21, CT-MON-23, CT-MON-24
**Dependencies:** Task 4
- [ ] Write failing contract tests with MockProvider and paused time
- [ ] Implement (done with Feature 14: supervision, backoff, coalescing, and notification candidates, which the reducer decides, so that their tests need no engine)
- [ ] Refactor; gates green

## Review checkpoint
Reviewed 2026-12-07; assumption 5 answered on 2026-12-26. All assumptions below are answered.

## Assumptions to review
1. Assumption: Missed runs are inferred only under the strict conditions of REQ-MON-004, with a grace period of 5 minutes plus declared delay/accuracy — Impact: HIGH
   Assumption answer: Confirmed (2026-12-07).
2. Assumption: Observations older than 5 minutes when received count as history and never produce notifications — Impact: HIGH
   Assumption answer: Confirmed (2026-12-07).
3. Assumption: Evidence from different sources is merged by run identity, otherwise by task and a 2-second start tolerance — Impact: MEDIUM
   Assumption answer: Confirmed (2026-12-07).
4. Assumption: A run interrupted by loss of monitoring puts the task in attention until a later run concludes — Impact: MEDIUM
   Assumption answer: Confirmed (2026-12-07).
5. Assumption: A run whose task is unclear prevents a "missed" result for every candidate task, whose status becomes unverified — Impact: HIGH
   Assumption answer: Confirmed (2026-12-26).
