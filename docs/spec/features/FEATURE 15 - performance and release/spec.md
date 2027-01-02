# SECTION 1: SPEC - Performance and release

## One-line purpose
Crontray meets its resource budgets, is hardened by broader automated testing, and ships as signed, documented packages for Linux and Windows.

## Users and use cases
- As a user, I want Crontray to be light enough that I forget it is running.
- As a Linux user, I want a package for my distribution; as a Windows user, I want a normal installer.
- As a user, I want clear installation, permission, and troubleshooting documentation, including what each operating system does not let Crontray see.
- As a contributor, I want build and development guides and a release process that cannot ship a vulnerable or unlicensed dependency unnoticed.

## Scope and exclusions
Performance measurement and budgets, soak and fuzz testing, release packaging and signing, release CI, and user/contributor documentation. Auto-update and app-store distribution are out of scope. Flatpak and Snap are out of scope because sandboxing blocks access to the system bus, journal, and cron files Crontray must read.

## Requirements
1. REQ-REL-001: A repeatable measurement MUST verify every budget in `architecture.md` §11 on the reference Linux machine with 500 synthetic tasks and 30 days of history, and the release MUST NOT ship when a budget is exceeded.
2. REQ-REL-002: A 24-hour soak run with continuous synthetic task activity MUST show no resident-memory growth beyond 10 % after the first hour and no crash.
4. REQ-REL-004: Release packages MUST be: Linux `.deb` and `.rpm` for x86_64 and aarch64, plus a portable tarball; a Windows setup program for x86_64 that installs for the current user without administrator rights, or for all users as administrator, as the user chooses (REQ-WIN-018), and registers the notification identity.
5. REQ-REL-005: The release pipeline MUST fail on known vulnerabilities, disallowed licenses, or unknown sources in dependencies, and MUST publish checksums and a software bill of materials for every artifact.
6. REQ-REL-006: Each package MUST install the application icon, a desktop entry or start-menu entry, and no autostart entry unless the user enables it; uninstalling MUST remove installed files but MUST leave the user's history and settings unless the user removes them.
8. REQ-REL-008: Every operating-system limitation recorded in `platform-analysis.md` MUST appear in the user documentation in plain words.
9. REQ-REL-009: The version shown in About MUST equal the release tag, and the build target and commit MUST be embedded.
11. REQ-REL-011: The repository and every package MUST declare exactly `MIT` as the project license and include the full MIT license text. The release MUST fail otherwise.
12. REQ-REL-012: Every parser of untrusted input (crontab, anacrontab, journal fields, systemd properties, event XML, history log lines) MUST have a fuzz target that runs for at least 10 minutes per release without a crash or a time-out.
13. REQ-REL-013: Documentation MUST include: README, installation per OS, build instructions per OS, architecture overview, supported schedulers and capability matrix, permission requirements and how to grant them, troubleshooting (no tray icon, cron results unavailable, Windows history disabled, history log not readable), and a development guide describing the spec/plan/contract workflow.

## Withdrawn identifiers
| Identifier | Earlier meaning | Now |
| --- | --- | --- |
| REQ-REL-003 | Fuzzing without the history log | REQ-REL-012 |
| REQ-REL-007 | Documentation with database troubleshooting | REQ-REL-013 |
| REQ-REL-010 | Any declared project license | REQ-REL-011 |

## Business rules
- **Release gate (owner: release workflow)**: contract coverage complete, all non-manual scenarios green on both supported OSes, manual scenarios verified within the last 30 days for the release's OS versions, budgets met, fuzzing done, deny check clean.

## Edge cases
- Distribution without journal group concept → troubleshooting explains journal access per distribution family.
- Upgrade from a previous version with an older history log format → read by the older-format reader (constitution §7), never reset.

## Traceability
| Requirement | Scenarios |
| --- | --- |
| REQ-REL-001 | CT-REL-01 |
| REQ-REL-002 | CT-REL-02 |
| REQ-REL-004 | CT-REL-04, CT-REL-05 |
| REQ-REL-005 | CT-REL-06 |
| REQ-REL-006 | CT-REL-07 |
| REQ-REL-008 | CT-REL-09 |
| REQ-REL-009 | CT-REL-10 |
| REQ-REL-011 | CT-REL-12, CT-REL-13 |
| REQ-REL-012 | CT-REL-03 |
| REQ-REL-013 | CT-REL-08 |
