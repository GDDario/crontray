# SECTION 1: SPEC - Settings and about

## One-line purpose
Users adjust how long history is kept, which notifications they receive, how often the few polled sources are checked, whether monitoring runs and starts at login, and the diagnostic level, and can see where Crontray keeps its data.

## Users and use cases
- As a user, I want to set how many days of history to keep, so that I balance insight and disk use.
- As a user, I want to turn notification types on or off and unmute tasks.
- As a user, I want to pause monitoring and resume it from settings and the tray.
- As a user, I want Crontray to start when I log in.
- As a user, I want to see where Crontray stores its data and logs.
- As a user, I want to restore defaults.

## Scope and exclusions
The Settings page, its validation and persistence, pause/resume control in the tray menu, start-at-login on Linux, and the About page extensions. Windows start-at-login is Feature 14. No themes or language choice (English only, backlog DEF-04).

## Requirements
1. REQ-SET-001: Settings MUST include: history retention in days (1–3 650, default 90), maximum stored executions (1 000–50 000, default 20 000; the upper limit keeps all history within the memory budget, ADR 0002), the four notification types, muted tasks, own-crontab check interval in seconds (30–600, default 60), monitoring paused, start at login (default off [ASSUMPTION]), and diagnostic log level.
2. REQ-SET-002: Values outside their range MUST be rejected with a message naming the allowed range, and the previous value MUST stay in effect.
3. REQ-SET-003: Valid changes MUST take effect immediately without restart and MUST be saved to the settings file atomically; a failed save MUST be reported on the page while the change stays in effect for the session.
4. REQ-SET-004: Lowering retention MUST state, before confirming, how many stored executions will be removed, and MUST run retention immediately after confirmation.
5. REQ-SET-005: Pause monitoring and Resume monitoring MUST be available in Settings and as one tray menu entry (above Refresh) whose label reflects the current state; the paused state MUST persist across restarts.
6. REQ-SET-006: Enabling start at login on Linux MUST create a desktop autostart entry for the current user that starts Crontray hidden in the tray; disabling MUST remove only that entry. Crontray MUST NOT modify system-wide autostart.
7. REQ-SET-007: Reset to defaults MUST ask for confirmation and then restore every setting to its default, keeping unknown keys in the file.
8. REQ-SET-008: The About page MUST additionally show the Crontray directory with the history log, settings, and diagnostic log paths and the link to the documentation.

## Business rules
- **Single owner (owner: `SettingsStore`, Feature 1)** for load/save; the settings view model only proposes changes and receives validation results.
- **Ranges** live once in `Settings::validate`.
- **Autostart entry** path: `$XDG_CONFIG_HOME/autostart/<application id>.desktop` (default `~/.config/autostart`). This is the location desktops read autostart entries from (freedesktop Desktop Application Autostart specification), not Crontray data, so it is the one exception to keeping everything in `~/.crontray`; `Exec=<absolute path to the running binary> --background`, file mode 0600.

## Edge cases
- Interval set to 30 while own-crontab polling is unavailable → stored, has no effect, page says the source is unavailable.
- Autostart directory missing → created owner-only.
- An autostart entry with the same name exists but was not written by Crontray (different Exec) → not overwritten; page explains [ASSUMPTION].
- Paused at shutdown → next start shows gray immediately, no integrations started.

## Amendments to previous specifications
- Feature 5 (REQ-TRY-006): the tray menu gains one Pause/Resume monitoring entry directly above Refresh.

## Traceability
| Requirement | Scenarios |
| --- | --- |
| REQ-SET-001 | CT-SET-01 |
| REQ-SET-002 | CT-SET-02 |
| REQ-SET-003 | CT-SET-03, CT-SET-04 |
| REQ-SET-004 | CT-SET-05 |
| REQ-SET-005 | CT-SET-06, CT-SET-07 |
| REQ-SET-006 | CT-SET-08, CT-SET-09 |
| REQ-SET-007 | CT-SET-10 |
| REQ-SET-008 | CT-SET-11 |
