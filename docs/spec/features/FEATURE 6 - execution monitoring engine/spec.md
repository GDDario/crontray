# SECTION 1: SPEC - Execution monitoring engine

## One-line purpose
Crontray turns raw observations from every scheduler and evidence source into a truthful, live picture of each task — registered, changed, removed, triggered, running, finished, succeeded, failed, missed — without ever claiming more than the evidence shows.

## Users and use cases
- As a user, I want to see when a task starts running and when it finishes, so that I know what is happening right now.
- As a user, I want a task marked failed only when there is evidence of failure, and successful only when success is confirmed.
- As a user, I want to know when a scheduled run did not happen, but only when Crontray can be sure it was missed.
- As a user, I want to know when tasks are added, removed, or changed on my system.
- As a user, I want to see for each task how much of its life Crontray can actually observe.
- As a user, I want to pause monitoring and resume it without losing track.

## Scope and exclusions
The platform-independent engine: event intake, execution lifecycle, task status derivation, missed-run inference, definition change tracking, observation coverage, pause/resume, acknowledgement, resilience, and publication of state. It does not read any OS source (Features 3, 4, 7, 14), write history (Feature 8 — the engine emits record effects), or notify (Feature 11 — the engine emits notification candidates).

## Requirements
1. REQ-MON-001: The engine MUST process observations from all scheduler integrations and evidence sources through one deterministic decision function: the same ordered observations and times MUST always produce the same state and effects.
2. REQ-MON-002: An execution MUST move only forward through triggered → running → finished, and only on evidence of that step (or of a later step, which implies earlier steps without inventing their times). Evidence for the same run from different sources MUST be merged into one execution using the scheduler's run identity when available, otherwise the task plus a start-time tolerance of 2 seconds.
3. REQ-MON-003: Each task's current status MUST be derived as: disabled if the task is disabled; running if it has an execution in progress; failed if its latest concluded execution failed and is not acknowledged; attention if any attention reason applies (missed run, scheduler not running, definition problem, monitoring interrupted during a run); never run if no execution, not even an ambiguous one that names the task as a candidate, and no last run is known; unverified if the latest concluded execution has result unknown, or if an ambiguous execution that names the task as a candidate is newer than it; succeeded if it is confirmed successful; otherwise idle.
4. REQ-MON-004: A run MUST be recorded as missed only when all of these hold: the task is enabled and has a time-based schedule with an expected run time T that is not marked approximate; the scheduler does not catch up missed runs, or its catch-up window has passed; Crontray had a working trigger evidence source for the task continuously from before T until T plus the grace period; the computer was running and not suspended for that whole interval; and no trigger evidence arrived, not even for an ambiguous execution that names the task as a candidate. The grace period MUST be 5 minutes plus any randomized delay and accuracy the scheduler declares. A scheduler-reported missed run MUST also be recorded as missed.
5. REQ-MON-005: When a running execution ends with a signal, core dump, out-of-memory kill, or watchdog, it MUST be recorded as failed with an unexpected-termination flag.
6. REQ-MON-006: When the evidence source for a running execution becomes unavailable, or Crontray stops while the execution runs, and later evidence does not resolve it, the execution MUST end as result unknown with reason "monitoring interrupted" and its task MUST show attention until a later execution concludes.
7. REQ-MON-007: Task registration, removal, and configuration changes MUST be recorded as task change records with the time they were observed and, for changes, which aspects changed (schedule, command, enabled state, account, other) — never the old or new command text.
8. REQ-MON-008: A full resynchronization from a scheduler integration MUST be reconciled against current state, producing only the additions, removals, and changes that actually differ, and MUST NOT create executions.
9. REQ-MON-009: Each task MUST expose its observation coverage: which of triggered, running, completed, exit status, and confirmed success are observable for it right now, derived from the capabilities of its scheduler integration and evidence sources.
10. REQ-MON-010: Pausing monitoring MUST stop all integrations and evidence processing, make the overall status gray, and record a monitoring gap starting at that time; resuming MUST restart integrations, resynchronize, close the gap, and process evidence that arrived during the pause as history without notification candidates.
11. REQ-MON-011: The user MUST be able to acknowledge a failed execution; an acknowledged failure MUST NOT make its task or the overall status failed. Acknowledgement MUST NOT change the execution's recorded result.
12. REQ-MON-012: A failing or crashing scheduler integration MUST NOT stop the engine or other integrations; it MUST be restarted with exponential backoff (1 s up to 5 min) and reported as unavailable meanwhile.
13. REQ-MON-013: When observations arrive faster than they can be processed, the engine MUST NOT drop them silently: on overflow of an integration's queue it MUST request a resynchronization of that integration and record a coverage gap for it.
14. REQ-MON-014: The engine MUST publish a new application state within 250 milliseconds of any state-changing observation, coalescing bursts, and MUST NOT publish when nothing changed.
15. REQ-MON-015: The engine MUST NOT poll. Time-based work MUST be limited to one-shot timers for specific due times (missed-run checks), and integrations poll only where their capability report declares it.
16. REQ-MON-016: The engine MUST emit notification candidates for: a new failure, an unexpected termination, a missed run, and a scheduler integration becoming unavailable or a scheduler not running — only for observations made live (observed within 5 minutes of occurring), never for history backfill.

## Business rules
- **Decision function (owner: `monitor::reducer`).** Pure; inputs are state, one event, and the current time; outputs are new state and effects (record, notify-candidate, schedule-timer, publish).
- **Coverage gaps (owner: `MonitoringGap`).** A gap records an interval in which evidence for an integration was not being observed (Crontray not running, paused, source unavailable, queue overflow, cursor lost) or was lost from history (not saved, damaged history line, history edited). It keeps its identifier from opening to closing. Missed-run inference never spans a gap; a gap for a damaged history line counts only for the task it names.
- **Computer activity (owner: `HostActivity`).** Boot, suspend, and resume events from the platform; an unknown activity period counts as a gap.
- **Catch-up schedulers.** Persistent systemd timers, and anacron jobs run missed occurrences later; for them a miss is only inferred if no run happened by the end of the catch-up window (systemd persistent: next boot/activation + grace; anacron: delay + grace after it becomes due).
- **Latest concluded** means the first of the finished, missed, and skipped executions in the event order of Feature 8 (REQ-PER-022), so a run read late never replaces a newer one. A later gap for a damaged history line that names the task takes its place, with result unknown (REQ-PER-020).

## Edge cases
- Finish evidence arrives before start evidence (reordered sources) → one execution with both, inconsistent flag if times contradict.
- Duplicate evidence (same journal cursor twice) → no change.
- Task removed while its execution runs → execution completes normally if evidence arrives; task change record "removed".
- Clock jumps backward → times are taken from evidence, not from receipt; expected-run timers rescheduled.
- The clock was set back, so a run read now has a time in the future → the run keeps the time its scheduler reported, but is ordered by when it was read, so it does not hide the runs after it. A run that was read before the clock was set back keeps its place until the clock passes it.
- Suspend at T−1 min, resume at T+30 min, no trigger → not missed (host not running).
- Persistent timer whose run at T was missed during downtime and ran at boot → not missed; a normal execution.
- An ambiguous run may have been the expected one → no missed run is claimed; the task is unverified, because Crontray cannot tell.
- Expected time marked approximate (daylight-saving change, monotonic timer) → no missed run is inferred for it.
- Two runs overlap (previous still running) → two executions.
- Scheduler reports "skipped because already running" → skipped execution, not failure.

## Traceability
| Requirement | Scenarios |
| --- | --- |
| REQ-MON-001 | CT-MON-01 |
| REQ-MON-002 | CT-MON-02, CT-MON-03, CT-MON-04 |
| REQ-MON-003 | CT-MON-05, CT-MON-25, CT-MON-26, CT-MON-28 |
| REQ-MON-004 | CT-MON-06, CT-MON-07, CT-MON-08, CT-MON-09, CT-MON-10, CT-MON-26, CT-MON-27 |
| REQ-MON-005 | CT-MON-11 |
| REQ-MON-006 | CT-MON-12 |
| REQ-MON-007 | CT-MON-13 |
| REQ-MON-008 | CT-MON-14 |
| REQ-MON-009 | CT-MON-15 |
| REQ-MON-010 | CT-MON-16, CT-MON-17 |
| REQ-MON-011 | CT-MON-18 |
| REQ-MON-012 | CT-MON-19 |
| REQ-MON-013 | CT-MON-20 |
| REQ-MON-014 | CT-MON-21 |
| REQ-MON-015 | CT-MON-22 |
| REQ-MON-016 | CT-MON-23, CT-MON-24 |
