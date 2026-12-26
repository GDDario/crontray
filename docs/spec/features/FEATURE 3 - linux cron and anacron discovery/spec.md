# SECTION 1: SPEC - Linux cron and anacron discovery

## One-line purpose
Crontray lists every cron and anacron job it is allowed to see on a Linux machine — system crontabs, drop-ins, periodic directories, the user's own crontab, and anacron jobs — with correct schedules and next runs, and says exactly which ones it cannot see.

## Users and use cases
- As a Linux user, I want all cron jobs on my machine listed with their schedule and next run, so that I know what runs when.
- As a Linux user, I want my own crontab included even though the spool directory is private, so that my personal jobs are monitored.
- As a Linux user, I want scripts in `/etc/cron.daily` and similar directories shown individually with how they are run, so that I see the jobs hidden behind `run-parts` and anacron.
- As a Linux user, I want to be told when other users' crontabs are hidden from me, so that I do not assume there are none.
- As a Linux user, I want new, removed, and edited cron entries reflected without restarting Crontray.

## Scope and exclusions
Discovery and definition-change detection only. Execution evidence (started, finished, result) is Feature 7. Systemd timers are Feature 4. Plain syslog files, and user anacrontabs started manually with `anacron -t` are out of scope (backlog DEF-01). Crontray never edits crontabs.

## Requirements
1. REQ-CRN-001: Every valid job line in the system crontab MUST become a task with the account named in its user field as owner and scope system.
2. REQ-CRN-002: Every valid job line in each drop-in file of the cron drop-in directory MUST become a task, except in files the installed cron implementation ignores by its naming rules, which MUST be reported as ignored with the reason.
3. REQ-CRN-003: The current user's own crontab MUST be discovered. When it cannot be read directly, it MUST be obtained through the system's crontab listing tool for the current user only, invoked as an allow-listed fixed command. An empty or absent crontab MUST yield no tasks and no error.
4. REQ-CRN-004: Other users' crontabs MUST be discovered when readable; when the per-user crontab location is not readable, discovery MUST report it as unreadable with reason "permission required" and the access hint.
5. REQ-CRN-005: Each regular file in the hourly, daily, weekly, and monthly periodic directories MUST become a task with scheduler kind cron or anacron according to the runner that the system's configuration actually uses for that directory. Files that the runner would skip (not executable, name not accepted by the runner's naming rules) MUST be shown as disabled with the reason.
6. REQ-CRN-006: Every job in the anacron table MUST become an anacron task with its period, delay, and job identifier. Its last run MUST be the date recorded by anacron for that job, with day granularity, or unavailable when no record exists.
7. REQ-CRN-007: Schedules MUST follow standard cron semantics: five time fields with lists, ranges, steps, and month/day names; the `@reboot`, `@yearly`, `@annually`, `@monthly`, `@weekly`, `@daily`, `@midnight`, and `@hourly` forms; and the rule that day-of-month and day-of-week match when either matches if both are restricted.
8. REQ-CRN-008: A line with an unsupported or invalid schedule MUST still be listed as a task, with schedule kind unknown, next run unavailable, and the reason, rather than dropped. Lines that are not job lines (comments, blank lines, environment assignments) MUST NOT become tasks.
9. REQ-CRN-009: Next run MUST be computed in the zone cron uses for that entry: the system time zone, or the entry's cron time zone variable where the installed implementation honors it. Next runs crossing a daylight-saving transition MUST be marked approximate. `@reboot` tasks MUST have next run unavailable with reason "not supported".
10. REQ-CRN-010: A crontab file larger than 1 MiB, or a line longer than 64 KiB, MUST be skipped with a reported reason, and parsing MUST remain bounded in time and memory for any input; a malformed line MUST affect only that line.
11. REQ-CRN-011: Symbolic links in cron directories MUST be followed only when the target is a regular file owned by the account that the file's location requires (root for system locations); otherwise the entry is reported as skipped with the reason, and the target's content is never displayed.
12. REQ-CRN-012: Environment assignments in crontabs MUST be recorded by name only. Standard input text after an unescaped percent sign MUST be treated as part of the hidden command and never shown separately.
13. REQ-CRN-013: Changes to system crontab, drop-in, periodic, and anacron files MUST be detected by file-system events and reflected as added, removed, or changed tasks within 2 seconds.
15. REQ-CRN-015: When no cron implementation is installed, the cron provider MUST report "not installed". When it is installed but its service is not running, cron tasks MUST be marked as requiring attention with reason "scheduler not running".
16. REQ-CRN-016: The cron provider's capability report MUST state that execution events are not available from cron definitions and are supplied by an evidence source when available.
17. REQ-CRN-017: Changes to the user's own crontab MUST be detected by comparing its fingerprint at the interval set in Feature 13 (default 60 seconds), because no event source exists for it; the interval in effect and the reason MUST appear in the capability report.
18. REQ-CRN-018: The name derived for a cron task MUST use only the program's base name: the last path component of the command's first word after any leading variable assignments. When that is longer than 64 characters or has characters other than letters, digits, `.`, `_`, `+`, and `-`, the name MUST be "cron job". Directories, arguments, and variable values MUST NOT appear in the name. This name MAY be stored in the history log.

## Withdrawn identifiers
| Identifier | Earlier meaning | Now |
| --- | --- | --- |
| REQ-CRN-014 | A fixed 60-second check | REQ-CRN-017 |

## Business rules
- **Line grammar (owner: cron schedule parser).** System-format lines have six leading fields (five time + user); user-format lines have five. Environment lines are `NAME=value` with optional quotes and spaces around `=`.
- **Runner resolution (owner: periodic-directory resolver).** A periodic directory's runner is determined from actual configuration in this order: an anacron table entry that runs it; a system crontab line that runs it (including the Debian guard form "if anacron is absent run directly"); otherwise "no runner found", and its scripts are listed as requiring attention with that reason.
- **Identity.** `cron:system:<file>#<fingerprint>` / `cron:user:<account>#<fingerprint>` / `anacron:system:<job id>` / `cron:periodic:<dir>/<script>`; repeated identical lines add `~<n>`.
- **Name.** Derived from the command's program base name (e.g., `logrotate`; REQ-CRN-018) plus file context; marked derived. The program base name is shown and stored even though the command and arguments are hidden.
- **Commented entries** are not tasks.
- **Bounded parsing.** No recursion, no regex backtracking on untrusted input.

## Edge cases
- `*/0` step or `60` in the minute field → invalid schedule, listed with reason.
- `0 0 31 2 *` (never matches) → valid; next run unavailable with reason "never matches" after searching 5 years.
- `CRON_TZ` honored by cronie only; on Debian cron it is listed as an environment name and ignored for next run computation, with a note.
- `/etc/cron.d/backup.dpkg-old` → ignored by Debian cron naming rules, reported as ignored.
- A periodic script named `logrotate.sh` on Debian → skipped by run-parts naming rules, shown disabled with reason.
- The crontab listing tool prints "no crontab for <user>" with non-zero status → no tasks, no error.
- The crontab listing tool hangs → killed after 5 seconds, own-crontab discovery reported unavailable for this cycle.
- File rewritten by editors via rename → detected as a change, not remove+add of every task in it, when lines are unchanged.
- Daylight-saving gap: `30 2 * * *` on the spring-forward day in a zone with a 02:00–03:00 gap → next run marked approximate.

## Traceability
| Requirement | Scenarios |
| --- | --- |
| REQ-CRN-001 | CT-CRN-01 |
| REQ-CRN-002 | CT-CRN-02, CT-CRN-03 |
| REQ-CRN-003 | CT-CRN-04, CT-CRN-05, CT-CRN-06 |
| REQ-CRN-004 | CT-CRN-07 |
| REQ-CRN-005 | CT-CRN-08, CT-CRN-09, CT-CRN-10 |
| REQ-CRN-006 | CT-CRN-11, CT-CRN-12 |
| REQ-CRN-007 | CT-CRN-13, CT-CRN-14 |
| REQ-CRN-008 | CT-CRN-15, CT-CRN-16 |
| REQ-CRN-009 | CT-CRN-17, CT-CRN-18, CT-CRN-19 |
| REQ-CRN-010 | CT-CRN-20, CT-CRN-21 |
| REQ-CRN-011 | CT-CRN-22 |
| REQ-CRN-012 | CT-CRN-23 |
| REQ-CRN-013 | CT-CRN-24 |
| REQ-CRN-015 | CT-CRN-26, CT-CRN-27 |
| REQ-CRN-016 | CT-CRN-28 |
| REQ-CRN-017 | CT-CRN-25, CT-CRN-28, CT-CRN-29 |
| REQ-CRN-018 | CT-CRN-30 |
