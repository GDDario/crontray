# Project Constitution

## 1. Purpose

This document defines the non-negotiable engineering principles of Crontray.

All specifications, plans, contracts, tests, and production code MUST comply
with this constitution.

When a specification, plan, contract, or implementation conflicts with this
document, this document takes precedence.

---

## 2. Specification-Driven Development

### 2.1 Specification First

Every non-trivial feature MUST have a feature folder under
`docs/spec/features/FEATURE <n> - <name>/` before implementation begins. The
folder contains exactly three documents:

| File | Section | Owns |
| --- | --- | --- |
| `spec.md` | SECTION 1: SPEC | Problem, use cases, requirements, business rules, edge cases |
| `plan.md` | SECTION 2: PLAN | Architecture impact, data model, interfaces, testing strategy, tasks, assumptions |
| `contract.md` | SECTION 3: CONTRACT | Executable behavior expressed as Given/When/Then scenarios |

A specification MUST describe:

* the problem being solved;
* expected system behavior;
* business rules;
* relevant edge cases.

Specifications MUST focus on behavior and requirements rather than
implementation details. Plans own implementation decisions. Contracts own
acceptance.

### 2.2 Source of Truth

The specification is the source of truth for intent. The contract is the
source of truth for acceptance. They MUST agree: every requirement is covered
by at least one contract scenario, and every scenario traces to at least one
requirement.

If implementation and specification or contract diverge, one of the following
MUST happen:

1. the implementation is corrected to satisfy the documents; or
2. the specification and contract are explicitly updated before the changed
   behavior is considered complete.

Code MUST NOT silently redefine specified behavior.

### 2.3 Requirement Language

Normative requirements MUST use:

* MUST / MUST NOT for mandatory requirements;
* SHOULD / SHOULD NOT for strong recommendations;
* MAY for optional behavior.

Requirements and contract scenarios MUST have stable identifiers:

* requirements: `REQ-<PREFIX>-<nnn>` (for example `REQ-CRN-004`);
* contract scenarios: `CT-<PREFIX>-<nn>` (for example `CT-CRN-07`).

Identifiers are never reused after withdrawal.

---

## 3. Contract-Driven Testing (TDD)

Behavior MUST be implemented using the Red-Green-Refactor cycle, starting from
a contract scenario.

### Red

A test that encodes the next contract scenario (or a smaller unit behavior that
moves toward it) MUST fail for the expected reason before production code is
introduced.

### Green

Only the minimum production code needed to satisfy that test SHOULD be
introduced.

### Refactor

After tests pass, code and tests MAY be improved without changing externally
observable behavior.

Every contract scenario MUST be bound to at least one automated test whose name
contains the scenario identifier (see `conventions.md` §17). A scenario that
cannot be automated (for example, visual integration with a specific desktop
panel) MUST be marked `@manual` in the contract and recorded in the feature's
verification checklist.

Tests MUST verify behavior rather than internal implementation details whenever
possible. Tests MUST NOT exist solely to increase coverage metrics.

---

## 4. Truthfulness of Monitoring

Crontray reports on systems it does not control. Its value depends entirely on
not lying. These rules are absolute:

1. Crontray MUST NOT fabricate, simulate, or infer an execution event that no
   evidence source reported. Mock providers exist only in tests and in
   explicitly labelled development builds.
2. Crontray MUST distinguish, in the model, the UI, and storage: *triggered*,
   *running*, *completed*, *confirmed successful*, *failed*, *missed*, and
   *result unknown*. A trigger is never a success. A completion without an exit
   status or scheduler-reported result is *result unknown*.
3. Unavailable information MUST be represented as unavailable, with a reason
   (not provided, not supported by this scheduler, permission denied,
   redacted), never as an empty string, zero, `false`, or epoch timestamp.
4. When monitoring for any scheduler is partial, degraded, or impossible,
   Crontray MUST tell the user what is missing and why. Silent fallback to a
   weaker source is forbidden.
5. Task configuration MUST NOT be treated as execution history.

---

## 5. Architecture

Domain rules (the normalized task and execution model, status derivation, and
aggregation) MUST remain independent from infrastructure concerns.

Domain code MUST NOT depend directly on:

* GTK or any other UI toolkit;
* D-Bus, COM, or other IPC/OS APIs;
* the history log format or any storage mechanism;
* the async runtime;
* the file system.

Dependencies MUST point toward the domain. Platform adapters, storage, and UI
depend on domain abstractions; never the reverse.

Platform-specific code MUST be isolated behind conditional compilation and
MUST NOT leak platform types through shared interfaces.

---

## 6. Domain Integrity

Invariants MUST be enforced by the type that owns them.

Invalid domain state SHOULD be impossible to represent. Examples: an execution
cannot be *confirmed successful* without success evidence; a duration cannot
exist without both start and end; an `Availability<T>` cannot be both known and
restricted.

Domain concepts SHOULD use explicit types instead of primitives:
`TaskId`, `ExecutionId`, `SchedulerKind`, `ExecutionResult`, `Availability<T>`,
`Evidence`, `UtcTimestamp`.

Validation MUST NOT be duplicated across layers without a concrete reason.

---

## 7. Stored History and Settings

Crontray stores no database. What it keeps on disk is limited to its own
history log, settings, diagnostic log, and instance lock, all inside
`~/.crontray/` (`architecture.md` §10). There are two exceptions: the desktop's
autostart entry on Linux, only while start at login is on, and a settings file
that the user made a link, which is saved where the link leads. Crontray never
writes to scheduler definitions.

The history log format MUST be versioned in its header line. A format change
MUST bump the version and keep a reader for every earlier version.

Crontray MUST NOT silently reset or truncate the history log or settings. A
file it cannot understand is left untouched and reported; unreadable lines are
skipped and counted, never guessed.

Rewriting the history log (compaction) MUST be atomic: an interruption leaves
either the old or the new complete file.

---

## 8. Security

Crontray is read-only by default and runs without elevated privileges.

* All external input — crontab files, unit files, journal entries,
  event log records, COM properties, command output — MUST be treated as
  untrusted.
* Crontray MUST NOT execute any scheduled command, script, or program.
* Crontray MUST NOT elevate privileges silently. Any elevation MUST be an
  explicit, user-initiated, per-operation action.
* Crontray MUST NOT modify, enable, disable, trigger, or delete any scheduled
  task without explicit per-operation user confirmation, and only through an
  administrative path separate from monitoring.
* Credentials, passwords, and environment variable values MUST NOT be stored,
  logged, or sent anywhere. Command arguments MUST be treated as potentially
  sensitive (see `threat-model.md`).
* Permission decisions MUST default to denial when the system cannot determine
  permission safely.
* Secrets MUST NOT be committed to version control.

---

## 9. Observability

Unexpected failures MUST provide enough diagnostic context to be fixed.

Structured logging through `tracing` is required. Logs identify scheduler kind,
task identifier, error kind, and source — never command lines, arguments,
environment values, or process output.

Errors MUST NOT be silently ignored. Expected conditions (permission denied,
scheduler not installed) MUST be distinguishable from unexpected technical
failures.

---

## 10. Resource Discipline

Crontray is a background utility. It MUST:

* prefer event-driven sources over polling; every polling loop MUST be
  justified in the owning plan, with its interval and why no event source
  exists;
* never block the UI thread on I/O;
* stay within the budgets in `architecture.md` §11.

---

## 11. Simplicity

The simplest design that correctly satisfies the specification SHOULD be
preferred.

Abstractions MUST solve an existing problem rather than a hypothetical future
requirement.

New dependencies MUST justify their build, security, and maintenance cost
(`conventions.md` §11).

---

## 12. Definition of Done

A feature is complete only when:

1. its specification is satisfied;
2. every contract scenario is bound to a passing test, or marked `@manual` and
   verified on the listed environments;
3. existing tests continue to pass;
4. formatting, linting, and dependency checks pass (`conventions.md` §20);
5. relevant documentation (README, capability matrix, permission guide) is
   synchronized with the implementation;
6. every task checklist item in `plan.md` is checked, or the remaining ones
   are explicitly recorded as blocked;
7. no known violation of this constitution remains.

Passing tests alone does not imply that a feature is complete.
