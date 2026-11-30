# SECTION 1: SPEC - Desktop notifications

## One-line purpose
Crontray tells the user through desktop notifications about task failures, unexpected terminations, reliably detected missed runs, and important scheduler problems — sparingly, and only when the user wants them.

## Users and use cases
- As a user, I want a notification when a task fails, so that I can react without watching the tray.
- As a user, I want to be told when a task was killed or crashed.
- As a user, I want to know about missed runs, but only when Crontray is sure.
- As a user, I want to know when a scheduler stops working or monitoring breaks.
- As a user, I want to choose which kinds of notifications I get, and not be flooded.

## Scope and exclusions
Notification policy (which candidates become notifications), preferences per event type, rate limiting, content, click action, and the Linux notification adapter. The Windows adapter is Feature 14. Sound, e-mail, and notification history are out of scope.

## Requirements
1. REQ-NTF-001: Notification candidates from the engine (Feature 6) of type failure, unexpected termination, missed run, and scheduler error MUST be shown as desktop notifications when their type is enabled in preferences.
2. REQ-NTF-002: Each event type MUST be enabled or disabled independently. Defaults: failure on, unexpected termination on, missed run on, scheduler error on [ASSUMPTION]. Individual tasks MAY be muted from task detail [ASSUMPTION]; muted tasks produce no task notifications.
3. REQ-NTF-003: No notification MUST be shown for: result unknown, successes, backfilled history, events while monitoring is paused, or acknowledged failures.
4. REQ-NTF-004: For the same task and event type, at most one notification MUST be shown per 15 minutes [ASSUMPTION]; further occurrences in that window MUST be folded into the next notification as a count. Across all tasks, at most 5 notifications MUST be shown per minute; beyond that, one summary notification ("n more problems") MUST replace the rest for that minute.
5. REQ-NTF-005: A failure notification MUST state the task name, scheduler, time, and the explanation of the result (Feature 10 wording); an unexpected-termination notification MUST state the terminating condition; a missed-run notification MUST state the expected time; a scheduler-error notification MUST name the scheduler and the problem.
6. REQ-NTF-006: Notifications MUST NOT contain commands, arguments, environment values, or log lines.
7. REQ-NTF-007: Notification text MUST be sent as plain text with any markup characters escaped, regardless of the notification server's markup support.
8. REQ-NTF-008: Activating a notification MUST open the corresponding task detail (or the permissions/integration page for scheduler errors) when the notification server supports actions.
9. REQ-NTF-009: When the notification service is unavailable, Crontray MUST continue without notifications, record the condition once, show it on the settings page, and retry when the service appears.
10. REQ-NTF-010: Startup MUST NOT produce notifications for problems that existed before Crontray started; only events observed live after start are eligible.

## Business rules
- **Policy (owner: `NotificationPolicy`, pure).** Inputs: candidate, preferences, mute list, recent-notification ledger, now. Output: Show(Notification) | Fold | Drop(reason).
- **Folding key**: (task, event type). Summary key: global minute window.
- **Urgency**: failure and termination "normal", scheduler error "critical" [ASSUMPTION], missed run "normal".

## Edge cases
- A task fails every minute → 1 notification, then one per 15 minutes saying "failed 15 times since …".
- 40 tasks fail at once (e.g., disk full) → 5 notifications plus 1 summary in that minute.
- Preferences changed to disable failures while a fold is pending → pending fold dropped.
- Notification server restarts → next notification after it reappears is delivered.
- Task renamed between failure and notification → notification uses the name at failure time.

## Traceability
| Requirement | Scenarios |
| --- | --- |
| REQ-NTF-001 | CT-NTF-01 |
| REQ-NTF-002 | CT-NTF-02, CT-NTF-03 |
| REQ-NTF-003 | CT-NTF-04 |
| REQ-NTF-004 | CT-NTF-05, CT-NTF-06 |
| REQ-NTF-005 | CT-NTF-07 |
| REQ-NTF-006 | CT-NTF-08 |
| REQ-NTF-007 | CT-NTF-09 |
| REQ-NTF-008 | CT-NTF-10 |
| REQ-NTF-009 | CT-NTF-11, CT-NTF-13 |
| REQ-NTF-010 | CT-NTF-12 |
