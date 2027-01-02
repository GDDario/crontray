//! What the events of Task Scheduler say about runs. Several events tell of one
//! run, and not every one of them names it.

use std::collections::{BTreeMap, BTreeSet};

use super::{result_codes::interpret, task_map::task_id};
use crate::{
    core::clock::UtcTimestamp,
    monitor::events::{ExecutionObservation, START_TOLERANCE, Step},
    scheduler::models::{
        Attribution, Availability, Ending, EvidenceRef, FailureReason, Origin, ResultMeaning,
        RunKey, SchedulerKind, SchedulerResult, SchedulerVerdict, SkipReason, TaskId,
    },
};

/// Runs remembered at once. Far more than can be running; the oldest are only
/// kept because an event can come after the end.
const KEPT_RUNS: usize = 1024;

/// `SCHED_S_TASK_TERMINATED`
const TERMINATED: u32 = 0x0004_1306;
/// `ERROR_CANCELLED`, which the action of a run that was ended reports.
const CANCELLED: u32 = 0x8007_04C7;

/// What is read from one event.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventFacts {
    /// Its number in the channel, which only grows.
    pub record: u64,
    pub id: u16,
    pub at: UtcTimestamp,
    /// The path of the task.
    pub task: Option<String>,
    /// The run it is about.
    pub instance: Option<u128>,
    pub code: Option<u32>,
}

impl EventFacts {
    /// It tells something of a run or a task. The channel has many others.
    pub fn is_relevant(&self) -> bool {
        self.changes_tasks()
            || matches!(
                self.id,
                100..=103 | 107..=111 | 117..=125 | 153 | 201..=203 | 322 | 323 | 327..=330
            )
    }

    /// A task was registered, updated, deleted or disabled.
    pub fn changes_tasks(&self) -> bool {
        matches!(self.id, 106 | 140 | 141 | 142)
    }
}

/// Why a run ended before its program did.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Cause {
    LaunchFailed,
    Stopped,
    Timeout,
}

#[derive(Clone, Debug)]
struct Run {
    task: TaskId,
    /// Of the latest event.
    record: u64,
    triggered_at: Option<UtcTimestamp>,
    started_at: Option<UtcTimestamp>,
    ended_at: Option<Availability<UtcTimestamp>>,
    /// Of its last action.
    code: Option<u32>,
    /// What the program returned, which `code` does not always tell.
    exact: Option<u32>,
    cause: Option<Cause>,
    /// Its task was not running when it was looked at.
    absent: bool,
}

/// Puts together the events of each run.
#[derive(Debug, Default)]
pub struct RunTracker {
    runs: BTreeMap<u128, Run>,
    /// The last run that could not start, as two events tell of it.
    launch_failure: Option<(TaskId, UtcTimestamp)>,
    /// The last time each task was told of by an event of its own, which the
    /// last run of the task may be.
    alone: BTreeMap<TaskId, UtcTimestamp>,
}

impl RunTracker {
    /// What `event` adds to what is known. Nothing for an event of no interest.
    pub fn read(&mut self, event: &EventFacts, origin: Origin) -> Vec<ExecutionObservation> {
        let Some(task) = event.task.as_deref().and_then(|path| task_id(path).ok()) else {
            return Vec::new();
        };
        let report = |run, step| ExecutionObservation {
            scheduler: SchedulerKind::WindowsTaskScheduler,
            task: Attribution::Exact(task.clone()),
            run: Some(run),
            step,
            evidence: EvidenceRef::EventRecord(event.record),
            origin,
        };
        // For what is told by a single event, which does not name the run.
        let alone = RunKey::Record(event.record);
        let at = event.at;

        let steps = match (event.id, event.instance) {
            // The instance it names is the one that is still running.
            (322, _) => {
                self.alone.insert(task.clone(), at);
                let reason = SkipReason::AlreadyRunning;
                return vec![report(alone, Step::Skipped { at, reason })];
            }
            (153, _) => {
                let missed = Step::Missed {
                    expected_at: Availability::not_provided(),
                    noticed_at: Some(at),
                };
                return vec![report(alone, missed)];
            }
            (101, _) => {
                let told = self
                    .launch_failure
                    .as_ref()
                    .is_some_and(|(failed, when)| *failed == task && near(*when, at));
                if told {
                    return Vec::new();
                }
                self.alone.insert(task.clone(), at);
                let ending = Ending {
                    at: Availability::Known(at),
                    exit: Availability::not_provided(),
                    scheduler_result: launch_failed(event.code).into(),
                };
                let started_at = None;
                return vec![report(alone, Step::Finished { started_at, ending })];
            }
            (_, Some(instance)) => {
                let run = self.runs.entry(instance).or_insert_with(|| Run {
                    task: task.clone(),
                    record: event.record,
                    triggered_at: None,
                    started_at: None,
                    ended_at: None,
                    code: None,
                    exact: None,
                    cause: None,
                    absent: false,
                });
                run.record = event.record;
                if matches!(event.id, 103 | 203) {
                    self.launch_failure = Some((task.clone(), at));
                }
                let steps = run.read(event);
                steps
                    .into_iter()
                    .map(|step| report(key(instance), step))
                    .collect()
            }
            _ => Vec::new(),
        };
        self.forget_oldest();

        steps
    }

    /// Whether events told of what `task` did at `last_run`.
    pub fn covers(&self, task: &TaskId, last_run: UtcTimestamp) -> bool {
        let alone = self.alone.get(task).copied();
        let of_task = self.runs.values().filter(|run| run.task == *task);
        of_task
            .filter_map(|run| run.started_at.or(run.triggered_at))
            .chain(alone)
            .any(|at| near(at, last_run))
    }

    /// Ends the runs of which no end was reported and whose tasks are not
    /// `running`. An end may be on its way, so unless the events are known to be
    /// complete, `caught_up`, that takes two looks.
    pub fn end_lost(
        &mut self,
        running: &BTreeSet<TaskId>,
        caught_up: bool,
        origin: Origin,
    ) -> Vec<ExecutionObservation> {
        let mut ended = Vec::new();
        for (instance, run) in &mut self.runs {
            if run.ended_at.is_some() {
                continue;
            }
            let was_absent = std::mem::replace(&mut run.absent, !running.contains(&run.task));
            if !run.absent || !(was_absent || caught_up) {
                continue;
            }
            run.ended_at = Some(Availability::not_provided());
            // A trigger that started nothing is no run.
            if run.started_at.is_some() {
                let evidence = EvidenceRef::EventRecord(run.record);
                ended.push(run.ended(*instance, evidence, origin));
            }
        }

        ended
    }

    /// Corrects the code of the run that started at `last_run` by the `code`
    /// that Task Scheduler keeps for it. In events the exit codes up to 65535
    /// look like errors of Windows.
    pub fn settle(
        &mut self,
        task: &TaskId,
        last_run: UtcTimestamp,
        code: u32,
    ) -> Option<ExecutionObservation> {
        let (instance, run) = self.runs.iter_mut().find(|(_, run)| {
            run.task == *task
                && run.ended_at.is_some()
                && run.started_at.is_some_and(|start| near(start, last_run))
        })?;
        if run.exact.is_some() || run.code != Some(as_reported(code)) {
            return None;
        }
        let before = run.result();
        run.exact = Some(code);

        (run.result() != before)
            .then(|| run.ended(*instance, EvidenceRef::LastRunRecord, Origin::Live))
    }

    fn forget_oldest(&mut self) {
        while self.runs.len() > KEPT_RUNS {
            let oldest = self
                .runs
                .iter()
                .min_by_key(|(_, run)| (run.ended_at.is_none(), run.record))
                .map(|(instance, _)| *instance);
            oldest.and_then(|instance| self.runs.remove(&instance));
        }
    }
}

impl Run {
    fn read(&mut self, event: &EventFacts) -> Vec<Step> {
        let at = event.at;
        let before = self.ended_at.is_some().then(|| self.result());
        let mut steps = Vec::new();
        match event.id {
            // Triggered by time, event, registration, user, idleness, signing in
            // and the other kinds of triggers.
            107..=110 | 117..=125 => {
                self.triggered_at.get_or_insert(at);
            }
            100 => {
                self.started_at = Some(at);
                steps.push(Step::Started { at });
                steps.extend(self.triggered_at.map(|at| Step::Triggered { at }));
            }
            201 | 202 => self.code = event.code.or(self.code),
            102 => self.end(at),
            103 | 203 => {
                self.code = event.code;
                self.cause = Some(Cause::LaunchFailed);
                if self.started_at.is_none() {
                    steps.extend(self.triggered_at.map(|at| Step::Triggered { at }));
                }
                self.end(at);
            }
            // Stopped for another instance, because of the power or idleness,
            // or by a user.
            323 | 327 | 328 | 330 => {
                self.cause.get_or_insert(Cause::Stopped);
            }
            111 => {
                self.cause.get_or_insert(Cause::Stopped);
                self.end(at);
            }
            // Comes after the end.
            329 => self.cause = Some(Cause::Timeout),
            _ => {}
        }

        // Also when a later event tells more about the end.
        if let Some(ended_at) = &self.ended_at
            && (before.is_none() || before != Some(self.result()) || event.id == 102)
        {
            steps.push(self.finished(ended_at.clone()));
        }

        steps
    }

    /// The first report of the end counts, unless it was only assumed.
    fn end(&mut self, at: UtcTimestamp) {
        if self
            .ended_at
            .as_ref()
            .and_then(Availability::known)
            .is_none()
        {
            self.ended_at = Some(Availability::Known(at));
        }
    }

    fn finished(&self, at: Availability<UtcTimestamp>) -> Step {
        Step::Finished {
            started_at: self.started_at,
            ending: Ending {
                at,
                // Only the scheduler's own code is reported.
                exit: Availability::not_provided(),
                scheduler_result: self.result().into(),
            },
        }
    }

    fn ended(&self, instance: u128, evidence: EvidenceRef, origin: Origin) -> ExecutionObservation {
        let at = self.ended_at.clone();
        ExecutionObservation {
            scheduler: SchedulerKind::WindowsTaskScheduler,
            task: Attribution::Exact(self.task.clone()),
            run: Some(key(instance)),
            step: self.finished(at.unwrap_or(Availability::not_provided())),
            evidence,
            origin,
        }
    }

    /// `None` when nothing tells how it ended.
    fn result(&self) -> Option<SchedulerResult> {
        let stopped = |verdict| SchedulerResult {
            code: self.code.unwrap_or(TERMINATED),
            verdict,
            description: None,
        };
        match (self.cause, self.exact, self.code) {
            (Some(Cause::LaunchFailed), ..) => launch_failed(self.code),
            (Some(Cause::Timeout), ..) => {
                let timeout = SchedulerVerdict::Failed(FailureReason::Timeout);
                Some(stopped(timeout))
            }
            (Some(Cause::Stopped), ..) | (None, None, Some(CANCELLED)) => {
                Some(stopped(SchedulerVerdict::Stopped))
            }
            (None, Some(exact), _) => Some(returned(exact)),
            (None, None, Some(code)) => Some(returned(as_returned(code))),
            (None, None, None) => None,
        }
    }
}

/// What an action that ended with `code` came to.
fn returned(code: u32) -> SchedulerResult {
    let read = interpret(code);
    let verdict = match read.meaning {
        ResultMeaning::Success => SchedulerVerdict::Success,
        ResultMeaning::Failure(reason) => SchedulerVerdict::Failed(reason),
        ResultMeaning::StoppedByUser => SchedulerVerdict::Stopped,
        ResultMeaning::AlreadyRunning
        | ResultMeaning::Running
        | ResultMeaning::NeverRun
        | ResultMeaning::NotAResult => SchedulerVerdict::Unclear,
    };

    SchedulerResult {
        code,
        verdict,
        description: read.description,
    }
}

fn launch_failed(code: Option<u32>) -> Option<SchedulerResult> {
    code.map(|code| SchedulerResult {
        code,
        verdict: SchedulerVerdict::Failed(FailureReason::LaunchFailed),
        description: interpret(code).description,
    })
}

/// How an event reports a code: as Windows makes an `HRESULT` of an error.
fn as_reported(code: u32) -> u32 {
    if code.cast_signed() <= 0 {
        code
    } else {
        (code & 0xFFFF) | 0x8007_0000
    }
}

/// The likely code behind the one in an event. Programs return small numbers far
/// more often than an `HRESULT`.
fn as_returned(code: u32) -> u32 {
    if code >> 16 == 0x8007 {
        code & 0xFFFF
    } else {
        code
    }
}

fn key(instance: u128) -> RunKey {
    RunKey::Named(format!("{instance:032x}"))
}

fn near(one: UtcTimestamp, other: UtcTimestamp) -> bool {
    let apart = one.since(other).or_else(|| other.since(one));
    apart.is_some_and(|apart| apart <= START_TOLERANCE)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::{
        core::{clock::UtcTimestamp, ids::SequentialIdGenerator},
        monitor::{
            events::SchedulerEvent,
            reducer::{EngineInput, reduce},
            state::MonitorState,
        },
        scheduler::models::{
            ExecutionResult, TaskExecution, UnknownReason, tests::instant as time,
        },
    };

    /// An event of `\Backup` at a second of 02:30.
    pub fn event(id: u16, second: u8, instance: Option<u128>, code: Option<u32>) -> EventFacts {
        EventFacts {
            record: u64::from(second) * 1000 + u64::from(id),
            id,
            at: at(second),
            task: Some(r"\Backup".into()),
            instance,
            code,
        }
    }

    fn at(second: u8) -> UtcTimestamp {
        time(&format!("2026-03-01T02:30:{second:02}Z"))
    }

    /// What the monitor makes of it, in the order in which the runs began.
    fn runs(observations: Vec<ExecutionObservation>) -> Vec<TaskExecution> {
        let ids = SequentialIdGenerator::default();
        let mut state = MonitorState::default();
        for observation in observations {
            let input = EngineInput::Scheduler(SchedulerEvent::Observation(observation));
            state = reduce(&state, input, at(59), &ids).0;
        }
        let mut runs = (*state.loose).clone();
        runs.sort_by_key(|run| run.id);
        runs
    }

    fn read(tracker: &mut RunTracker, events: &[EventFacts]) -> Vec<ExecutionObservation> {
        let observe = |event| tracker.read(event, Origin::Live);
        events.iter().flat_map(observe).collect()
    }

    const A: Option<u128> = Some(0xA1);
    const B: Option<u128> = Some(0xB2);

    fn one(events: &[EventFacts]) -> TaskExecution {
        let runs = runs(read(&mut RunTracker::default(), events));
        let [run] = runs.as_slice() else {
            panic!("one run expected: {runs:?}");
        };
        run.clone()
    }

    fn code(run: &TaskExecution) -> Option<(u32, Option<&'static str>)> {
        run.scheduler_result
            .known()
            .map(|result| (result.code, result.description))
    }

    /// The sequences are those of a real Windows.
    #[test]
    fn a_successful_run() {
        let run = one(&[
            event(325, 0, None, None),
            event(110, 0, A, None),
            event(129, 1, None, None),
            event(100, 1, A, None),
            event(200, 1, A, None),
            event(201, 9, A, Some(0)),
            event(102, 9, A, None),
        ]);

        assert_eq!(run.triggered_at, Availability::Known(at(0)));
        assert_eq!(run.started_at, Availability::Known(at(1)));
        assert_eq!(run.finished_at, Availability::Known(at(9)));
        assert!(matches!(run.result(), ExecutionResult::ConfirmedSuccess(_)));
    }

    #[test]
    fn ct_win_24_endings() {
        let started = [event(110, 0, A, None), event(100, 1, A, None)];
        let with = |more: &[EventFacts]| one(&[&started, more].concat());
        let failed = ExecutionResult::Failed;
        let unknown = ExecutionResult::ResultUnknown(UnknownReason::NotReported);

        let exit_code = with(&[event(201, 2, A, Some(0x8007_0003)), event(102, 2, A, None)]);
        assert_eq!(exit_code.result(), failed(FailureReason::SchedulerReported));
        assert_eq!(code(&exit_code), Some((3, None)));

        // Without an event for the start.
        let missing = one(&[
            event(110, 0, A, None),
            event(203, 1, A, Some(0x8007_0002)),
            event(101, 1, None, Some(0x8007_0002)),
        ]);
        assert_eq!(missing.result(), failed(FailureReason::LaunchFailed));
        assert_eq!(
            code(&missing),
            Some((0x8007_0002, Some("a file was not found")))
        );
        assert_eq!(missing.started_at, Availability::not_provided());

        let stopped = with(&[
            event(330, 2, A, None),
            event(201, 2, A, Some(CANCELLED)),
            event(102, 2, A, None),
            event(111, 2, A, None),
        ]);
        assert_eq!(stopped.result(), ExecutionResult::Stopped);

        // The reason comes last.
        let timeout = with(&[
            event(201, 2, A, Some(CANCELLED)),
            event(102, 2, A, None),
            event(329, 3, A, None),
        ]);
        assert_eq!(timeout.result(), failed(FailureReason::Timeout));
        assert_eq!(timeout.finished_at, Availability::Known(at(2)));

        let unclear = with(&[event(102, 2, A, None)]);
        assert_eq!(unclear.result(), unknown);

        let mut tracker = RunTracker::default();
        let mut seen = read(&mut tracker, &started);
        let running = BTreeSet::from([task_id(r"\Backup").unwrap()]);
        seen.extend(tracker.end_lost(&running, false, Origin::Live));
        // The end may be on its way.
        seen.extend(tracker.end_lost(&BTreeSet::new(), false, Origin::Live));
        assert!(runs(seen.clone())[0].is_in_progress());
        seen.extend(tracker.end_lost(&BTreeSet::new(), false, Origin::Live));
        assert_eq!(runs(seen.clone())[0].result(), unknown);
        // And even then it counts.
        seen.extend(read(
            &mut tracker,
            &[event(201, 9, A, Some(0)), event(102, 9, A, None)],
        ));
        let run = &runs(seen)[0];
        assert!(matches!(run.result(), ExecutionResult::ConfirmedSuccess(_)));
        assert_eq!(run.finished_at, Availability::Known(at(9)));
    }

    #[test]
    fn ct_win_25_ignored_launch_skipped() {
        let mut tracker = RunTracker::default();
        let seen = read(
            &mut tracker,
            &[
                event(110, 0, A, None),
                event(100, 1, A, None),
                event(110, 5, B, None),
                event(322, 5, A, None),
            ],
        );

        let [running, skipped] = &runs(seen)[..] else {
            panic!("two runs expected");
        };
        assert!(running.is_in_progress());
        let reason = SkipReason::AlreadyRunning;
        assert_eq!(skipped.result(), ExecutionResult::Skipped(reason));
        assert_eq!(skipped.triggered_at, Availability::Known(at(5)));
        // What the other trigger announced never took place.
        let lost = tracker.end_lost(&BTreeSet::new(), true, Origin::Live);
        assert_eq!(lost.len(), 1);
    }

    #[test]
    fn the_last_action_decides() {
        let run = one(&[
            event(100, 1, A, None),
            event(201, 2, A, Some(0x8007_0001)),
            event(201, 3, A, Some(0)),
            event(102, 3, A, None),
        ]);

        assert!(matches!(run.result(), ExecutionResult::ConfirmedSuccess(_)));
    }

    #[test]
    fn a_launch_failure_told_by_one_event_is_a_run() {
        let run = one(&[event(101, 1, None, Some(0x8007_10E0))]);

        let failed = ExecutionResult::Failed(FailureReason::LaunchFailed);
        assert_eq!(run.result(), failed);
    }

    #[test]
    fn a_missed_run_is_known_by_when_it_was_noticed() {
        let run = one(&[event(153, 7, None, None)]);

        assert_eq!(run.result(), ExecutionResult::Missed);
        assert_eq!(run.order_time(), at(7));
    }

    #[test]
    fn the_last_result_settles_an_ambiguous_code() {
        for (reported, kept, corrected) in [
            // The program itself returned an error of Windows.
            (0x8007_0002, 0x8007_0002, Some(Some("a file was not found"))),
            (0x8007_2345, 0x0001_2345, Some(None)),
            // As assumed.
            (0x8007_0003, 3, None),
            // Of another run.
            (0x8007_0003, 4, None),
        ] {
            let mut tracker = RunTracker::default();
            let mut seen = read(
                &mut tracker,
                &[
                    event(100, 1, A, None),
                    event(201, 2, A, Some(reported)),
                    event(102, 2, A, None),
                ],
            );

            let task = task_id(r"\Backup").unwrap();
            let settled = tracker.settle(&task, at(0), kept);

            assert_eq!(settled.is_some(), corrected.is_some(), "{kept:#x}");
            seen.extend(settled);
            if let Some(description) = corrected {
                assert_eq!(code(&runs(seen)[0]), Some((kept, description)));
            }
        }
    }

    #[test]
    fn only_so_many_runs_are_remembered() {
        let mut tracker = RunTracker::default();
        for instance in 0..KEPT_RUNS as u128 + 9 {
            read(&mut tracker, &[event(100, 1, Some(instance), None)]);
        }

        assert_eq!(tracker.runs.len(), KEPT_RUNS);
    }
}
