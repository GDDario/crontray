# System Architecture

## 1. Purpose

This document defines Crontray's architecture, module boundaries, dependency
rules, concurrency model, and resource budgets.

All specifications, plans, contracts, tests, and production code MUST comply
with it unless a feature plan demonstrates that a simpler structure is more
appropriate and records that decision in an ADR.

Platform facts that shape this architecture are in
`docs/spec/project/platform-analysis.md`.

---

## 2. Overview

Crontray is a single Rust binary that observes native OS schedulers, normalizes
what they report into one domain model, records execution history in a
plain-text log file, and
presents it through a system tray icon and a small window.

It is organized as a ports-and-adapters (hexagonal) design with a layered
presentation on top:

```text
┌──────────────────────────── Presentation ────────────────────────────┐
│  tray/ (status icon + menu)        ui/ views (GTK4 on Linux)         │
│                │                          │                          │
│                └────────► ui view models ◄┘   (toolkit-free)         │
└────────────────────────────────┬─────────────────────────────────────┘
                                 │ commands ↓   snapshots ↑
┌─────────────────────────── Application ──────────────────────────────┐
│  app/ (composition root, use cases, AppState store, settings)        │
│  monitor/ (engine: event intake → reducer → history log → publish)   │
└────────────────────────────────┬─────────────────────────────────────┘
                                 │ depends on ports (scheduler/traits.rs)
┌───────────────────────────── Domain ─────────────────────────────────┐
│  scheduler/models.rs   monitor/events.rs   monitor/reducer.rs        │
│  status derivation, aggregation, Availability<T>, Evidence           │
└────────────────────────────────▲─────────────────────────────────────┘
                                 │ implement ports
┌──────────────────────────── Adapters ────────────────────────────────┐
│ scheduler/linux/*  scheduler/windows/*                               │
│ history/ (log file)  notifications/*   platform file/IPC services    │
└──────────────────────────────────────────────────────────────────────┘
```

Commands flow down; state flows up as immutable snapshots.

---

## 3. Module Map

```text
src/
├── main.rs                 # parse args, init tracing, call app::run()
├── lib.rs                  # re-exports modules for integration tests
├── app/
│   ├── mod.rs              # composition root: builds adapters, wires everything
│   ├── state.rs            # AppState snapshot + store (watch channel)
│   ├── events.rs           # AppCommand (UI intents) and AppEvent (notifications to UI)
│   ├── settings.rs         # Settings model, load/save, defaults
│   ├── paths.rs            # Crontray directory (~/.crontray) and logs/, owner-only creation, file checks
│   ├── instance.rs         # one Crontray per user: lock file, activation
│   ├── lifecycle.rs        # runtime, background work, termination signals, shutdown
│   ├── diagnostics.rs      # diagnostic log setup
│   ├── autostart.rs        # start at login
│   ├── options.rs          # what the user switches in the tray menu
│   ├── notify.rs           # shows the problems that the policy lets through
│   └── use_cases/          # one file per application operation
├── core/                   # shared kernel: clock and id ports, logging; never imports app
│   ├── clock.rs            # clock port and providers
│   ├── ids.rs              # identifier port and providers
│   └── logging.rs          # diagnostic logging setup
├── tray/
│   ├── mod.rs              # TrayController: snapshot → icon + menu; menu → AppCommand
│   ├── icon.rs             # OverallStatus → icon asset + tooltip text
│   ├── menu.rs             # menu model (toolkit-free)
│   ├── sni.rs              # SNI binding (cfg linux)
│   └── windows.rs          # notification area binding (cfg windows)
├── ui/
│   ├── mod.rs              # window lifecycle on the UI thread
│   ├── dashboard.rs        # DashboardViewModel
│   ├── tasks.rs            # TaskListViewModel (all / running / failed)
│   ├── history.rs          # HistoryViewModel
│   ├── logs.rs             # LogViewModel
│   ├── settings.rs         # SettingsViewModel
│   └── gtk/                # GTK4 views (Linux and Windows, ADR 0007); one file per screen
├── scheduler/
│   ├── mod.rs              # provider registry
│   ├── traits.rs           # SchedulerProvider, EvidenceSource, ports
│   ├── models.rs           # ScheduledTask, TaskExecution, Availability, Evidence…
│   ├── capabilities.rs     # ProviderCapabilities, ProviderHealth, restrictions
│   ├── mock.rs             # MockProvider (cfg test / feature "mock-provider")
│   ├── linux/              # cfg(target_os = "linux")
│   │   ├── mod.rs
│   │   ├── cron.rs         # crontab discovery (I/O)
│   │   ├── cron_syntax.rs  # pure parser + next-run calculation
│   │   ├── anacron.rs
│   │   ├── systemd.rs      # timers via org.freedesktop.systemd1 (zbus)
│   │   └── journal.rs      # execution evidence from the systemd journal
│   ├── windows/            # cfg(target_os = "windows")
│   │   ├── mod.rs
│   │   ├── task_scheduler.rs  # Task Scheduler 2.0 COM
│   │   └── event_log.rs       # TaskScheduler/Operational subscription
├── monitor/
│   ├── mod.rs
│   ├── engine.rs           # async loop; owns providers' event streams
│   ├── events.rs           # SchedulerEvent (normalized observations)
│   ├── reducer.rs          # pure: (MonitorState, SchedulerEvent) → (MonitorState, Effects)
│   └── status.rs           # pure: task status + OverallStatus aggregation
├── history/
│   ├── mod.rs              # ExecutionStore port impl entry (history.log)
│   ├── format.rs           # pure: record ⇄ line encoding, header version
│   ├── writer.rs           # single owner task: append, pending queue, repair
│   ├── index.rs            # in-memory history restored from the file
│   └── compaction.rs       # retention + atomic rewrite
├── admin/                  # the one elevated action, ADR 0008
│   ├── mod.rs              # TaskHistorySwitch port
│   └── windows.rs          # runs wevtutil.exe as administrator
└── notifications/
    ├── mod.rs              # NotificationPolicy (pure: dedupe, rate limit, prefs)
    ├── linux.rs            # org.freedesktop.Notifications via zbus
    └── windows.rs
```

This is the target layout. Files appear only when the feature that needs them
is implemented (constitution §11).

---

## 4. Layers and Responsibilities

### 4.1 Domain

`scheduler/models.rs`, `scheduler/capabilities.rs`,
`monitor/events.rs`, `monitor/reducer.rs`, `monitor/status.rs`,
`notifications/mod.rs` (policy only).

* Pure Rust. No I/O, no async runtime types, no platform crates, no clock
  calls (time is passed in or read through the `Clock` port).
* Owns every truthfulness rule in constitution §4.
* Exhaustively unit-tested.

### 4.2 Ports

Traits implemented by adapters. The scheduler ports are in
`scheduler/traits.rs`. They use only domain types in their signatures, plus
`async-trait` and `CancellationToken` (`tokio-util`), because their operations
are asynchronous and cancellable. They never use a runtime, spawn a task, or do
I/O. Domain modules (§4.1) do not depend on them.

| Port | Purpose | Implemented by |
| --- | --- | --- |
| `SchedulerProvider` | Discover tasks, report capabilities, stream observations | cron, anacron, systemd, Task Scheduler, mock |
| `EvidenceSource` | Execution evidence that is not the scheduler itself (journal, event log) | journald, Windows event log |
| `ExecutionStore` | Record and query executions and task snapshots | history log file |
| `Notifier` | Show a desktop notification | freedesktop, WinRT toast |
| `Clock` | Current UTC time | system clock, fixed clock in tests |
| `IdGenerator` | UUIDv7 for new executions | `uuid` v7, sequential in tests |
| `LogReader` | Bounded, on-demand log lines for a task | journald, event log |

### 4.3 Application

`app/` and `monitor/engine.rs`.

* `app/mod.rs` is the only place that constructs concrete adapters.
* Use cases (`app/use_cases/`) represent user-meaningful operations
  (`RefreshAll`, `LoadDashboard`, `QueryHistory`, `AcknowledgeFailure`,
  `ApplySettings`, `PruneHistory`).
* The monitor engine runs on the async runtime, merges provider streams,
  feeds the reducer, executes its effects (record, notify, publish), and
  publishes `AppState` snapshots.

### 4.4 Presentation

* View models (`ui/*.rs`, `tray/menu.rs`) are toolkit-free and unit-tested.
  They turn `AppState` into display state (local-time formatting, labels for
  unavailable values, filters) and turn user input into `AppCommand`s.
* Views (`ui/gtk/`, SNI binding in `tray/`) only render and forward input.

### 4.5 Adapters

* One adapter per native source. Adapters translate native data into domain
  types and native failures into typed errors (`ProviderError`).
* Pure parsing (crontab lines, unit properties, event XML)
  lives in functions that take bytes/values and are tested with fixtures
  without touching the system.
* Adapters MUST NOT decide task status or execution results beyond mapping the
  evidence they read; the reducer decides.

---

## 5. Dependency Rules

Allowed:

```text
ui/gtk views     → ui view models
tray binding     → tray menu model
ui, tray         → app (commands, state)
app              → monitor, scheduler (ports + models), history (port), notifications (port)
monitor          → scheduler (models, ports)
adapters         → scheduler (models, ports)
history          → scheduler (models)
```

Forbidden:

```text
scheduler/models, monitor/reducer, monitor/status → any adapter, history, ui, tray, tokio, zbus, gtk
ui, tray         → adapters, history
adapters         → ui, tray, app, monitor/engine, history
history          → ui, tray, adapters
any module       → platform modules of another OS
```

An architecture test (`tests/architecture.rs`) scans `use crate::` paths and
fails on forbidden edges. When boundaries need compile-time enforcement, the
crate MAY be split into a workspace (ADR required).

---

## 6. Concurrency Model

```text
Main thread:      GTK main loop (Linux UI) — never blocks
Windows UI:       a thread for the tray icon and its menu; a thread for GTK, started with the first window (ADR 0007)
Runtime threads:  Tokio multi-thread runtime (2 workers max) — engine, D-Bus, journal, history writer
Exit requests:    received on the main thread, not on a runtime worker, so blocked background work cannot delay them
Tray:             SNI service on the runtime (zbus), menu actions → AppCommand channel
Blocking pool:    spawn_blocking for history file I/O, file reads, COM calls (Windows: dedicated thread)
```

* UI → application: `AppCommand` over a bounded `tokio::sync::mpsc` channel.
* Application → UI/tray: `AppState` over `tokio::sync::watch`; the UI side
  bridges into the GTK main context with `glib::MainContext::spawn_local`.
* Providers → engine: `SchedulerEvent` over a bounded mpsc per provider.
  Backpressure drops nothing silently: overflow triggers a full resync of that
  provider and is logged.
* All public adapter operations are cancellable and have timeouts.

---

## 7. Data Flow

```text
native source ──observe──► adapter ──SchedulerEvent──► engine
                                                          │
                                       reducer(state, event) → (state', effects)
                                                          │
                       ┌──────────────────┬───────────────┼────────────────┐
                       ▼                  ▼               ▼                ▼
                 ExecutionStore      NotificationPolicy  AppState publish  tracing
                 (history.log)       → Notifier          → tray + ui
```

The reducer is deterministic: the same event sequence always yields the same
state and effects. This is what makes the monitoring rules testable without a
real scheduler.

---

## 8. Platform Isolation

* Platform modules are gated with `#[cfg(target_os = "...")]` at the `mod`
  declaration.
* Platform crates are declared under `[target.'cfg(...)'.dependencies]` in
  `Cargo.toml`.
* Shared interfaces use domain types only; platform details travel in
  `PlatformMetadata`, a typed enum with one variant per scheduler kind.
* `cargo check --target <triple>` for every supported OS is a CI gate.

---

## 9. Identifiers

* `TaskId` is deterministic and derived from the scheduler's own identity
  (see Feature 2), so the same task keeps its id across restarts.
* `ExecutionId` is a UUIDv7 (RFC 9562) generated through the injected
  `IdGenerator`.
* Every timestamp is UTC internally (`UtcTimestamp`); conversion to local time
  happens only in view models.

---

## 10. Storage and Files

All of Crontray's files live in one directory in the user's home: the
**Crontray directory**. XDG base directories and `%APPDATA%`/`%LOCALAPPDATA%`
are deliberately not used.

| What | Linux | Windows |
| --- | --- | --- |
| Crontray directory | `~/.crontray/` | `%USERPROFILE%\.crontray\` |
| Execution history | `~/.crontray/history.log` | `%USERPROFILE%\.crontray\history.log` |
| Settings | `~/.crontray/settings.toml` | `%USERPROFILE%\.crontray\settings.toml` |
| Diagnostic log | `~/.crontray/logs/crontray.log` (rotated) | `%USERPROFILE%\.crontray\logs\crontray.log` (rotated) |
| Single-instance lock (empty) | `~/.crontray/crontray.lock` | `%USERPROFILE%\.crontray\crontray.lock` |

`~` is `$HOME`; when `$HOME` is unset or empty, the home directory from the
user account database is used. On Windows the home is the user profile folder.
Crontray writes outside the Crontray directory in three cases only: the optional
start-at-login entry, whose location is fixed by the desktop or OS (Feature 13,
Feature 14); on Windows, the name of Crontray for notifications
(`HKCU\Software\Classes\AppUserModelId`), without which they are not shown; and
a settings file that the user made a link, which is saved where
the link leads (Feature 1).

There is no database. Directories are created owner-only (0700 / owner ACL),
files 0600. See ADR 0002.

---

## 11. Resource Budgets

Measured on the reference machine (Linux, XFCE, 500 tasks, 30 days of history)
in a release build. Feature 15 owns the measurement harness.

| Metric | Budget |
| --- | --- |
| Resident memory, idle, window closed | ≤ 40 MiB |
| Resident memory, window open | ≤ 120 MiB |
| CPU while idle (no scheduler activity) | < 0.5 % average over 10 min |
| Wake-ups while idle | No polling loop shorter than 30 s |
| Time to tray icon visible after launch | ≤ 1.5 s |
| Initial discovery of 500 tasks | ≤ 2 s |
| UI frame blocked by I/O | never (all I/O off the main thread) |

---

## 12. Architecture Summary

```text
View → ViewModel → AppCommand → Use case / Engine → Port → Adapter → OS
OS → Adapter → SchedulerEvent → Reducer → AppState → ViewModel → View
```

Each component has one primary responsibility:

```text
Adapter    → read one native source truthfully
Reducer    → decide state from evidence, deterministically
Engine     → move events and effects between ports
Store      → append, restore, compact, and query the history log
ViewModel  → turn state into display state and input into commands
View       → render and forward input
```
