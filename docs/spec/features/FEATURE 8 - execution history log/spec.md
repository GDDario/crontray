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
4. REQ-PER-004: Command lines, arguments, environment values, standard input text, process output, and log message bodies MUST NOT be written to the history log. A task name derived from the program name (REQ-CRN-018) is allowed. Error information MUST be limited to structured reasons and scheduler-provided result codes/names, at most 512 characters.
13. REQ-PER-013: History file I/O MUST never run on the UI thread. Restoring a history log holding 20 000 executions MUST complete within 1 second, and a history page query (50 executions, any filter) over 20 000 restored executions MUST return within 20 milliseconds, on the reference machine.
14. REQ-PER-014: Every execution state change (triggered, running, concluded) MUST be appended to the history log as one record with the full current state: execution identifier, task identifier or candidates, task name at the time of execution, scheduler kind, execution account, source operating system, trigger time, start, end, exit status, the scheduler's own result, result (with reason), error information, unexpected-termination and inconsistent-evidence flags, whether it was observed live or backfilled, first observation time, run identity, evidence references, and, for a missed run, the time it was expected. A missed run MAY have no evidence reference, because it is inferred from missing evidence. Unavailable values MUST be written with their reason. A value that is not known yet MUST be written as such, distinct from an unavailable value. Duration MUST NOT be written; it is derived from start and end.
15. REQ-PER-015: When the history log is read, the records of one execution identifier MUST combine into exactly one execution whose state is that of its last readable record. The rules for a live success also apply here (Features 2 and 7): a record that claims a success its evidence does not prove is a damaged line.
16. REQ-PER-016: Task snapshots (identifier, name, scheduler kind, scope, owner, schedule expression, definition fingerprint, first seen, removed at), task change records, monitoring gaps, acknowledgements, and evidence source positions MUST be appended to the history log as records, and MUST be read back unchanged. Each gap MUST have an identifier, so that a later record can close it.
17. REQ-PER-017: The history log MUST be UTF-8 text with one record per line: a UTC timestamp, a record type, `key=value` fields, and a checksum of that line. Every value MUST be encoded so that no value can end a line, start a new record, add or override a field, or be taken for a marker such as "unavailable". Except for values shortened under REQ-PER-021, reading a written record MUST return the original values exactly.
18. REQ-PER-018: A new history log MUST start with a format version line, be readable and writable only by the current user, and appear complete or not at all, without replacing an existing file that has content. A file that fails the checks of REQ-FND-016, whose format version is newer than the application supports, or whose first line is not a Crontray history header MUST NOT be modified; history MUST be reported unavailable with the reason while monitoring continues.
19. REQ-PER-019: A line that is unreadable or does not match its checksum MUST be skipped without affecting how any other line is read. Skipped lines MUST be counted with history ("N history lines could not be read"), and each MUST be shown as a gap.
20. REQ-PER-020: A skipped line MUST NOT make a failure look like a success. When a skipped `execution` line still names an execution, and comes after the last readable record of that execution, which says confirmed success, that execution MUST become result unknown. When it still names a task and is later than the task's latest remaining conclusion, the task's latest result MUST be result unknown. The gap of such a line MUST name the task, so that this stays true after compaction and restarts, until the task has a later conclusion. A skipped line of any other type MUST NOT change a result.
21. REQ-PER-021: A line MUST NOT exceed 16 KiB. Longer names and other text values MUST be saved shortened, with a visible mark. Identifiers MUST NOT be shortened, so that tasks with similar names stay apart.
22. REQ-PER-022: Executions MUST be ordered by event time, newest first, with ties ordered by execution identifier. An event time later than the moment its evidence was received, which happens when the clock was set back, counts as that moment. History pages, retention, and the latest conclusion of a task MUST use this order, whatever the order of recording.
23. REQ-PER-023: Compaction MUST remove executions, task change records, and closed gaps older than the configured retention age (default 90 days), then the oldest executions until the configured target remains (default and highest setting 20 000), and MUST write each kept execution as a single record. In-progress executions, the latest conclusion of each current task, open gaps, and the gaps that make a current task's latest result unknown (REQ-PER-020) MUST always be kept, even above the target, and MUST NOT delay the removal of anything else. Compaction MUST run at startup, every 24 hours, immediately after retention settings change, and as soon as the target is exceeded by more than 10 %.
24. REQ-PER-024: Compaction MUST replace the history log atomically: if it is interrupted at any point, the history log contains either all records from before compaction or the complete compacted result, never a mix or a truncated file. The temporary file of an interrupted compaction MUST be removed at the next start.
25. REQ-PER-025: When the history log cannot be written, monitoring MUST continue in memory, history MUST be reported as "not being saved" with the reason, unwritten records MUST be kept (at most 10 000; beyond that the oldest are dropped and the number of dropped records is reported), and saving MUST resume automatically once the file is writable again (checked at most every 60 seconds). An incomplete write, including an incomplete last line found at startup, MUST be repaired before anything else is appended.
26. REQ-PER-026: The evidence of a source and the position it leads to MUST be saved in one step, evidence first. A position MUST NOT pass evidence that was not saved unless a gap covering that evidence is saved before it.
27. REQ-PER-027: At startup each source MUST be read again from shortly before its last saved position, so that evidence damaged by a crash is recovered.
28. REQ-PER-028: Recording the same evidence twice (same evidence source and position, or same run identity) MUST NOT create a second execution, including across restarts.
29. REQ-PER-029: Before each write and at exit, Crontray MUST check that the history log is still the file it last wrote, unchanged in identity, size, and modification time. If it was deleted, emptied, or replaced by another file, Crontray MUST tell the user, start a new history log, and record only new runs and records that were still waiting to be saved. It MUST NOT write saved runs back or read sources again to recover them.
30. REQ-PER-030: At startup the engine MUST restore from the history log the latest conclusion of each task, recent executions, acknowledgements, open gaps, and evidence positions, and MUST close any execution left in progress by a previous run as described by Feature 6 (monitoring interrupted) unless backfill resolves it; the closing MUST be appended as a new record.
31. REQ-PER-031: A file found in place of the history log MUST be kept, with its content unchanged, under another name that the user is told. Crontray MUST NOT delete it, and retention does not apply to it.
32. REQ-PER-032: If the check of REQ-PER-029 finds the same file, not empty, with another size or modification time, the file was edited. Crontray MUST read it again before it writes anything else, so that only damaged lines are skipped (REQ-PER-019, REQ-PER-020), and MUST show the history and the task results that were read. Executions in progress MUST stay in progress. Runs that are no longer in the file MUST NOT be written back; when the last saved position of a source is no longer in the file, a gap MUST be saved for the evidence that may be missing before that position is saved again.

## Withdrawn identifiers
| Identifier | Earlier meaning | Now |
| --- | --- | --- |
| REQ-PER-001 | Stored execution fields, including duration | REQ-PER-014 |
| REQ-PER-002 | Executions updated in place | REQ-PER-015 |
| REQ-PER-003 | Stored snapshots, changes, gaps, and positions | REQ-PER-016 |
| REQ-PER-005 | Duplicate evidence within one run of Crontray | REQ-PER-028 |
| REQ-PER-006 | Bound database parameters | REQ-PER-017 |
| REQ-PER-007 | Schema migrations | REQ-PER-018 |
| REQ-PER-008 | Retention of a database; later, unreadable lines | REQ-PER-023, REQ-PER-019 |
| REQ-PER-009 | Database write failures; later, retention | REQ-PER-025, REQ-PER-023 |
| REQ-PER-010 | Stored acknowledgements; later, atomic compaction | REQ-PER-016, REQ-PER-024 |
| REQ-PER-011 | Database query time; later, write failures | REQ-PER-013, REQ-PER-025 |
| REQ-PER-012 | Restore from a database | REQ-PER-030 |

## Business rules
- **Append-only (owner: history writer task).** A single task owns the file, and only one Crontray runs per user (Feature 1). It only appends, except during compaction and when it starts a new history log. Each batch is one append ending in a newline, followed by one sync to disk; only then does it count as saved.
- **Format (owner: `history::format`).** Defined in the plan, with one example per record type. Values made only of letters, digits, and `-_.:/@+` are written bare; any other value, the empty text, and text that is `-` or starts with `unavailable:`, is written in double quotes with `\"`, `\\`, `\n`, `\r`, `\t` and `\u{…}` escapes for other control characters. Two bare markers exist: `-` means not known yet, and `unavailable:<reason>` means the source cannot provide the value.
- **Record types:** `execution`, `task`, `change`, `gap`, `ack`, `position`.
- **Checksums** detect accidental damage and careless edits of a line. They do not detect a deleted line or an edit that also recomputes the checksum.
- **Damaged lines.** The gap for a skipped line is dated by the line's own timestamp if that is still readable, otherwise by the time the damage was found. The gap starts and ends at that time, so it is closed. Compaction replaces the line with its gap. A line names an execution or a task only if the identifier can still be read in its field and is already known; a line with several tasks names none of them, as for any ambiguous run (REQ-SCH-012). When the time of the line cannot be read, its place in the file decides whether it is later.
- **Time.** UTC with microseconds, RFC 3339.
- **Event time (owner: execution model)** is the end; if unavailable or not known yet, the start; otherwise the trigger or expected time; otherwise the first observation. It starts the execution's line. The time of recording is never used.
- **Retention details.** A run is older than the retention age when its event time is. When the always-kept executions alone exceed the target, the 10 % is counted from their number. Acknowledgements are removed with their execution. Removed tasks keep their snapshot until their last execution is removed. The positions needed by REQ-PER-027 are always kept.
- **New history log after a deletion, emptying, or replacement.** It starts with the current tasks, open gaps, and the last saved position of each source, so that the next start does not read old runs again. Every record that was waiting to be saved follows, because it was never in the old file. Earlier runs leave the history page; the task statuses on screen stay until Crontray exits.
- **Edited file.** A file changed less than 2 seconds ago may be half saved, so Crontray waits until its last change is 2 seconds old, also at exit within the time limit of REQ-FND-018. New records wait meanwhile. If the file keeps changing for 60 seconds, history is reported as not being saved, with that reason. After reading, the current tasks and open gaps missing from the file are saved again, then the gap of REQ-PER-032 for each source that needs one, from the newest position still in the file (or the start of the retained period) to the last saved one, then that position, and then the waiting records. An execution that the file shows in progress, but that is not in progress, ends as at startup (REQ-PER-030).
- **Name snapshot.** Executions keep the task name at the time of execution so history remains readable after a task is removed.
- **Diagnostics are separate.** The diagnostic log (`crontray.log`, Feature 1) never contains history records, and the history log never contains diagnostic messages.

## Edge cases
- Disk full → append fails, "not being saved" shown, retried; no crash.
- Crash while appending → last line incomplete → skipped, counted, and shown as a gap; earlier records intact; the evidence is read again (REQ-PER-027).
- The user edits a line while Crontray is not running → that line is skipped, counted, and shown as a gap.
- A tool only touches the file (new modification time) while Crontray runs → read again; nothing visible changes.
- The user saves an edit with a program that puts a new file in place of the old one, as many editors do → the file was replaced: it is kept under another name and a new history log starts.
- An edit removes or breaks the header but leaves other content → not a Crontray history file; left untouched, history unavailable, monitoring continues (REQ-PER-018).
- An older copy is written over the file in place (`cp backup history.log`), or an editor saves the text it opened earlier → edited; the runs saved since then are gone, and a gap says so.
- Crontray is killed after it renamed a replaced file and before the new history log exists → the next start is a first start, so runs of the last 7 days may be read from their sources again.
- The last line is incomplete and compaction at startup fails → nothing is appended until the file is repaired (REQ-PER-025).
- An existing file with an incomplete header → not a Crontray history file; left untouched. A completely empty file holds nothing to preserve → at startup it is replaced by a new history log.
- Something Crontray did not create has the name of its temporary file → left untouched; the failing compaction is reported, and appending continues.
- A record that is still too long after shortening → not saved; handled as evidence that was not saved (REQ-PER-026).
- An execution's event time is far in the future (wrong clock) → it counts as the newest, and is kept until the retention age after that time has passed.
- Retention lowered from 90 to 7 days → compaction runs immediately and removes older records.
- 10 000 backfilled executions on first start → appended in batches; one sync per batch.
- File larger than 64 MiB at startup (e.g., compaction never ran) → read to the end, then compacted immediately.

## Traceability
| Requirement | Scenarios |
| --- | --- |
| REQ-PER-004 | CT-PER-58 |
| REQ-PER-013 | CT-PER-20, CT-PER-57 |
| REQ-PER-014 | CT-PER-01, CT-PER-02, CT-PER-21, CT-PER-60 |
| REQ-PER-015 | CT-PER-22, CT-PER-23, CT-PER-24 |
| REQ-PER-016 | CT-PER-04, CT-PER-14, CT-PER-21, CT-PER-25 |
| REQ-PER-017 | CT-PER-18, CT-PER-26, CT-PER-27 |
| REQ-PER-018 | CT-PER-28, CT-PER-29, CT-PER-30, CT-PER-31, CT-PER-59, CT-PER-73, CT-PER-75 |
| REQ-PER-019 | CT-PER-32, CT-PER-33, CT-PER-34 |
| REQ-PER-020 | CT-PER-35, CT-PER-36, CT-PER-61, CT-PER-62, CT-PER-69 |
| REQ-PER-021 | CT-PER-37, CT-PER-38 |
| REQ-PER-022 | CT-PER-18, CT-PER-39, CT-PER-40 |
| REQ-PER-023 | CT-PER-11, CT-PER-41, CT-PER-42, CT-PER-43, CT-PER-44, CT-PER-45 |
| REQ-PER-024 | CT-PER-19, CT-PER-46 |
| REQ-PER-025 | CT-PER-13, CT-PER-17, CT-PER-47, CT-PER-48, CT-PER-63 |
| REQ-PER-026 | CT-PER-49, CT-PER-50 |
| REQ-PER-027 | CT-PER-51, CT-PER-64 |
| REQ-PER-028 | CT-PER-06, CT-PER-65 |
| REQ-PER-029 | CT-PER-52, CT-PER-53, CT-PER-66 |
| REQ-PER-030 | CT-PER-55, CT-PER-56 |
| REQ-PER-031 | CT-PER-54 |
| REQ-PER-032 | CT-PER-67, CT-PER-68, CT-PER-70, CT-PER-71, CT-PER-72, CT-PER-74, CT-PER-75 |
