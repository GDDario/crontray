# SECTION 2: PLAN - Scheduler abstraction and task model

## Required context
Constitution (§4 truthfulness, §6 domain integrity), `architecture.md` §4–§5, `conventions.md` §6, §14, `platform-analysis.md` §4–§5, ADR 0004. Feature 1 must be complete.

## Architecture impact
Adds the domain core: `scheduler/models.rs`, `scheduler/traits.rs`, `scheduler/capabilities.rs`, `scheduler/mod.rs` (registry), `scheduler/mock.rs`, `monitor/events.rs` (event type only). No adapters, no storage. These modules may depend only on `core/` and std/serde/jiff/sha2; the ports in `scheduler/traits.rs` may also use `async-trait` and `tokio-util` (`architecture.md` §4.2).

## Data model changes
```rust
pub enum Availability<T> { Known(T), NotYetKnown, Unavailable(Unavailable) }   // NotYetKnown: only values of an execution that may still arrive
pub enum Unavailable { NotProvided, NotSupported, PermissionRequired { hint: Option<AccessHint> }, Hidden }   // the hint describes the system now: capability reports carry it, executions never do

pub struct TaskId(String);                // "<kind>:<scope>:<native key>", validated on construction
pub struct ExecutionId(Uuid);             // UUIDv7
pub enum SchedulerKind { Cron, Anacron, SystemdTimer, WindowsTaskScheduler, Mock }
pub enum TaskScope { System, User { account: String }, OtherUser { account: String } }

pub struct ScheduledTask {
    id: TaskId, kind: SchedulerKind, scope: TaskScope,
    name: TaskName /* { text, derived: bool } */, description: Availability<String>,
    owner: Availability<String>, command: Availability<SensitiveText>,
    arguments: Availability<Vec<SensitiveText>>, environment_names: Vec<String>,
    schedule: Schedule /* { expression: String, kind: ScheduleKind, time_zone: Availability<String> } */,
    enabled: Availability<EnabledState>, last_run: Availability<UtcTimestamp>,
    next_run: Availability<NextRun> /* { at, approximate: bool } */,
    status: TaskStatus, source: SourceLocation, fingerprint: DefinitionFingerprint,
    metadata: PlatformMetadata,
}
pub enum ScheduleKind { Calendar, Interval, Boot, Monotonic, Periodic, OnDemand, Unknown }
pub enum TaskStatus { Idle, Running, LastSucceeded, LastFailed, Unverified, Disabled, NeverRun, Attention(AttentionReason), Unknown }

pub struct TaskExecution {
    id: ExecutionId, task: Attribution /* Exact(TaskId) | Ambiguous(Vec<TaskId>) */, task_name: String /* at the time of execution */,
    kind: SchedulerKind, account: Availability<String>, source_os: SourceOs,
    triggered_at: Availability<UtcTimestamp>, started_at: Availability<UtcTimestamp>,
    finished_at: Availability<UtcTimestamp>, exit: Availability<ExitStatus>,
    scheduler_result: Availability<SchedulerResult> /* name or code, as reported */,
    result: ExecutionResult, error: Availability<ErrorInfo>,
    run: Availability<RunKey>, first_seen: UtcTimestamp, origin: Origin /* Live | Backfilled */,
    evidence: Vec<EvidenceRef>, omitted_evidence: u32, inconsistent: bool, unexpected_termination: bool,
}
impl TaskExecution {
    pub fn duration(&self) -> Availability<Duration>;   // derived, never stored separately
    pub fn restore(record: ExecutionRecord) -> Result<Self, UnprovenResult>;   // history (Feature 8): same result rules as live
}

pub enum ExitStatus { Code(i32), Signal(i32), SchedulerCode(u32) }
pub enum ExecutionResult {
    InProgress, ConfirmedSuccess(SuccessProof), Failed(FailureReason),
    ResultUnknown(UnknownReason), Missed { expected_at: Availability<UtcTimestamp> }, Skipped(SkipReason), Stopped,
}
pub struct SuccessProof(SuccessKind);   // ExitZero | SchedulerSuccess; private ctor, only from live evidence of that kind or, in restore, from the recorded exit and scheduler_result
pub enum FailureReason { NonZeroExit, Signal, CoreDump, Timeout, OutOfMemory, Watchdog, LaunchFailed, SchedulerReported /* its text is scheduler_result */ }
pub struct Evidence { source: EvidenceSourceKind, reference: EvidenceRef, observed_at: UtcTimestamp, kind: EvidenceKind }   // of one observation; the execution keeps only the reference, which includes its source

pub struct SensitiveText(String);    // Debug/Display = "<redacted>", reveal() -> &str
pub enum PlatformMetadata { Cron(CronMeta), Anacron(AnacronMeta), Systemd(SystemdMeta), Windows(WinMeta), Mock }

pub struct ProviderCapabilities(BTreeMap<Capability, Support>);
pub enum Support { Event, Poll { interval: Duration }, Derived, Unavailable(Unavailable) }
pub enum ProviderHealth { Active, Degraded { missing: Vec<Capability> }, Unavailable(Unavailable), NotInstalled }
pub struct Discovery { tasks: Vec<ScheduledTask>, unreadable: Vec<Restriction> }
```
`PlatformMetadata` variants hold only typed fields defined by Features 3/4/14 (empty structs now). `EvidenceRef` and `RunKey` get their variants in Features 7 and 14.

## Interfaces
```rust
#[async_trait]
pub trait SchedulerProvider: Send + Sync {
    fn kind(&self) -> SchedulerKind;
    fn capabilities(&self) -> ProviderCapabilities;
    async fn health(&self) -> ProviderHealth;
    async fn list_tasks(&self) -> Result<Discovery, ProviderError>;
    async fn get_task_details(&self, id: &TaskId) -> Result<Option<ScheduledTask>, ProviderError>;
    async fn get_execution_history(&self, id: &TaskId, range: TimeRange) -> Result<HistoryAnswer, ProviderError>;
    async fn start_monitoring(&self, sink: EventSink, cancel: CancellationToken) -> Result<(), ProviderError>;
}
#[async_trait]
pub trait EvidenceSource: Send + Sync {
    fn name(&self) -> EvidenceSourceKind;
    async fn availability(&self) -> Support;
    async fn follow(&self, from: Option<Cursor>, sink: EventSink, cancel: CancellationToken) -> Result<(), ProviderError>;
}
pub enum HistoryAnswer { Executions(Vec<TaskExecution>), Unavailable(Unavailable) }
pub enum ProviderError { PermissionDenied(AccessHint), NotInstalled, Unsupported, Io(..), Protocol(..), Parse(..), Timeout }
pub enum SchedulerEvent { Resync(SchedulerKind, Discovery), TaskAdded(..), TaskRemoved(TaskId), TaskChanged(..), Observation(ExecutionObservation), HealthChanged(SchedulerKind, ProviderHealth) }
```
`get_execution_history` is the brief's method, adapted to return *unavailable* instead of an empty list.

## Platform sources and permissions
None.

## Dependencies
| Crate | Why |
| --- | --- |
| `async-trait` | Providers are stored as `Box<dyn SchedulerProvider>`; dyn-compatible async methods; replace with native dyn async once stable |
| `sha2` | Definition fingerprints |
| `tokio-util` (sync) | `CancellationToken` |
| `serde` (already) | Model serialization for storage snapshots |

## Testing strategy
All scenarios are unit tests in `scheduler/models.rs`, `scheduler/capabilities.rs`, `scheduler/mock.rs`. `proptest`: any sequence of evidence never yields `ConfirmedSuccess` without success-kind evidence (CT-SCH-06). `trybuild` compile-fail test proves `SuccessProof` cannot be built outside the module (CT-SCH-05).

## Security and performance constraints
`SensitiveText` must also redact in `serde` serialization unless serialized through an explicit `RevealForDisplay` wrapper (not used by storage). Model types are `Clone` but cheap (`Arc<str>` for large strings) to keep 500 tasks × snapshots small.

## Built with Feature 14
On 2026-12-31 the parts that Windows needs were built, with tests for CT-SCH-01 to CT-SCH-19 and CT-SCH-22. The checklists stay open until they are reviewed for Linux. Differences from the interfaces above:
- `SchedulerProvider` has `resync`, one look at everything, which Refresh also uses; `start_monitoring` begins with it.
- `SchedulerEvent` has `CapabilitiesChanged`, because what Windows lets Crontray observe can change while it runs.
- Still missing: the `EvidenceSource` port, and the scenarios of the mock provider (CT-SCH-20, CT-SCH-21).

## Tasks

### Task 1: Availability and timestamps
**What to build:** `Availability<T>`, `Unavailable`, `UtcTimestamp`, precedence rule.
**Files likely affected:** `src/scheduler/models.rs`
**Contract scenarios:** CT-SCH-03, CT-SCH-04, CT-SCH-19
**Dependencies:** Feature 1
- [ ] Write failing tests `ct_sch_03_*`, `ct_sch_04_*`, `ct_sch_19_*`
- [ ] Implement
- [ ] Refactor

### Task 2: Sensitive text and environment names
**What to build:** `SensitiveText` (Debug, Display, serde redaction), environment name extraction type.
**Files likely affected:** `src/scheduler/models.rs`
**Contract scenarios:** CT-SCH-13, CT-SCH-14, CT-SCH-15
**Dependencies:** Task 1
- [ ] Write failing tests
- [ ] Implement
- [ ] Refactor

### Task 3: Identity and fingerprints
**What to build:** `TaskId` construction/validation, `DefinitionFingerprint`.
**Files likely affected:** `src/scheduler/models.rs`
**Contract scenarios:** CT-SCH-10, CT-SCH-11
**Dependencies:** Task 2
- [ ] Write failing tests
- [ ] Implement
- [ ] Refactor

### Task 4: Executions, results, and evidence
**What to build:** `TaskExecution`, `ExecutionResult`, `SuccessProof`, `Evidence`, duration derivation, attribution, inconsistency flag.
**Files likely affected:** `src/scheduler/models.rs`, `tests/compile_fail/success_proof.rs`
**Contract scenarios:** CT-SCH-02, CT-SCH-05, CT-SCH-06, CT-SCH-07, CT-SCH-08, CT-SCH-09, CT-SCH-18, CT-SCH-22
**Dependencies:** Task 3
- [ ] Write failing tests including the property test and compile-fail test
- [ ] Implement
- [ ] Refactor

### Task 5: Scheduled task and platform metadata
**What to build:** `ScheduledTask`, `Schedule`, `TaskStatus`, `PlatformMetadata` skeleton.
**Files likely affected:** `src/scheduler/models.rs`
**Contract scenarios:** CT-SCH-01
**Dependencies:** Task 4
- [ ] Write failing test
- [ ] Implement
- [ ] Refactor

### Task 6: Capabilities, health, discovery, ports
**What to build:** `ProviderCapabilities`, `ProviderHealth`, `Discovery`, `SchedulerProvider`, `EvidenceSource`, `SchedulerEvent`, registry.
**Files likely affected:** `src/scheduler/capabilities.rs`, `src/scheduler/traits.rs`, `src/scheduler/mod.rs`, `src/monitor/events.rs`
**Contract scenarios:** CT-SCH-12, CT-SCH-16, CT-SCH-17
**Dependencies:** Task 5
- [ ] Write failing tests
- [ ] Implement
- [ ] Refactor

### Task 7: Mock provider
**What to build:** Scriptable `MockProvider` behind `cfg(test)` / `mock-provider` feature, release-exclusion check.
**Files likely affected:** `src/scheduler/mock.rs`, `Cargo.toml`, `tests/contract/sch_contract.rs`
**Contract scenarios:** CT-SCH-20, CT-SCH-21
**Dependencies:** Task 6
- [ ] Write failing tests
- [ ] Implement
- [ ] Refactor; gates green

## Review checkpoint
"Result unknown" is neutral and editing a cron entry creates a new identity (both confirmed 2026-11-30). Failure result wins over exit code 0, out-of-order evidence is kept and flagged, and `async-trait` is accepted (confirmed 2026-11-30). No open assumptions.

## Assumptions to review
1. Assumption: Result unknown is neutral — neither success nor failure, and does not make a task require attention — Impact: HIGH (drives the tray color for every cron task)
   Assumption answer: Confirmed (2026-11-30).
2. Assumption: Editing a cron entry's schedule or command produces a new task identity (old one removed, new one added) — Impact: MEDIUM
   Assumption answer: Confirmed (2026-11-30).
3. Assumption: The scheduler's explicit failure result wins over an exit code of 0 — Impact: MEDIUM
   Assumption answer: Confirmed (2026-11-30): a failure reported by the scheduler wins over exit code 0.
4. Assumption: Out-of-order evidence is kept and flagged inconsistent rather than dropped — Impact: LOW
   Assumption answer: Confirmed (2026-11-30): keep and flag.
5. Assumption: `async-trait` is used for dyn-compatible async provider traits — Impact: LOW
   Assumption answer: Confirmed (2026-11-30).
