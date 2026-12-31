# ADR 0007: Windows UI with a GTK4 window and a native tray

- Status: Accepted
- Date: 2026-12-31 (the choice of toolkit was confirmed on 2026-12-07, Feature 14, assumption 1)

## Context

On Windows, Crontray needs a tray icon with a menu, notifications, and the same
windows as on Linux. The view models are toolkit-free (ADR 0003), so only the
views are open. The options were:

- (a) GTK4 on Windows: reuses `ui/gtk`, looks less native, and needs the GTK
  libraries next to the program.
- (b) Native views (Win32 or WinUI) over the same view models: a second view
  layer to write and maintain for every page.
- (c) A cross-platform toolkit for both systems: replaces what ADR 0003 decided.

Crontray spends most of its life as a tray icon with no window open.

## Decision

- **Windows and pages: GTK4**, from the same `ui/gtk` views as Linux.
- **Tray and menu: native**, with `Shell_NotifyIconW` and `TrackPopupMenu`, on a
  thread of their own with a message loop. **Notifications: native** toasts.
- **GTK starts with the first window, not with Crontray.** It runs on its own
  thread, and stays loaded after the window is closed, because GTK cannot be
  started twice in one process.
- **The GTK libraries are loaded when they are first called** (`/DELAYLOAD`, set
  in `build.rs`). GLib and GObject are not, because the program reads data of
  GObject, which Windows cannot load late.
- The release program has no console. A failure to start is shown in a message
  box when there is no standard error to write to.

## Consequences

- One view layer for both systems.
- A build needs the GTK4 development files for MSVC, and an installation needs
  the GTK libraries (Feature 15).
- Without delayed loading, Windows loaded all of GTK at startup even though no
  window was shown: 1.9 s of processor time and 42 MB instead of 0.1 s and
  21 MB (release build, 2026-12-31).
- Once a window was opened, GTK's memory (about 150 MB with the default
  renderer) is not returned when it is closed. This is above the budgets of
  `architecture.md`; reducing it is part of Feature 15.
- Revisit option (b) if the look, the memory, or the size of the GTK libraries
  is not acceptable.
