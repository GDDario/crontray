# SECTION 1: SPEC - Execution history log

## One-line purpose
Crontray keeps a private, bounded, human-readable record of executions, task changes, monitoring gaps, acknowledgements, and evidence positions in a plain `.log` file, so history survives restarts without a database and without ever storing commands or secrets.

## Users and use cases
- As a user, I want execution history to survive restarts and reboots.
- As a user, I want to open the history file in any text editor or with `grep`/`tail` and understand it.
- As a user, I want history to be kept only as long as I configure, so that the file does not grow forever.
- As a user, I want to know when history is unavailable or incomplete instead of seeing an empty list.
- As a security-conscious user, I want the history file to contain no command lines, arguments, environment values, or output.

## Scope and exclusions
The history log file format, appending records, restoring state from the file at startup, compaction and retention, the storage port implementation, and failure behavior. Browsing and filtering history in the UI is Feature 10; retention settings UI is Feature 13. Crontray's own diagnostic log (Feature 1) is a separate file and is not history. No database is used.

## Requirements
1. REQ-PER-001: Every execution state change (triggered, running, concluded) MUST be appended to the history log as one record containing: execution identifier, task identifier, task name at the time of execution, scheduler kind, execution account, start, end, exit status, result (with reason), error information, source operating system, trigger time, attribution, unexpected-termination flag, evidence references, and whether it was observed live or backfilled. Unavailable values MUST be written with their reason. Duration MUST NOT be written; it is derived from start and end.
2. REQ-PER-002: When the history log is read, the records of one execution identifier MUST combine into exactly one execution whose state is that of its last record.
3. REQ-PER-003: Task snapshots (identifier, name, scheduler kind, scope, owner, schedule expression, definition fingerprint, first seen, removed at), task change records, monitoring gaps, acknowledgements, and evidence source positions MUST be appended to the history log as records, and MUST be read back unchanged.
4. REQ-PER-004: Command lines, arguments, environment values, standard input text, process output, and log message bodies MUST NOT be written to the history log. Error information MUST be limited to structured reasons and scheduler-provided result codes/names, at most 512 characters [ASSUMPTION].
5. REQ-PER-005: Recording the same evidence twice (same evidence source and position, or same run identity) MUST NOT create a second execution, including across restarts.
6. REQ-PER-006: The history log MUST be UTF-8 text with one record per line: a UTC timestamp, a record type, then `key=value` fields. Every value MUST be encoded so that no value can end a line, start a new record, or add or override a field; reading a written record MUST return the original values exactly.
7. REQ-PER-007: A new history log MUST start with a format version line and be readable and writable only by the current user. A file whose format version is newer than the application supports, or whose first line is not a Crontray history header, MUST NOT be modified; history MUST be reported unavailable with the reason while monitoring continues.
8. REQ-PER-008: A line that cannot be read MUST be skipped without creating, changing, or removing any execution, and the number of skipped lines MUST be reported with history ("N history lines could not be read").
9. REQ-PER-009: Compaction MUST remove executions, task change records, and gaps older than the configured retention age (default 90 days [ASSUMPTION]) and keep at most the configured number of executions (default 20 000 [ASSUMPTION]), removing oldest first, and MUST write each kept execution as a single record. In-progress executions and the latest concluded execution of each existing task MUST never be removed. Compaction MUST run at startup, every 24 hours, and immediately after retention settings change.
10. REQ-PER-010: Compaction MUST replace the history log atomically: if it is interrupted at any point, the history log contains either all records from before compaction or the complete compacted result, never a mix or a truncated file.
11. REQ-PER-011: When the history log cannot be written, monitoring MUST continue in memory, history MUST be reported as "not being saved" with the reason, unwritten records MUST be kept (at most 10 000 [ASSUMPTION]; beyond that the oldest unwritten records are dropped and their count is reported), and appending MUST resume automatically once the file is writable again (checked at most every 60 seconds [ASSUMPTION]).
12. REQ-PER-012: At startup the engine MUST restore from the history log the latest concluded execution of each task, recent executions, acknowledgements, open gaps, and evidence positions, and MUST close any execution left in progress by a previous run as described by Feature 6 (monitoring interrupted) unless backfill resolves it; the closing MUST be appended as a new record.
13. REQ-PER-013: History file I/O MUST never run on the UI thread. Restoring a history log holding 20 000 executions MUST complete within 1 second, and a history page query (50 executions, any filter) over 20 000 restored executions MUST return within 20 milliseconds, on the reference machine.

## Business rules
- **Append-only (owner: history writer task).** A single task owns the file; it only appends, except during compaction. Each record is written with one write call ending in a newline, so a crash can at most leave one incomplete last line (which is then skipped under REQ-PER-008).
- **Format (owner: `history::format`).** `2026-11-30T02:04:10.000000Z execution id=… task=… result=failed exit=code:2 …`. Values made only of letters, digits, and `-_.:/@+` are written bare; any other value is written in double quotes with `\"`, `\\`, `\n`, `\r`, `\t` and `\u{…}` escapes for other control characters. Unavailable values are written as `unavailable:<reason>`.
- **Record types:** `header`, `execution`, `task`, `change`, `gap`, `ack`, `position`.
- **Time.** UTC with microseconds, RFC 3339.
- **Name snapshot.** Executions keep the task name at the time of execution so history remains readable after a task is removed.
- **Removed tasks** keep their snapshot until their last execution is compacted away.
- **Diagnostics are separate.** The diagnostic log (`crontray.log`, Feature 1) never contains history records, and the history log never contains diagnostic messages.

## Edge cases
- Disk full → append fails, "not being saved" shown, retried; no crash.
- Crash while appending → last line incomplete → skipped and counted on next start; earlier records intact.
- The user edits the file and breaks a line → that line is skipped and counted; the next compaction drops it.
- The user deletes the file while Crontray runs → a new file with a header is created at the next append; history in memory is kept and written in full at the next compaction.
- Clock far in the future on a record → retention by recorded time still works; not removed early.
- Retention lowered from 90 to 7 days → compaction runs immediately and removes older records.
- 10 000 backfilled executions on first start → appended in batches; one flush per batch.
- File larger than 64 MiB [ASSUMPTION] at startup (e.g., compaction never ran) → read to the end, then compacted immediately.

## Traceability
| Requirement | Scenarios |
| --- | --- |
| REQ-PER-001 | CT-PER-01, CT-PER-02 |
| REQ-PER-002 | CT-PER-03 |
| REQ-PER-003 | CT-PER-04, CT-PER-14 |
| REQ-PER-004 | CT-PER-05 |
| REQ-PER-005 | CT-PER-06 |
| REQ-PER-006 | CT-PER-07, CT-PER-18 |
| REQ-PER-007 | CT-PER-08, CT-PER-09 |
| REQ-PER-008 | CT-PER-10 |
| REQ-PER-009 | CT-PER-11, CT-PER-12 |
| REQ-PER-010 | CT-PER-19 |
| REQ-PER-011 | CT-PER-13, CT-PER-17 |
| REQ-PER-012 | CT-PER-16 |
| REQ-PER-013 | CT-PER-15, CT-PER-20 |
