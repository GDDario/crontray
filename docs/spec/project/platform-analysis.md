# Platform Analysis: Native Schedulers and Observable Events

## 1. Purpose

This document records, per operating system, which native scheduler
interfaces exist, what each can tell an unprivileged observer, and which
execution events are actually observable. Feature specs and plans reference
its sections instead of repeating them.

Statements marked **[VERIFY]** are believed correct but MUST be confirmed on a
real system (and the result recorded here) by the feature that depends on
them, before its contract is considered satisfied. Distribution- and
version-specific behavior is called out explicitly.

Legend for observability:

* **Event** — the source pushes a notification; no polling needed.
* **Poll** — only a snapshot read is available; changes are found by
  comparing snapshots.
* **None** — not observable without privileges or at all.

---

## 2. Linux

### 2.1 cron (Vixie cron / Debian cron, cronie)

**Definitions**

| Source | Typical path | Typical permission | Unprivileged read |
| --- | --- | --- | --- |
| System crontab | `/etc/crontab` | `0644 root` | Yes |
| Drop-in crontabs | `/etc/cron.d/*` | `0644 root` | Yes |
| Periodic directories | `/etc/cron.{hourly,daily,weekly,monthly}/` | `0755 root` | Yes (names, script contents) |
| User crontabs (Debian/Ubuntu) | `/var/spool/cron/crontabs/<user>` | dir `1730 root:crontab`, file `0600 <user>` | No direct read, not even own file |
| User crontabs (Fedora/RHEL/Arch cronie) | `/var/spool/cron/<user>` | dir `0700 root` | No direct read |
| Own user crontab via tool | `crontab -l` (setgid `crontab` / setuid) | — | Own crontab only |

* System crontab and `/etc/cron.d` lines have six leading fields (five time
  fields + user). User crontabs have five time fields.
* Special strings: `@reboot`, `@yearly`/`@annually`, `@monthly`, `@weekly`,
  `@daily`/`@midnight`, `@hourly`.
* Day-of-month and day-of-week are OR-combined when both are restricted
  (Vixie semantics).
* `%` in the command field is a newline (stdin) separator unless escaped.
* Variables: `SHELL`, `PATH`, `MAILTO`; cronie also supports `CRON_TZ` and
  `RANDOM_DELAY`. **[VERIFY]** Debian cron ignores `CRON_TZ`.
* `/etc/cron.d` file names containing `.` or other characters outside
  `[A-Za-z0-9_-]` are ignored by Debian cron (run-parts naming rules)
  **[VERIFY per distro]**.
* Periodic directories are run by `run-parts` from `/etc/crontab` (Debian,
  with `test -x /usr/sbin/anacron ||` guard), by anacron
  (`/etc/anacrontab`), or by cronie's `0hourly` + anacron on Fedora. Which
  runner applies MUST be determined from the actual configuration, not
  assumed.

**Definition change detection**

* `/etc/crontab`, `/etc/cron.d`, periodic dirs: **Event** via inotify.
* Other users' crontabs: **None** without privileges.
* Own user crontab: **Poll** (`crontab -l` output fingerprint). The spool
  directory is not readable, so inotify cannot watch it.

**Execution evidence**

cron has no API. Evidence comes only from its log output, which goes to the
systemd journal (via syslog) on systemd distributions, or to
`/var/log/syslog` / `/var/log/cron` otherwise.

| Evidence | Debian cron | cronie |
| --- | --- | --- |
| Job start: `(<user>) CMD (<command>)` | Yes (default log level) | Yes |
| Job end | Only with `-L 2` **[VERIFY]**; otherwise PAM session close `pam_unix(cron:session): session closed for user <user>`, linked by cron session (below) | PAM session close **[VERIFY]** |
| Exit status | Only with `-L 4`: logs failed jobs with exit status **[VERIFY wording]** | Not logged by default **[VERIFY]** |
| Output | Mailed (`MAILTO`), never in the journal | Mailed |

Consequences:

* A cron job's **start** is observable when the log is readable.
* A cron job's **end** is observable only through the PAM session close (or
  Debian `-L 2`), linked by the cron session.
* **The start and the end of a run are logged by different processes.** One cron
  process opens and closes the PAM session; a child of it logs `CMD`. Their PIDs
  differ, by no fixed amount. The session open and close share one PID, and all
  three records carry the same `_AUDIT_SESSION` when the journal could collect
  it. Checked on Ubuntu 26.04 with cron 3.0pl1 and systemd 259 (2026-12-26);
  Debian and cronie, which may also log `CMDEND`, **[VERIFY]**.
* **Short jobs lose metadata.** When the process that logs `CMD` ends before the
  journal looks it up, the entry has `_PID` and `_UID` (sent with the message)
  but no `_COMM`, `_SYSTEMD_UNIT`, or `_AUDIT_SESSION`. On the same system this
  was so for 42 of 96 starts, each with exactly one matching open session. The
  session records were always complete.
* A cron job's **success** is generally **not** observable. Without exit
  evidence, the result is *Result unknown*, never success.
* Attribution matches the logged user and command text to discovered
  entries; identical commands in several entries for the same user are
  ambiguous and MUST be reported as such. Long commands may be truncated in
  the log **[VERIFY limit]**.
* `run-parts` jobs are logged as one command: individual scripts in
  periodic directories are not individually observable unless
  `run-parts --report` output reaches the log.

**Journal access**

* Reading system journal entries requires membership in `systemd-journal`,
  `adm`, or `wheel` (distribution-dependent). Without it, an unprivileged
  user sees only their own user journal, which does not contain cron
  messages. This is the most common permission restriction Crontray will
  report on Linux.
* The journal supports **Event**-style following (`sd_journal_wait` /
  file-descriptor readiness) and cursors for resumable reading.

### 2.2 anacron

* Definitions: `/etc/anacrontab` (`period delay job-identifier command`,
  plus `@monthly` etc.). User anacrontabs are possible but rare
  (`anacron -t`) and are out of scope unless configured.
* Last-run evidence: `/var/spool/anacron/<job-identifier>` contains the date
  (`YYYYMMDD`) of the last run. Usually world-readable **[VERIFY]**. This is
  a day-granular *last ran* fact, not a start/end/result.
* Log evidence: `Job '<id>' started`, `Job '<id>' terminated` and, on
  non-zero status, an exit-status note **[VERIFY exact wording and whether
  status is logged]**; `Normal exit (<n> jobs run)`.
* On systemd distributions anacron is started by `anacron.timer` /
  `anacron.service`, so systemd evidence (§2.3) covers the anacron run as a
  whole.
* Change detection: **Event** via inotify on `/etc/anacrontab` and the spool
  directory.

### 2.3 systemd timers

**Interface:** D-Bus service `org.freedesktop.systemd1` on the system bus
(system units) and on the user's session bus (user units).

* Listing: `Manager.ListUnitsByPatterns([], ["*.timer"])`, plus
  `ListUnitFilesByPatterns` for timers that are installed but not loaded.
* Timer properties (`org.freedesktop.systemd1.Timer`): `Unit`,
  `TimersCalendar`, `TimersMonotonic`, `NextElapseUSecRealtime`,
  `NextElapseUSecMonotonic`, `LastTriggerUSec`, `Persistent`,
  `AccuracyUSec`, `RandomizedDelayUSec`, `Result`.
* `NextElapseUSecMonotonic` counts on the clock that stops while the computer is
  suspended. `systemctl list-timers` converts it to a wall-clock time from the
  current readings of both clocks and shows the earlier of the two next elapses.
  A timer with only monotonic triggers has an empty `NextElapseUSecRealtime`
  (checked with systemd 259). Timers with `WakeSystem=` may use another clock
  **[VERIFY]**.
* Unit properties: `ActiveState`, `SubState`, `UnitFileState` (enabled /
  disabled / masked / static), `FragmentPath`, `Description`.
* Triggered service properties (`org.freedesktop.systemd1.Service`):
  `ExecMainStartTimestamp`, `ExecMainExitTimestamp`, `ExecMainCode`,
  `ExecMainStatus`, `Result` (`success`, `exit-code`, `signal`,
  `core-dump`, `timeout`, `watchdog`, `start-limit-hit`, `resources`,
  `oom-kill`, …), `InvocationID`, `User`, `ExecStart` (command, sensitive).
* Signals after `Manager.Subscribe()`: `UnitNew`, `UnitRemoved`, `JobNew`,
  `JobRemoved(id, job, unit, result)`, `Reloading`, `UnitFilesChanged`, and
  `org.freedesktop.DBus.Properties.PropertiesChanged` on unit objects.
* Reading all of the above is permitted to unprivileged users on the system
  bus by default; polkit gates only mutations **[VERIFY on Debian, Fedora,
  Arch]**.

**Observability**

| Event | How | Kind |
| --- | --- | --- |
| Registration / removal / change | `UnitNew`, `UnitRemoved`, `UnitFilesChanged`, `Reloading` | Event |
| Triggered | Timer `LastTriggerUSec` change; `JobNew` for the service | Event |
| Running | Service `ActiveState` → `activating`/`active` | Event |
| Completed | Service `ExecMainExitTimestamp` change / `JobRemoved` | Event |
| Confirmed success | Service `Result = success` and `ExecMainCode = CLD_EXITED`, `ExecMainStatus = 0` for the invocation | Event |
| Failed | `Result ≠ success` (with reason) | Event |
| Disabled | `UnitFileState`, timer not active | Event |
| History before Crontray started | Journal entries with `_SYSTEMD_UNIT=<service>` / `UNIT=` and `INVOCATION_ID`, including systemd's own start/finish/failure records **[VERIFY message IDs]** | Journal |
| Missed | Not reported by systemd. `Persistent=true` timers catch up after downtime, which is not a miss | Derived only (Feature 6) |

* Properties reflect only the **latest** invocation. Short jobs may start and
  finish between two property reads; subscribing to signals and correlating
  with `InvocationID` and the journal avoids losing them.
* Another user's user timers are on that user's bus: **None**.
* A timer may trigger a unit that is not a service (e.g. a target); then only
  trigger evidence exists.

### 2.4 Desktop integration

* Tray: StatusNotifierItem (SNI) over D-Bus, menu via `com.canonical.dbusmenu`.
  * XFCE: `xfce4-panel` Status Tray plugin supports SNI (4.16+); older panels
    need `xfce4-statusnotifier-plugin` **[VERIFY minimum versions]**.
  * KDE Plasma: native SNI.
  * GNOME: requires the AppIndicator/KStatusNotifierItem extension (shipped
    by default on Ubuntu, not on upstream GNOME). Without a SNI host there is
    no tray; Crontray MUST detect the missing `StatusNotifierWatcher` and tell
    the user.
  * `ItemIsMenu = true` asks hosts to open the menu on primary click.
* GTK4 has no tray API; the tray and the window are separate components.
* Notifications: `org.freedesktop.Notifications` on the session bus.
* Suspend/resume: `org.freedesktop.login1.Manager.PrepareForSleep` signal;
  boot identity from `/proc/sys/kernel/random/boot_id`.

---

## 3. Windows

### 3.1 Task Scheduler

**Interface:** Task Scheduler 2.0 COM API (`ITaskService`, `ITaskFolder`,
`IRegisteredTask`, `ITaskDefinition`, `IRunningTask`), via the `windows`
crate.

* Enumerate folders recursively from `\` and tasks with
  `GetTasks(TASK_ENUM_HIDDEN)`.
* `IRegisteredTask`: `Name`, `Path`, `State` (`Unknown`, `Disabled`,
  `Queued`, `Ready`, `Running`), `Enabled`, `LastRunTime`,
  `LastTaskResult` (HRESULT or process exit code), `NextRunTime`,
  `NumberOfMissedRuns`, `Definition` (triggers, actions, principal, settings).
* `ITaskService::GetRunningTasks(TASK_ENUM_HIDDEN)` lists running instances
  with `InstanceGuid`, `CurrentAction`, `EnginePID`.
* Folders and tasks carry security descriptors. Windows leaves those that an
  unprivileged user may not see out of its lists **without an error** (verified
  2026-12-31), so Crontray cannot name them and MUST always say that some may be
  missing. One that does report `E_ACCESSDENIED` MUST be named as restricted.
* A task that never ran reports 1999-11-30 as `LastRunTime`, and one without a
  next run reports 1899-12-30 as `NextRunTime`. These are not dates.
* Times are in local time without a zone. After the clock was set back, as
  happens on a computer that also runs Linux, `LastRunTime` can be in the
  future.
* Special `LastTaskResult` values include `0x41301` (currently running),
  `0x41303` (has not yet run), `0x41306` (terminated by user), `0x8004131F`
  (instance already running) **[VERIFY full list used]**.
* Change detection without the event log: **Poll** (definition
  fingerprint + `LastRunTime`).

### 3.2 Event log: Microsoft-Windows-TaskScheduler/Operational

* Event-driven via `EvtSubscribe` (wevtapi), which also gives the events from
  before; the last record number is where to go on.
* Events of a run, as recorded on Windows Server 2025 on 2027-01-01. The
  instance is in `InstanceId`, or `TaskInstanceId` for 200–203, 322 and
  327–330; 101 and 153 name no instance.
  * Success: 110 (triggered by a user; 107 on schedule, 117–125 by other
    triggers), 100 started, 200 action started, 201 action completed with its
    code, 102 completed. With several actions, the last code counts.
  * The program does not exist: 110, 203 with the error, 101. No 100 or 102.
  * Stopped by a user: 330, 201 with `0x800704C7`, 102, 111.
  * Time limit: 201 with `0x800704C7`, 102, and only then 329.
  * A launch ignored because the task runs: 110 of the new instance, then 322
    with the instance that is **still running**. `LastRunTime` moves to the
    ignored launch.
  * Definitions: 106 registered, 140 updated, 141 deleted, 142 disabled.
  * Not seen in the experiment, used as documented by Microsoft: 103, 111 alone,
    153 missed, 202, 323, 327, 328.
* **Codes in events are ambiguous.** An exit code `x` of 1 or more is reported as
  `HRESULT_FROM_WIN32(x)`: exit code 3 and the error "path not found" are both
  `0x80070003`. `LastTaskResult` keeps the original.
* `LastRunTime` has whole seconds and is less than a second before event 100.
* The channel is **disabled by default** on many installations ("History
  (disabled)" in Task Scheduler UI). Enabling it requires an administrator.
  Without it, only `LastRunTime` / `LastTaskResult` snapshots exist and short
  runs between polls are lost — Crontray MUST say so.
* Read access for standard users: yes. The access list of the channel lets every
  user who is signed in interactively read it (verified 2027-01-01). It is turned
  on with `wevtutil set-log <channel> /enabled:true`.
* Some fields, such as `ActionName` and `Path`, name programs. Crontray does not
  read them.

### 3.3 Desktop integration

* Tray: `Shell_NotifyIconW`; menu: `TrackPopupMenu`.
* Notifications: WinRT toast (`ToastNotificationManager`), which requires an
  AppUserModelID. A program without a package registers its name under
  `HKCU\Software\Classes\AppUserModelId` (verified 2027-01-01); the setup
  program also gives it to the Start-menu shortcut.

---

## 4. Capability Matrix (unprivileged user)

| Capability | cron | anacron | systemd timers | Task Scheduler |
| --- | --- | --- | --- | --- |
| List own tasks | Poll (`crontab -l`) | n/a | Event | Poll/Event |
| List system tasks | Event (files) | Event | Event | Partial (ACLs) |
| List other users' tasks | None | n/a | None (user units) | Partial |
| Next run | Computed | Computed (day) | Reported | Reported |
| Triggered | Log (needs journal group) | Log | Event | Event log* |
| Running | Log + PID correlation | Log | Event | Poll / Event log* |
| Completed | Log (PAM close) | Log | Event | Event log* / Poll |
| Exit code | Rarely (config) | Partial | Event | Event log* / last only |
| Confirmed success | Rarely | Partial | Yes | Event log* / last only |
| Missed | Derived only | Derived | Derived only | Event log* / counter |
| History before app start | Journal | Journal + spool date | Journal | Event log* |

`*` only when the Operational channel is enabled.

"Derived" means Crontray may infer it under the strict conditions of
Feature 6 (continuous evidence coverage, host awake, grace period elapsed).

---

## 5. Implications for the Design

1. Capability must be a first-class, per-provider and per-task value shown to
   the user (Feature 2, Feature 12).
2. The normalized model needs `Availability<T>` and evidence-bearing results;
   a single "status" string is insufficient.
3. Execution evidence is often a separate source from the scheduler
   (journal, event log). The `EvidenceSource` port is distinct from
   `SchedulerProvider`.
4. Attribution can be ambiguous (cron); ambiguity is a modelled outcome.
5. Polling is unavoidable for: own crontab, Windows
   without the Operational log. Each is justified in its feature plan.
6. Linux delivers the richest unprivileged visibility through systemd; cron
   visibility depends on journal group membership.
