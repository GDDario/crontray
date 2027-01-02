# Crontray

**Universal scheduler monitor — a lightweight system tray app that shows what your operating system's schedulers are running, and whether it actually worked.**

Crontray watches the schedulers that already exist on your machine — cron, anacron and systemd timers on Linux, and Task Scheduler on Windows — regardless of who created the tasks. It lists every task it can see, follows their executions, keeps a history, and turns its tray icon green, yellow, red, or gray accordingly.

Crontray is **not** a scheduler. It never runs, edits, enables, or deletes tasks, and it runs without administrator rights. When the operating system hides something from an ordinary user, Crontray tells you what is hidden and why instead of guessing. The only thing it ever offers to change is on Windows: turning on the task history that Windows keeps, which needs an administrator once.

> **Status:** early development. On **Windows**, Crontray shows the tasks of Task Scheduler and their runs, and has a tray icon, a menu, a task list, notifications, start at login, and a setup program. It has no history or settings page yet, and it forgets which failures you marked as seen when it exits. On **Linux**, only the application foundation (Feature 1) works: it starts, runs once per user, logs, and exits, and shows no tasks yet.

## What the tray colors mean

| Icon | Meaning |
| --- | --- |
| 🟢 check | All monitored tasks are healthy |
| 🟡 clock | A task is running or needs attention |
| 🔴 cross | A task failed (until a later run succeeds or you acknowledge it) |
| ⚪ dash | Monitoring is paused, starting, or no scheduler is available |

"Healthy" never means "assumed fine": a run is counted as successful only when the system reported success. Runs whose result the scheduler does not record (common for cron) are shown as *unverified*.

## Supported schedulers (planned)

| OS | Schedulers | First delivered in |
| --- | --- | --- |
| Linux (popular desktops via StatusNotifierItem: KDE Plasma, GNOME with SNI extension, XFCE, more added incrementally) | cron, `/etc/cron.d`, periodic directories, anacron, systemd timers (system and user) | Phases 1–3 |
| Windows 10/11 | Task Scheduler | Phase 4 |

What can actually be observed on each platform, and what needs extra permissions, is documented in [`docs/spec/project/platform-analysis.md`](docs/spec/project/platform-analysis.md) §4.

## Roadmap

| Phase | Feature | Folder |
| --- | --- | --- |
| 1 | Application foundation | `docs/spec/features/FEATURE 1 - application foundation` |
| 1 | Scheduler abstraction and task model | `FEATURE 2 - scheduler abstraction and task model` |
| 1 | Linux cron and anacron discovery | `FEATURE 3 - linux cron and anacron discovery` |
| 1 | Linux systemd timer discovery | `FEATURE 4 - linux systemd timer discovery` |
| 1 | Linux tray interface | `FEATURE 5 - linux tray interface` |
| 2 | Execution monitoring engine | `FEATURE 6 - execution monitoring engine` |
| 2 | Linux execution evidence | `FEATURE 7 - linux execution evidence` |
| 2 | Execution history log | `FEATURE 8 - execution history log` |
| 2 | Dashboard and task views | `FEATURE 9 - dashboard and task views` |
| 3 | Execution history and logs | `FEATURE 10 - execution history and logs` |
| 3 | Desktop notifications | `FEATURE 11 - desktop notifications` |
| 3 | Permissions and read-only safety | `FEATURE 12 - permissions and read-only safety` |
| 3 | Settings and about | `FEATURE 13 - settings and about` |
| 4 | Windows Task Scheduler support | `FEATURE 14 - windows task scheduler support` |
| 5 | Performance and release | `FEATURE 15 - performance and release` |

## Where Crontray keeps its data

Crontray uses no database. Everything is in one owner-only directory in your
home, `~/.crontray/` (Windows: `%USERPROFILE%\.crontray\`), except the autostart
entry that Linux desktops need while start at login is on, and on Windows two
entries in your part of the registry: start at login, and the name shown above
notifications. If you make
`settings.toml` a link to your own file, Crontray saves to that file:

| File | Purpose |
| --- | --- |
| `~/.crontray/history.log` | Execution history: plain text, one record per line, kept for the configured retention |
| `~/.crontray/history-<UTC time>.log` | Only if another file replaced `history.log` while Crontray was running: that file, kept unchanged. Crontray never deletes it and retention does not apply, so remove it yourself |
| `~/.crontray/settings.toml` | Settings |
| `~/.crontray/logs/crontray.log` | Crontray's own diagnostic log (rotated) |
| `~/.crontray/crontray.lock` | Empty; makes sure only one Crontray runs per user. Crontray does not run without it |
| `~/.config/autostart/io.github.gddario.Crontray.desktop` | Only on Linux, and only while start at login is on |

Exit Crontray before you edit `history.log`. Many editors save by putting a new
file in place of the old one, and a running Crontray then starts a new history.

Command lines, environment values, and process output are never written to any
of these files. Only the program name of a cron job (for example `pg_dump`) is
kept, because it is the task's name. To remove all Crontray data, turn off start at login,
exit Crontray, and delete `~/.crontray/`.

## How this project is built

Crontray follows **Spec → Plan → Contract** development with contract-driven TDD:

- `spec.md` — requirements (`REQ-…`), business rules, edge cases.
- `plan.md` — design decisions, ordered tasks with checklists, assumptions awaiting review.
- `contract.md` — Given/When/Then acceptance scenarios (`CT-…`) written to the GWT design principles; every scenario is bound to a test named after it.

Start with:

- [`docs/spec/project/constitution.md`](docs/spec/project/constitution.md) — non-negotiable principles (including the truthfulness rules)
- [`docs/spec/project/architecture.md`](docs/spec/project/architecture.md) — modules, boundaries, concurrency, budgets
- [`docs/spec/project/conventions.md`](docs/spec/project/conventions.md) — Rust conventions and the GWT contract principles (§17)
- [`docs/spec/project/platform-analysis.md`](docs/spec/project/platform-analysis.md) — native scheduler APIs and what is observable
- [`docs/spec/project/threat-model.md`](docs/spec/project/threat-model.md)
- [`docs/adr/`](docs/adr/) — architecture decisions

### Installing on Windows

The setup program `Crontray-<version>-x64-setup.exe` needs Windows 10 (1809) or
later. There is no release yet: each run of the CI workflow has one as the
artifact `crontray-windows-setup`. It is not signed, so Windows SmartScreen warns
about it. It asks for whom to install:

- **only for you**, without an administrator;
- **for all users**, as administrator.

Windows records the runs of tasks only while its *task history* is on, and it is
off by default. Without it, Crontray looks every 30 seconds and sees only the
last run of each task. There are three ways to turn it on, and each needs an
administrator once:

- during setup (already selected when you install as administrator);
- **Turn on task history…** in the menu of the Crontray icon, which is there only
  while it is off;
- start Crontray as administrator once: it then turns it on by itself.

Crontray itself does not need an administrator afterwards. Removing Crontray
leaves task history on; to turn it off, choose *Disable All Tasks History* in Task
Scheduler.

Which problems you are told of can be set in `settings.toml`. All are on unless
the file says otherwise:

```toml
[notifications]
failure = true
unexpected_termination = true
missed_run = true
scheduler_error = true
```

### Building on Windows

You need Rust with the MSVC toolchain, `pkg-config`, and the GTK4 development
files for MSVC, for example a [gvsbuild](https://github.com/wingtk/gvsbuild/releases)
release, which contains both. With it unpacked in `C:\gtk`, in PowerShell:

```powershell
$env:PKG_CONFIG_PATH = 'C:\gtk\lib\pkgconfig'
$env:LIB = "C:\gtk\lib;$env:LIB"
$env:PATH = "C:\gtk\bin;$env:PATH"
cargo run --release
```

The program needs the GTK libraries when it runs, either in the `PATH` or next
to `crontray.exe`. To make the setup program, install
[Inno Setup](https://jrsoftware.org/isinfo.php) 6.3 or later and run, with
PowerShell 7:

```powershell
packaging\windows\package.ps1 -Program target\release\crontray.exe -Gtk C:\gtk -Output dist -Compiler 'C:\Program Files (x86)\Inno Setup 6\ISCC.exe'
```

Installation, permission, and troubleshooting guides are delivered by Feature 15.

## Security

See [`SECURITY.md`](SECURITY.md).
