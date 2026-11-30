# Backlog

Work that is planned but not scheduled into a feature yet. Any agent or
contributor may pick an item.

## Conventions

- One file per theme (for example `syslog-files.md`). Each item has a stable
  ID (`SYS-01`), the requirements it serves, its type (`test`,
  `implementation`, `documentation`, `manual check`), dependencies, steps, and
  binary acceptance criteria written as Given/When/Then.
- **Claiming an item:** set `Status: in progress (<agent or person>,
  <YYYY-MM-DD>)` in the change that starts the work.
- **Finishing an item:** set `Status: done (<YYYY-MM-DD>)`, link the commit or
  pull request, and update the owning feature's `plan.md` checklist and
  `contract.md` coverage table. If behavior changes, update the spec and
  contract first (constitution §2.2).
- **Blocked items:** `Status: blocked — <reason>`; never mark an unverified
  item done.
- Implementation items follow the project rules: constitution, conventions,
  the owning feature's three documents; contract-first Red-Green-Refactor;
  all quality gates green.

## Index

| File | Theme | Owning feature |
| --- | --- | --- |
| [deferred-scope.md](deferred-scope.md) | Capabilities explicitly deferred from release 1 | Various |
