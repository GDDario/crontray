# SECTION 1: SPEC - Application foundation

## One-line purpose
Crontray starts as a single, well-behaved background process with a private Crontray directory (`~/.crontray`), safe logging, and the architectural guards every later feature relies on.

## Users and use cases
- As a Crontray user, I want launching Crontray twice to bring up the running instance instead of starting a second monitor, so that I never get duplicate notifications or history.
- As a Crontray user, I want Crontray's own files to be readable only by me, so that information about my systems is not exposed to other local users.
- As a Crontray user, I want Exit to stop everything promptly, so that nothing keeps running in the background after I quit.
- As a maintainer, I want diagnostic logs that never contain commands or secrets, so that users can share logs safely.
- As a contributor, I want automated checks for architecture boundaries and contract coverage, so that the rules in the project documents cannot erode silently.

## Scope and exclusions
This feature establishes architectural capability only: process lifecycle, directories, settings file access, logging, ports for time and identifiers, quality guards, and CI. It MUST NOT discover tasks, read any scheduler, show a tray icon, or open windows (Features 2–5). Settings *screens* belong to Feature 13; this feature only loads and saves the settings file.

## Requirements
1. REQ-FND-001: The product MUST build as one library plus one executable from a single project, with the module layout in `architecture.md` §3 limited to modules this feature needs.
2. REQ-FND-002: Only one instance MUST run per user session. A second launch MUST hand control to the running instance (which brings itself forward when it has a visible surface) and exit with status 0 within 2 seconds.
3. REQ-FND-003: At startup the application MUST ensure the Crontray directory (`~/.crontray` on Linux, `%USERPROFILE%\.crontray` on Windows) and its `logs` subdirectory exist, creating missing ones. Crontray MUST NOT create or use XDG base directories or `%APPDATA%`/`%LOCALAPPDATA%` for its files.
4. REQ-FND-004: Crontray's directories MUST be accessible only to the owning user, and files it creates MUST be readable and writable only by that user. When existing permissions are broader and the user owns the path, they MUST be tightened at startup; when they cannot be tightened, startup MUST continue and a permission warning MUST be recorded for display.
5. REQ-FND-005: The application MUST write structured diagnostic logs to a size-bounded rotating file in the log directory, keeping at most 5 files of 5 MiB each [ASSUMPTION: 5 × 5 MiB], and to standard error when attached to a terminal. The level MUST be configurable through the settings file and overridable by an environment variable.
6. REQ-FND-006: Diagnostic logs MUST NOT contain command lines, command arguments, environment variable names or values, process output, or journal/event message bodies. Log messages MUST be fixed texts with values in named fields.
7. REQ-FND-007: Selecting Exit (or receiving a termination signal) MUST stop all background work and flush the history log within 3 seconds, then end the process with status 0.
8. REQ-FND-008: The settings file MUST be loaded at startup. A missing file MUST yield defaults without error. An unreadable or invalid file MUST yield defaults, MUST NOT be overwritten automatically, and MUST record a settings warning for display. Saving MUST be atomic and MUST preserve keys the application does not recognize.
9. REQ-FND-009: Current time and new identifiers MUST be obtained through replaceable providers so that every behavior can be tested deterministically.
10. REQ-FND-010: An automated check MUST fail when a module depends on a module the architecture forbids.
11. REQ-FND-011: An automated check MUST fail when a contract scenario (not marked manual) has no bound test, or when a test references a scenario that does not exist.
12. REQ-FND-012: Continuous integration MUST run formatting, linting with warnings as errors, all tests, and dependency policy checks on every push and pull request.
13. REQ-FND-013: An unrecoverable startup failure MUST be logged with its error kind and reported on standard error with a human-readable message, and the process MUST exit with a non-zero status; it MUST NOT leave partial files with broader permissions.

## Business rules
- **Instance identity:** one instance per OS user per graphical session. A second instance from another session of the same user is allowed [ASSUMPTION: per-session, not per-user-global].
- **Private by default:** "owner-only" means POSIX mode `0700` for directories and `0600` for files, or an ACL granting access only to the owner (plus SYSTEM/Administrators on Windows, which cannot be removed).
- **Settings precedence:** environment override > settings file > built-in default, for the log level only. Other settings have no environment override.
- **Warnings are state, not logs:** permission and settings warnings are kept in application state so the UI (Features 9, 12, 13) can show them; logging them is not enough.

## Edge cases
- `$HOME` unset or empty → use the home directory from the user account database; if there is no usable home directory, unrecoverable startup failure (REQ-FND-013).
- `~/.crontray` exists but is a regular file → not changed; unrecoverable startup failure naming the path (REQ-FND-013).
- Existing data from another location (for example `~/.local/share/crontray`) → ignored; never moved or deleted.
- Crontray directory exists but is owned by another user → do not change it; warning recorded; the history log will report unavailability (Feature 8).
- Settings file is a symbolic link → read through it only if the target is owned by the user; never replace the link with a file [ASSUMPTION].
- Log directory not writable → logging continues to standard error only, warning recorded.
- Two launches at the same instant → exactly one instance survives.
- Termination signal during startup → shutdown still completes within 3 seconds.
- Environment log level invalid → ignored, settings level used, warning recorded.

## Traceability
| Requirement | Scenarios |
| --- | --- |
| REQ-FND-001 | CT-FND-01 |
| REQ-FND-002 | CT-FND-02, CT-FND-03 |
| REQ-FND-003 | CT-FND-04 |
| REQ-FND-004 | CT-FND-04, CT-FND-05, CT-FND-06 |
| REQ-FND-005 | CT-FND-07, CT-FND-08 |
| REQ-FND-006 | CT-FND-09 |
| REQ-FND-007 | CT-FND-10 |
| REQ-FND-008 | CT-FND-11, CT-FND-12, CT-FND-13 |
| REQ-FND-009 | CT-FND-14 |
| REQ-FND-010 | CT-FND-15 |
| REQ-FND-011 | CT-FND-16 |
| REQ-FND-012 | CT-FND-17 |
| REQ-FND-013 | CT-FND-18 |
