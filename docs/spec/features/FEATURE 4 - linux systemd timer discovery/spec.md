# SECTION 1: SPEC - Linux systemd timer discovery

## One-line purpose
Crontray lists every system-level and user-level systemd timer the user can see, with its schedule, the unit it triggers, enablement, last trigger, and next elapse exactly as systemd reports them, and keeps the list current through systemd's own change notifications.

## Users and use cases
- As a Linux user, I want all system timers (e.g., `logrotate.timer`, `apt-daily.timer`) and my own user timers listed, so that I see everything systemd will run.
- As a Linux user, I want the next and last trigger times to match what `systemctl list-timers` shows, so that I can trust Crontray's numbers.
- As a Linux user, I want installed-but-inactive, disabled, and masked timers shown with that state, so that I notice timers that will not fire.
- As a Linux user, I want timers that appear, disappear, or change after a daemon reload reflected immediately.

## Scope and exclusions
Timer discovery, timer metadata, and timer-level runtime facts (last trigger, next elapse, active state). Execution lifecycle of the triggered service (running, exit status, result) and journal history are Feature 7. Other users' user timers are not reachable and are out of scope (reported as unavailable). Crontray never starts, stops, enables, or edits units.

## Requirements
1. REQ-SYD-001: All timer units known to the system service manager — loaded ones and installed unit files not currently loaded — MUST be listed as system-scope tasks.
2. REQ-SYD-002: All timer units of the current user's service manager MUST be listed as user-scope tasks owned by the current user. When the user service manager is not reachable, this MUST be reported as unavailable with the reason, while system timers are still listed.
3. REQ-SYD-003: For each timer the task MUST include: the triggered unit, description, calendar expressions and monotonic triggers in systemd's own notation, persistence, accuracy, randomized delay, unit file state (enabled, disabled, static, masked, generated, transient, or other reported state), active state, last trigger, and next elapse.
5. REQ-SYD-005: Last run MUST be the last trigger time reported by systemd; when systemd reports none, last run MUST be unavailable with reason "not provided" (never run since tracking began), not a zero timestamp.
6. REQ-SYD-006: Enabled state MUST be "enabled" only when the timer is active (waiting or running) or its unit file is enabled; masked timers MUST be disabled with reason "masked"; installed timers that are inactive and not enabled MUST be disabled with reason "inactive".
7. REQ-SYD-007: The execution account MUST be the account configured on the triggered service when systemd reports one, "root" for system services without one, and the current user for user services.
8. REQ-SYD-008: Additions, removals, and property changes of timers, including those caused by a daemon reload or unit file changes, MUST be reflected within 2 seconds from systemd's change notifications, without periodic polling.
9. REQ-SYD-009: When the connection to a service manager is lost, the provider MUST report degraded or unavailable health, MUST reconnect with exponential backoff (1 s up to 60 s), and MUST perform a full resynchronization after reconnecting.
10. REQ-SYD-010: The triggered service's command line MUST be treated as sensitive, and environment settings on the service MUST be recorded by name only.
11. REQ-SYD-011: When systemd is not the init system, the systemd provider MUST report "not installed".
12. REQ-SYD-012: The capability report MUST declare listing of system and own timers, next run, last trigger, and definition changes as event-driven, and listing other users' timers as unavailable with reason "not supported".
13. REQ-SYD-013: Next run MUST be the earliest next elapse systemd reports for the timer. An elapse that systemd reports relative to the computer's running time (monotonic triggers) MUST be converted to a wall-clock time, marked approximate, and recalculated when the computer resumes from suspension. When systemd reports no next elapse, next run MUST be unavailable with reason "not provided". The trigger expressions MUST be shown in every case.

## Withdrawn identifiers
| Identifier | Earlier meaning | Now |
| --- | --- | --- |
| REQ-SYD-004 | No next run for timers with only monotonic triggers | REQ-SYD-013 |

## Business rules
- **Identity.** `systemd:system:<timer unit name>` and `systemd:user:<account>:<timer unit name>`. Template instances keep their full instance name (`foo@bar.timer`).
- **Name.** The timer unit name without `.timer`; description from the unit, unavailable if empty.
- **systemd is authoritative** for next and last times; Crontray never recomputes calendar expressions for timers (ADR 0006). It only converts a relative time that systemd reports.
- **Transient timers** (created by `systemd-run --on-calendar`) are listed and marked transient; they disappear when systemd drops them.
- **Timers triggering non-service units** are listed; their execution evidence (Feature 7) will be trigger-only.

## Edge cases
- Timer whose triggered service does not exist → listed, requires attention with reason "triggered unit not found".
- Unit file with a syntax error (load state "error") → listed with attention reason "unit failed to load" and the load error kind.
- Timer with both calendar and monotonic triggers → all expressions listed; next run is the earlier of the two next elapses.
- Both next elapse values empty, 0, or infinity → next run unavailable "not provided".
- User session bus absent (Crontray started outside a session) → user timers unavailable with reason; system timers still listed.
- 300+ timers → discovery uses batched property reads (single `GetAll` per object) and completes within 1 second.
- Reload storm (many `UnitFilesChanged` signals) → coalesced into one resynchronization per 500 ms.

## Traceability
| Requirement | Scenarios |
| --- | --- |
| REQ-SYD-001 | CT-SYD-01, CT-SYD-02 |
| REQ-SYD-002 | CT-SYD-03, CT-SYD-04 |
| REQ-SYD-003 | CT-SYD-05 |
| REQ-SYD-005 | CT-SYD-08 |
| REQ-SYD-006 | CT-SYD-09 |
| REQ-SYD-007 | CT-SYD-10 |
| REQ-SYD-008 | CT-SYD-11, CT-SYD-12 |
| REQ-SYD-009 | CT-SYD-13 |
| REQ-SYD-010 | CT-SYD-14 |
| REQ-SYD-011 | CT-SYD-15 |
| REQ-SYD-012 | CT-SYD-16 |
| REQ-SYD-013 | CT-SYD-06, CT-SYD-17, CT-SYD-18, CT-SYD-19, CT-SYD-20 |
