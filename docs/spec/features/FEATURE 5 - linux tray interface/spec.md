# SECTION 1: SPEC - Linux tray interface

## One-line purpose
A tray icon on any StatusNotifierItem-capable Linux desktop shows the overall scheduler status at a glance through color, shape, and text, and its menu opens every part of Crontray.

## Users and use cases
- As a Linux desktop user (KDE Plasma, GNOME, XFCE or another popular desktop), I want a Crontray icon in my panel whose color tells me whether anything failed, is running, or needs attention, so that I do not have to open anything to know my jobs are fine.
- As a user, I want the status readable without relying on color, so that I can use it with color-vision deficiency or a monochrome panel.
- As a user, I want one click on the icon to open a menu with Dashboard, task lists, history, logs, refresh, settings, about, and exit.
- As a GNOME user without a tray host, I want Crontray to tell me why there is no icon and how to get one, instead of running invisibly.

## Scope and exclusions
Overall status aggregation, the tray icon and tooltip, the tray menu, a main-window shell with navigation, a basic read-only list of all scheduled tasks, and the About page. Dashboard, running/failed views, filters and search (Feature 9), history and logs pages (Feature 10), settings pages, and pausing (Feature 13) are added by their features; their menu entries appear when they exist. The Windows tray is Feature 14.

## Requirements
1. REQ-TRY-001: The overall status MUST be exactly one of gray, red, yellow, or green, decided in this order: gray when monitoring is paused by the user, when Crontray is still starting, or when no scheduler integration is active or degraded; red when at least one task's latest concluded execution failed and has not been acknowledged; yellow when at least one task is running or requires attention; green otherwise.
2. REQ-TRY-002: Degraded monitoring (some capability unavailable) MUST NOT change the color by itself, but MUST always be stated in the tooltip and the menu summary.
3. REQ-TRY-003: Each status MUST have a distinct icon shape in addition to its color: green with a check mark, yellow with a clock/dot mark, red with a cross mark, gray with a dash mark. Icons MUST render sharply at 16, 22, 24, 32, and 48 pixels.
4. REQ-TRY-004: The tooltip MUST state the overall status in words, the counts of failed, running, and attention tasks when non-zero, and every degraded or unavailable scheduler integration by name.
5. REQ-TRY-005: The icon and tooltip MUST update within 1 second of a change of overall status, and MUST NOT be re-sent to the panel when nothing visible changed.
6. REQ-TRY-006: Activating the icon (primary click) MUST open the menu on hosts that honor menu-only items. The menu MUST contain, in this order: a non-interactive summary line, Dashboard, All scheduled tasks, Currently running tasks, Failed tasks, Execution history, Logs, a separator, Pause monitoring or Resume monitoring (Feature 13), Refresh, Settings, About, a separator, Exit. On Windows, "Turn on task history…" follows Refresh while it is off (REQ-WIN-016), and "Start at login" follows Settings (REQ-WIN-011). Entries for pages and functions not yet delivered MUST be omitted rather than shown inactive.
7. REQ-TRY-007: Choosing a page entry MUST open the main window on that page, creating the window if needed and bringing it to the front if it already exists. Closing the window MUST keep Crontray running in the tray.
8. REQ-TRY-008: Refresh MUST request a full resynchronization of every scheduler integration; while it runs, the Refresh entry MUST read "Refreshing…" and be inactive, and a second request MUST NOT start another resynchronization.
9. REQ-TRY-009: Every text from scheduler data shown in the tooltip, menu, or window MUST be rendered as plain text (markup is never interpreted).
10. REQ-TRY-010: When no tray host is available at startup, Crontray MUST open the main window and show a persistent notice explaining that no compatible tray area was found and how to add one on XFCE and GNOME. When a tray host appears later, the icon MUST be registered without restarting.
11. REQ-TRY-011: The "All scheduled tasks" page MUST list every discovered task with name, scheduler kind, scope/owner, schedule, next run, last run, and status, using local time and the unavailable-value labels; it MUST show the places discovery could not read.
12. REQ-TRY-012: The About page MUST show the product name, version, license, build target, and the list of scheduler integrations with their health.
13. REQ-TRY-013: The tray and window MUST work on XFCE 4.18 or newer with the Status Tray plugin, KDE Plasma 6, and GNOME with an AppIndicator/StatusNotifierItem extension. This is the initial verified set, not a preference order; further desktops are added to this list as they are verified (backlog DEF-06).

## Business rules
- **Overall status (owner: `OverallStatus::derive`)** is a pure function of task statuses, unacknowledged failures, provider health, and the paused/starting flags. Nothing else may compute it.
- **Disabled, never-run, and result-unknown tasks are neutral**: they never produce yellow or red (Feature 2 assumption 1).
- **The menu summary line** reads like "2 failed · 1 running · 3 need attention" or "All 42 tasks healthy", followed by "Limited: cron results unavailable" when degraded.
- **Tooltip task names**: at most 3 failing task names, then "and n more".

## Edge cases
- Zero tasks discovered and providers active → green with "No scheduled tasks found".
- All providers "not installed" → gray, "No supported scheduler found".
- A task fails then succeeds → red clears without acknowledgement (latest concluded execution is a success).
- Tray host restarts (panel restart) → icon re-registered within 2 seconds.
- Status flips rapidly (job of 50 ms) → final state shown within 1 second; intermediate updates may be skipped.
- Task name containing markup such as `<b>bold</b>` or `&amp;` → shown literally.
- High-contrast or dark panel → icons remain distinguishable by shape.

## Traceability
| Requirement | Scenarios |
| --- | --- |
| REQ-TRY-001 | CT-TRY-01, CT-TRY-02 |
| REQ-TRY-002 | CT-TRY-03 |
| REQ-TRY-003 | CT-TRY-04 |
| REQ-TRY-004 | CT-TRY-05 |
| REQ-TRY-005 | CT-TRY-06, CT-TRY-07 |
| REQ-TRY-006 | CT-TRY-08, CT-TRY-09 |
| REQ-TRY-007 | CT-TRY-10, CT-TRY-11 |
| REQ-TRY-008 | CT-TRY-12 |
| REQ-TRY-009 | CT-TRY-13 |
| REQ-TRY-010 | CT-TRY-14, CT-TRY-15 |
| REQ-TRY-011 | CT-TRY-16 |
| REQ-TRY-012 | CT-TRY-17 |
| REQ-TRY-013 | CT-TRY-18 |
