# SECTION 2: PLAN - SQLite persistence

## Required context
Constitution §7, ADR 0002, `conventions.md` §14, `threat-model.md`. Features 2 and 6 complete (store port and effects exist; in-memory store is replaced).

## Architecture impact
```text
src/database/mod.rs            # ExecutionStore port impl entry, StoreHandle (async API over owner task)
src/database/sqlite.rs         # connection setup, statements, row mapping
src/database/migrations/0001_initial.sql
src/database/migrations.rs     # ordered list, apply, version checks, integrity check
src/database/retention.rs      # pure policy → delete statements
src/app/use_cases/prune_history.rs
```
The store runs in a dedicated thread owning the `rusqlite::Connection`; requests via `mpsc` with `oneshot` replies.

## Data model changes
Schema version 1:

```sql
CREATE TABLE tasks (
  id TEXT PRIMARY KEY, kind TEXT NOT NULL CHECK (kind IN ('cron','anacron','systemd_timer','windows_task')),
  scope TEXT NOT NULL, owner TEXT, owner_reason TEXT, name TEXT NOT NULL, schedule TEXT NOT NULL,
  fingerprint BLOB NOT NULL CHECK (length(fingerprint) = 32),
  first_seen INTEGER NOT NULL, last_seen INTEGER NOT NULL, removed_at INTEGER
);
CREATE TABLE executions (
  id TEXT PRIMARY KEY, task_id TEXT REFERENCES tasks(id), ambiguous_candidates TEXT,   -- JSON array when ambiguous
  task_name TEXT NOT NULL, kind TEXT NOT NULL, account TEXT, account_reason TEXT, source_os TEXT NOT NULL,
  triggered_at INTEGER, triggered_reason TEXT, started_at INTEGER, started_reason TEXT,
  finished_at INTEGER, finished_reason TEXT,
  exit_kind TEXT CHECK (exit_kind IN ('code','signal','scheduler_code')), exit_value INTEGER, exit_reason TEXT,
  result TEXT NOT NULL CHECK (result IN ('in_progress','confirmed_success','failed','result_unknown','missed','skipped','stopped')),
  result_reason TEXT, error_info TEXT CHECK (length(error_info) <= 512),
  unexpected_termination INTEGER NOT NULL DEFAULT 0 CHECK (unexpected_termination IN (0,1)),
  inconsistent INTEGER NOT NULL DEFAULT 0, live INTEGER NOT NULL CHECK (live IN (0,1)),
  run_key TEXT, acknowledged_at INTEGER,
  sort_time INTEGER NOT NULL,                                      -- coalesce(finished, started, triggered)
  CHECK (result <> 'confirmed_success' OR exit_kind IS NOT NULL OR result_reason = 'scheduler_success')
);
CREATE UNIQUE INDEX executions_run_key ON executions(kind, run_key) WHERE run_key IS NOT NULL;
CREATE TABLE execution_evidence (execution_id TEXT NOT NULL REFERENCES executions(id) ON DELETE CASCADE,
  source TEXT NOT NULL, reference TEXT NOT NULL, kind TEXT NOT NULL, observed_at INTEGER NOT NULL,
  PRIMARY KEY (source, reference, kind));
CREATE TABLE task_changes (id INTEGER PRIMARY KEY, task_id TEXT NOT NULL, at INTEGER NOT NULL, change TEXT NOT NULL, aspects TEXT);
CREATE TABLE monitoring_gaps (id INTEGER PRIMARY KEY, scope TEXT NOT NULL, from_at INTEGER NOT NULL, to_at INTEGER, cause TEXT NOT NULL);
CREATE TABLE evidence_positions (source TEXT PRIMARY KEY, position TEXT NOT NULL, at INTEGER NOT NULL);
CREATE INDEX executions_task_time ON executions(task_id, sort_time DESC);
CREATE INDEX executions_time ON executions(sort_time DESC);
CREATE INDEX executions_result_time ON executions(result, sort_time DESC);
```
Duration is derived on read (never stored), keeping one source of truth (REQ-SCH-005).

## Interfaces
```rust
#[async_trait]
pub trait ExecutionStore: Send + Sync {
    async fn upsert_execution(&self, e: &TaskExecution) -> Result<UpsertOutcome, StoreError>;   // Inserted | Updated | Duplicate
    async fn record_task_snapshot(&self, t: &TaskSnapshot) -> Result<(), StoreError>;
    async fn record_change(&self, c: &TaskChange) -> Result<(), StoreError>;
    async fn record_gap(&self, g: &MonitoringGap) -> Result<(), StoreError>;
    async fn acknowledge(&self, id: ExecutionId, at: UtcTimestamp) -> Result<(), StoreError>;
    async fn save_position(&self, source: &str, pos: &str, at: UtcTimestamp) -> Result<(), StoreError>;
    async fn restore(&self) -> Result<RestoredState, StoreError>;
    async fn query_executions(&self, q: &HistoryQuery, page: PageRequest) -> Result<Page<TaskExecution>, StoreError>;
    async fn prune(&self, policy: &RetentionPolicy, now: UtcTimestamp) -> Result<PruneReport, StoreError>;
    fn health(&self) -> StoreHealth;   // Available | NotSaving(reason) | Unavailable(reason)
}
pub enum StoreError { Unavailable(StoreUnavailable), NewerSchema { found: u32, supported: u32 }, Integrity, Io, Busy }
```

## Platform sources and permissions
Database file in the owner-only data directory (Feature 1).

## Dependencies
| Crate | Why |
| --- | --- |
| `rusqlite` (`bundled`) | SQLite mandated; bundled avoids system version drift (ADR 0002) |
| `serde_json` | Ambiguous candidate list column |

## Testing strategy
- All store tests use real SQLite in a temp file (and `:memory:` where speed matters).
- Migration tests: fresh, newer-version refusal, corrupted file (fixture), failure rollback.
- Privacy test: record executions/tasks built from fixtures containing secret markers, then scan every text column of every table and the raw file bytes for the markers.
- SQL guard: a test fails if `format!` / string concatenation appears in `database/` statements (scan with `syn`).
- Benchmark (Criterion, not a gate) + contract test for 100 ms on 200 000 rows (release profile, `#[ignore]` in debug).

## Security and performance constraints
- `secure_delete=ON` so pruned rows are overwritten.
- WAL with `synchronous=NORMAL`.
- Batches of 500 inserts per transaction during backfill.

## Tasks

### Task 1: Connection and migrations
**What to build:** Connection setup, migration runner, version/integrity checks, initial schema.
**Files likely affected:** `src/database/sqlite.rs`, `src/database/migrations.rs`, `src/database/migrations/0001_initial.sql`
**Contract scenarios:** CT-PER-08, CT-PER-09, CT-PER-10
**Dependencies:** Feature 1
- [ ] Write failing tests
- [ ] Implement
- [ ] Refactor

### Task 2: Execution upsert, evidence, idempotence
**What to build:** Row mapping with availability reasons, in-place updates, duplicate detection, bound parameters guard.
**Files likely affected:** `src/database/sqlite.rs`, `src/database/mod.rs`
**Contract scenarios:** CT-PER-01, CT-PER-02, CT-PER-03, CT-PER-06, CT-PER-07
**Dependencies:** Task 1
- [ ] Write failing tests
- [ ] Implement
- [ ] Refactor

### Task 3: Snapshots, changes, gaps, positions, acknowledgements, privacy
**What to build:** Remaining writes; privacy scan test.
**Files likely affected:** `src/database/sqlite.rs`
**Contract scenarios:** CT-PER-04, CT-PER-05, CT-PER-14
**Dependencies:** Task 2
- [ ] Write failing tests
- [ ] Implement
- [ ] Refactor

### Task 4: Retention
**What to build:** Pure policy, prune statements, protection of in-progress and latest-per-task, scheduling at startup and daily.
**Files likely affected:** `src/database/retention.rs`, `src/app/use_cases/prune_history.rs`
**Contract scenarios:** CT-PER-11, CT-PER-12
**Dependencies:** Task 3
- [ ] Write failing tests
- [ ] Implement
- [ ] Refactor

### Task 5: Engine integration, restore, failure behavior, performance
**What to build:** Replace in-memory store; restore at startup; NotSaving/Unavailable handling and 60 s recovery check; query performance.
**Files likely affected:** `src/app/mod.rs`, `src/monitor/engine.rs`, `src/database/mod.rs`, `tests/contract/per_contract.rs`
**Contract scenarios:** CT-PER-13, CT-PER-15, CT-PER-16, CT-PER-17
**Dependencies:** Task 4
- [ ] Write failing contract tests
- [ ] Implement
- [ ] Refactor; gates green

## Review checkpoint
Confirm the retention defaults (90 days / 200 000 executions) and the 512-character limit on error information.

## Assumptions to review
1. Assumption: Default retention is 90 days and at most 200 000 executions — Impact: MEDIUM
   Assumption answer: Pending
2. Assumption: Error information is limited to structured reasons and scheduler result names/codes, at most 512 characters — Impact: MEDIUM
   Assumption answer: Pending
3. Assumption: When the database is unusable, availability is re-checked at most every 60 seconds — Impact: LOW
   Assumption answer: Pending
