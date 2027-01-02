# SECTION 2: PLAN - Permissions and read-only safety

## Required context
Constitution §8; ADR 0005; `threat-model.md`; `platform-analysis.md` §4; Features 3, 4, 7, 9.

## Architecture impact
```text
src/core/command.rs            # AllowedCommand enum + CommandRunner (the only process-spawning code in the crate)
src/scheduler/capabilities.rs  # AccessHint rendering per platform/distro
src/app/use_cases/permission_report.rs
src/ui/permissions.rs, src/ui/gtk/permissions_page.rs
src/scheduler/linux/systemd_bus.rs  # method allow-list wrapper
tests/no_process_spawn.rs      # static guard
tests/read_only_guard.rs       # static guard
```

## Data model changes
- `PermissionReport { entries: Vec<PermissionEntry { integration, visible: Vec<Capability>, hidden: Vec<(Capability, Unavailable)>, hint: Option<AccessHint> }>, elevated_warning: bool }`
- `AppWarning::RunningElevated`.
- `AppWarningKind` gains kinds for a diagnostic log that stopped being written and for a failed background task (REQ-PRM-011). Feature 1 leaves both out of application state: it logs a failed background task and says nothing about failed log writes.

## Interfaces
```rust
pub enum AllowedCommand { OwnCrontab }
pub struct CommandRunner; impl CommandRunner { pub async fn run(&self, cmd: AllowedCommand) -> Result<BoundedOutput, RunError>; }
pub fn permission_report(state: &AppState, platform: &PlatformInfo) -> PermissionReport;   // pure
```

## Platform sources and permissions
Linux: `getuid`/`geteuid`, `getgroups`, `/etc/os-release`. Windows equivalents in Feature 14.

## Dependencies
None new (`syn` already a dev-dependency for guards).

## Testing strategy
- Static guards (unit level, run in every `cargo test`):
  - `no_process_spawn`: fails if `std::process::Command`, `tokio::process::Command`, `libc::exec*`, `posix_spawn`, or `ShellExecute*` appear outside `src/core/command.rs`.
  - `read_only_guard`: fails if `OpenOptions` with `write/append/create/truncate` appears in `src/scheduler/`; fails if a D-Bus/COM method outside the allow-list is referenced in adapters.
  - `no_elevation`: fails if `pkexec`, `sudo`, `runas`, `AuthorizationExecuteWithPrivileges`, `ShellExecute` with "runas", or polkit `CheckAuthorization` appear anywhere but in `src/admin/` (ADR 0008). Delivered with Feature 14 as `ct_prm_04_no_elevation_guard` in `tests/architecture.rs`.
- Unit: `CommandRunner` with test binaries in a temp dir (timeout, output cap, env cleared, symlink resolution).
- Contract: permission report from MockProvider capabilities; access re-check on refresh with a fake file system flipping permissions.

## Security and performance constraints
- `CommandRunner` uses `Command::new(abs_path).args(FIXED).env_clear().env("LC_ALL","C")`, `stdin(null)`, `kill_on_drop(true)`.

## Tasks

### Task 1: Static guards
**What to build:** The three guard tests with violating fixtures.
**Files likely affected:** `tests/no_process_spawn.rs`, `tests/read_only_guard.rs`, `tests/no_elevation.rs`, fixtures
**Contract scenarios:** CT-PRM-01, CT-PRM-04, CT-PRM-05
**Dependencies:** Feature 1
- [ ] Write the guards and fixtures proving they detect violations
- [ ] Make the real tree pass (move any spawning into `core/command.rs`)
- [ ] Refactor

### Task 2: Command runner hardening
**What to build:** Allow-list, absolute path and symlink checks, env clearing, timeout, output cap.
**Files likely affected:** `src/core/command.rs`
**Contract scenarios:** CT-PRM-02, CT-PRM-03
**Dependencies:** Task 1
- [ ] Write failing tests
- [ ] Implement
- [ ] Refactor

### Task 3: Remote method allow-list
**What to build:** Wrapper restricting systemd/logind/notification calls.
**Files likely affected:** `src/scheduler/linux/systemd_bus.rs`
**Contract scenarios:** CT-PRM-06
**Dependencies:** Task 1
- [ ] Write failing tests
- [ ] Implement
- [ ] Refactor

### Task 4: Permission report, labels, elevated warning
**What to build:** `permission_report`, hints per distro, page, "Permission required" links, link from the dashboard banner, root warning, notices for problems with Crontray's own operation.
**Files likely affected:** `src/app/use_cases/permission_report.rs`, `src/ui/permissions.rs`, `src/ui/dashboard.rs`, `src/ui/gtk/permissions_page.rs`
**Contract scenarios:** CT-PRM-07, CT-PRM-08, CT-PRM-09, CT-PRM-13, CT-PRM-14
**Dependencies:** Task 2
- [ ] Write failing tests
- [ ] Implement
- [ ] Refactor

### Task 5: Runtime access changes and isolation
**What to build:** Re-check on Refresh and on access errors; degrade/recover; error logging once per state change.
**Files likely affected:** `src/monitor/engine.rs`, adapters
**Contract scenarios:** CT-PRM-10, CT-PRM-11, CT-PRM-12
**Dependencies:** Task 4
- [ ] Write failing contract tests
- [ ] Implement
- [ ] Refactor; gates green

## Review checkpoint
Reviewed 2026-12-07: all assumptions below are answered.

## Assumptions to review
1. Assumption: When started as root/Administrator, Crontray warns and continues read-only instead of refusing to start — Impact: MEDIUM
   Assumption answer: Confirmed (2026-12-07).
2. Assumption: A task whose definition becomes unreadable is kept with "permission required" rather than reported removed — Impact: MEDIUM
   Assumption answer: Confirmed (2026-12-07).
