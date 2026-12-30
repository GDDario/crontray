# SECTION 1: SPEC - Scheduler abstraction and task model

## One-line purpose
Every native scheduler is described through one normalized model of tasks, executions, capabilities, and evidence that keeps platform detail, never hides what is unknown, and never turns a trigger into a success.

## Users and use cases
- As a Crontray user, I want tasks from different schedulers to look and behave the same in Crontray, so that I can compare and filter them in one place.
- As a Crontray user, I want to see when a value is unknown and why (not provided, not supported, permission required, hidden), so that I never mistake missing information for "nothing happened".
- As a Crontray user, I want each execution's result to say whether success was actually confirmed, so that I can trust a green status.
- As a Crontray user, I want commands hidden until I ask to see them, so that secrets in command lines are not shown by accident.
- As a contributor, I want a mock scheduler for tests, so that I can test monitoring without touching real schedules.

## Scope and exclusions
Defines the domain model, the scheduler and evidence-source interfaces, capability reporting, identity rules, sensitive-text handling, and the test-only mock provider. It does not read any real scheduler (Features 3, 4, 7, 14), decide task status from events (Feature 6), or persist anything (Feature 8).

## Requirements
1. REQ-SCH-001: A scheduled task MUST carry: identifier, name, description, scheduler kind, owner/execution account, command, arguments (when safely available), schedule expression in the scheduler's own syntax, enabled state, last run, next run, current status, source location, definition fingerprint, and scheduler-specific metadata.
2. REQ-SCH-002: An execution MUST carry: identifier, task identifier, scheduler kind, execution account, source operating system, trigger time, start time, end time, duration, exit status, result, error information, attribution quality, and the evidence it is based on.
3. REQ-SCH-003: Every value a scheduler may not provide MUST be representable as unavailable with exactly one reason: not provided by the scheduler, not supported by the scheduler, permission required, or hidden for privacy. Unavailable MUST be distinguishable from empty text, zero, false, and the absence of executions.
4. REQ-SCH-004: An execution result MUST be one of: in progress, confirmed success, failed (with a reason), result unknown (with why), missed, skipped (with a reason), or stopped. Confirmed success MUST require success evidence (exit status 0 or the scheduler's explicit success result for that invocation). A trigger or a start alone MUST NOT produce confirmed success. A finished execution without result evidence MUST be result unknown.
5. REQ-SCH-005: Duration MUST be available only when both start and end are known. While one of them is not known yet, the duration is not known yet; otherwise it MUST be unavailable with the reason of the missing side.
6. REQ-SCH-006: A task identifier MUST be deterministic from the scheduler's own identity of the task, stable across restarts and re-discovery, unique across all schedulers, and MUST NOT contain command text or arguments.
7. REQ-SCH-007: Every scheduler integration MUST declare, for each capability (list own tasks, list system tasks, list other users' tasks, next run, triggered, running, completed, exit status, confirmed success, missed, past history, definition changes), whether it is event-driven, polled (with interval), derived, or unavailable (with a reason and, for permission reasons, what would grant access).
8. REQ-SCH-008: Commands and arguments MUST be hidden in every textual representation by default and MUST be revealed only on an explicit request for a single task. A task name derived from the program name (REQ-CRN-018) is not command text.
9. REQ-SCH-009: Environment assignments found in task definitions MUST be represented by name only; their values MUST NOT be retained.
10. REQ-SCH-010: Each scheduler integration MUST report its health as active, degraded (listing missing capabilities), unavailable (with a reason), or not installed. A scheduler that is not installed MUST NOT be reported as a failure.
11. REQ-SCH-011: Discovery results MUST carry the tasks found and the list of places that could not be read, with the reason, so that partial discovery is never presented as complete.
12. REQ-SCH-012: Execution attribution MUST be exact (one task) or ambiguous (listing the candidate tasks). An ambiguous execution MUST NOT update any single task's last result.
13. REQ-SCH-013: All timestamps in the model MUST be UTC instants. Schedule expressions MUST keep the time zone the scheduler uses to evaluate them, when known.
14. REQ-SCH-014: A mock scheduler MUST exist for tests that serves a scripted task list and scripted event sequence, declares scripted capabilities, and MUST NOT be available in release builds.
15. REQ-SCH-015: Scheduler-specific information MUST be preserved per scheduler kind (for example timer persistence, task folder path) without being forced into common fields.
16. REQ-SCH-016: A value of an execution that may still arrive (for example, the end of a run in progress) MUST be representable as not known yet, distinct from every unavailable reason.

## Business rules
- **Evidence owns truth (owner: `ExecutionResult`).** Each non-pending result carries the evidence that justifies it. `ConfirmedSuccess` cannot be built without a success-kind evidence item.
- **Lifecycle order (owner: `TaskExecution`).** trigger ≤ start ≤ end when the values are known. Out-of-order evidence is kept but the execution is marked `inconsistent` (kept and flagged, never dropped, because dropping would hide a real execution).
- **Exit status kinds (owner: `ExitStatus`).** Process exit code, terminating signal, or scheduler result code (e.g., Windows HRESULT). Signal and core-dump are failures; scheduler codes are mapped by each adapter.
- **Result unknown is neutral.** It is not success and not failure. It does not by itself require attention (otherwise every cron task would be permanently "attention").
- **Identity (owner: `TaskId`).** Format `<kind>:<scope>:<native key>`, where native key is the scheduler's own identifier (unit name, task path) or, when none exists (cron), source file plus a fingerprint of the entry. Editing a cron entry's schedule or command therefore yields a new task identity.
- **Fingerprint (owner: `DefinitionFingerprint`).** SHA-256 over the normalized definition; used for change detection, never displayed as content.

## Edge cases
- Scheduler reports an exit status but no end time → result decided by the status; duration unavailable (not provided).
- Scheduler reports success but evidence belongs to a previous invocation → not success for the current one (adapters must supply invocation identity; otherwise result unknown).
- Negative exit codes (Windows) are preserved as reported.
- Exit code 0 with a failure result from the scheduler (e.g., timeout after exit) → failed; scheduler's explicit result wins over exit code.
- Two cron entries in the same file with identical schedule and command → identities disambiguated by occurrence index, and attribution of their executions is ambiguous.
- Task name absent → name derived from the native key (unit name, label, file name) and marked as derived.
- A value unavailable for two reasons (unsupported and restricted) → "not supported" wins, since granting permission would not help.

## Traceability
| Requirement | Scenarios |
| --- | --- |
| REQ-SCH-001 | CT-SCH-01 |
| REQ-SCH-002 | CT-SCH-02 |
| REQ-SCH-003 | CT-SCH-03, CT-SCH-04 |
| REQ-SCH-004 | CT-SCH-05, CT-SCH-06, CT-SCH-07, CT-SCH-08 |
| REQ-SCH-005 | CT-SCH-09, CT-SCH-22 |
| REQ-SCH-006 | CT-SCH-10, CT-SCH-11 |
| REQ-SCH-007 | CT-SCH-12 |
| REQ-SCH-008 | CT-SCH-13, CT-SCH-14 |
| REQ-SCH-009 | CT-SCH-15 |
| REQ-SCH-010 | CT-SCH-16 |
| REQ-SCH-011 | CT-SCH-17 |
| REQ-SCH-012 | CT-SCH-18 |
| REQ-SCH-013 | CT-SCH-19 |
| REQ-SCH-014 | CT-SCH-20, CT-SCH-21 |
| REQ-SCH-015 | CT-SCH-01 |
| REQ-SCH-016 | CT-SCH-22 |
