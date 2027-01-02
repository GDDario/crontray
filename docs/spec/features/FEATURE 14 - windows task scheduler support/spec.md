# SECTION 1: SPEC - Windows Task Scheduler support

## One-line purpose
On Windows, Crontray lists every Task Scheduler task the user may see — including tasks of other applications and service accounts — and reports their real runs and results from Task Scheduler and its event log, with a native tray icon and notifications.

## Users and use cases
- As a Windows user, I want all scheduled tasks, including those created by other applications and running as SYSTEM, listed with their triggers, account, last result, and next run.
- As a Windows user, I want task runs and failures shown live when the Task Scheduler history is enabled.
- As a Windows user, I want to be told when task history is disabled and what that means for monitoring, and to turn it on from Crontray without looking for the setting.
- As a Windows user, I want the same tray, dashboard, history, and notifications as on Linux.

## Scope and exclusions
Task discovery and runtime state through the native Task Scheduler interface, execution evidence from the Task Scheduler operational event channel, Windows tray icon and menu, toast notifications, Windows storage location (`%USERPROFILE%\.crontray`), start at login, turning task history on at the user's request, the setup program, and the Windows UI layer. Running, ending, enabling, or disabling tasks are out of scope.

## Requirements
1. REQ-WIN-001: Tasks MUST be discovered through the native Task Scheduler interface by walking all folders from the root, including hidden tasks. Windows leaves protected folders and tasks out of these lists without an error, so Crontray MUST always state that tasks protected by the system may be missing, with reason "permission required". A folder or task that does report an access error MUST be named as unreadable with the same reason.
2. REQ-WIN-002: Each task MUST include: path and name, description, author, run-as account (including SYSTEM, LOCAL SERVICE, NETWORK SERVICE, groups), enabled state, state, triggers in readable form, actions (executable actions as hidden command and arguments; other action kinds by type), last run time, last result, next run time, and the number of missed runs.
3. REQ-WIN-003: The last result MUST be interpreted: 0 as confirmed success of the last run; known Task Scheduler status codes ("has not yet run", "currently running", "terminated by user", "instance already running", and others in the code table) as their meaning, not as failures where they are not failures; any other value as a failure with the code shown in hexadecimal and, when known, its description.
4. REQ-WIN-004: When the Task Scheduler operational event channel is enabled and readable, task registered/updated/deleted/disabled, triggered, started, action started/completed (with result code), completed, start failed, terminated, and launch-skipped events MUST be observed through an event subscription, correlated by task instance, and backfilled at every start: from the last saved bookmark once Feature 8 saves one, otherwise from the last 7 days. An event that was already read MUST NOT be read again while Crontray runs.
5. REQ-WIN-005: When the operational channel is disabled or unreadable, Crontray MUST say so on the dashboard and permissions page, explain that only the last run and result are visible and short runs between checks can be missed, say where the user can turn task history on and that this needs an administrator, and fall back to checking running tasks and last run/result every 30 seconds — declared as polling in the capability report.
6. REQ-WIN-006: In fallback mode, a change of last run time MUST produce one execution with the reported last run time as start and the last result as its outcome; its end MUST be unavailable with reason "not provided" unless a running instance was observed ending.
7. REQ-WIN-007: The number of missed runs reported by Task Scheduler increasing MUST produce missed executions.
8. REQ-WIN-008: The tray icon MUST use the Windows notification area with the same four statuses, shapes, tooltip, and menu as Feature 5, with left click opening the menu.
9. REQ-WIN-009: Notifications MUST use Windows toast notifications with the same policy as Feature 11; activating one MUST open the task.
10. REQ-WIN-010: The application MUST run without administrator rights and MUST NOT request elevation, except for the one action of REQ-WIN-016; data, settings, and logs MUST be stored in the per-user locations of `architecture.md` §10 with access limited to the user.
11. REQ-WIN-011: Start at login MUST use the current user's run registration only and MUST be switchable in the tray menu, and in Settings once Feature 13 provides them. A registration with Crontray's name that starts another program MUST NOT be changed.
12. REQ-WIN-012: Task definition XML MUST NOT be stored; environment-like values and credentials in definitions MUST NOT be read into state.
13. REQ-WIN-013: The placeholder dates Task Scheduler reports for a task that never ran (30 November 1999) and for a task without a next run (30 December 1899) MUST be shown as not provided, never as dates.
14. REQ-WIN-014: The last run that Task Scheduler reports when a task is first discovered MUST become one backfilled execution with the reported start and result, so that a failure from before Crontray started is visible. It MUST NOT be a notification candidate.
15. REQ-WIN-015: A second launch MUST bring the running Crontray forward by opening its window, and exit with status 0 within 2 seconds. Signing out, shutting down, or Exit MUST end Crontray within the limits of REQ-FND-018.
16. REQ-WIN-016: While task history is off, the tray menu MUST offer to turn it on. Only when the user chooses this, Windows MUST be asked to run its own event log tool as administrator, with fixed arguments (ADR 0008). Crontray itself MUST NOT be elevated, and MUST NOT bring the offer up in any other way. After it was turned on, the history MUST be used without a restart. A declined prompt MUST change nothing; any other failure MUST be told to the user.
17. REQ-WIN-017: Started with administrator rights while task history is off, Crontray MUST turn it on before it first looks at the tasks.
18. REQ-WIN-018: The setup program MUST let the user choose between installing for the current user, without administrator rights, and for all users, as administrator. It MUST offer to turn on task history: selected beforehand when installing as administrator, and otherwise not selected and followed by the prompt of Windows. For the current user it MUST also offer start at login, not selected beforehand. Removing Crontray MUST remove its start-at-login registration, and MUST leave task history and the user's data as they are.
19. REQ-WIN-019: How a run ended MUST be told from its events: the result of its last action; could not start; stopped; timed out; skipped because another run was still going. A run whose end is in no event and that is not running any more MUST have result unknown.

## Business rules
- **Identity.** `windows_task:<scope>:<task path>`; scope `system` for tasks under the root folder tree.
- **Result code table (owner: `TaskResultCode`)** lists every Task Scheduler status code Crontray interprets, sourced from Microsoft documentation [VERIFY], and is the only place codes are interpreted.
- **Trigger text** uses Crontray's own concise English rendering of trigger types (daily, weekly, monthly, at logon, at startup, on idle, on event, time, registration, session state change).
- **Saved bookmark (owner: Feature 8).** After a start, reading begins shortly before the last saved bookmark (REQ-PER-027); events already in history are ignored.
- **Event trust**: only events from the Task Scheduler provider in that channel are accepted.
- **Exit codes in events.** The events report an exit code from 1 to 65535 like an error of Windows: both exit code 3 and the error "a path was not found" are 0x80070003. Crontray shows the exit code without a description, and corrects it when the last result that Task Scheduler keeps for the same run tells which one it was.

## Edge cases
- Task in a folder the user cannot list → not listed; Windows does not name the folder either, so only the general notice of REQ-WIN-001 covers it.
- Task with multiple actions → each action listed; result refers to the task as a whole.
- COM handler action → shown as "custom handler" without arguments.
- Task running for days → status running throughout.
- Task deleted while running → removal recorded; run completes if events arrive.
- Event channel enabled while Crontray runs → detected on Refresh or within 5 minutes, fallback polling stops.
- Event channel disabled while Crontray runs → detected on Refresh or within 5 minutes; the fallback takes over and is disclosed.
- Runs from before task history was turned on → only the last run of each task, as in the fallback.
- A trigger that started nothing → no execution.
- Event of a task that the user may not see → not shown.
- Setup for all users → start at login is not offered, because setup then may run as another user.
- The Crontray directory or lock file is deleted or renamed while Crontray runs → Windows refuses, because Crontray holds them open; the lock cannot be lost (REQ-FND-014).

## Traceability
| Requirement | Scenarios |
| --- | --- |
| REQ-WIN-001 | CT-WIN-01, CT-WIN-02 |
| REQ-WIN-002 | CT-WIN-03 |
| REQ-WIN-003 | CT-WIN-04 |
| REQ-WIN-004 | CT-WIN-05, CT-WIN-06 |
| REQ-WIN-005 | CT-WIN-07 |
| REQ-WIN-006 | CT-WIN-08 |
| REQ-WIN-007 | CT-WIN-09 |
| REQ-WIN-008 | CT-WIN-10 |
| REQ-WIN-009 | CT-WIN-11 |
| REQ-WIN-010 | CT-WIN-12 |
| REQ-WIN-011 | CT-WIN-13 |
| REQ-WIN-012 | CT-WIN-14 |
| REQ-WIN-013 | CT-WIN-15 |
| REQ-WIN-014 | CT-WIN-16 |
| REQ-WIN-015 | CT-WIN-17, CT-WIN-18 |
| REQ-WIN-016 | CT-WIN-19, CT-WIN-20, CT-WIN-21 |
| REQ-WIN-017 | CT-WIN-22 |
| REQ-WIN-018 | CT-WIN-23 |
| REQ-WIN-019 | CT-WIN-24, CT-WIN-25 |
