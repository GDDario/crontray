//! One run of a task, and the only place that decides how it ended.

use std::time::Duration;

use super::{Availability, ExecutionId, SchedulerKind, TaskId, Unavailable};
use crate::core::clock::UtcTimestamp;

/// Which task an execution belongs to.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Attribution {
    Exact(TaskId),
    /// It is one of these. It never changes the last result of any of them.
    Ambiguous(Vec<TaskId>),
}

/// The scheduler's identity of a run, by which evidence is merged.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RunKey {
    /// An identifier the scheduler gave the run.
    Named(String),
    /// The start that the scheduler reports as the task's last run.
    LastRun(UtcTimestamp),
    /// The one record that tells of it, for a run without an identifier.
    Record(u64),
}

/// Whether Crontray saw the run happen or read about it later.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Origin {
    Live,
    Backfilled,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SourceOs {
    Linux,
    Windows,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExitStatus {
    /// Negative codes are kept as reported.
    Code(i32),
    Signal(i32),
}

/// What the scheduler itself says about a run that ended.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SchedulerResult {
    /// As reported.
    pub code: u32,
    pub verdict: SchedulerVerdict,
    /// What the code is known to say, if Crontray knows it.
    pub description: Option<&'static str>,
}

/// The adapter's reading of a scheduler result.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SchedulerVerdict {
    Success,
    Failed(FailureReason),
    Stopped,
    /// The code does not say how the run ended.
    Unclear,
}

/// How an execution ended, or that it has not.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExecutionResult {
    InProgress,
    ConfirmedSuccess(SuccessProof),
    Failed(FailureReason),
    /// It ended, but nothing says how. Neither success nor failure.
    ResultUnknown(UnknownReason),
    Missed,
    Skipped(SkipReason),
    Stopped,
}

/// Evidence of success. Only this module makes one, from an exit status of 0 or
/// the scheduler's own success result.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SuccessProof(SuccessKind);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SuccessKind {
    ExitZero,
    SchedulerSuccess,
}

impl SuccessProof {
    pub fn kind(self) -> SuccessKind {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
pub enum FailureReason {
    NonZeroExit,
    Signal,
    CoreDump,
    Timeout,
    OutOfMemory,
    Watchdog,
    /// The scheduler could not start the program.
    LaunchFailed,
    /// The text is in the scheduler result.
    SchedulerReported,
}

impl FailureReason {
    /// Whether the program was ended by something outside it.
    pub fn is_unexpected_termination(self) -> bool {
        matches!(
            self,
            Self::Signal | Self::CoreDump | Self::OutOfMemory | Self::Watchdog
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UnknownReason {
    /// Neither an exit status nor a result was reported.
    NotReported,
    MonitoringInterrupted,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SkipReason {
    AlreadyRunning,
}

/// Where a piece of evidence can be found again.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EvidenceRef {
    /// The last run and result that Task Scheduler keeps for a task.
    LastRunRecord,
    /// The number of an event in the history of Task Scheduler.
    EventRecord(u64),
    /// A position in the script of the mock scheduler.
    Script(u64),
}

/// One run of a task.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TaskExecution {
    pub id: ExecutionId,
    pub task: Attribution,
    /// The name at the time of the run.
    pub task_name: String,
    pub kind: SchedulerKind,
    pub account: Availability<String>,
    pub source_os: SourceOs,
    pub triggered_at: Availability<UtcTimestamp>,
    pub started_at: Availability<UtcTimestamp>,
    pub finished_at: Availability<UtcTimestamp>,
    pub exit: Availability<ExitStatus>,
    pub scheduler_result: Availability<SchedulerResult>,
    /// When the scheduler noticed it, for a run that never took place.
    pub noticed_at: Option<UtcTimestamp>,
    pub run: Option<RunKey>,
    pub first_seen: UtcTimestamp,
    /// When the latest evidence was received.
    pub last_seen: UtcTimestamp,
    pub origin: Origin,
    pub evidence: Vec<EvidenceRef>,
    /// Private, so that no other code can claim a result.
    result: ExecutionResult,
}

/// What is known of an execution before any of its steps.
#[derive(Clone, Debug)]
pub struct ExecutionSubject {
    pub id: ExecutionId,
    pub task: Attribution,
    pub task_name: String,
    pub kind: SchedulerKind,
    pub account: Availability<String>,
    pub run: Option<RunKey>,
    pub first_seen: UtcTimestamp,
    pub origin: Origin,
}

/// Evidence that an execution ended.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Ending {
    pub at: Availability<UtcTimestamp>,
    pub exit: Availability<ExitStatus>,
    pub scheduler_result: Availability<SchedulerResult>,
}

impl TaskExecution {
    /// An execution of which nothing is known yet but that it exists.
    pub fn new(subject: ExecutionSubject) -> Self {
        Self {
            id: subject.id,
            task: subject.task,
            task_name: subject.task_name,
            source_os: match subject.kind {
                SchedulerKind::WindowsTaskScheduler => SourceOs::Windows,
                _ => SourceOs::Linux,
            },
            kind: subject.kind,
            account: subject.account,
            triggered_at: Availability::not_provided(),
            started_at: Availability::NotYetKnown,
            finished_at: Availability::NotYetKnown,
            exit: Availability::NotYetKnown,
            scheduler_result: Availability::NotYetKnown,
            noticed_at: None,
            run: subject.run,
            first_seen: subject.first_seen,
            last_seen: subject.first_seen,
            origin: subject.origin,
            evidence: Vec::new(),
            result: ExecutionResult::InProgress,
        }
    }

    pub fn result(&self) -> ExecutionResult {
        self.result
    }

    pub fn is_in_progress(&self) -> bool {
        self.result == ExecutionResult::InProgress
    }

    /// Records the trigger, which says nothing about the result.
    pub fn trigger(&mut self, at: UtcTimestamp) {
        self.triggered_at = Availability::Known(at);
    }

    /// Records the start, which says nothing about the result.
    pub fn start(&mut self, at: UtcTimestamp) {
        self.started_at = Availability::Known(at);
    }

    /// Records the end, and derives the result from what came with it.
    pub fn finish(&mut self, ending: Ending) {
        if self.started_at == Availability::NotYetKnown {
            self.started_at = Availability::not_provided();
        }
        self.finished_at = ending.at;
        self.exit = ending.exit;
        self.scheduler_result = ending.scheduler_result;
        self.result = conclude(&self.exit, &self.scheduler_result);
    }

    /// Records that the run was expected and did not happen.
    pub fn miss(
        &mut self,
        expected_at: Availability<UtcTimestamp>,
        noticed_at: Option<UtcTimestamp>,
    ) {
        self.triggered_at = expected_at;
        self.noticed_at = noticed_at;
        self.never_ran(ExecutionResult::Missed);
    }

    /// Records that the scheduler decided not to run it.
    pub fn skip(&mut self, reason: SkipReason) {
        self.never_ran(ExecutionResult::Skipped(reason));
    }

    fn never_ran(&mut self, result: ExecutionResult) {
        let none = Unavailable::NotSupported;
        self.started_at = Availability::Unavailable(none.clone());
        self.finished_at = Availability::Unavailable(none.clone());
        self.exit = Availability::Unavailable(none.clone());
        self.scheduler_result = Availability::Unavailable(none);
        self.result = result;
    }

    /// Ends an execution whose end can no longer be observed.
    pub fn interrupt(&mut self) {
        self.finished_at = Availability::not_provided();
        self.exit = Availability::not_provided();
        self.scheduler_result = Availability::not_provided();
        self.result = ExecutionResult::ResultUnknown(UnknownReason::MonitoringInterrupted);
    }

    /// The time between start and end, when both are known; otherwise why not.
    pub fn duration(&self) -> Availability<Duration> {
        match (&self.started_at, &self.finished_at) {
            // `None` when the end is before the start, see `is_inconsistent`.
            (Availability::Known(start), Availability::Known(end)) => end.since(*start).into(),
            (Availability::NotYetKnown, _) | (_, Availability::NotYetKnown) => {
                Availability::NotYetKnown
            }
            (Availability::Unavailable(reason), _) | (_, Availability::Unavailable(reason)) => {
                Availability::Unavailable(reason.clone())
            }
        }
    }

    /// The known times contradict trigger ≤ start ≤ end. The execution is kept
    /// and flagged, because dropping it would hide a real one.
    pub fn is_inconsistent(&self) -> bool {
        let times = [&self.triggered_at, &self.started_at, &self.finished_at];
        let known: Vec<_> = times.iter().filter_map(|time| time.known()).collect();
        !known.is_sorted()
    }

    /// The program was ended by something outside it.
    pub fn is_unexpected_termination(&self) -> bool {
        matches!(self.result, ExecutionResult::Failed(reason) if reason.is_unexpected_termination())
    }

    /// The time by which executions are ordered. A run cannot end after its end
    /// was read, so a later time means that the clock was set back.
    pub fn order_time(&self) -> UtcTimestamp {
        self.event_time().min(self.last_seen)
    }

    /// The latest known time of the run.
    pub fn event_time(&self) -> UtcTimestamp {
        [&self.finished_at, &self.started_at, &self.triggered_at]
            .into_iter()
            .find_map(Availability::known)
            .copied()
            .or(self.noticed_at)
            .unwrap_or(self.first_seen)
    }
}

/// The result that the evidence of an ended run supports. A failure reported by
/// the scheduler wins over an exit code of 0.
fn conclude(
    exit: &Availability<ExitStatus>,
    scheduler: &Availability<SchedulerResult>,
) -> ExecutionResult {
    let verdict = scheduler.known().map(|result| result.verdict);

    match (verdict, exit.known()) {
        (Some(SchedulerVerdict::Failed(reason)), _) => ExecutionResult::Failed(reason),
        (Some(SchedulerVerdict::Stopped), _) => ExecutionResult::Stopped,
        (_, Some(ExitStatus::Signal(_))) => ExecutionResult::Failed(FailureReason::Signal),
        (_, Some(ExitStatus::Code(0))) => success(SuccessKind::ExitZero),
        (_, Some(ExitStatus::Code(_))) => ExecutionResult::Failed(FailureReason::NonZeroExit),
        (Some(SchedulerVerdict::Success), None) => success(SuccessKind::SchedulerSuccess),
        (Some(SchedulerVerdict::Unclear) | None, None) => {
            ExecutionResult::ResultUnknown(UnknownReason::NotReported)
        }
    }
}

fn success(kind: SuccessKind) -> ExecutionResult {
    ExecutionResult::ConfirmedSuccess(SuccessProof(kind))
}

#[cfg(test)]
pub(crate) mod tests {
    use proptest::prelude::*;

    use super::super::tests::instant;
    use super::*;
    use crate::core::ids::{IdGenerator, SequentialIdGenerator};

    pub(crate) fn ending(
        at: &str,
        exit: Option<ExitStatus>,
        verdict: Option<SchedulerVerdict>,
    ) -> Ending {
        Ending {
            at: Availability::Known(instant(at)),
            exit: exit.into(),
            scheduler_result: verdict
                .map(|verdict| SchedulerResult {
                    code: 0,
                    verdict,
                    description: None,
                })
                .into(),
        }
    }

    const END: &str = "2026-03-01T02:00:07Z";

    fn backup() -> TaskExecution {
        let id = TaskId::new(SchedulerKind::Cron, "system", "/etc/cron.d/rotate#a1").unwrap();
        TaskExecution::new(ExecutionSubject {
            id: SequentialIdGenerator::default().new_execution_id().into(),
            task: Attribution::Exact(id),
            task_name: "rotate".into(),
            kind: SchedulerKind::Cron,
            account: Availability::Known("root".into()),
            run: None,
            first_seen: instant("2026-03-01T02:00:00Z"),
            origin: Origin::Live,
        })
    }

    #[test]
    fn ct_sch_02_execution_full_record() {
        let mut run = backup();
        run.start(instant("2026-03-01T02:00:00Z"));
        run.finish(ending(END, Some(ExitStatus::Code(0)), None));
        run.evidence.push(EvidenceRef::Script(4));

        let Attribution::Exact(task) = &run.task else {
            panic!("the task is known");
        };
        assert_eq!(task.as_str(), "cron:system:/etc/cron.d/rotate#a1");
        assert_eq!(run.kind, SchedulerKind::Cron);
        assert_eq!(run.account, Availability::Known("root".into()));
        assert_eq!(run.source_os, SourceOs::Linux);
        assert_eq!(run.duration(), Availability::Known(Duration::from_secs(7)));
        assert_eq!(run.exit, Availability::Known(ExitStatus::Code(0)));
        assert_eq!(run.result(), success(SuccessKind::ExitZero));
        assert_eq!(run.evidence, [EvidenceRef::Script(4)]);
    }

    #[test]
    fn ct_sch_07_result_from_evidence() {
        use FailureReason::{NonZeroExit, Signal, Timeout};
        let failed = ExecutionResult::Failed;
        let unknown = ExecutionResult::ResultUnknown(UnknownReason::NotReported);
        let by_scheduler = success(SuccessKind::SchedulerSuccess);

        for (exit, verdict, expected) in [
            (
                Some(ExitStatus::Code(0)),
                None,
                success(SuccessKind::ExitZero),
            ),
            (None, Some(SchedulerVerdict::Success), by_scheduler),
            (Some(ExitStatus::Code(3)), None, failed(NonZeroExit)),
            (Some(ExitStatus::Code(-1)), None, failed(NonZeroExit)),
            (Some(ExitStatus::Signal(9)), None, failed(Signal)),
            (None, None, unknown),
            (
                Some(ExitStatus::Code(0)),
                Some(SchedulerVerdict::Failed(Timeout)),
                failed(Timeout),
            ),
        ] {
            let mut run = backup();
            run.finish(ending(END, exit, verdict));

            assert_eq!(run.result(), expected, "{exit:?} {verdict:?}");
        }
    }

    #[test]
    fn ct_sch_08_started_is_in_progress() {
        let mut run = backup();
        run.start(instant("2026-03-01T02:00:00Z"));

        assert_eq!(run.result(), ExecutionResult::InProgress);
    }

    #[test]
    fn ct_sch_09_duration_requires_both_ends() {
        let mut run = backup();
        run.finish(ending("2026-03-01T03:10:00Z", None, None));

        assert_eq!(run.duration(), Availability::not_provided());
        assert_ne!(run.duration(), Availability::Known(Duration::ZERO));
    }

    #[test]
    fn ct_sch_22_end_not_known_yet() {
        let mut run = backup();
        run.start(instant("2026-03-01T02:00:01Z"));

        assert_eq!(run.finished_at, Availability::NotYetKnown);
        assert_eq!(run.duration(), Availability::NotYetKnown);
    }

    #[test]
    fn contradicting_times_are_kept_and_flagged() {
        let mut run = backup();
        run.start(instant("2026-03-01T03:00:00Z"));
        run.finish(ending(END, Some(ExitStatus::Code(0)), None));

        assert!(run.is_inconsistent());
        // There is no negative duration to give.
        assert_eq!(run.duration(), Availability::not_provided());
    }

    #[test]
    fn ct_sch_05_success_proof_private() {
        trybuild::TestCases::new().compile_fail("tests/compile_fail/success_proof.rs");
    }

    proptest! {
        #[test]
        fn ct_sch_06_no_success_without_evidence(steps in prop::collection::vec(0..5u8, 0..12)) {
            let at = instant("2026-03-01T02:00:00Z");
            let mut run = backup();
            for step in steps {
                match step {
                    0 => run.trigger(at),
                    1 => run.start(at),
                    2 => run.finish(ending(END, None, None)),
                    3 => run.finish(ending(END, None, Some(SchedulerVerdict::Unclear))),
                    _ => run.interrupt(),
                }
                prop_assert!(!matches!(run.result(), ExecutionResult::ConfirmedSuccess(_)));
            }
        }
    }
}
