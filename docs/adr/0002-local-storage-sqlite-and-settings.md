# ADR 0002: Local storage — SQLite for history, TOML for settings

- Status: Accepted
- Date: 2026-11-30

## Context

The brief mandates SQLite for persistent execution history. Settings must
remain available even if the database cannot be opened (so the user can, for
example, change the retention policy or see why monitoring is degraded).
Constitution §7 requires versioned migrations and no silent resets.

## Decision

- Use `rusqlite` with the `bundled` feature (no system SQLite version drift).
- One database file per OS user at the locations in `architecture.md` §10.
- Connection setup: `journal_mode=WAL`, `foreign_keys=ON`,
  `busy_timeout=5000`, `secure_delete=ON`.
- Schema version in `PRAGMA user_version`; each migration plus version bump
  runs in one transaction. Migrations are embedded SQL files under
  `src/database/migrations/NNNN_<name>.sql`.
- A database whose `user_version` is newer than the binary knows, or which
  fails integrity checks, is never modified: monitoring continues in memory
  and the user is told history is unavailable (Feature 8).
- All database access runs off the UI thread through one owner task;
  callers use async methods on the `ExecutionStore` port.
- Settings live in `settings.toml` (serde + `toml`), written atomically
  (write temp file, fsync, rename). Unknown keys are preserved on save.
- Data, config, and log directories are created `0700` (owner-only ACL on
  Windows); files `0600`. Permissions are checked at startup and repaired
  when owned by the user; otherwise a warning is shown.
- Timestamps stored as INTEGER Unix microseconds UTC; enums as constrained
  TEXT; identifiers as TEXT.

## Consequences

- No external SQLite dependency on any OS; slightly larger binary.
- Settings survive database corruption.
- Two storage formats to maintain; acceptable because settings are tiny and
  human-editable.
