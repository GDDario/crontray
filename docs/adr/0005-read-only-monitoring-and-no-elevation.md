# ADR 0005: Read-only monitoring, no elevation, fixed helper binaries

- Status: Accepted
- Date: 2026-11-30

## Context

Security is a major requirement: run unprivileged, read-only by default,
never execute scheduled commands, never elevate silently, never modify tasks
without explicit confirmation. Some information is reachable only through
system tools (`crontab -l` for one's own crontab on Debian).

## Decision

- Release 1 ships **monitoring only**. No code path modifies, enables,
  disables, triggers, or deletes a task. Administrative operations are a
  future, separately specified feature with its own module
  (`admin/`), confirmation flow, and threat-model update.
- (Amended by ADR 0008: turning on the task history of Windows, when the user
  asks for it, is the one exception.)
- No privilege elevation in release 1 (no `pkexec`, `sudo`, polkit actions,
  UAC prompts, or helper tools). When elevation would reveal more, Crontray
  explains what is hidden and the concrete OS-level way to grant read access
  (e.g., adding the user to the `systemd-journal` group), and never performs
  it.
- Helper binaries are allowed only from an allow-list, by absolute path,
  with fixed arguments, without a shell, with a timeout and an output size
  cap: `/usr/bin/crontab -l` (Linux own crontab). Each use is justified in
  the owning plan and in `platform-analysis.md`.
- Task-derived strings (commands, paths, names) are never passed to any
  process, shell, or URL opener.

## Consequences

- Some data remains hidden without group membership or admin rights; this
  is surfaced as permission restrictions (Feature 12).
- Adding administrative features later requires a new ADR.
