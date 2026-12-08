# SECTION 2: PLAN - Execution history log

## Required context
Constitution §7, ADR 0002, `conventions.md` §14, `threat-model.md`. Features 2 and 6 complete (store port and effects exist; the in-memory store is replaced).

## Architecture impact
```text
src/history/mod.rs             # ExecutionStore port impl entry, HistoryHandle (async API over the writer task)
src/history/format.rs          # pure: Record ⇄ line encoding, escaping, header, version check
src/history/writer.rs          # owner task: open, append, flush, pending queue, recovery check
src/history/index.rs           # in-memory history: fold records by id, queries, dedupe keys
src/history/compaction.rs      # pure policy (what to keep) + atomic rewrite
src/app/use_cases/prune_history.rs
```
One writer task owns the file handle; requests arrive over `mpsc` with `oneshot` replies. The restored history lives in `history::index` in memory (bounded by the retention cap), so queries never read the file.

## Data model changes
No database. History log format version 1, file `~/.crontray/history.log` (`architecture.md` §10):

```text
# crontray history v1
2026-11-30T02:00:01.000000Z execution id=0193a1b2-… task=cron:system:9f3c… name=backup kind=cron account=root os=linux triggered=unavailable:not_provided start=2026-11-30T02:00:01.000000Z end=- exit=- result=in_progress live=true evidence=journal:"s=abc;i=12"
2026-11-30T02:04:10.000000Z execution id=0193a1b2-… task=cron:system:9f3c… name=backup kind=cron account=root os=linux triggered=unavailable:not_provided start=2026-11-30T02:00:01.000000Z end=2026-11-30T02:04:10.000000Z exit=code:2 result=failed reason=exit_code error="exit-code" live=true evidence=journal:"s=abc;i=12",journal:"s=abc;i=19"
2026-11-30T02:04:10.000000Z task id=cron:system:9f3c… name=backup kind=cron scope=system owner=root schedule="0 2 * * *" fingerprint=sha256:5e1f… first_seen=2026-10-01T08:00:00.000000Z
2026-11-30T09:12:00.000000Z ack id=0193a1b2-…
2026-11-30T10:30:00.000000Z gap scope=journal from=2026-11-30T10:00:00.000000Z to=2026-11-30T10:30:00.000000Z cause=source_unavailable
2026-11-30T10:30:00.000000Z change task=systemd:user:backup.timer change=changed aspects=schedule
2026-11-30T10:31:00.000000Z position source=journal value="s=abc;i=40"
```

Rules:
- The leading timestamp is the time the record was written; record fields carry the domain times.
- `-` means "not yet known" for fields of an in-progress execution (`end`, `exit`); `unavailable:<reason>` means the source cannot provide it.
- Unknown keys are ignored on read (forward-compatible within v1); an unknown record type is a skipped line.
- Each execution record carries the full current state (not a delta), so the last record for an id is self-sufficient.
- Maximum line length 4 KiB; task names longer than 256 characters are truncated with "…" before writing.
- Duration is derived on read (never written), keeping one source of truth (REQ-SCH-005).

## Interfaces
```rust
#[async_trait]
pub trait ExecutionStore: Send + Sync {
    async fn record_execution(&self, e: &TaskExecution) -> Result<RecordOutcome, StoreError>;   // Recorded | Duplicate
    async fn record_task_snapshot(&self, t: &TaskSnapshot) -> Result<(), StoreError>;
    async fn record_change(&self, c: &TaskChange) -> Result<(), StoreError>;
    async fn record_gap(&self, g: &MonitoringGap) -> Result<(), StoreError>;
    async fn acknowledge(&self, id: ExecutionId, at: UtcTimestamp) -> Result<(), StoreError>;
    async fn save_position(&self, source: &str, pos: &str, at: UtcTimestamp) -> Result<(), StoreError>;
    async fn restore(&self) -> Result<RestoredState, StoreError>;   // includes skipped_lines: u32
    async fn query_executions(&self, q: &HistoryQuery, page: PageRequest) -> Result<Page<TaskExecution>, StoreError>;
    async fn compact(&self, policy: &RetentionPolicy, now: UtcTimestamp) -> Result<CompactionReport, StoreError>;
    fn health(&self) -> StoreHealth;   // Available { skipped_lines } | NotSaving { reason, dropped } | Unavailable(reason)
}
pub enum StoreError { Unavailable(StoreUnavailable), NewerFormat { found: u32, supported: u32 }, NotHistoryFile, Io }

// history::format (pure)
pub fn encode(record: &Record) -> String;               // no trailing newline
pub fn decode(line: &str) -> Result<Record, LineError>;
```

## Platform sources and permissions
History log at `~/.crontray/history.log` in the owner-only Crontray directory (Feature 1), created `0600` (owner-only ACL on Windows).

## Dependencies
None. Encoding is a small hand-written escaper (no `serde_json`, no database crate), because the format is fixed, tiny, and must stay human-readable.

## Testing strategy
- All store tests use a real file in a temp directory.
- Format: property test (`proptest`) that `decode(encode(r)) == r` for arbitrary records including arbitrary Unicode and control characters in every string field, and that `encode(r)` never contains `\n` or `\r`.
- Fuzz target for `decode` (Feature 15 runs it).
- Version tests: fresh file, newer version, foreign file, damaged lines, incomplete last line.
- Privacy test: record executions/tasks built from fixtures containing secret markers, then scan the raw file bytes for the markers.
- Compaction atomicity: fault injection at each step (temp write, fsync, rename) through a `FileSystem` test seam.
- Benchmark (Criterion, not a gate) + contract test for 1 s restore and 20 ms page on 20 000 executions (release profile, `#[ignore]` in debug).

## Security and performance constraints
- Append: one `write` per record ending in `\n`, `O_APPEND`; flush after each live record and after each backfill batch.
- Compaction: write `history.log.tmp` (0600) → `fsync` file → rename over `history.log` → `fsync` directory. A leftover `history.log.tmp` at startup is deleted.
- Compaction streams the file; peak extra memory is bounded by the retention cap.
- Backfill: appended in batches of 500 with one flush per batch.

## Tasks

### Task 1: Record format
**What to build:** Pure encode/decode with escaping, header line, version check, unavailable/unknown markers, line-length limit.
**Files likely affected:** `src/history/format.rs`
**Contract scenarios:** CT-PER-01, CT-PER-02, CT-PER-07, CT-PER-18
**Dependencies:** Feature 2
- [ ] Write failing tests `ct_per_01_…`, `ct_per_02_…`, `ct_per_07_…`, `ct_per_18_…` and the round-trip property test
- [ ] Implement the minimum and confirm they pass
- [ ] Refactor; run fmt, clippy, test, deny

### Task 2: Writer, header, and unsupported files
**What to build:** Writer task that creates the file with header and permissions, appends records, and refuses newer or foreign files without touching them.
**Files likely affected:** `src/history/writer.rs`, `src/history/mod.rs`
**Contract scenarios:** CT-PER-08, CT-PER-09, CT-PER-05
**Dependencies:** Task 1
- [ ] Write failing tests `ct_per_08_…`, `ct_per_09_…`, `ct_per_05_…`
- [ ] Implement the minimum and confirm they pass
- [ ] Refactor; run fmt, clippy, test, deny

### Task 3: Reading, folding, dedupe, and damaged lines
**What to build:** Read the file into the in-memory index, combining records by id, restoring snapshots/changes/gaps/acks/positions, evidence dedupe keys, skipped-line count.
**Files likely affected:** `src/history/index.rs`, `src/history/mod.rs`
**Contract scenarios:** CT-PER-03, CT-PER-04, CT-PER-14, CT-PER-06, CT-PER-10
**Dependencies:** Task 2
- [ ] Write failing tests `ct_per_03_…`, `ct_per_04_…`, `ct_per_14_…`, `ct_per_06_…`, `ct_per_10_…`
- [ ] Implement the minimum and confirm they pass
- [ ] Refactor; run fmt, clippy, test, deny

### Task 4: Compaction and retention
**What to build:** Pure keep-policy (age, cap, protections), streaming atomic rewrite with one record per execution, fault-injection seam, scheduling at startup, daily, and on settings change.
**Files likely affected:** `src/history/compaction.rs`, `src/app/use_cases/prune_history.rs`
**Contract scenarios:** CT-PER-11, CT-PER-12, CT-PER-19
**Dependencies:** Task 3
- [ ] Write failing tests `ct_per_11_…`, `ct_per_12_…`, `ct_per_19_…`
- [ ] Implement the minimum and confirm they pass
- [ ] Refactor; run fmt, clippy, test, deny

### Task 5: Engine integration, restore, failure behavior, performance
**What to build:** Replace the in-memory store; restore at startup and close interrupted runs; NotSaving handling with bounded pending queue and 60 s recovery check; query and restore performance.
**Files likely affected:** `src/app/mod.rs`, `src/monitor/engine.rs`, `src/history/mod.rs`, `tests/contract/per_contract.rs`
**Contract scenarios:** CT-PER-13, CT-PER-17, CT-PER-16, CT-PER-15, CT-PER-20
**Dependencies:** Task 4
- [ ] Write failing contract tests `ct_per_13_…`, `ct_per_17_…`, `ct_per_16_…`, `ct_per_15_…`, `ct_per_20_…`
- [ ] Implement the minimum and confirm they pass
- [ ] Refactor; run fmt, clippy, test, deny

## Review checkpoint
Confirm the retention defaults (90 days / 20 000 executions), the 512-character limit on error information, and the line format example above before Task 1.

## Assumptions to review
1. Assumption: History is a plain-text `.log` file in a Crontray-specific `key=value` line format (not JSON Lines), read back at startup so history and acknowledgements survive restarts — Impact: HIGH
   Assumption answer: Pending
2. Assumption: All retained history is held in memory; default cap 20 000 executions (was 200 000 with SQLite) to stay inside the 40 MiB idle memory budget — Impact: HIGH
   Assumption answer: Pending
3. Assumption: Default retention age is 90 days — Impact: MEDIUM
   Assumption answer: Pending
4. Assumption: Error information is limited to structured reasons and scheduler result names/codes, at most 512 characters — Impact: MEDIUM
   Assumption answer: Pending
5. Assumption: Up to 10 000 unwritten records are kept while the file is unwritable; availability is re-checked at most every 60 seconds — Impact: LOW
   Assumption answer: Pending
6. Assumption: A history log over 64 MiB at startup is compacted immediately after reading — Impact: LOW
   Assumption answer: Pending
