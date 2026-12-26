# SECTION 2: PLAN - Settings and about

## Required context
Constitution; ADR 0002; Features 1, 6, 8, 11.

## Architecture impact
```text
src/app/settings.rs              # Settings fields + validate()
src/app/use_cases/apply_settings.rs   # validate → apply to engine/store/notifications → save
src/app/autostart.rs             # Linux XDG autostart entry (cfg linux)
src/ui/settings.rs, src/ui/gtk/settings_page.rs
src/ui/about.rs                  # extended
src/tray/menu.rs                 # Pause/Resume entry
```

## Data model changes
`Settings { retention_days: RetentionDays, max_executions: MaxExecutions, notifications: NotificationPreferences, own_crontab_interval: PollInterval, paused: bool, start_at_login: bool, log_level: LogLevel, extra: toml::Table }` with range-checked newtypes.

## Interfaces
```rust
impl Settings { pub fn validate(&self) -> Result<(), Vec<SettingError>>; }
pub async fn apply_settings(new: Settings, deps: &AppDeps) -> ApplyOutcome;   // Applied { saved: bool } | Rejected(errors)
pub async fn preview_retention(new: &RetentionPolicy, store: &dyn ExecutionStore) -> Result<u64, StoreError>;   // ExecutionStore::count_removed_by
AppCommand::{PauseMonitoring, ResumeMonitoring, ApplySettings(Settings), ResetSettings}
```

## Platform sources and permissions
The Crontray directory (`~/.crontray`) and, for start at login only, the desktop's autostart directory.

## Dependencies
None new.

## Testing strategy
- Unit: validation ranges, view model, autostart file content.
- Contract: apply_settings end-to-end (engine interval change, retention preview + prune, pause persistence) with temp dirs and a real history log.
- Manual: XFCE "Session and Startup" shows the entry; login starts Crontray in the tray.

## Security and performance constraints
- Autostart `Exec` uses the absolute path of the current executable, quoted per the Desktop Entry spec.
- No settings value is logged except the log level.

## Tasks

### Task 1: Settings model and validation
**What to build:** Newtypes, ranges, defaults, reset keeping unknown keys.
**Files likely affected:** `src/app/settings.rs`
**Contract scenarios:** CT-SET-02, CT-SET-10, CT-SET-12
**Dependencies:** Feature 1
- [ ] Write failing tests
- [ ] Implement
- [ ] Refactor

### Task 2: Applying and saving
**What to build:** `apply_settings`, live application to engine/store/notifier, save failure handling, retention preview.
**Files likely affected:** `src/app/use_cases/apply_settings.rs`
**Contract scenarios:** CT-SET-03, CT-SET-04, CT-SET-05, CT-SET-15
**Dependencies:** Task 1, Features 6, 8, 11
- [ ] Write failing contract tests
- [ ] Implement
- [ ] Refactor

### Task 3: Pause/resume entry and persistence
**What to build:** Tray entry and persisted paused state.
**Files likely affected:** `src/tray/menu.rs`, `src/app/mod.rs`
**Contract scenarios:** CT-SET-06, CT-SET-07
**Dependencies:** Task 2
- [ ] Write failing tests
- [ ] Implement
- [ ] Refactor

### Task 4: Start at login (Linux)
**What to build:** Autostart entry create/remove with ownership check.
**Files likely affected:** `src/app/autostart.rs`
**Contract scenarios:** CT-SET-08, CT-SET-09, CT-SET-14
**Dependencies:** Task 2
- [ ] Write failing tests in temp config dirs
- [ ] Implement
- [ ] Manual XFCE login check

### Task 5: Pages
**What to build:** GTK settings page, About extensions, tray Settings entry appears.
**Files likely affected:** `src/ui/settings.rs`, `src/ui/about.rs`, `src/ui/gtk/settings_page.rs`
**Contract scenarios:** CT-SET-13, CT-SET-16
**Dependencies:** Tasks 3, 4
- [ ] Write failing view-model tests
- [ ] Implement
- [ ] Refactor; gates green

## Review checkpoint
All assumptions below are answered; the last one on 2026-12-24.

## Assumptions to review
1. Assumption: Start at login is off by default — Impact: MEDIUM
   Assumption answer: Confirmed (2026-12-07).
2. Assumption: An existing autostart entry not written by Crontray is never overwritten — Impact: LOW
   Assumption answer: Confirmed (2026-12-07).
3. Assumption: Start at login on Linux may create the desktop's XDG autostart file, only while the option is on; it is the only exception to keeping every file under `~/.crontray/` — Impact: HIGH
   Assumption answer: Confirmed (2026-12-24).
