# SECTION 2: PLAN - Linux tray interface

## Required context
Constitution, `architecture.md` (§4.4, §6), `conventions.md` (§10), `platform-analysis.md` §2.4, ADR 0003. Features 1–4 complete (discovery feeds the task list).

## Architecture impact
```text
src/monitor/status.rs      # OverallStatus::derive (pure) — added here, extended by Feature 6
src/tray/icon.rs           # OverallStatus → IconSpec { name, pixmaps, tooltip }
src/tray/menu.rs           # MenuModel (pure) from AppState + delivered pages; MenuAction → AppCommand
src/tray/sni.rs            # ksni binding (cfg linux): render IconSpec/MenuModel, watcher presence
src/ui/mod.rs              # GtkApplication, window shell, page routing, notices
src/ui/tasks.rs            # TaskListViewModel (basic list; extended in Feature 9)
src/ui/about.rs            # AboutViewModel
src/ui/gtk/{window.rs,tasks_page.rs,about_page.rs}
src/app/state.rs           # AppState gains tasks, provider health, paused/starting, refresh_in_progress
src/app/events.rs          # AppCommand::{OpenPage(Page), Refresh, Exit}
assets/icons/              # crontray-{ok,busy,failed,off}.svg + PNG 16–48
```
The activation part of Feature 1's single instance moves from zbus to `GtkApplication` (same application id); its lock file stays. A second launch that has nothing to bring forward, for example from another graphical session, shows "Crontray is already running" in a small window before it exits. A startup failure, and closing because the lock was lost (REQ-FND-014), are shown in the same kind of window, because nobody reads standard error when Crontray is started from the desktop. CT-FND-02, CT-FND-03, and CT-FND-19 must stay green.

Before Feature 6 exists, the engine only performs discovery: tasks are Idle/Disabled/Attention, so red never occurs; that is correct, not a placeholder.

## Data model changes
- `OverallStatus { level: Gray|Red|Yellow|Green, reason: StatusReason, counts: StatusCounts, degraded: Vec<SchedulerKind> }`
- `Page { Dashboard, AllTasks, Running, Failed, History, Logs, Settings, About }`; `DeliveredPages` set compiled in.
- `AppNotice::NoTrayHost`.

## Interfaces
```rust
pub fn derive(tasks: &[TaskStatusView], providers: &[ProviderHealthView], flags: MonitorFlags) -> OverallStatus;  // pure
pub fn icon_for(status: &OverallStatus) -> IconSpec;                                                              // pure
pub fn build_menu(state: &AppState, pages: &DeliveredPages) -> MenuModel;                                        // pure
pub struct TrayController { /* owns ksni handle; subscribes to watch<AppState>; dedupes IconSpec */ }
```

## Platform sources and permissions
Session bus: `org.kde.StatusNotifierWatcher` (presence + `NameOwnerChanged` to detect hosts appearing), SNI object, `com.canonical.dbusmenu`. GTK4 on the main thread.

## Dependencies
| Crate | Why |
| --- | --- |
| `ksni` | SNI + dbusmenu over zbus (ADR 0003) |
| `gtk4` | Linux window toolkit mandated by the brief |
| `resvg` (build-time only, via `build.rs`) | Render SVG icons to PNG sizes so pixmaps exist when the icon theme path is not honored |

## Testing strategy
- Unit: `derive` (table + property: never green when a failed unacknowledged task exists), `icon_for`, `build_menu`, tooltip text, view models.
- Contract: `TrayController` with a fake SNI sink (records sent icon/tooltip/menu) — dedupe and 1 s update.
- Manual (`@manual`): XFCE 4.18/4.20 Status Tray plugin, KDE Plasma 6, GNOME + AppIndicator extension, GNOME without extension, panel restart. Results recorded in this plan's verification log.

## Security and performance constraints
- dbusmenu labels and tooltip are plain text; GTK labels use `set_text`, never `set_markup` with external data.
- Tray process work ≤ 1 ms per state change; no timers while idle.
- Window created lazily; destroyed on close to return memory (budget: idle ≤ 40 MiB).

## Built with Feature 14
On 2026-12-31 the shared parts were built for Windows: the overall status, icon, tooltip, menu model, task list and About view models, and their GTK views. The checklists stay open, because nothing of it is connected on Linux yet. Differences:
- The icons are drawn by `tray/icon.rs` at the size that is needed, not rendered from SVG files at build time, so there is no `resvg` and no `assets/icons`. Linux may still need named icons for the icon theme.
- `WindowHost` (`ui/mod.rs`) and `TrayHost` (`tray/mod.rs`) are the ports to the toolkit and the tray of the system.

## Tasks

### Task 1: Overall status derivation
**What to build:** `OverallStatus::derive` with precedence and neutral statuses.
**Files likely affected:** `src/monitor/status.rs`
**Contract scenarios:** CT-TRY-01, CT-TRY-02, CT-TRY-03
**Dependencies:** Feature 2
- [ ] Write failing tests (table + property)
- [ ] Implement
- [ ] Refactor

### Task 2: Icons and tooltip
**What to build:** SVG icon set with shapes, PNG renditions, `icon_for`, tooltip text builder with plain-text escaping and name limit.
**Files likely affected:** `assets/icons/*`, `build.rs`, `src/tray/icon.rs`
**Contract scenarios:** CT-TRY-04, CT-TRY-05, CT-TRY-13
**Dependencies:** Task 1
- [ ] Write failing tests (icon spec per status, sizes exist, tooltip content)
- [ ] Draw icons and implement
- [ ] Refactor

### Task 3: Menu model
**What to build:** `build_menu` with order, summary line, delivered-page filtering, refresh state.
**Files likely affected:** `src/tray/menu.rs`, `src/app/events.rs`
**Contract scenarios:** CT-TRY-08, CT-TRY-09, CT-TRY-12
**Dependencies:** Task 1
- [ ] Write failing tests
- [ ] Implement
- [ ] Refactor

### Task 4: SNI binding and tray controller
**What to build:** ksni service, dedupe, watcher detection, late host registration, `ItemIsMenu`.
**Files likely affected:** `src/tray/sni.rs`, `src/tray/mod.rs`, `tests/contract/try_contract.rs`
**Contract scenarios:** CT-TRY-06, CT-TRY-07, CT-TRY-14, CT-TRY-15
**Dependencies:** Tasks 2, 3
- [ ] Write failing contract tests with a fake sink and fake watcher
- [ ] Implement
- [ ] Refactor

### Task 5: Window shell, task list, About
**What to build:** `GtkApplication` (replacing Feature 1's zbus activation), window with navigation, AllTasks and About pages, no-tray notice.
**Files likely affected:** `src/ui/*`, `src/ui/gtk/*`, `src/app/mod.rs`
**Contract scenarios:** CT-TRY-10, CT-TRY-11, CT-TRY-16, CT-TRY-17
**Dependencies:** Task 4
- [ ] Write failing view-model tests and a contract test for page routing via commands
- [ ] Implement views
- [ ] Refactor; re-run CT-FND-02/03

### Task 6: Desktop verification
**What to build:** Manual verification on the listed desktops.
**Files likely affected:** this `plan.md` (verification log)
**Contract scenarios:** CT-TRY-18
**Dependencies:** Task 5
- [ ] XFCE 4.18+ Status Tray plugin: icon, colors, shapes, click opens menu, every entry works
- [ ] KDE Plasma 6
- [ ] GNOME with AppIndicator extension; GNOME without (notice shown)
- [ ] Panel restart re-registers icon

## Review checkpoint
Reviewed 2026-12-07: all assumptions below are answered.

## Assumptions to review
1. Assumption: Degraded monitoring does not change the tray color; it is always stated in tooltip and menu — Impact: HIGH (otherwise users without journal access see permanent yellow)
   Assumption answer: Confirmed (2026-12-07).
2. Assumption: Menu entries for pages not yet delivered are omitted — Impact: LOW
   Assumption answer: Confirmed (2026-12-07).
3. Assumption: Supported desktops are XFCE 4.18+, KDE Plasma 6, GNOME with an SNI extension — Impact: MEDIUM
   Assumption answer: Confirmed (2026-12-07).
4. Assumption: SVG icons are rendered to PNG at build time with `resvg` — Impact: LOW
   Assumption answer: Confirmed (2026-12-07), on the condition of better performance: met, because no SVG is rendered while the application runs.
5. Assumption: A failure clears from red when the task's next concluded execution succeeds, without acknowledgement — Impact: MEDIUM
   Assumption answer: Confirmed (2026-12-07).

## Verification log
| Date | Environment | Result |
| --- | --- | --- |
