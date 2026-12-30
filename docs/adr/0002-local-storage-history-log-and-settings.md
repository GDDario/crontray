# ADR 0002: Local storage — plain-text history log, TOML settings, no database

- Status: Accepted
- Date: 2026-11-30 (revised: SQLite replaced by a `.log` file; revised 2026-12-24: one writer per user, line checksums, safe positions)

## Context

Crontray needs execution history that survives restarts, but it is a small
monitoring tool: the history is append-mostly, bounded by retention, and only
ever queried for recent records. A database adds a native dependency, schema
migrations, and a binary file the user cannot inspect. The project decision is
that history is stored in a `.log` file instead. Settings must remain available
even if the history cannot be read (so the user can, for example, change the
retention policy or see why monitoring is degraded).

## Decision

- **No database.** No SQLite or other storage engine is used.
- All files live in one directory per OS user, `~/.crontray/`
  (`%USERPROFILE%\.crontray\` on Windows); XDG base directories and
  `%APPDATA%` are not used (`architecture.md` §10). One place to find, back
  up, or delete everything. The exceptions are the desktop's XDG autostart
  entry on Linux, which exists only while start at login is on (Feature 13), and
  a settings file that the user made a link, saved where the link leads (Feature 1).
- One Crontray runs per OS user, across graphical sessions. It holds a lock on
  `~/.crontray/crontray.lock` for its whole life, so the history log has one
  writer and needs no hand-over. Crontray does not run without that lock (Feature 1).
- Execution history is a plain-text, append-only file `~/.crontray/history.log`. Format: UTF-8, one record per
  line (`<UTC timestamp> <record type> key=value … sum=<CRC-32>`), starting with the header
  `# crontray history v1`. The format is specified in Feature 8.
- One writer task owns the file; callers use async methods on the
  `ExecutionStore` port. Each batch is one append and one sync: evidence first,
  then the source position it leads to. A position never passes evidence that
  was not saved, unless a gap says so.
- Each line has its own checksum. A damaged line is skipped, counted, and shown
  as a gap; other lines are not affected.
- Before writing, the file's identity, size, and modification time are checked.
  If something else deleted, emptied, or replaced it, a new history log is started,
  earlier runs are not written back, and a file found in its place is kept as
  `history-<UTC time>.log`. If it was edited in place, it is read again,
  and runs that an edit may have removed leave a gap.
- At startup the whole file is read into an in-memory index bounded by the
  retention cap; queries are served from memory, never from the file.
- Retention is enforced by **compaction**: the kept records are written to
  `history.log.tmp`, fsynced, and renamed over `history.log` (atomic replace).
  It runs at startup, daily, after a settings change, and when the target is
  exceeded by 10 %.
- The format version is in the header line. A file with a newer version, or
  that is not a Crontray history file, is never modified: monitoring continues
  in memory and the user is told history is unavailable (Feature 8).
  Unreadable lines are skipped and their number is reported; the file is never
  reset.
- Crontray's own diagnostic log (`~/.crontray/logs/crontray.log`, rotated,
  Feature 1) is a separate file and never holds history.
- Settings live in `~/.crontray/settings.toml` (serde + `toml`), written atomically
  (write temp file, fsync, rename). Unknown keys are preserved on save.
- `~/.crontray/` and `~/.crontray/logs/` are created `0700` (owner-only ACL on
  Windows); files `0600`. Permissions are checked at startup and repaired
  when owned by the user; otherwise a warning is shown and the file is not used;
  without a usable directory or lock file Crontray does not start (Feature 1).
- Timestamps are written as RFC 3339 UTC with microseconds.

## Consequences

- No native storage dependency; smaller binary and simpler build.
- The user can read, `grep`, `tail`, and back up history with ordinary tools.
- No query engine: all retained history must fit in memory, so the default
  and highest execution target is 20 000 (Feature 8, Feature 13). The latest
  result of each current task is kept even above it. Larger histories would
  need a new ADR.
- A crash can damage at most the last batch. It is read again from its source
  at the next start; duplicates are ignored.
- Checksums detect accidental damage, not deleted lines or deliberate forgery.
- Format changes require a new header version and a reader for the old one
  (constitution §7).
- Settings survive a damaged history log.
