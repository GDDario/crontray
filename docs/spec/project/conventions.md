# Engineering Conventions

## 1. Purpose

This document defines coding, naming, organization, documentation, and
workflow conventions for Crontray.

These conventions apply to all production code, tests, and documentation
unless a feature plan explicitly records an exception.

The project follows:

* the Rust API Guidelines and idiomatic Rust (`rustfmt` defaults, `clippy`);
* the architecture in `architecture.md`;
* the Spec → Plan → Contract workflow in `constitution.md`.

---

## 2. Language

All source code, identifiers, tests, commit messages, and technical
documentation MUST be in English. Domain terms (task, execution, trigger,
evidence, provider) MUST be used consistently between specs, contracts, and
code.

---

## 3. Toolchain

* Rust stable, edition 2024. MSRV is recorded in `Cargo.toml`
  (`rust-version`) and changes only with a commit that says so.
* `rustfmt` with default settings; no `rustfmt.toml` overrides without an ADR.
* `clippy` with `-D warnings`. Crate-level lints in `lib.rs`:
  `#![deny(unsafe_code)]` everywhere except modules that wrap FFI, which use
  `#[allow(unsafe_code)]` locally (`forbid` would reject that) and document each `unsafe` block with a
  `// SAFETY:` comment.

---

## 4. Naming

| Item | Style | Example |
| --- | --- | --- |
| Files and modules | `snake_case` | `cron_syntax.rs` |
| Types, traits, enums | `PascalCase` | `ScheduledTask`, `SchedulerProvider` |
| Functions, variables | `snake_case` | `list_tasks`, `next_run` |
| Constants, statics | `SCREAMING_SNAKE_CASE` | `DEFAULT_RETENTION_DAYS` |
| Cargo features | `kebab-case` | `mock-provider` |

Avoid vague names (`Manager`, `Helper`, `Util`, `Service` without a noun).
Name things after what they do: `CrontabParser`, `JournalEvidenceSource`.

---

## 5. Modules and Visibility

* Default to private. Use `pub(crate)` for cross-module internals; `pub` only
  for what `lib.rs` re-exports for integration tests.
* One primary type per file when the type is substantial.
* Platform modules are gated at their `mod` declaration, never inside function
  bodies scattered across shared code.

---

## 6. Types and Domain Modelling

* Prefer newtypes for identifiers and constrained values (`TaskId`,
  `ExecutionId`, `ExitCode`, `UtcTimestamp`).
* Use `Availability<T>` (Feature 2) for any value a scheduler may not provide.
  Never use `Option<T>` when the *reason* for absence matters to the user.
* Use enums to make invalid states unrepresentable
  (`ExecutionResult::ConfirmedSuccess { evidence }` carries its evidence).
* Derive `Debug` for domain types, but implement it manually (redacting) for
  any type that holds command lines or arguments (§14).
* Do not use `bool` parameters in public functions; use a two-variant enum.

---

## 7. Error Handling

* Library code returns `Result<T, E>` with typed errors defined with
  `thiserror`, one error enum per module boundary (`ProviderError`,
  `StoreError`, `SettingsError`).
* `anyhow` is allowed only in `main.rs` and test helpers.
* Distinguish expected conditions from failures:
  `ProviderError::PermissionDenied`, `::NotInstalled`, `::Unsupported` are
  expected and drive UI; `::Io`, `::Protocol`, `::Parse` are failures.
* `unwrap()` and `expect()` are forbidden in production code except for
  invariants proven locally; `expect` messages state the invariant.
* No `panic!` across FFI boundaries.
* Error messages shown to users come from view models, not from `Display` of
  low-level errors.

---

## 8. Async and Threads

* Tokio is used for I/O-bound work only. CPU-light pure functions stay
  synchronous.
* Blocking calls (history file I/O, file reads, COM) run in `spawn_blocking` or on a
  dedicated thread; never on the GTK main thread and never directly inside an
  async task.
* Every spawned task has an owner that can cancel it (`CancellationToken` /
  `JoinHandle` kept by the engine).
* Every external call has a timeout.
* Polling loops MUST document interval and justification next to the code and
  in the feature plan (constitution §10).

---

## 9. Time

* Internally only UTC (`UtcTimestamp`, a newtype over `jiff::Timestamp`).
* Conversion to local time and formatting happen only in view models, using the
  system time zone.
* Scheduler-local semantics (cron runs in the system zone or `CRON_TZ`) are
  modelled explicitly with `jiff::Zoned` in the parser, never by assuming UTC.
* Time is read through the `Clock` port so tests are deterministic.

---

## 10. Presentation

* View models are toolkit-free structs with immutable state. They expose
  intent methods (`select_filter`, `refresh`, `acknowledge`) that return
  `AppCommand`s or new state.
* GTK views only bind widgets to view-model state and forward signals.
* Every unavailable value renders a specific label: "Not provided by
  scheduler", "Not supported", "Permission required", "Hidden" — never a blank
  cell, `0`, or `—` alone.
* Status is never conveyed by color alone: icon shape and text accompany it.
* User-facing strings live in one place per screen so they can be localized
  later (English only for the first release; see Feature 13).

---

## 11. Dependencies

Before adding a crate, the feature plan MUST state:

* the existing problem it solves;
* why the standard library or an existing dependency is not enough;
* maintenance status and license (must be compatible with the project
  license, see Feature 15);
* whether it parses untrusted input (then also note it in the threat model).

`cargo deny` enforces licenses, bans, and advisories.

---

## 12. Comments and Documentation

* Comments explain *why*, not *what*.
* Every public item in `scheduler/traits.rs` and `scheduler/models.rs` has a
  doc comment stating its semantics, including what "unavailable" means for it.
* Platform quirks are documented next to the code with a link to the relevant
  section of `platform-analysis.md`.

---

## 13. Logging

* Use `tracing` with structured fields: `scheduler`, `task_id`, `source`,
  `error.kind`.
* Event messages are fixed string literals; values go in fields.
* NEVER log: command lines, arguments, environment variable names or values,
  journal message bodies, process output, user home paths beyond the base
  name. A test (`tests/logging_hygiene.rs`) scans call sites for forbidden
  field names and interpolation.
* Default level `info`; `debug` for adapter diagnostics; `trace` is never
  enabled in release builds by default.

---

## 14. Sensitive Data

* Command lines and arguments are held in `SensitiveText`, whose `Debug` and
  `Display` print `"<redacted>"`. Reading the value requires calling
  `.reveal()`, which is only done in the task-detail view model after an
  explicit user action.
* Environment assignments found in crontabs, unit files, or task XML
  are recorded as names only, and only when needed to explain behavior
  (`CRON_TZ`, `SHELL`, `PATH`). Values are never stored.
* The history log stores task identity, names, schedules, and a SHA-256
  fingerprint of each definition — not command lines, arguments, or output.
  The program name used as a cron task's derived name is allowed
  (REQ-CRN-018).
* History log values are always written through `history::format::encode`,
  which escapes them so no value can break a line or forge a field.
  Hand-built history lines are forbidden.

---

## 15. Repository Layout

```text
Cargo.toml / Cargo.lock / deny.toml
src/                     # see architecture.md §3
tests/                   # integration and contract tests
  contract/              # one file per feature: <prefix>_contract.rs
  fixtures/              # crontabs, unit property dumps, event XML
  architecture.rs
  logging_hygiene.rs
assets/icons/            # tray icons (SVG source + PNG renditions)
docs/
  spec/project/          # constitution, architecture, conventions, platform analysis, threat model
  spec/features/         # FEATURE <n> - <name>/{spec,plan,contract}.md
  adr/                   # architecture decision records
  backlog/               # unscheduled work
  guides/                # user and developer guides
```

Fixtures MUST be synthetic or scrubbed: no real hostnames, usernames, paths
from a developer machine, or secrets.

---

## 16. Feature Documents

### 16.1 Folder

`docs/spec/features/FEATURE <n> - <short name>/` using only letters, numbers,
spaces, and hyphens. Exactly three files: `spec.md`, `plan.md`, `contract.md`.

### 16.2 `spec.md` — SECTION 1: SPEC

1. Title `# SECTION 1: SPEC - <name>`
2. One-line purpose
3. Users and use cases (`As a …, I want … so that …`)
4. Scope and exclusions
5. Requirements (`REQ-<PREFIX>-<nnn>`, MUST/SHOULD/MAY)
6. Business rules (each stated once, naming its owning type)
7. Edge cases (situation → expected behavior)
8. Traceability: requirement → contract scenarios

Technology-agnostic. Inline `[ASSUMPTION: …]` for every decision the user did
not make.

### 16.3 `plan.md` — SECTION 2: PLAN

1. Required context
2. Architecture impact
3. Data model changes
4. Interfaces (traits, functions, commands, errors)
5. Platform sources and permissions (adapter features)
6. Dependencies added (with §11 justification)
7. Testing strategy (which scenarios are unit, integration, contract, manual)
8. Security and performance constraints
9. Tasks (ordered, each with what/files/scenarios/dependencies and a `- [ ]`
   checklist starting with a failing test)
10. Review checkpoint
11. Assumptions to review (`Assumption:` / `Assumption answer: Pending`,
    HIGH first)

### 16.4 `contract.md` — SECTION 3: CONTRACT

Gherkin-style scenarios following §17. Ends with a coverage table mapping each
scenario to its requirement(s), its test level, and its test name.

---

## 17. Contract Design Principles (Given/When/Then)

Contracts are executable acceptance. They follow these principles; a reviewer
rejects a scenario that breaks one.

1. **One behavior per scenario.** A scenario proves one rule. If the title
   needs "and", split it.
2. **Exactly one When.** The When is a single event or user intent. Multiple
   triggers mean multiple scenarios. `And` under When is not allowed.
3. **Given describes state, not steps.** Givens are facts true before the
   event ("a user crontab contains …", "the journal is readable"), written in
   present tense. No clicks, no "the user opens …" in Given.
4. **Then describes observable outcomes.** Only things a user, the tray, the
   store, or an external interface can observe. Never internal fields,
   function calls, or log lines (except logging-hygiene contracts, where the
   log is the observable).
5. **Declarative, domain language.** "the task is shown as Result unknown",
   not "the third label's text equals …". UI wording lives in view-model
   tests, not in contracts.
6. **Concrete examples.** Use specific, realistic data (`30 2 * * 1-5`,
   `backup.timer`, exit status `3`) — Specification by Example. Use
   `Scenario Outline` + `Examples` for the same rule over several values.
7. **Assert the negative where it matters.** When a rule forbids something
   (no success claimed, no notification, nothing persisted), the Then states
   it explicitly with `And … not …`.
8. **Independent and order-free.** Each scenario sets up all of its state.
   `Background` holds only Givens shared by every scenario in the file.
9. **No implementation detail.** No crate names, SQL, D-Bus paths, or type
   names in Given/When/Then. Platform facts are expressed as what the source
   reports ("systemd reports the service result as exit-code with status 3").
10. **Truthfulness scenarios are mandatory.** Every feature that reads
    evidence MUST include scenarios for: evidence unavailable, permission
    denied, and partial evidence.
11. **Stable identity and traceability.** Each scenario has a
    `CT-<PREFIX>-<nn>` tag and a `@req` tag listing the requirements it
    proves. Tags: `@unit`, `@integration`, `@contract`, `@manual`, plus
    `@linux`, `@windows` when platform-bound.
12. **Binary outcome.** A scenario either passes or fails; no "should be
    fast" — state the number.

Format:

```gherkin
Feature: <feature name>

  Background:
    Given <shared state>

  @CT-CRN-01 @req:REQ-CRN-001 @unit
  Scenario: <behavior in one sentence>
    Given <state>
    And <more state>
    When <one event>
    Then <observable outcome>
    And <observable outcome or explicit negative>
```

### 17.1 Binding scenarios to tests

* Test function names start with the scenario id in snake case:
  `fn ct_crn_01_user_crontab_entry_becomes_task()`.
* A scenario MAY be proven by several tests (one per `Examples` row is fine);
  each carries the id prefix.
* Contract tests live in `tests/contract/<prefix>_contract.rs` when they
  exercise more than one module; otherwise next to the unit in `#[cfg(test)]`.
* `tests/contract_coverage.rs` parses every `contract.md` and `plan.md`. A
  scenario is **due** once every plan task that lists it has all of its
  checklist items ticked. The check fails if:
  * a due scenario that is not tagged `@manual` has no test with that prefix;
  * a scenario that is not tagged `@manual` is listed in no plan task, since it
    would never become due;
  * a test references an id that does not exist.

  Features that have not started therefore do not fail the gate.

---

## 18. Testing

* Tests describe behavior: `rejects_six_field_line_in_user_crontab`, not
  `test_parse_2`.
* No test may require root/administrator, a running scheduler, a session bus,
  a display, or network. Tests that need a real OS facility are `#[ignore]`d,
  tagged `@manual` or `@integration` in the contract, and run by a dedicated CI
  job or by hand.
* System access goes through ports; tests use `MockProvider`, fake stores
  (a real history log in a temp directory is preferred over fakes), `FixedClock`,
  and `SequentialIdGenerator`.
* Parsers are tested from fixture files in `tests/fixtures/`.
* Property tests (`proptest`) are used for parsers and the reducer.
* Snapshot tests MAY be used for view-model output (`insta`).

---

## 19. Workflow

```text
spec.md requirement
     ↓
contract.md scenario (CT id)
     ↓
failing test named ct_<id>_…   (Red)
     ↓
minimum implementation          (Green)
     ↓
refactor, gates green           (Refactor)
     ↓
tick the plan.md checklist item
```

Production code MUST NOT be added speculatively for future requirements.

---

## 20. Quality Gates

Before a change is complete, all of these MUST pass:

```bash
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-features
cargo deny check
```

CI additionally runs `cargo check` (and `clippy`) for
the `x86_64-pc-windows-msvc` target once Feature 14
begins, and the `#[ignore]`d integration suites on matching runners.

---

## 21. Commit Messages

[Conventional Commits 1.0.0](https://www.conventionalcommits.org/en/v1.0.0/):

```text
<type>[optional scope]: <description> [#issue-number]
```

Scopes follow modules (`cron`, `systemd`, `tray`, `monitor`, `history`, `ui`,
`docs`). When the branch name starts with `<category>/<number>-`, append
`#<number>` to every subject on that branch. If no issue is known, omit it
rather than inventing one. An explicit user instruction about the message
always wins. Breaking changes use `!` or a `BREAKING CHANGE:` footer.
