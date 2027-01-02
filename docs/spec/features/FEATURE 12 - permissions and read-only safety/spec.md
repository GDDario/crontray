# SECTION 1: SPEC - Permissions and read-only safety

## One-line purpose
Crontray proves it is read-only and unprivileged, explains every permission restriction in plain words with the OS-level way to lift it, and recovers gracefully when access changes.

## Users and use cases
- As a user, I want one page that tells me what Crontray can and cannot see on this machine and why.
- As a user, I want to know exactly what I could do (outside Crontray) to let it see more, without Crontray ever doing it for me.
- As a security-conscious user, I want assurance that Crontray never runs my jobs, never changes them, and never asks for administrator rights behind my back.
- As a user, I want Crontray to keep working when a permission is lost or gained while it runs.

## Scope and exclusions
Permissions page, restriction labels at the point of missing data, read-only and no-execution guarantees with automated enforcement, helper-binary allow-list enforcement, running-as-root handling, runtime access re-checks, and error recovery. Administrative operations and privileged helpers are out of scope for this release (ADR 0005; backlog DEF-02, DEF-03).

## Requirements
1. REQ-PRM-001: No code path MAY start a process whose program, arguments, working directory, or environment derive from scheduler data (task commands, paths, names, unit values).
2. REQ-PRM-002: The only processes Crontray MAY start are those in the helper allow-list, each by absolute path, with fixed arguments, without a shell, with a cleared environment except a fixed locale, a timeout of 5 seconds, and an output limit of 1 MiB.
3. REQ-PRM-003: Crontray MUST NOT request, acquire, or prompt for elevated privileges by any mechanism, except for turning on the task history of Windows at the user's request (REQ-WIN-016, ADR 0008).
4. REQ-PRM-004: Crontray MUST open scheduler definition files read-only and MUST call only read-only methods of scheduler interfaces; an allow-list of permitted remote methods per interface MUST be enforced.
5. REQ-PRM-005: The permissions page MUST list, per scheduler integration and evidence source: what is visible, what is hidden, the reason, and the concrete OS-level action that would grant access (with the note that Crontray will not perform it), plus whether a new login is required.
6. REQ-PRM-006: Wherever a value is unavailable because of permissions, the label MUST say "Permission required" and link to the relevant entry on the permissions page. Commands, arguments, and environment values MUST remain hidden by default everywhere (Feature 2, Feature 9).
7. REQ-PRM-007: Started as root (or Administrator), Crontray MUST show a persistent warning that elevated rights are not needed and not recommended, and MUST behave identically otherwise (still read-only), except that it turns on the task history of Windows (REQ-WIN-017).
8. REQ-PRM-008: Access MUST be re-checked on Refresh and when a source reports an access error; gained access MUST be used without restart, and lost access MUST degrade the affected capability and be shown, without stopping other monitoring.
9. REQ-PRM-009: A permission or I/O error in one source MUST NOT crash Crontray or affect other sources; each failure MUST be logged once per state change with its error kind.
10. REQ-PRM-010: The limitations banner of the dashboard (Feature 9) MUST link to the permissions page.
11. REQ-PRM-011: Every problem with Crontray's own operation MUST be shown in the main window until it is resolved or Crontray exits: the warnings recorded by Feature 1, a diagnostic log that stops being written, and a background task that ended because of an internal error. The text MUST name what is affected and MUST NOT contain the message of the internal error.

## Business rules
- **Helper allow-list (owner: `AllowedCommand`).** Linux: `/usr/bin/crontab -l`. Windows: `%SystemRoot%\System32\wevtutil.exe set-log Microsoft-Windows-TaskScheduler/Operational /enabled:true /quiet:true`, only to turn on task history (ADR 0008); Windows may ask the user first, and the time limit counts from the answer and is 30 seconds. Adding an entry requires an ADR amendment and a threat-model update.
- **Hints (owner: `AccessHint`).** Structured: `{ kind: GroupMembership(name) | Administrator | EnableEventLog(channel) | FileReadable(path) | NotPossible, requires_new_login: bool }`, rendered per platform and distribution.
- **Read-only remote method allow-list.** systemd: `ListUnitsByPatterns`, `ListUnitFilesByPatterns`, `GetUnit`, `LoadUnit`(read) [VERIFY it has no side effects beyond loading metadata], `Subscribe`, `Properties.Get/GetAll`; logind: signal subscription only; notifications: `Notify`, `GetCapabilities`, `CloseNotification`.

## Edge cases
- User added to `systemd-journal` but has not logged in again → access still denied; page says a new login is required.
- File becomes unreadable mid-run (permissions changed) → task kept with "permission required" for its details until readable again; not reported as removed.
- Helper binary missing → capability unavailable with reason "tool not installed".
- Helper binary is a symlink → resolved path must remain in the allow-listed system directory; otherwise refused.

## Traceability
| Requirement | Scenarios |
| --- | --- |
| REQ-PRM-001 | CT-PRM-01 |
| REQ-PRM-002 | CT-PRM-02, CT-PRM-03 |
| REQ-PRM-003 | CT-PRM-04 |
| REQ-PRM-004 | CT-PRM-05, CT-PRM-06 |
| REQ-PRM-005 | CT-PRM-07 |
| REQ-PRM-006 | CT-PRM-08 |
| REQ-PRM-007 | CT-PRM-09 |
| REQ-PRM-008 | CT-PRM-10, CT-PRM-11 |
| REQ-PRM-009 | CT-PRM-12 |
| REQ-PRM-010 | CT-PRM-13 |
| REQ-PRM-011 | CT-PRM-14 |
