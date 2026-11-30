# Deferred scope

Items excluded from release 1 by the feature specs. Each becomes a feature
(spec, plan, contract) when scheduled.

## DEF-01: Plain syslog file evidence on non-journald Linux
- Status: open
- Serves: REQ-LXE-001 (extends evidence sources)
- Type: implementation
- Why deferred: trusted-origin checks (threat model) are not possible on
  plain text logs; needs its own trust decision.
- Acceptance: Given a system without journald and a readable `/var/log/cron`,
  When a cron job starts, Then its trigger is recorded with evidence marked
  "untrusted text log" and the user has opted in to that source.

## DEF-02: Administrative operations
- Status: open
- Serves: brief §9 (separate administrative operations)
- Type: implementation + ADR (supersedes part of ADR 0005)
- Scope: enable/disable a task, with explicit per-operation confirmation,
  through a separate `admin/` module and the native authorization mechanism
  (polkit / UAC / authorization services).

## DEF-03: Opt-in privilege-separated reader
- Status: open
- Type: design
- Scope: a minimal, audited, read-only helper to expose other users'
  crontabs to an authorized desktop user. Requires ADR and threat-model
  update.

## DEF-04: Localization
- Status: open
- Type: implementation
- Scope: translate user-facing strings; English only in release 1.

## DEF-05: (withdrawn)
- Status: withdrawn (2026-11-30) — macOS is out of scope; the ID is not
  reused.

## DEF-06: Verified support for further Linux desktops
- Status: open
- Serves: REQ-TRY-013 (extends the verified desktop list)
- Type: manual check + implementation where a desktop needs it
- Scope: one desktop at a time — e.g. Cinnamon, MATE, LXQt, Budgie,
  COSMIC, and GNOME/KDE versions beyond the initial set. For each: verify
  tray icon, colors, shapes, menu, notifications and autostart; fix
  desktop-specific gaps without desktop-specific branches in shared code
  where the standards (SNI, freedesktop notifications, XDG autostart)
  suffice; add the desktop to REQ-TRY-013, the Feature 5 manual matrix and
  the README.
- Acceptance: Given a clean install of the desktop with its default panel,
  When Crontray starts, Then every Feature 5 `@manual` check passes on it,
  or the missing tray host is reported per REQ-TRY-010.
