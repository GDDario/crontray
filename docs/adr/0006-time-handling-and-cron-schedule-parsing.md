# ADR 0006: Time handling with jiff and an in-house cron schedule parser

- Status: Accepted
- Date: 2026-11-30

## Context

Timestamps must be UTC internally and local in the UI. cron schedules are
evaluated in the system time zone (or `CRON_TZ` on cronie), with
Vixie-specific semantics (day-of-month/day-of-week OR rule, names, steps,
`@` macros) and DST quirks. Crates that parse "cron expressions" commonly
target Quartz-style 6/7-field syntax or differ in DOM/DOW semantics, and
cannot report *which* construct is unsupported.

## Decision

- Use `jiff` for timestamps, time zones (system tzdb), and DST-correct
  arithmetic. `UtcTimestamp` wraps `jiff::Timestamp`.
- Implement the cron schedule grammar in-house (`scheduler/linux/cron_syntax.rs`):
  a pure parser producing a `CronSchedule` and a `next_after(zoned)` function,
  with Vixie semantics and explicit `Unsupported { construct }` results for
  non-standard extensions.
- DST: next-run results across a DST transition are flagged
  `approximate` when the cron implementation's own DST handling is not
  modelled.
- `anacron` periods and systemd values are not recomputed: anacron is
  day-granular from its spool date; systemd reports the next elapse. When it
  reports one only on its monotonic clock, that value is converted to a
  wall-clock time and flagged `approximate` (Feature 4).

## Consequences

- One small, fuzzed, property-tested parser owned by the project.
- No dependency on chrono/chrono-tz.
