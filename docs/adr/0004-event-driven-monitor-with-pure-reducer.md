# ADR 0004: Event-driven monitor with a pure reducer and separate evidence sources

- Status: Accepted
- Date: 2026-11-30

## Context

Schedulers expose different, often partial, information
(`platform-analysis.md` §4). Execution evidence frequently comes from a
different source than the scheduler (journal, event log). The product must
never fabricate success, must prefer events over polling, and must be
testable without touching real schedulers.

## Decision

- Split adapters into two port types:
  - `SchedulerProvider`: discovery, capabilities, definition changes,
    scheduler-reported runtime state.
  - `EvidenceSource`: execution observations from logs/event channels,
    each carrying an `Evidence` reference (source kind, cursor/record id,
    observed time).
- Both emit normalized `SchedulerEvent`s into the monitor engine.
- The engine feeds a pure reducer
  `reduce(&MonitorState, SchedulerEvent, now) -> (MonitorState, Vec<Effect>)`.
  Effects: record execution, record snapshot (history log), notify, publish state.
- Execution lifecycle is a state machine owned by the domain
  (`Triggered → Running → Completed → {ConfirmedSuccess | Failed | ResultUnknown}`,
  plus `Missed`, `Skipped`, `Terminated`); transitions require evidence of the
  matching kind.
- Each provider declares, per capability, `Event`, `Poll(interval)`, or
  `Unavailable(reason)`; polling exists only where declared.
- On startup and after a bus/channel reconnect, providers emit a full
  snapshot (`Resync`), and evidence sources resume from their persisted
  cursor.

## Consequences

- Monitoring rules are unit-testable with event sequences and `proptest`.
- Adapters stay thin translators.
- Correlating evidence to tasks (e.g., cron command text → entry) is explicit
  and can yield `Ambiguous` attribution.
