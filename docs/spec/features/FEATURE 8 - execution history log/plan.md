# SECTION 2: PLAN - Execution history log

## Required context
Constitution §7, ADR 0002, `conventions.md` §14, `threat-model.md`. Features 1 (single instance, file checks, exit), 2 and 6 complete (store port and effects exist; the in-memory store is replaced).

## Architecture impact
```text
src/history/mod.rs             # ExecutionStore port impl entry, HistoryHandle (async API over the writer task)
src/history/format.rs          # pure: Record ⇄ line encoding, escaping, header, version check
src/history/writer.rs          # owner task: open, append, sync, pending queue, file check, repair
src/history/index.rs           # in-memory history: fold records by id, queries, dedupe keys
src/history/compaction.rs      # pure policy (what to keep) + atomic rewrite
src/app/use_cases/prune_history.rs
```
One writer task owns the file handle; requests arrive over `mpsc` with `oneshot` replies. The restored history lives in `history::index` in memory (bounded by the retention cap), so queries never read the file.

## Data model changes
No database. History log format version 1, file `~/.crontray/history.log` (`architecture.md` §10):

```text
# crontray history v1
2026-11-30T02:00:01.000000Z execution id=01a22a2e-34fc-7d10-8a55-3f0c9e21b604 task=systemd:system:backup.timer name=backup.timer kind=systemd account=root os=linux triggered=2026-11-30T02:00:00.000000Z start=2026-11-30T02:00:01.000000Z end=- exit=- verdict=- result=in_progress unexpected=false inconsistent=false live=true seen=2026-11-30T02:00:01.020000Z run=systemd:0f3c5a7d9b1e4c268a40d2f6b8e01357 evidence="journal s=6c7c;i=12" sum=8d7fc572
2026-11-30T02:04:10.000000Z execution id=01a22a2e-34fc-7d10-8a55-3f0c9e21b604 task=systemd:system:backup.timer name=backup.timer kind=systemd account=root os=linux triggered=2026-11-30T02:00:00.000000Z start=2026-11-30T02:00:01.000000Z end=2026-11-30T02:04:10.000000Z exit=code:2 verdict=exit-code result=failed reason=non_zero_exit unexpected=false inconsistent=false live=true seen=2026-11-30T02:00:01.020000Z run=systemd:0f3c5a7d9b1e4c268a40d2f6b8e01357 evidence="journal s=6c7c;i=12" evidence="journal s=6c7c;i=19" sum=a324bfa2
2026-11-29T02:00:00.000000Z execution id=01a2250c-68e0-7c55-b1f2-6a0e4d92c817 task=systemd:system:backup.timer name=backup.timer kind=systemd account=root os=linux expected=2026-11-29T02:00:00.000000Z triggered=unavailable:not_provided start=unavailable:not_provided end=unavailable:not_provided exit=unavailable:not_provided verdict=unavailable:not_provided result=missed unexpected=false inconsistent=false live=true seen=2026-11-29T02:05:00.000000Z run=unavailable:not_provided sum=a8df8991
2026-10-01T08:00:00.000000Z task id=systemd:system:backup.timer name=backup.timer kind=systemd scope=system owner=root schedule="*-*-* 02:00:00" fingerprint=sha256:5e1f8c0b7a294d36e1f05b9c8d7a6e4f3021bcde9f8a7b6c5d4e3f2a1b0c9d8e first_seen=2026-10-01T08:00:00.000000Z sum=68d05135
2026-11-30T09:12:00.000000Z ack id=01a22a2e-34fc-7d10-8a55-3f0c9e21b604 sum=ce734767
2026-11-30T10:30:00.000000Z change task=systemd:system:backup.timer change=changed aspects="schedule,command" sum=c0967bae
2026-11-30T10:00:00.000000Z gap id=01a22be5-a500-7a42-9c03-71b2e8d0445f scope=source:journal from=2026-11-30T10:00:00.000000Z to=- cause=source_unavailable sum=87143c23
2026-11-30T10:00:00.000000Z gap id=01a22be5-a500-7a42-9c03-71b2e8d0445f scope=source:journal from=2026-11-30T10:00:00.000000Z to=2026-11-30T10:30:00.000000Z cause=source_unavailable sum=01a654a2
2026-11-30T10:31:00.000000Z position source=journal value="s=6c7c;i=40" sum=4645fd47
```

The example shows one run in progress and then failed, one missed run, one record of each other type, and one gap opened and then closed.

| Record | First timestamp | Fields, in order |
| --- | --- | --- |
| `execution` | event time | `id`, `task`+, `name`, `kind`, `account`, `os`, `expected`?, `triggered`, `start`, `end`, `exit`, `verdict`, `result`, `reason`?, `error`?, `unexpected`, `inconsistent`, `live`, `seen`, `last_seen`?, `run`, `evidence`\*, `omitted`? |
| `task` | `first_seen` | `id`, `name`, `kind`, `scope`, `owner`, `schedule`, `fingerprint`, `first_seen`, `removed`? |
| `change` | when it was observed | `task`, `change` (`added`, `removed`, `changed`), `aspects`? |
| `gap` | `from` | `id`, `scope` (`all`, `integration:<kind>`, `source:<name>`, or `history` for a damaged line), `from`, `to`, `cause`, `task`? |
| `ack` | when the user acknowledged | `id` (the execution) |
| `position` | time of the evidence at that position | `source`, `value` |

- `?` marks a field that is left out when it does not apply, `+` one that may repeat, and `*` one that may repeat or be absent. Only a missed run may have no `evidence`, and only a missed run has `expected`. Several `task` fields mean ambiguous attribution. Any other repeated or missing field makes the line damaged. Unknown keys are ignored (forward-compatible within v1); an unknown record type is a skipped line.
- Markers, always bare: `-` (not known yet) is allowed in `triggered`, `start`, `end`, `exit`, `verdict`, and a gap's `to`. `unavailable:<reason>`, with reason `not_provided`, `not_supported`, `permission_required`, or `hidden`, is allowed in every field whose domain type is `Availability<T>`. Text that is `-` or starts with `unavailable:` is quoted, and an empty text is written `""`.
- `exit` is `code:<n>`, `signal:<n>`, or `scheduler:<n>`. `verdict` is the result name or code the scheduler reported for this run. `result` is `in_progress`, `confirmed_success`, `failed`, `result_unknown`, `missed`, `skipped`, or `stopped`; `reason` is the Feature 2 reason in snake case. `error` is structured error information, at most 512 characters.
- `run` is the Feature 7 or 14 run key, its parts joined by `:`. `evidence` is the source name, a space, and the reference.
- `expected` is when a missed run should have started. `seen` is the first observation time. `last_seen` is the time of the latest evidence, written only when the event time is later than it, because it then decides the order (REQ-PER-022). `task` in a gap names the task of a damaged line. `omitted` is the number of evidence references left out.
- `sum`, always last, is the CRC-32 (IEEE) of the line's bytes before ` sum=`, as 8 lowercase hexadecimal digits.
- Decoding builds the execution with `TaskExecution::restore` (Feature 2), which derives the proof of a success from `exit` and `verdict` alone, by the rules for a live run. A claimed success that they do not prove is a damaged line. The kind and the observation time of each evidence item are not stored, because nothing needs them after the result is decided.
- In a damaged line, the `id` and `task` fields are read one by one. A value counts only if it decodes and equals an identifier already known from a readable line or from discovery.
- The gap of a damaged line has `scope=history`, and `to` equal to `from`. It has a `task` only when the line was an `execution` line that names exactly one known task. While such a gap is later than the task's latest conclusion, it counts as that conclusion, with result unknown (Feature 6).
- What the log leaves out is defined: `error` is absent when the domain value is unavailable (not provided); the text of `scheduler_reported` is `verdict`; the access hint of `permission_required` is never part of an execution (Feature 2).
- Shortening: a text value (`name`, `account`, `owner`, `schedule`, `error`, `verdict`) longer than 1 KiB once encoded is cut at a character boundary and ends with `… (shortened)`; with that mark, it is at most 1 KiB. If the line still exceeds 16 KiB including its newline, evidence references after the first are left out, oldest first. The reader skips a longer line up to its newline without loading it.
- `UnknownReason` gains `DamagedHistoryLine`; the gap causes are those of Feature 6 in snake case, with `NotSaved`, `DamagedLine`, and `Edited` for history itself. Gap identifiers are UUIDv7 from the `IdGenerator` port.
- Each execution record carries the full current state (not a delta), so the last record for an id is self-sufficient. Duration is derived on read, keeping one source of truth (REQ-SCH-005).

## Interfaces
```rust
#[async_trait]
pub trait ExecutionStore: Send + Sync {
    /// Saves the records in order, then the position, in one append and one sync.
    async fn record(&self, batch: Batch) -> Result<Vec<RecordOutcome>, StoreError>;   // Recorded | Duplicate
    async fn restore(&self) -> Result<RestoredState, StoreError>;   // includes skipped_lines: u32 and resume positions
    async fn query_executions(&self, q: &HistoryQuery, page: PageRequest) -> Result<Page<TaskExecution>, StoreError>;
    async fn count_removed_by(&self, policy: &RetentionPolicy, now: UtcTimestamp) -> Result<u64, StoreError>;   // Feature 13 confirmation
    async fn compact(&self, policy: &RetentionPolicy, now: UtcTimestamp) -> Result<CompactionReport, StoreError>;
    async fn close(&self, deadline: Instant) -> Result<(), Unsaved>;   // last attempt at exit (REQ-FND-018)
    fn changes(&self) -> watch::Receiver<Option<RestoredState>>;   // what was read after an edit; the engine applies it (Feature 6)
    fn health(&self) -> StoreHealth;   // Available { skipped_lines, restarted: Option<KeptFile> } | NotSaving { reason, dropped /* records, not batches */ } | Unavailable(reason)
}
pub struct Batch { records: Vec<Record>, position: Option<SourcePosition> }
pub enum StoreError { Unavailable(StoreUnavailable), NewerFormat { found: u32, supported: u32 }, NotHistoryFile, Io }

// history::format (pure)
pub fn encode(record: &Record) -> String;               // no trailing newline
pub fn decode(line: &str) -> Result<Record, LineError>;
```

## Platform sources and permissions
History log at `~/.crontray/history.log` in the owner-only Crontray directory (Feature 1), created `0600` (owner-only ACL on Windows) and checked as described in Feature 1 (REQ-FND-016) before use.

Poll justification (constitution §10): while saving fails, the writer retries every 60 s, because no event reports that a disk or file is writable again.

## Dependencies
None. Encoding is a small hand-written escaper and CRC-32 a dozen lines with a table (no `serde_json`, no database crate), because the format is fixed, tiny, and must stay human-readable.

## Testing strategy
- All store tests use a real file in a temp directory.
- Format: property test (`proptest`) that `decode(encode(r)) == r` for arbitrary records including arbitrary Unicode, control characters, and marker texts in every string field, and that `encode(r)` never contains `\n` or `\r`.
- Fuzz target for `decode` (Feature 15 runs it).
- Version tests: fresh file, newer version, foreign file, damaged lines, incomplete last line.
- Privacy test: record executions/tasks built from fixtures containing secret markers, then scan the raw file bytes for the markers.
- Write, repair, creation, and compaction: fault injection at each step (short write, sync, temp write, rename) through a `FileSystem` test seam.
- The examples in this plan are decoded by a test, checksums included.
- Benchmark (Criterion, not a gate) + contract test for 1 s restore and 20 ms page on 20 000 executions (release profile, `#[ignore]` in debug).

## Security and performance constraints
- **Write.** One batch is one `O_APPEND` write of its records and then its position, followed by one `fdatasync`. Live observations are saved as they arrive; backfill uses batches of 500 observations.
- **File check.** After each own write, complete or not, and before each read, the writer keeps the file's identity (device and inode, or Windows file id), size, and modification time. A file that no longer matches after a read changed during it, and is read again. Before each append and each rename, and at exit, it compares them with what is at the path. A change made between the check and the write cannot be excluded.
- **Deleted, emptied, or replaced file** (no file, size 0, or another identity). A file of size 0 waits for the 2 seconds below, because some editors empty the file before they save, and is then removed. Anything else at the path is renamed to `history-<UTC time>.log` without overwriting. Then clear the in-memory executions and create a new log with the current tasks, open gaps, and only the last saved position of each source. An earlier position would make the next start read the last old batch again. Then append every waiting batch, old or new: none of it was in the old file.
- **Edited file** (same identity, other size or modification time). Hold all writes. If the modification time is less than 2 seconds from now, wait for the rest with one one-shot timer and check again; an older change is read at once, also at exit. After 60 s of changes, report `NotSaving` and keep checking under the 60 s retry. Read the file into a new in-memory index, publish it to the engine, and append, in one batch, what the Business rules of the spec list. The gap for a lost position has the scope of its source and cause `edited`, and is closed.
- **Creation.** Write header and first records to `history.log.tmp`, sync, and move it into place with a no-replace rename (`renameat2` with `RENAME_NOREPLACE`, `MoveFileEx` without replace) [VERIFY: file systems without it use a hard link], then sync the directory.
- **Compaction.** Write the kept history from memory to `history.log.tmp` (exclusive creation, 0600) → `fsync` file → rename over `history.log` → `fsync` directory. At startup, the instance that holds the lock deletes a leftover `history.log.tmp` if it is a regular file owned by the user.
- **Repair.** After a short write or a failed sync, or when the last line found at startup has no newline, the writer appends nothing more. Each retry first compacts, which leaves only complete saved records, and then appends the waiting batches.
- **Queue.** At most 10 000 waiting records. Beyond that the oldest whole batch is dropped, position included, and one `gap` per source with cause `not_saved`, covering all its dropped evidence, goes ahead of the remaining batches. These gaps are kept outside the limit. The reported count is of records: one backfill batch can hold 500.
- **Resume.** Compaction keeps the last two different positions of each source. A source resumes from the last position that differs from its newest one, so the whole last batch is read again even if it was damaged twice, or from its only one. On first start, the position where reading begins is saved before the first batch.
- **Trimming.** With the highest target, memory holds at most 22 000 executions plus those always kept.

## Tasks

### Task 1: Record format
**What to build:** Pure encode/decode with escaping, markers, checksum, shortening, header line, version check, and evidence validation, plus the round-trip property test.
**Files likely affected:** `src/history/format.rs`
**Contract scenarios:** CT-PER-01, CT-PER-02, CT-PER-18, CT-PER-21, CT-PER-23, CT-PER-24, CT-PER-26, CT-PER-27, CT-PER-37, CT-PER-60
**Dependencies:** Feature 2
- [ ] Write failing tests `ct_per_01_…`, `ct_per_02_…`, `ct_per_18_…`, `ct_per_21_…`, `ct_per_23_…`, `ct_per_24_…`, `ct_per_26_…`, `ct_per_27_…`, `ct_per_37_…`, `ct_per_60_…`
- [ ] Implement the minimum and confirm they pass
- [ ] Refactor; run fmt, clippy, test, deny

### Task 2: Writer, header, and unsupported files
**What to build:** Writer task that creates the file whole with header and permissions, saves batches, and refuses newer or foreign files without touching them.
**Files likely affected:** `src/history/writer.rs`, `src/history/mod.rs`
**Contract scenarios:** CT-PER-28, CT-PER-29, CT-PER-30, CT-PER-31, CT-PER-58, CT-PER-59, CT-PER-73
**Dependencies:** Task 1, Feature 1
- [ ] Write failing tests `ct_per_28_…`, `ct_per_29_…`, `ct_per_30_…`, `ct_per_31_…`, `ct_per_58_…`, `ct_per_59_…`, `ct_per_73_…`
- [ ] Implement the minimum and confirm they pass
- [ ] Refactor; run fmt, clippy, test, deny

### Task 3: Reading, folding, dedupe, and damaged lines
**What to build:** Read the file into the in-memory index: combine records by id, order by event time, restore snapshots, changes, gaps, acknowledgements, and positions, keep dedupe keys, and turn skipped lines into gaps.
**Files likely affected:** `src/history/index.rs`, `src/history/mod.rs`
**Contract scenarios:** CT-PER-04, CT-PER-06, CT-PER-14, CT-PER-22, CT-PER-25, CT-PER-32, CT-PER-33, CT-PER-34, CT-PER-35, CT-PER-36, CT-PER-38, CT-PER-39, CT-PER-40, CT-PER-61, CT-PER-62, CT-PER-65
**Dependencies:** Task 2
- [ ] Write failing tests `ct_per_04_…`, `ct_per_06_…`, `ct_per_14_…`, `ct_per_22_…`, `ct_per_25_…`, `ct_per_32_…`, `ct_per_33_…`, `ct_per_34_…`, `ct_per_35_…`, `ct_per_36_…`, `ct_per_38_…`, `ct_per_39_…`, `ct_per_40_…`, `ct_per_61_…`, `ct_per_62_…`, `ct_per_65_…`
- [ ] Implement the minimum and confirm they pass
- [ ] Refactor; run fmt, clippy, test, deny

### Task 4: Compaction and retention
**What to build:** Pure keep-policy (age, target, always-kept records), atomic rewrite with one record per execution, scheduling at startup, daily, on settings change, and above the target, and removal of a leftover temporary file.
**Files likely affected:** `src/history/compaction.rs`, `src/app/use_cases/prune_history.rs`
**Contract scenarios:** CT-PER-11, CT-PER-19, CT-PER-41, CT-PER-42, CT-PER-43, CT-PER-44, CT-PER-45, CT-PER-46, CT-PER-69
**Dependencies:** Task 3
- [ ] Write failing tests `ct_per_11_…`, `ct_per_19_…`, `ct_per_41_…`, `ct_per_42_…`, `ct_per_43_…`, `ct_per_44_…`, `ct_per_45_…`, `ct_per_46_…`, `ct_per_69_…`
- [ ] Implement the minimum and confirm they pass
- [ ] Refactor; run fmt, clippy, test, deny

### Task 5: Engine integration, restore, failures, performance
**What to build:** Replace the in-memory store; restore, resume sources, and close interrupted runs; repair, waiting queue, gaps for dropped evidence, and the 60 s retry; restore and query performance. Run CT-FND-26 and CT-FND-27 against the real store.
**Files likely affected:** `src/app/mod.rs`, `src/monitor/engine.rs`, `src/history/writer.rs`, `tests/contract/per_contract.rs`
**Contract scenarios:** CT-PER-13, CT-PER-17, CT-PER-20, CT-PER-47, CT-PER-48, CT-PER-49, CT-PER-50, CT-PER-51, CT-PER-55, CT-PER-56, CT-PER-57, CT-PER-63, CT-PER-64
**Dependencies:** Task 4
- [ ] Write failing tests `ct_per_13_…`, `ct_per_17_…`, `ct_per_20_…`, `ct_per_47_…`, `ct_per_48_…`, `ct_per_49_…`, `ct_per_50_…`, `ct_per_51_…`, `ct_per_55_…`, `ct_per_56_…`, `ct_per_57_…`, `ct_per_63_…`, `ct_per_64_…`
- [ ] Implement the minimum and confirm they pass
- [ ] Refactor; run fmt, clippy, test, deny

### Task 6: Changed history log
**What to build:** Detect a deleted, emptied, replaced, or edited file before each write and at exit. Start a new log after a deletion, emptying, or replacement, keeping the file found there, and read an edited file again, in the store and in the engine.
**Files likely affected:** `src/history/writer.rs`, `src/monitor/engine.rs`, `tests/contract/per_contract.rs`
**Contract scenarios:** CT-PER-52, CT-PER-53, CT-PER-54, CT-PER-66, CT-PER-67, CT-PER-68, CT-PER-70, CT-PER-71, CT-PER-72, CT-PER-74, CT-PER-75
**Dependencies:** Task 5
- [ ] Write failing tests `ct_per_52_…`, `ct_per_53_…`, `ct_per_54_…`, `ct_per_66_…`, `ct_per_67_…`, `ct_per_68_…`, `ct_per_70_…`, `ct_per_71_…`, `ct_per_72_…`, `ct_per_74_…`, `ct_per_75_…`
- [ ] Implement the minimum and confirm they pass
- [ ] Refactor; run fmt, clippy, test, deny

## Review checkpoint
Assumptions 1–6 were answered on 2026-12-07, 7–11 on 2026-12-24, and 12–15 on 2026-12-25. Assumption 16 (LOW) is open.

## Assumptions to review
1. Assumption: History is a plain-text `.log` file in a Crontray-specific `key=value` line format (not JSON Lines), read back at startup so history and acknowledgements survive restarts — Impact: HIGH
   Assumption answer: Confirmed (2026-12-07).
2. Assumption: All retained history is held in memory; default cap 20 000 executions (was 200 000 with SQLite) to stay inside the 40 MiB idle memory budget — Impact: HIGH
   Assumption answer: Confirmed (2026-12-07).
3. Assumption: Default retention age is 90 days — Impact: MEDIUM
   Assumption answer: Confirmed (2026-12-07).
4. Assumption: Error information is limited to structured reasons and scheduler result names/codes, at most 512 characters — Impact: MEDIUM
   Assumption answer: Confirmed (2026-12-07).
5. Assumption: Up to 10 000 unwritten records are kept while the file is unwritable; availability is re-checked at most every 60 seconds — Impact: LOW
   Assumption answer: Confirmed (2026-12-07).
6. Assumption: A history log over 64 MiB at startup is compacted immediately after reading — Impact: LOW
   Assumption answer: Confirmed (2026-12-07).
7. Assumption: The oldest executions are trimmed as soon as the target is exceeded by about 10 %, as well as at startup, daily, and after a settings change; the highest setting is 20 000 executions; the latest conclusion of each current task is always kept, even above the target — Impact: HIGH
   Assumption answer: Confirmed (2026-12-24). Refines assumption 2, which stays valid.
8. Assumption: Each line has its own short checksum; a damaged line is skipped, counted, and shown as a gap, without a chain between lines and without distrust of other tasks or lines, and it never turns a failure into a success — Impact: HIGH
   Assumption answer: Confirmed (2026-12-24).
9. Assumption: When the history log is deleted or replaced while Crontray runs, Crontray starts a new empty one, tells the user, and records only new runs; old runs are not written back and sources are not read again to refill it — Impact: HIGH
   Assumption answer: Confirmed (2026-12-24).
10. Assumption: A source position never passes evidence that was not saved without a visible gap; each batch is saved in one append with one sync, evidence first; anything unsaved at exit is reported with a nonzero exit status (Feature 1) — Impact: HIGH
   Assumption answer: Confirmed (2026-12-24).
11. Assumption: A line holds at most about 16 KiB; longer names and values are saved visibly shortened, and the task identifier keeps tasks apart — Impact: MEDIUM
   Assumption answer: Confirmed (2026-12-24).
12. Assumption: When a damaged line still names a task and is later than that task's latest remaining conclusion, the task's latest result is shown as result unknown. Otherwise an older success would hide a failure that was on the damaged line — Impact: MEDIUM
   Assumption answer: Confirmed (2026-12-25).
13. Assumption: When the history log was replaced while Crontray runs, the file found there is renamed to `history-<UTC time>.log`, the user is told, and Crontray never deletes it, because it may be a backup the user put back — Impact: MEDIUM
   Assumption answer: Confirmed (2026-12-25).
14. Assumption: When the history log was edited in place while Crontray runs, it is read again and only damaged lines are skipped, as if it had been edited while Crontray was closed; a new history log starts only after a deletion or replacement — Impact: MEDIUM
   Assumption answer: Confirmed (2026-12-25).
15. Assumption: A history log that was emptied counts as deleted, so a new one starts and the user is told; a file with content but no valid header stays untouched — Impact: MEDIUM
   Assumption answer: Confirmed (2026-12-25).
16. Assumption: An edited file is read once its last change is 2 seconds old; one that keeps changing for 60 seconds is reported as not being saved — Impact: LOW
   Assumption answer: Pending
