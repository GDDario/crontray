# SECTION 1: SPEC - SQLite persistence

## One-line purpose
Crontray keeps a durable, private, bounded record of executions, task changes, monitoring gaps, acknowledgements, and evidence positions, so history survives restarts without ever storing commands or secrets.

## Users and use cases
- As a user, I want execution history to survive restarts and reboots.
- As a user, I want history to be kept only as long as I configure, so that it does not grow forever.
- As a user, I want to know when history is unavailable or incomplete instead of seeing an empty list.
- As a security-conscious user, I want the stored history to contain no command lines, arguments, environment values, or output.

## Scope and exclusions
Schema, migrations, the storage port implementation, retention enforcement, idempotent recording, and failure behavior. Browsing and filtering history in the UI is Feature 10; retention settings UI is Feature 13.

## Requirements
1. REQ-PER-001: Each execution MUST be stored with: execution identifier, task identifier, task name at the time of execution, scheduler kind, execution account, start, end, duration, exit status, result (with reason), error information, source operating system, trigger time, attribution, unexpected-termination flag, acknowledgement, evidence references, and whether it was observed live or backfilled. Unavailable values MUST be stored with their reason.
2. REQ-PER-002: Executions MUST be updated in place as they progress (triggered → running → finished), and the stored record MUST always reflect the latest state after each update commits.
3. REQ-PER-003: Task snapshots (identifier, name, scheduler kind, scope, owner, schedule expression, definition fingerprint, first seen, last seen, removed at), task change records, monitoring gaps, and evidence source positions MUST be stored.
4. REQ-PER-004: Command lines, arguments, environment values, standard input text, process output, and log message bodies MUST NOT be stored. Error information MUST be limited to structured reasons and scheduler-provided result codes/names, at most 512 characters [ASSUMPTION].
5. REQ-PER-005: Recording the same evidence twice (same evidence source and position, or same run identity) MUST NOT create a second execution.
6. REQ-PER-006: All values MUST be passed to the database as bound parameters.
7. REQ-PER-007: The schema MUST be created and upgraded only through ordered, versioned migrations applied in a single transaction each. A database whose version is newer than the application supports, or that fails its integrity check, MUST NOT be modified, and history MUST be reported unavailable with the reason while monitoring continues.
8. REQ-PER-008: History retention MUST remove executions, task change records, and gaps older than the configured age (default 90 days [ASSUMPTION]) and keep at most the configured number of executions (default 200 000 [ASSUMPTION]), removing oldest first. In-progress executions and the latest concluded execution of each existing task MUST never be removed. Retention MUST run at startup and every 24 hours.
9. REQ-PER-009: When the database cannot be opened or written, monitoring MUST continue in memory, history MUST be reported unavailable or "not being saved" with the reason, and writes MUST resume automatically once the database is usable again (checked at most every 60 seconds [ASSUMPTION]).
10. REQ-PER-010: Acknowledgements MUST be stored, so that an acknowledged failure stays acknowledged after restart.
11. REQ-PER-011: Database work MUST never run on the UI thread; a history page query (50 rows, any filter) over 200 000 executions MUST return within 100 milliseconds on the reference machine.
12. REQ-PER-012: At startup the engine MUST restore from storage the latest concluded execution of each task, acknowledgements, open gaps, and evidence positions, and MUST close any execution left in progress by a previous run as described by Feature 6 (monitoring interrupted) unless backfill resolves it.

## Business rules
- **One writer (owner: store task).** A single task owns the connection; callers send requests and await replies.
- **Time storage.** UTC microseconds since the Unix epoch; availability reasons as a constrained text column alongside a nullable value column.
- **Name snapshot.** Executions keep the task name at the time of execution so history remains readable after a task is removed.
- **Removed tasks** keep their snapshot until their last execution is pruned.

## Edge cases
- Disk full → write fails, "not being saved" shown, retried; no crash.
- Database locked by another process (e.g., a user opened it in a viewer) → busy timeout 5 s then treated as temporarily unavailable.
- Migration fails halfway → transaction rolled back; history unavailable with reason; file untouched.
- Clock far in the future on a record → retention by recorded time still works; not deleted early.
- Retention settings lowered from 90 to 7 days → next retention run (immediately on settings change) removes older records.
- 10 000 backfilled executions on first start → inserted in batches of 500 within transactions.

## Traceability
| Requirement | Scenarios |
| --- | --- |
| REQ-PER-001 | CT-PER-01, CT-PER-02 |
| REQ-PER-002 | CT-PER-03 |
| REQ-PER-003 | CT-PER-04 |
| REQ-PER-004 | CT-PER-05 |
| REQ-PER-005 | CT-PER-06 |
| REQ-PER-006 | CT-PER-07 |
| REQ-PER-007 | CT-PER-08, CT-PER-09, CT-PER-10 |
| REQ-PER-008 | CT-PER-11, CT-PER-12 |
| REQ-PER-009 | CT-PER-13, CT-PER-17 |
| REQ-PER-010 | CT-PER-14 |
| REQ-PER-011 | CT-PER-15 |
| REQ-PER-012 | CT-PER-16 |
