# Project Instructions

Crontray is a lightweight, cross-platform Rust system tray application that
**monitors** the operating system's native schedulers — cron, anacron and
systemd timers on Linux; Task Scheduler on Windows — and shows
their tasks and actual execution results in one place. It is not a scheduler: it
never schedules, runs, or modifies tasks. It is read-only by default and runs
without elevated privileges.

Linux is implemented first; Windows follows (see the feature roadmap in
`README.md`). macOS is out of scope: there is no way to develop or test on it.
On Linux the target is every popular desktop environment via
StatusNotifierItem, not one desktop. XFCE is only the initial development and
manual-test environment; support for each further desktop is added and verified
incrementally (backlog `DEF-06`). Do not design for XFCE-specific behavior.

**Status: Feature 1 (application foundation) and Feature 14 (Windows) are
implemented, with the shared parts that Windows needs from Features 2, 5, 6
and 11; their plans say what is missing.** Do not write
code for a feature until its `spec.md`, `plan.md` and `contract.md` exist and
its HIGH-impact assumptions are answered.

This project follows Spec-Driven Development with contract-driven TDD.

## Technologies

- Rust (stable, edition 2024)
- GTK4 (windows on both systems), StatusNotifierItem (Linux tray),
  `Shell_NotifyIconW` (Windows tray)
- Tokio, zbus, tracing
- Plain-text history log file (`~/.crontray/history.log`); no database; all
  Crontray files under `~/.crontray/`, never XDG directories, except the
  desktop autostart entry while start at login is on and the target of a
  settings file that the user made a link
- Native Windows APIs for the Windows adapters

## Commands

```bash
cargo build                                              # debug build
cargo run                                                # run the tray app
cargo fmt --all -- --check                               # formatting gate
cargo clippy --all-targets --all-features -- -D warnings # lint gate (warnings are blocking)
cargo test --all-features                                # all unit, contract and architecture tests
cargo test ct_crn_                                       # every test bound to the CT-CRN-* scenarios
cargo test --test contract_coverage                      # every scenario of a finished task has a bound test
cargo test -- --ignored                                  # real-OS integration tests (never needs root)
cargo deny check                                         # licenses, advisories, bans
```

Linux build prerequisites: `libgtk-4-dev`, `libsystemd-dev`, `pkg-config`
(exact list maintained in Feature 1's plan and the README). Windows build
prerequisites are in the README.

Before a change is considered complete, the four gates in
`docs/spec/project/conventions.md` §20 MUST pass.

## Sources of Truth

Project governance and engineering rules:

- `docs/spec/project/constitution.md`
- `docs/spec/project/architecture.md`
- `docs/spec/project/conventions.md`
- `docs/spec/project/platform-analysis.md`
- `docs/spec/project/threat-model.md`

Architectural decisions: `docs/adr/`

Feature documents: `docs/spec/features/FEATURE <n> - <name>/`, each with
exactly three files:

- `spec.md` — what and why: requirements `REQ-<PREFIX>-<nnn>`, business rules,
  edge cases. Technology-agnostic.
- `plan.md` — how: architecture impact, data model, interfaces,
  sources/permissions, testing strategy, **ordered tasks with checklists**, and
  **Assumptions to review**.
- `contract.md` — acceptance: Given/When/Then scenarios `CT-<PREFIX>-<nn>`
  written to the GWT design principles in `conventions.md` §17, with a coverage
  table.

Use the `spec-writer` skill (`.agents/skills/spec-writer/`) to create or update
feature folders.

Unscheduled work lives in `docs/backlog/` (see its `README.md`).

## Required Context

Load only what the task needs.

Always read:

- `docs/spec/project/constitution.md`

For structure, dependencies, layers, or architectural decisions, also read:

- `docs/spec/project/architecture.md`
- relevant files under `docs/adr/`

Before writing or modifying production code, read:

- `docs/spec/project/conventions.md`

Before touching a scheduler adapter or evidence source, read:

- `docs/spec/project/platform-analysis.md`

Before touching data, commands, logs or permissions, read:

- `docs/spec/project/threat-model.md`

Before implementing or modifying behavior, read the feature's `spec.md`,
`plan.md`, and `contract.md`.

Do not implement behavior without an applicable specification and contract.

## Development Workflow

For feature development:

1. Read the feature's spec, plan, and contract.
2. Pick the next unchecked task in `plan.md` and its contract scenarios.
3. Write a test named after the scenario id (`ct_<prefix>_<nn>_<slug>`).
4. Confirm the test fails for the expected reason (Red).
5. Implement the minimum required behavior (Green).
6. Confirm the test passes.
7. Refactor with all quality gates green.
8. Tick the checklist item in `plan.md` only once verified.
9. Validate the implementation against the spec and contract.

If behavior must differ from the spec or contract, update those documents first
(constitution §2.2).

For bug fixes:

1. Identify the spec and contract governing the behavior.
2. If no scenario covers the defect, add one to `contract.md` first.
3. Reproduce the defect with a failing test bound to that scenario.
4. Fix the implementation.
5. Verify the regression test passes and the gates are green.

## Hard Rules (blocking in review)

- **Truthfulness** (constitution §4): never fabricate executions; a trigger is
  not a success; completion without an exit status/result is *Result unknown*;
  unavailable values carry a reason (`Availability<T>`), never `0`/empty/`false`;
  degraded monitoring is always shown to the user.
- **Read-only, unprivileged** (ADR 0005): never execute scheduled commands;
  never elevate, except for the one action of ADR 0008, whose code is only in
  `src/admin/`; never modify tasks. Helper binaries only from the allow-list,
  absolute path, fixed args, no shell.
- **Sensitive data**: commands/arguments are `SensitiveText` (redacted
  `Debug`/`Display`); env values never stored; commands never written to
  the history log, except a cron job's program name as its task name (REQ-CRN-018); `tracing` messages are fixed literals with allow-listed fields.
- **Dependency direction** (`architecture.md` §5): domain
  (`scheduler/models.rs`, `monitor/reducer.rs`, `monitor/status.rs`) depends on
  nothing platform/IO; UI never reaches adapters or the history log; adapters never
  reach UI/app. `tests/architecture.rs` enforces it.
- **Composition root**: only `src/app/mod.rs` constructs concrete adapters.
  Everything else receives ports (traits) by constructor.
- **Platform isolation**: `cfg(target_os)` at `mod` declarations; platform
  crates in target-specific dependency tables.
- **Threads**: never block the GTK main thread; blocking I/O in
  `spawn_blocking`/dedicated threads; every task cancellable; every external
  call has a timeout.
- **Time**: UTC internally (`UtcTimestamp`), local only in view models; time via
  the `Clock` port.
- **IDs**: `TaskId` deterministic from scheduler identity; `ExecutionId` UUIDv7
  via injected generator.
- **History log**: versioned header, records written only through the
  encoder, atomic compaction; never auto-reset or truncate it.
- **Tests** never require root, a real scheduler, a session bus, a display or
  network; real-OS tests are `#[ignore]`.

## Project Bootstrap

Scaffolding is governed by Feature 1 together with the project documents and
ADRs. Bootstrap establishes architectural capability only; it must not
introduce scheduler-specific behavior.

## Commit Messages

Conventional Commits 1.0.0:
`<type>[optional scope]: <description> [#issue-number]`. If the branch name
begins with `<category>/<number>-...`, append `#<number>` to every subject on
that branch. If no issue is identifiable, omit it. An explicit user instruction
about the message always wins.

## Agent Configuration

- `AGENTS.md` (this file) is the single source of project instructions.
- Skills live only in `.agents/skills/`. Agent-specific folders (for example
  `.claude/skills`) are relative symlinks to it, never copies.
- Use the [worktree skill](.agents/skills/worktree/SKILL.md) to open or remove
  Git worktrees.
- Agent-specific instruction files (for example `CLAUDE.md`) only point to this
  file; do not add project rules to them.
