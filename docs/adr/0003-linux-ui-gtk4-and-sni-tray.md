# ADR 0003: Linux UI with GTK4 and a StatusNotifierItem tray

- Status: Accepted
- Date: 2026-11-30

## Context

The brief targets every popular Linux desktop through StatusNotifierItem,
prefers GTK4 and zbus, and requires a native look. XFCE is the initial
development and manual-test desktop only; other desktops are verified
incrementally. GTK4 removed `GtkStatusIcon`, so the tray must be
implemented outside GTK. XFCE's panel supports SNI via its Status Tray plugin;
KDE supports it natively; GNOME needs the AppIndicator extension.

## Decision

- Tray: StatusNotifierItem + `com.canonical.dbusmenu`, implemented with the
  `ksni` crate (pure Rust, zbus-based) instead of a
  hand-written zbus SNI implementation (revisit if ksni lags zbus versions).
  `ItemIsMenu = true`; icon by name from the installed theme path plus
  embedded pixmaps as fallback.
- Windows (dashboard, tasks, history, logs, settings, about): GTK4 via
  `gtk4-rs`, plain GTK (no libadwaita) to follow the user's GTK theme on any desktop.
- The window is created lazily on first open and destroyed on close; the
  process stays alive in the tray.
- Single instance per user through the lock file of Feature 1. `GtkApplication`
  with the D-Bus application id `io.github.gddario.Crontray` lets a second
  launch in the same session activate the existing instance.
- View models are toolkit-free (`ui/*.rs`), so Windows can reuse
  them with a different view layer (decided in Features 14 and 15).
- If no `StatusNotifierWatcher` is present, Crontray opens the dashboard
  window and shows a persistent notice explaining that no compatible tray host
  was found and how to add one (XFCE Status Tray plugin, GNOME extension).

## Consequences

- No dependency on libappindicator/GTK3.
- Two event loops (GTK main loop, Tokio runtime) bridged by channels
  (`architecture.md` §6).
- Visual integration on each desktop is verified manually (`@manual`
  scenarios in Feature 5).
