# SECTION 2: PLAN - Performance and release

## Required context
All project documents; Features 1–14.

## Architecture impact
```text
benches/                          # Criterion: discovery, reducer, history restore and queries, filters
tools/perf/                       # synthetic scheduler (MockProvider-based, feature "mock-provider") + measurement script
fuzz/                             # cargo-fuzz targets per parser
packaging/linux/{deb,rpm}/        # cargo-deb / cargo-generate-rpm metadata, desktop file, icons
packaging/windows/                # Inno Setup script, packaging script, test of the setup program (built with Feature 14)
.github/workflows/release.yml
docs/guides/{installation,building,architecture,capabilities,permissions,troubleshooting,development}.md
LICENSE                           # MIT
```
The measurement binary uses the `mock-provider` feature and is never shipped.

## Data model changes
None.

## Interfaces
`crontray --version` prints version, target, commit. `build.rs` embeds `GIT_COMMIT` and `TARGET`.

## Platform sources and permissions
Release signing secrets (Windows code signing) live only in CI secrets; never in the repository.

## Dependencies
Tooling only (not linked): `cargo-deb`, `cargo-generate-rpm`, Inno Setup, `cargo-fuzz`, `cargo-cyclonedx`, `cargo-deny`, Criterion (dev).

## Testing strategy
- `tools/perf` produces a JSON report compared to budgets (CT-REL-01, 02).
- Fuzz job (scheduled weekly + pre-release).
- Package smoke tests in CI containers/VMs: install, launch headless `--version`, uninstall (CT-REL-04, 05, 07).
- Documentation checks: link checker and a test asserting every `platform-analysis.md` limitation heading is referenced from `docs/guides/capabilities.md` (CT-REL-09).

## Security and performance constraints
- Release builds: `lto = "thin"`, `codegen-units = 1`, `panic = "abort"` only if no FFI unwinding concerns [VERIFY], stripped symbols with separate debug files.
- Artifacts signed; checksums SHA-256.

## Tasks

### Task 1: Performance harness and budgets
**What to build:** Synthetic scheduler, measurement script, Criterion benches, CI budget check.
**Files likely affected:** `tools/perf/*`, `benches/*`
**Contract scenarios:** CT-REL-01, CT-REL-02
**Dependencies:** Features 1–13
- [ ] Write the budget check so it fails on an artificially lowered budget
- [ ] Measure; optimize until budgets pass
- [ ] Run the 24 h soak and record results

### Task 2: Fuzzing
**What to build:** Fuzz targets for every untrusted-input parser.
**Files likely affected:** `fuzz/*`
**Contract scenarios:** CT-REL-03
**Dependencies:** Features 3, 4, 7, 8, 14
- [ ] Add targets and seed corpora from fixtures
- [ ] Run 10 minutes each; fix findings with regression tests
- [ ] Add the scheduled CI job

### Task 3: Linux packaging
**What to build:** deb, rpm, tarball for x86_64 and aarch64 with desktop file and icons.
**Files likely affected:** `packaging/linux/*`, `Cargo.toml` metadata
**Contract scenarios:** CT-REL-04, CT-REL-07, CT-REL-10
**Dependencies:** Task 1
- [ ] Write failing package smoke tests
- [ ] Implement packaging
- [ ] Verify on Debian 13, Ubuntu 24.04, Fedora 43

### Task 4: Windows packaging
**What to build:** The setup program. Built with Feature 14 (its Task 9), with Inno Setup instead of an MSI: one program that offers both an installation for the current user and one as administrator needs no second package, and can offer task history (REQ-WIN-018). Open here: signing and the icon of the program file.
**Files likely affected:** `packaging/windows/*`
**Contract scenarios:** CT-REL-05, CT-REL-07
**Dependencies:** Feature 14
- [ ] Write failing smoke tests
- [ ] Implement
- [ ] Verify on Windows 11

### Task 5: Release pipeline
**What to build:** Tag-triggered workflow, deny, SBOM, checksums, version embedding, release gate, license check.
**Files likely affected:** `.github/workflows/release.yml`, `build.rs`, `deny.toml`
**Contract scenarios:** CT-REL-06, CT-REL-10, CT-REL-12, CT-REL-13
**Dependencies:** Tasks 3, 4
- [ ] Write a dry-run test release with a deliberately disallowed dependency and confirm it fails
- [ ] Implement
- [ ] Dry-run a release candidate

### Task 6: Documentation
**What to build:** All guides and README update; limitation coverage check.
**Files likely affected:** `README.md`, `docs/guides/*`
**Contract scenarios:** CT-REL-08, CT-REL-09
**Dependencies:** Features 1–14
- [ ] Write the failing documentation check
- [ ] Write the guides
- [ ] Review with a user who did not build Crontray

## Review checkpoint
Reviewed 2026-12-07: all assumptions below are answered.

## Assumptions to review
1. Assumption: License is MIT OR Apache-2.0 — Impact: HIGH
   Assumption answer: Changed (2026-12-07): the license is MIT only.
2. Assumption: Flatpak and Snap are not offered because sandboxing prevents reading system schedulers — Impact: MEDIUM
   Assumption answer: Confirmed (2026-12-07).
3. Assumption: Uninstall keeps history and settings unless the user removes them — Impact: MEDIUM
   Assumption answer: Confirmed (2026-12-07).
4. Assumption: No auto-update and no app-store distribution in this release — Impact: LOW
   Assumption answer: Confirmed (2026-12-07).
