# SECTION 1: SPEC - Execution history and logs

## One-line purpose
Users browse past executions, filter them by date, task, scheduler, and result, inspect why one failed, and read the scheduler's own log lines for it — with gaps in Crontray's observation shown honestly.

## Users and use cases
- As a user, I want to browse past executions newest first, so that I can see what ran and how it ended.
- As a user, I want to filter history by date range, task, scheduler, and result.
- As a user, I want to open a failed execution and see its exit status, failure reason, scheduler error, and evidence.
- As a user, I want to read the log lines the system recorded for that execution, without leaving Crontray.
- As a user, I want to see periods when Crontray was not watching, so that an empty stretch of history is not mistaken for "nothing ran".
- As a user, I want to see Crontray's own diagnostic log when something about Crontray itself is wrong.

## Scope and exclusions
History page, execution detail, scheduler log viewer, Crontray diagnostic log viewer, task change and gap display. Retention values are edited in Feature 13 and enforced by Feature 8's compaction. No export, no editing or deleting individual records.

## Requirements
1. REQ-HIS-001: The history page MUST list stored executions newest first, loading pages of 50 as the user scrolls, with time (local), task name, scheduler, account, duration, result, and exit status.
2. REQ-HIS-002: History MUST be filterable by date range (presets today, last 7 days, last 30 days, and custom), task, scheduler kind, and result; filters MUST combine.
3. REQ-HIS-003: Monitoring gaps, in which evidence was not being observed, that overlap the visible range MUST appear in the list at their position as "Not monitored from … to … (reason)".
4. REQ-HIS-004: Task change records (added, removed, changed with aspects) MUST be viewable in the history of a task and MAY be shown inline in the main history when the "show task changes" option is on.
5. REQ-HIS-005: Execution detail MUST show all stored fields with unavailable labels, the failure reason and exit status explained in words (including signal names and known scheduler result codes), the unexpected-termination flag, the attribution (exact or ambiguous with candidates), whether it was observed live or from history, and the evidence sources.
6. REQ-HIS-006: From execution detail, the user MUST be able to view the scheduler's log lines for that execution, fetched on demand from the native source: for systemd services, entries of that run identity; for cron and anacron, the daemon's entries for that run; for other schedulers, as their features define. Lines MUST NOT be stored by Crontray.
7. REQ-HIS-007: The log viewer MUST show at most 1 000 lines for one request, newest last, with timestamps in local time, as plain text, and MUST display a notice that log lines may contain sensitive data.
8. REQ-HIS-008: When log lines cannot be fetched, the viewer MUST state why: source not readable (with permission hint), entries no longer retained by the system, or not supported for this scheduler.
9. REQ-HIS-009: The Logs page MUST show recent scheduler log lines across all monitored tasks (last 1 000 lines from the trusted evidence sources) filterable by task, and a separate Crontray diagnostics view of the application's own log file.
10. REQ-HIS-010: When history is unavailable or not being saved, the history page MUST say so with the reason, and MUST still list executions observed live during this session, marked as not saved.
12. REQ-HIS-012: Loading any history page MUST NOT block the interface; a page MUST appear within 200 milliseconds on 20 000 stored executions.
13. REQ-HIS-013: Gaps in history itself (evidence that was not saved, a damaged history line, or runs lost by an edit of the history log) that overlap the visible range MUST appear in the list at their position as "History incomplete" with the time or times and the reason, and MUST NOT be shown as "Not monitored".

## Withdrawn identifiers
| Identifier | Earlier meaning | Now |
| --- | --- | --- |
| REQ-HIS-011 | Page time on 200 000 executions | REQ-HIS-012 |

## Business rules
- **Log lines are never persisted (owner: `LogReader`).** They are read from the source for the request and discarded when the viewer closes.
- **Explanations (owner: `ExitExplanation`)**: signal numbers → names (e.g., 9 → SIGKILL), systemd results → plain words, Windows result codes (Feature 14) → known descriptions; unknown codes shown as numbers.
- **Order and dates.** Executions are listed by event time (Feature 8, REQ-PER-022). A date filter covers whole local days, from midnight to the next midnight, so a day may last 23 or 25 hours.
- **Diagnostics view** shows Crontray's own log, which by Feature 1 rules contains no commands or secrets.

## Edge cases
- Execution's journal entries vacuumed → "entries no longer retained by the system".
- Ambiguous execution → detail lists candidate tasks; log lines fetched by run identity still work.
- Custom date range with end before start → rejected with message; previous filter kept.
- Task filter for a removed task → still selectable from tasks seen in stored history.
- 1 200 log lines for one run → newest 1 000 shown with "200 earlier lines not shown".

## Traceability
| Requirement | Scenarios |
| --- | --- |
| REQ-HIS-001 | CT-HIS-01 |
| REQ-HIS-002 | CT-HIS-02, CT-HIS-03, CT-HIS-15 |
| REQ-HIS-003 | CT-HIS-04 |
| REQ-HIS-004 | CT-HIS-05 |
| REQ-HIS-005 | CT-HIS-06, CT-HIS-07 |
| REQ-HIS-006 | CT-HIS-08 |
| REQ-HIS-007 | CT-HIS-09 |
| REQ-HIS-008 | CT-HIS-10 |
| REQ-HIS-009 | CT-HIS-11 |
| REQ-HIS-010 | CT-HIS-12 |
| REQ-HIS-012 | CT-HIS-14 |
| REQ-HIS-013 | CT-HIS-16 |
