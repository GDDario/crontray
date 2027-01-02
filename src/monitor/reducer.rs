//! Decides the new state from the old one and one input. The same inputs always
//! give the same state and effects.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::Duration,
};

use super::{
    events::{
        Candidate, ChangedAspect, ExecutionObservation, START_TOLERANCE, SchedulerEvent, Step,
        TaskChange, TaskChangeKind,
    },
    state::{KEPT_EXECUTIONS, MonitorState, TaskEntry},
};
use crate::{
    core::{clock::UtcTimestamp, ids::IdGenerator},
    scheduler::{
        capabilities::{Discovery, ProviderHealth},
        models::{
            Attribution, Availability, Ending, ExecutionId, ExecutionResult, ExecutionSubject,
            Origin, RunKey, ScheduledTask, SchedulerKind, SchedulerVerdict, TaskExecution, TaskId,
        },
    },
};

/// What ended longer ago than this is history, whoever reports it.
const NEWS: Duration = Duration::from_secs(5 * 60);

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum EngineInput {
    Scheduler(SchedulerEvent),
    /// The user has seen this failure.
    Acknowledge(ExecutionId),
}

/// What has to be done about a new state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Effect {
    /// An execution is new, or more is known about it.
    RecordExecution(Box<TaskExecution>),
    RecordTaskChange(TaskChange),
    /// A problem that has just happened.
    Notify(Candidate),
    /// Something that is shown has changed.
    Publish,
}

/// Applies `input`. Without effects the state is the same as before.
pub fn reduce(
    state: &MonitorState,
    input: EngineInput,
    now: UtcTimestamp,
    ids: &dyn IdGenerator,
) -> (MonitorState, Vec<Effect>) {
    let mut next = state.clone();
    let mut effects = match input {
        EngineInput::Scheduler(SchedulerEvent::Resync(kind, discovery)) => {
            resync(&mut next, kind, discovery, now)
        }
        EngineInput::Scheduler(SchedulerEvent::CapabilitiesChanged(kind, capabilities)) => {
            let health = capabilities.health();
            next.providers.entry(kind).or_default().capabilities = Some(capabilities);
            set_health(&mut next, kind, health)
        }
        EngineInput::Scheduler(SchedulerEvent::HealthChanged(kind, health)) => {
            set_health(&mut next, kind, health)
        }
        EngineInput::Scheduler(SchedulerEvent::Observation(observation)) => {
            observe(&mut next, observation, now, ids)
        }
        EngineInput::Acknowledge(execution) => {
            acknowledge(&mut next, execution);
            Vec::new()
        }
    };
    if next != *state {
        effects.push(Effect::Publish);
    }

    (next, effects)
}

/// An integration that never worked is a limitation, not news.
fn set_health(
    state: &mut MonitorState,
    kind: SchedulerKind,
    health: ProviderHealth,
) -> Vec<Effect> {
    let fails = health.is_failure();
    let before = state
        .providers
        .entry(kind)
        .or_default()
        .health
        .replace(health);
    let worked = before.is_some_and(|before| !before.is_failure());

    if fails && worked {
        vec![Effect::Notify(Candidate::Scheduler(kind))]
    } else {
        Vec::new()
    }
}

/// Replaces the tasks of one scheduler, keeping what is known of their runs.
fn resync(
    state: &mut MonitorState,
    kind: SchedulerKind,
    discovery: Discovery,
    now: UtcTimestamp,
) -> Vec<Effect> {
    let provider = state.providers.entry(kind).or_default();
    provider.unreadable = discovery.unreadable;
    // Whether a task found at the first look is new cannot be known.
    let first = !std::mem::replace(&mut provider.discovered, true);

    let found: BTreeMap<TaskId, ScheduledTask> = discovery
        .tasks
        .into_iter()
        .map(|task| (task.id.clone(), task))
        .collect();
    let gone: Vec<_> = state
        .tasks
        .iter()
        .filter(|(id, entry)| entry.task.kind == kind && !found.contains_key(*id))
        .map(|(id, _)| id.clone())
        .collect();

    let mut changes = Vec::new();
    for id in gone {
        if let Some(entry) = state.tasks.remove(&id) {
            // A run in progress may still be seen to end.
            let running = entry.executions.iter().filter(|run| run.is_in_progress());
            let loose = Arc::make_mut(&mut state.loose);
            loose.extend(running.cloned());
        }
        changes.push((id, TaskChangeKind::Removed));
    }
    for (id, task) in found {
        match state.tasks.get_mut(&id) {
            None => {
                state
                    .tasks
                    .insert(id.clone(), Arc::new(TaskEntry::new(task)));
                if !first {
                    changes.push((id, TaskChangeKind::Added));
                }
            }
            Some(entry) if entry.task != task => {
                let aspects = changed_aspects(&entry.task, &task);
                Arc::make_mut(entry).task = task;
                if !aspects.is_empty() {
                    changes.push((id, TaskChangeKind::Changed(aspects)));
                }
            }
            Some(_) => {}
        }
    }

    changes
        .into_iter()
        .map(|(task, kind)| {
            Effect::RecordTaskChange(TaskChange {
                task,
                at: now,
                kind,
            })
        })
        .collect()
}

/// What differs in the definition. Empty when only the times of runs do.
fn changed_aspects(old: &ScheduledTask, new: &ScheduledTask) -> BTreeSet<ChangedAspect> {
    let command = old.command != new.command || old.arguments != new.arguments;
    let mut aspects: BTreeSet<_> = [
        (old.schedule != new.schedule, ChangedAspect::Schedule),
        (command, ChangedAspect::Command),
        (old.enabled != new.enabled, ChangedAspect::EnabledState),
        (old.owner != new.owner, ChangedAspect::Account),
    ]
    .into_iter()
    .filter_map(|(changed, aspect)| changed.then_some(aspect))
    .collect();
    if aspects.is_empty() && old.fingerprint != new.fingerprint {
        aspects.insert(ChangedAspect::Other);
    }

    aspects
}

/// Adds the evidence to the execution it belongs to, or starts a new one.
fn observe(
    state: &mut MonitorState,
    observation: ExecutionObservation,
    now: UtcTimestamp,
    ids: &dyn IdGenerator,
) -> Vec<Effect> {
    let entry = match &observation.task {
        Attribution::Exact(id) => state.tasks.get_mut(id),
        Attribution::Ambiguous(_) => None,
    };
    let (name, account) = match &entry {
        Some(entry) => (entry.task.name.text.clone(), entry.task.owner.clone()),
        None => (String::new(), Availability::not_provided()),
    };
    // Cloned only once something changes.
    let known = match &entry {
        Some(entry) => &entry.executions,
        None => &*state.loose,
    };

    let found = known.iter().position(|run| is_same_run(run, &observation));
    let mut run = match found {
        Some(index) => known[index].clone(),
        None => TaskExecution::new(ExecutionSubject {
            id: ids.new_execution_id().into(),
            task: observation.task.clone(),
            task_name: name,
            kind: observation.scheduler,
            account,
            run: observation.run.clone(),
            first_seen: now,
            origin: observation.origin,
        }),
    };
    apply(&mut run, &observation);
    if found.is_some_and(|index| known[index] == run) {
        return Vec::new();
    }
    run.last_seen = now;
    let was_problem = found.is_some_and(|index| is_problem(&known[index]));
    let news = !was_problem && entry.is_some() && is_news(&run, &observation, now);

    let executions = match entry {
        Some(entry) => &mut Arc::make_mut(entry).executions,
        None => Arc::make_mut(&mut state.loose),
    };
    match found {
        Some(index) => executions[index] = run.clone(),
        None => executions.push(run.clone()),
    }
    executions.sort_by_key(|run| (run.order_time(), run.id));
    forget_oldest(executions);

    let run = Box::new(run);
    let mut effects = vec![Effect::RecordExecution(run.clone())];
    if news {
        effects.push(Effect::Notify(Candidate::Run(run)));
    }

    effects
}

fn is_problem(run: &TaskExecution) -> bool {
    matches!(
        run.result(),
        ExecutionResult::Failed(_) | ExecutionResult::Missed
    )
}

/// Whether the run is a problem that has just happened. When the end is not
/// reported, it was seen between two looks.
fn is_news(run: &TaskExecution, observation: &ExecutionObservation, now: UtcTimestamp) -> bool {
    let happened = run.finished_at.known().copied().or(run.noticed_at);
    let recent = happened.is_none_or(|at| now.since(at).is_none_or(|ago| ago <= NEWS));

    is_problem(run) && observation.origin == Origin::Live && recent
}

/// Whether the evidence is of `run`: by the scheduler's identity when both have
/// one, otherwise by the start.
fn is_same_run(run: &TaskExecution, observation: &ExecutionObservation) -> bool {
    if run.task != observation.task {
        return false;
    }
    match (&run.run, &observation.run) {
        // Two sources that each identify the run in their own way.
        (Some(RunKey::Named(_)), Some(RunKey::LastRun(_)))
        | (Some(RunKey::LastRun(_)), Some(RunKey::Named(_))) => {}
        (Some(one), Some(other)) => return one == other,
        _ => {}
    }

    let start = run.started_at.known().or(run.triggered_at.known());
    let near = |at: &UtcTimestamp| {
        start.is_some_and(|start| {
            let apart = at.since(*start).or_else(|| start.since(*at));
            apart.is_some_and(|apart| apart <= START_TOLERANCE)
        })
    };
    match &observation.step {
        Step::Triggered { at } | Step::Started { at } => {
            near(at) || (run.is_in_progress() && start.is_none())
        }
        Step::Finished {
            started_at: Some(at),
            ..
        } => near(at),
        // Without an identity or a start, it ends the run that is going on.
        Step::Finished {
            started_at: None,
            ending,
        } => run.is_in_progress() || (run.finished_at == ending.at && ending.at.known().is_some()),
        Step::Missed { expected_at, .. } => {
            run.result() == ExecutionResult::Missed
                && expected_at.known().is_some()
                && run.triggered_at == *expected_at
        }
        Step::Skipped { .. } => false,
    }
}

fn apply(run: &mut TaskExecution, observation: &ExecutionObservation) {
    match &observation.step {
        Step::Triggered { at } => run.trigger(*at),
        Step::Started { at } => {
            // A later source does not correct the first.
            if run.started_at.known().is_none() {
                run.start(*at);
            }
        }
        Step::Finished { started_at, ending } => {
            if let Some(at) = started_at
                && run.started_at.known().is_none()
            {
                run.start(*at);
            }
            finish(run, ending);
        }
        Step::Missed {
            expected_at,
            noticed_at,
        } => run.miss(expected_at.clone(), *noticed_at),
        Step::Skipped { at, reason } => {
            run.trigger(*at);
            run.skip(*reason);
        }
    }
    // The identity that the scheduler gave is the better one.
    if matches!(run.run, None | Some(RunKey::LastRun(_))) && observation.run.is_some() {
        run.run.clone_from(&observation.run);
    }
    if !run.evidence.contains(&observation.evidence) {
        run.evidence.push(observation.evidence);
    }
}

/// Ends the run, without giving up what a better source said before.
fn finish(run: &mut TaskExecution, ending: &Ending) {
    let verdict = ending.scheduler_result.known().map(|result| result.verdict);
    let says_nothing =
        ending.exit.known().is_none() && matches!(verdict, None | Some(SchedulerVerdict::Unclear));
    if says_nothing && !run.is_in_progress() {
        return;
    }

    let mut ending = ending.clone();
    if ending.at.known().is_none() && run.finished_at.known().is_some() {
        ending.at.clone_from(&run.finished_at);
    }
    run.finish(ending);
}

fn forget_oldest(executions: &mut Vec<TaskExecution>) {
    let concluded = executions.iter().filter(|run| !run.is_in_progress());
    let mut surplus = concluded.count().saturating_sub(KEPT_EXECUTIONS);
    executions.retain(|run| {
        let forget = surplus > 0 && !run.is_in_progress();
        surplus -= usize::from(forget);
        !forget
    });
}

/// Marks a failure as seen. Its result stays what it was.
fn acknowledge(state: &mut MonitorState, execution: ExecutionId) {
    let failed = |run: &TaskExecution| {
        run.id == execution && matches!(run.result(), ExecutionResult::Failed(_))
    };
    let entry = state
        .tasks
        .values_mut()
        .find(|entry| entry.executions.iter().any(failed));
    if let Some(entry) = entry {
        Arc::make_mut(entry).acknowledged.insert(execution);
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::{
        core::ids::SequentialIdGenerator,
        scheduler::models::{
            AttentionReason, EnabledState, EvidenceRef, ExitStatus, FailureReason, Schedule,
            SensitiveText, SkipReason, TaskStatus, Unavailable,
            tests::{ending, instant, task},
        },
    };

    /// A monitor fed by hand.
    struct Script {
        state: MonitorState,
        ids: SequentialIdGenerator,
        effects: Vec<Effect>,
        evidence: u64,
        now: UtcTimestamp,
    }

    impl Script {
        fn new(tasks: Vec<ScheduledTask>) -> Self {
            let mut script = Self {
                state: MonitorState::default(),
                ids: SequentialIdGenerator::default(),
                effects: Vec::new(),
                evidence: 0,
                now: instant("2026-03-01T03:00:00Z"),
            };
            script.resync(tasks);
            script
        }

        fn backup() -> Self {
            Self::new(vec![task("backup")])
        }

        fn input(&mut self, input: EngineInput) {
            (self.state, self.effects) = reduce(&self.state, input, self.now, &self.ids);
        }

        fn resync(&mut self, tasks: Vec<ScheduledTask>) {
            let discovery = Discovery {
                tasks,
                unreadable: Vec::new(),
            };
            let event = SchedulerEvent::Resync(SchedulerKind::Mock, discovery);
            self.input(EngineInput::Scheduler(event));
        }

        fn observe(&mut self, run: Option<&str>, step: Step) {
            self.evidence += 1;
            let observation = ExecutionObservation {
                scheduler: SchedulerKind::Mock,
                task: Attribution::Exact(task("backup").id),
                run: run.map(|name| RunKey::Named(name.into())),
                step,
                evidence: EvidenceRef::Script(self.evidence),
                origin: Origin::Live,
            };
            self.input(EngineInput::Scheduler(SchedulerEvent::Observation(
                observation,
            )));
        }

        fn started(&mut self, run: Option<&str>, at: &str) {
            self.observe(run, Step::Started { at: instant(at) });
        }

        fn finished(&mut self, run: Option<&str>, at: &str, exit: Option<ExitStatus>) {
            let step = Step::Finished {
                started_at: None,
                ending: ending(at, exit, None),
            };
            self.observe(run, step);
        }

        fn executions(&self) -> &[TaskExecution] {
            &self.state.tasks[&task("backup").id].executions
        }

        fn status(&self) -> TaskStatus {
            let id = task("backup").id;
            let snapshot = self.state.snapshot(&[], false);
            let view = snapshot.tasks.iter().find(|view| view.entry.task.id == id);
            view.unwrap().status
        }

        fn candidates(&self) -> Vec<&Candidate> {
            self.effects
                .iter()
                .filter_map(|effect| match effect {
                    Effect::Notify(candidate) => Some(candidate),
                    _ => None,
                })
                .collect()
        }

        /// Evidence that Task Scheduler keeps of the last run.
        fn last_run(&mut self, at: &str, verdict: SchedulerVerdict) {
            let at = instant(at);
            let step = Step::Finished {
                started_at: Some(at),
                ending: Ending {
                    at: Availability::not_provided(),
                    ..ending("2026-03-01T02:00:00Z", None, Some(verdict))
                },
            };
            let observation = ExecutionObservation {
                scheduler: SchedulerKind::Mock,
                task: Attribution::Exact(task("backup").id),
                run: Some(RunKey::LastRun(at)),
                step,
                evidence: EvidenceRef::LastRunRecord,
                origin: Origin::Live,
            };
            self.input(EngineInput::Scheduler(SchedulerEvent::Observation(
                observation,
            )));
        }

        fn changes(&self) -> Vec<&TaskChangeKind> {
            self.effects
                .iter()
                .filter_map(|effect| match effect {
                    Effect::RecordTaskChange(change) => Some(&change.kind),
                    _ => None,
                })
                .collect()
        }
    }

    const OK: Option<ExitStatus> = Some(ExitStatus::Code(0));
    const ERROR: Option<ExitStatus> = Some(ExitStatus::Code(1));

    #[test]
    fn ct_mon_02_lifecycle() {
        let mut script = Script::backup();
        let triggered = instant("2026-03-01T02:00:00Z");
        script.observe(None, Step::Triggered { at: triggered });
        assert_eq!(script.status(), TaskStatus::Running);
        script.started(None, "2026-03-01T02:00:01Z");
        script.finished(None, "2026-03-01T02:03:00Z", OK);

        let [run] = script.executions() else {
            panic!("one execution expected");
        };
        assert_eq!(run.triggered_at, Availability::Known(triggered));
        assert_eq!(
            run.started_at,
            Availability::Known(instant("2026-03-01T02:00:01Z"))
        );
        assert_eq!(
            run.finished_at,
            Availability::Known(instant("2026-03-01T02:03:00Z"))
        );
        assert_eq!(script.status(), TaskStatus::LastSucceeded);
    }

    #[test]
    fn ct_mon_03_merge_by_run_identity() {
        let mut script = Script::backup();
        script.started(Some("inv-7"), "2026-03-01T02:00:01Z");
        script.finished(Some("inv-7"), "2026-03-01T02:03:00Z", ERROR);

        let [run] = script.executions() else {
            panic!("one execution expected");
        };
        assert_eq!(
            run.result(),
            ExecutionResult::Failed(FailureReason::NonZeroExit)
        );
    }

    #[test]
    fn ct_mon_03_without_identity_the_start_decides() {
        let mut script = Script::backup();
        script.started(None, "2026-03-01T02:00:01Z");
        script.started(None, "2026-03-01T02:00:03Z");
        assert_eq!(script.executions().len(), 1);

        script.started(None, "2026-03-01T02:00:06Z");
        assert_eq!(script.executions().len(), 2);
    }

    #[test]
    fn ct_mon_04_finish_only_no_start_invented() {
        let mut script = Script::backup();
        script.finished(None, "2026-03-01T02:03:00Z", OK);

        let [run] = script.executions() else {
            panic!("one execution expected");
        };
        assert_eq!(run.started_at, Availability::not_provided());
        assert_eq!(script.status(), TaskStatus::LastSucceeded);
    }

    #[test]
    fn a_run_seen_by_two_sources_is_one() {
        let mut script = Script::backup();
        // The last run is kept in whole seconds.
        script.last_run("2026-03-01T02:00:01Z", SchedulerVerdict::Success);
        script.started(Some("a"), "2026-03-01T02:00:01.7Z");
        script.finished(Some("a"), "2026-03-01T02:03:00Z", ERROR);
        // Of the same run, and it says less.
        script.last_run("2026-03-01T02:00:01Z", SchedulerVerdict::Unclear);

        let [run] = script.executions() else {
            panic!("one execution expected");
        };
        assert_eq!(run.run, Some(RunKey::Named("a".into())));
        let end = instant("2026-03-01T02:03:00Z");
        assert_eq!(run.finished_at, Availability::Known(end));
        let failed = ExecutionResult::Failed(FailureReason::NonZeroExit);
        assert_eq!(run.result(), failed);

        // A clear result without the time of the end corrects only the result.
        script.last_run("2026-03-01T02:00:01Z", SchedulerVerdict::Stopped);
        let run = &script.executions()[0];
        assert_eq!(run.finished_at, Availability::Known(end));
        assert_eq!(run.result(), ExecutionResult::Stopped);
    }

    #[test]
    fn ct_mon_23_live_notification_candidates() {
        let run = |script: &Script| match script.candidates()[..] {
            [Candidate::Run(run)] => (**run).clone(),
            ref other => panic!("one run expected: {other:?}"),
        };
        let end = "2026-03-01T02:59:57Z";

        let mut script = Script::backup();
        script.finished(Some("a"), end, ERROR);
        let failed = ExecutionResult::Failed(FailureReason::NonZeroExit);
        assert_eq!(run(&script).result(), failed);
        // More about the same failure is not another one.
        script.started(Some("a"), "2026-03-01T02:59:50Z");
        assert!(script.candidates().is_empty());

        let mut script = Script::backup();
        script.finished(None, end, Some(ExitStatus::Signal(9)));
        assert!(run(&script).is_unexpected_termination());

        let mut script = Script::backup();
        let missed = Step::Missed {
            expected_at: Availability::not_provided(),
            noticed_at: Some(instant(end)),
        };
        script.observe(None, missed);
        assert_eq!(run(&script).result(), ExecutionResult::Missed);

        let mut script = Script::backup();
        let kind = SchedulerKind::Mock;
        let mut health = |health| {
            let event = SchedulerEvent::HealthChanged(kind, health);
            script.input(EngineInput::Scheduler(event));
            script.candidates().into_iter().cloned().collect::<Vec<_>>()
        };
        let broken = ProviderHealth::Unavailable(Unavailable::NotProvided);
        assert_eq!(health(broken.clone()), [], "it never worked");
        assert_eq!(health(ProviderHealth::Active), []);
        assert_eq!(health(broken.clone()), [Candidate::Scheduler(kind)]);
        assert_eq!(health(broken), [], "nothing new");
    }

    #[test]
    fn ct_mon_24_backfill_no_candidates() {
        let mut script = Script::backup();
        // Three hours old, whatever the source says of it.
        script.now = instant("2026-03-01T05:03:00Z");
        script.finished(Some("a"), "2026-03-01T02:03:00Z", ERROR);
        assert!(script.candidates().is_empty());

        let observation = ExecutionObservation {
            scheduler: SchedulerKind::Mock,
            task: Attribution::Exact(task("backup").id),
            run: None,
            step: Step::Finished {
                started_at: None,
                ending: ending("2026-03-01T05:02:00Z", ERROR, None),
            },
            evidence: EvidenceRef::Script(9),
            origin: Origin::Backfilled,
        };
        script.input(EngineInput::Scheduler(SchedulerEvent::Observation(
            observation,
        )));

        assert!(script.candidates().is_empty());
        assert_eq!(script.executions().len(), 2);
    }

    #[test]
    fn duplicate_evidence_changes_nothing() {
        let mut script = Script::backup();
        script.finished(Some("a"), "2026-03-01T02:03:00Z", OK);
        let before = script.state.clone();
        script.evidence -= 1;

        script.finished(Some("a"), "2026-03-01T02:03:00Z", OK);

        assert_eq!(script.state, before);
        assert!(script.effects.is_empty());
    }

    #[test]
    fn ct_mon_10_scheduler_reported_miss() {
        let mut script = Script::backup();
        let expected_at = Availability::Known(instant("2026-03-01T02:00:00Z"));
        let noticed_at = None;
        script.observe(
            None,
            Step::Missed {
                expected_at,
                noticed_at,
            },
        );

        assert_eq!(script.executions()[0].result(), ExecutionResult::Missed);
        let missed = TaskStatus::Attention(AttentionReason::MissedRun);
        assert_eq!(script.status(), missed);
    }

    #[test]
    fn misses_without_an_expected_time_are_separate() {
        let mut script = Script::backup();
        for _ in 0..2 {
            let expected_at = Availability::not_provided();
            let noticed_at = None;
            script.observe(
                None,
                Step::Missed {
                    expected_at,
                    noticed_at,
                },
            );
        }

        assert_eq!(script.executions().len(), 2);
    }

    #[test]
    fn a_skipped_run_is_no_failure() {
        let mut script = Script::backup();
        let at = instant("2026-03-01T02:00:00Z");
        let reason = SkipReason::AlreadyRunning;
        script.observe(None, Step::Skipped { at, reason });

        assert_eq!(script.status(), TaskStatus::Idle);
    }

    #[test]
    fn ct_mon_11_unexpected_termination() {
        use FailureReason::{CoreDump, OutOfMemory, Signal, Watchdog};
        for (exit, verdict, expected) in [
            (Some(ExitStatus::Signal(9)), None, Signal),
            (None, Some(SchedulerVerdict::Failed(CoreDump)), CoreDump),
            (
                None,
                Some(SchedulerVerdict::Failed(OutOfMemory)),
                OutOfMemory,
            ),
            (None, Some(SchedulerVerdict::Failed(Watchdog)), Watchdog),
        ] {
            let mut script = Script::backup();
            script.started(None, "2026-03-01T02:00:01Z");
            let step = Step::Finished {
                started_at: None,
                ending: ending("2026-03-01T02:01:00Z", exit, verdict),
            };
            script.observe(None, step);

            let run = &script.executions()[0];
            assert_eq!(run.result(), ExecutionResult::Failed(expected));
            assert!(run.is_unexpected_termination());
        }
    }

    #[test]
    fn ct_mon_13_change_records() {
        let changed = |aspect| TaskChangeKind::Changed([aspect].into());
        let rescheduled = ScheduledTask {
            schedule: Schedule {
                expression: "0 3 * * *".into(),
                ..task("backup").schedule
            },
            ..task("backup")
        };
        let disabled = ScheduledTask {
            enabled: Availability::Known(EnabledState::Disabled),
            ..task("backup")
        };
        let other_command = ScheduledTask {
            command: Availability::Known(SensitiveText::new("/bin/s3cret")),
            ..task("backup")
        };

        for (tasks, expected) in [
            (vec![rescheduled], changed(ChangedAspect::Schedule)),
            (vec![disabled], changed(ChangedAspect::EnabledState)),
            (vec![other_command], changed(ChangedAspect::Command)),
            (vec![], TaskChangeKind::Removed),
            (vec![task("backup"), task("new")], TaskChangeKind::Added),
        ] {
            let mut script = Script::backup();
            assert!(script.changes().is_empty(), "nothing is new at first");

            script.resync(tasks);

            assert_eq!(script.changes(), [&expected]);
            assert!(!format!("{:?}", script.effects).contains("s3cret"));
        }
    }

    #[test]
    fn ct_mon_14_unchanged_resync_noop() {
        let tasks: Vec<_> = (0..40).map(|n| task(&format!("task {n}"))).collect();
        let mut script = Script::new(tasks.clone());
        let before = script.state.clone();

        script.resync(tasks);

        assert!(script.effects.is_empty());
        assert_eq!(script.state, before);
    }

    #[test]
    fn ct_mon_18_acknowledge() {
        let mut script = Script::backup();
        script.finished(None, "2026-03-01T02:03:00Z", ERROR);
        let failed = script.executions()[0].clone();
        assert_eq!(script.status(), TaskStatus::LastFailed);

        script.input(EngineInput::Acknowledge(failed.id));

        assert_eq!(script.status(), TaskStatus::Idle);
        assert_eq!(script.executions()[0], failed);
    }

    #[test]
    fn ct_mon_25_late_older_run_keeps_status() {
        let mut script = Script::backup();
        script.finished(Some("b"), "2026-03-01T02:10:00Z", OK);
        script.finished(Some("a"), "2026-03-01T02:01:00Z", ERROR);

        assert_eq!(script.executions().len(), 2);
        assert_eq!(script.status(), TaskStatus::LastSucceeded);
    }

    #[test]
    fn ct_mon_28_future_run_does_not_hide_later_ones() {
        let future = "2026-03-01T05:30:00Z";
        let mut script = Script::backup();
        script.now = instant("2026-03-01T02:40:00Z");
        script.finished(Some("a"), future, OK);
        script.now = instant("2026-03-01T03:00:00Z");
        script.finished(Some("b"), "2026-03-01T03:00:00Z", ERROR);

        assert_eq!(script.status(), TaskStatus::LastFailed);
        let earlier = &script.executions()[0];
        assert_eq!(earlier.finished_at.known(), Some(&instant(future)));
    }

    #[test]
    fn a_long_run_that_ends_last_is_the_latest() {
        let mut script = Script::backup();
        script.now = instant("2026-03-01T01:00:00Z");
        script.started(Some("long"), "2026-03-01T01:00:00Z");
        script.now = instant("2026-03-01T02:05:00Z");
        script.finished(Some("short"), "2026-03-01T02:05:00Z", OK);
        script.now = instant("2026-03-01T03:00:00Z");
        script.finished(Some("long"), "2026-03-01T03:00:00Z", ERROR);

        assert_eq!(script.status(), TaskStatus::LastFailed);
    }

    #[test]
    fn a_run_of_a_removed_task_can_still_end() {
        let mut script = Script::backup();
        script.started(Some("a"), "2026-03-01T02:00:01Z");
        script.resync(Vec::new());
        script.finished(Some("a"), "2026-03-01T02:03:00Z", OK);

        assert_eq!(script.state.loose.len(), 1);
        assert!(!script.state.loose[0].is_in_progress());
    }

    #[test]
    fn only_the_newest_executions_are_kept() {
        let mut script = Script::backup();
        for n in 0..KEPT_EXECUTIONS + 5 {
            let at = format!("2026-03-01T{:02}:{:02}:00Z", n / 60, n % 60);
            script.finished(Some(&n.to_string()), &at, OK);
        }

        assert_eq!(script.executions().len(), KEPT_EXECUTIONS);
        let oldest = script.executions()[0].event_time();
        assert_eq!(oldest, instant("2026-03-01T00:05:00Z"));
    }

    proptest! {
        #[test]
        fn ct_mon_01_deterministic(steps in prop::collection::vec((0..4u8, 0..5u8, 0..59u8), 200)) {
            let play = || {
                let mut script = Script::backup();
                let mut effects = Vec::new();
                for (kind, run, second) in &steps {
                    let run = (*run > 0).then(|| run.to_string());
                    let run = run.as_deref();
                    let at = format!("2026-03-01T02:00:{second:02}Z");
                    match kind {
                        0 => script.observe(run, Step::Triggered { at: instant(&at) }),
                        1 => script.started(run, &at),
                        2 => script.finished(run, &at, OK),
                        _ => script.finished(run, &at, ERROR),
                    }
                    effects.extend(script.effects.clone());
                }
                (script.state, effects)
            };

            prop_assert_eq!(play(), play());
        }
    }
}
