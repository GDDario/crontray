# ADR 0001: Single Rust crate with enforced module boundaries

- Status: Accepted
- Date: 2026-11-30

## Context

Crontray needs a domain core, several platform adapters, storage, tray, and UI.
The product brief proposes a `src/` layout with `app`, `tray`, `ui`,
`scheduler`, `monitor`, `database`, and `notifications` modules (`database`
was later replaced by `history`, ADR 0002). A Cargo
workspace would enforce boundaries at compile time but adds build and
release overhead before there is a second platform.

## Decision

- One package `crontray` with a library target (`src/lib.rs`) and a binary
  target (`src/main.rs`). Integration and contract tests use the library.
- Keep the brief's module layout, extended as in `architecture.md` §3
  (`monitor/reducer.rs`, `monitor/status.rs`, `scheduler/capabilities.rs`,
  `scheduler/mock.rs`, `ui/gtk/`, `history/format.rs`).
- Enforce dependency rules (`architecture.md` §5) with `tests/architecture.rs`,
  which parses `use crate::…` paths per file and fails on forbidden edges.
- Platform code is gated at `mod` declarations with `cfg(target_os)`;
  platform crates live under `[target.'cfg(…)'.dependencies]`.
- `MockProvider` is compiled only under `cfg(test)` or the `mock-provider`
  Cargo feature, which release builds never enable.
- Edition 2024, `rust-version` pinned in `Cargo.toml`.

## Consequences

- Fast iteration and a single build for Phase 1–3.
- Boundary violations are caught by a test rather than the compiler; the test
  must stay part of the quality gates.
- Revisit (new ADR) when Windows adapters land if compile times or
  dependency isolation suffer; the module layout maps 1:1 to future crates.
