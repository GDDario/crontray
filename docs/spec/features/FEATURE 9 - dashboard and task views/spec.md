# SECTION 1: SPEC - Dashboard and task views

## One-line purpose
A dashboard and task views summarize every monitored task and its real execution results, with filtering, search, status indicators, task details, and failure acknowledgement.

## Users and use cases
- As a user, I want a dashboard with totals, running tasks, successes, failures, tasks needing attention, the last execution, and the next scheduled execution, so that I understand the state of my machine in seconds.
- As a user, I want to filter and search tasks by scheduler, account, status, name, frequency, and last result.
- As a user, I want dedicated views of running and failed tasks.
- As a user, I want a task's full details, including what Crontray can and cannot observe about it, and its recent executions.
- As a user, I want to acknowledge a failure I have dealt with, so that the tray stops showing red for it.

## Scope and exclusions
Dashboard, All/Running/Failed task views (extending Feature 5's list), task detail, filters, search, sorting, acknowledgement, monitoring-coverage banner. Full history browsing and log viewing are Feature 10. Settings are Feature 13. No task modification.

## Requirements
1. REQ-DSH-001: The dashboard MUST show: total tasks, active (enabled) tasks, currently running tasks, confirmed successful executions in the period, failed executions in the period, executions with result unknown in the period, tasks requiring attention, the most recent execution time (with task), and the next scheduled execution (with task) when any next run is known.
2. REQ-DSH-002: The dashboard period MUST be selectable among last 24 hours, 7 days, and 30 days, defaulting to 24 hours. When history storage is unavailable, period-based counts MUST show as unavailable with the reason, not zero.
3. REQ-DSH-003: Successful-execution counts MUST include only confirmed successes; executions with result unknown MUST be counted and labelled separately as unverified.
4. REQ-DSH-004: When any scheduler integration is degraded or unavailable, or history is not being saved, the dashboard MUST show a banner naming each limitation. Feature 12 adds the link to the permissions page (REQ-PRM-010).
5. REQ-DSH-005: Task views MUST support combinable filters by scheduler kind, account, status, execution frequency, and last execution result, and a case-insensitive name search that matches any part of the task name; the number of matching tasks out of the total MUST be shown.
6. REQ-DSH-006: Execution frequency MUST be classified as: more than hourly, hourly, daily, weekly, monthly, less often, at boot, on demand, or irregular/unknown, from the schedule definition.
7. REQ-DSH-007: The Running view MUST list tasks with an execution in progress, with start time (or trigger time) and elapsed duration updated every second while visible.
8. REQ-DSH-008: The Failed view MUST list tasks whose latest concluded execution failed and is not acknowledged, with failure time, reason, exit status, and an Acknowledge action.
9. REQ-DSH-009: Task detail MUST show every task field with unavailable labels, the observation coverage, the definition source, task change records, and the 20 most recent executions.
10. REQ-DSH-010: The command and arguments MUST be hidden in task detail until the user explicitly chooses to reveal them for that task; the revealed text MUST be hidden again when the detail is closed or after 60 seconds.
11. REQ-DSH-011: Views MUST update live within 1 second of state changes without resetting filters, search, sort, selection, or scroll position.
12. REQ-DSH-012: Applying a filter or search over 2 000 tasks MUST update the view within 100 milliseconds.
13. REQ-DSH-013: Task views MUST be sortable by name, scheduler, next run, last run, and status, and every control MUST be operable by keyboard with accessible names; status MUST be shown by text and icon, not color alone.

## Business rules
- **Period counts (owner: dashboard use case)** come from the history index by the execution's event time (Feature 8) within the period; live in-progress executions are not counted as success or failure.
- **Requiring attention (owner: dashboard use case)** counts tasks whose Feature 6 status is failed or attention; running, unverified, and disabled tasks are not counted.
- **Next scheduled execution** is the earliest known next run among enabled tasks; approximate next runs are marked "approx.".
- **Frequency classification (owner: `FrequencyClass`)** uses: for cron, the median interval between consecutive matches; for systemd calendar expressions, the expression's fields; for interval schedules, their interval.
- **Cron sample.** The next 50 matches, looking at most 5 years ahead and ignoring daylight-saving changes. For an even number of intervals, the smaller of the middle two is the median. One match in 5 years → less often; none → irregular/unknown.
- **Interval classes.** Under 1 hour → more than hourly; from 1 hour → hourly; from 12 hours → daily; from 3 days → weekly; from 20 days → monthly; from 45 days → less often.

## Edge cases
- No tasks → dashboard shows zeros for counts that are truly zero and a "no scheduled tasks found" message.
- All next runs unavailable → "Next scheduled execution: not available" with reason.
- A filter combination matching nothing → empty state with "Clear filters".
- Acknowledging a failure while a newer failure arrives → only the acknowledged execution changes; task stays failed.
- Task removed while its detail is open → detail shows "This task no longer exists" with its last known data.
- Elapsed time for a run whose start is unavailable → elapsed since trigger, labelled.

## Traceability
| Requirement | Scenarios |
| --- | --- |
| REQ-DSH-001 | CT-DSH-01 |
| REQ-DSH-002 | CT-DSH-18 |
| REQ-DSH-003 | CT-DSH-03 |
| REQ-DSH-004 | CT-DSH-04 |
| REQ-DSH-005 | CT-DSH-05, CT-DSH-06 |
| REQ-DSH-006 | CT-DSH-07 |
| REQ-DSH-007 | CT-DSH-08 |
| REQ-DSH-008 | CT-DSH-09, CT-DSH-10 |
| REQ-DSH-009 | CT-DSH-11 |
| REQ-DSH-010 | CT-DSH-12, CT-DSH-13 |
| REQ-DSH-011 | CT-DSH-14 |
| REQ-DSH-012 | CT-DSH-15 |
| REQ-DSH-013 | CT-DSH-16, CT-DSH-17 |
