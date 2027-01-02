//! The status of a task, and the one status of everything. Nothing else may
//! compute either.

use std::collections::BTreeMap;

use super::state::{ProviderState, TaskEntry, TaskView};
use crate::scheduler::{
    capabilities::ProviderHealth,
    models::{
        AttentionReason, Availability, EnabledState, ExecutionResult, SchedulerKind, TaskExecution,
        TaskStatus, UnknownReason,
    },
};

/// The status that the executions and the definition of a task support.
/// `ambiguous` are the executions that may be of this task or of another.
pub fn task_status<'a>(
    entry: &TaskEntry,
    ambiguous: impl Iterator<Item = &'a TaskExecution>,
) -> TaskStatus {
    if entry.task.enabled == Availability::Known(EnabledState::Disabled) {
        return TaskStatus::Disabled;
    }
    if entry.running().is_some() {
        return TaskStatus::Running;
    }

    let latest = entry.latest_concluded();
    let maybe_newer = ambiguous.map(TaskExecution::order_time).max();
    let unclear = match (latest, maybe_newer) {
        (Some(latest), Some(other)) => other > latest.order_time(),
        (None, other) => other.is_some(),
        (Some(_), None) => false,
    };
    let acknowledged = latest.is_some_and(|run| entry.acknowledged.contains(&run.id));

    match latest.map(TaskExecution::result) {
        Some(ExecutionResult::Failed(_)) if !acknowledged => TaskStatus::LastFailed,
        Some(ExecutionResult::Missed) => TaskStatus::Attention(AttentionReason::MissedRun),
        Some(ExecutionResult::ResultUnknown(UnknownReason::MonitoringInterrupted)) => {
            TaskStatus::Attention(AttentionReason::MonitoringInterrupted)
        }
        _ if unclear => TaskStatus::Unverified,
        None if entry.task.last_run.known().is_none() => TaskStatus::NeverRun,
        Some(ExecutionResult::ResultUnknown(_)) => TaskStatus::Unverified,
        Some(ExecutionResult::ConfirmedSuccess(_)) => TaskStatus::LastSucceeded,
        _ => TaskStatus::Idle,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StatusLevel {
    /// Nothing is being monitored.
    Gray,
    /// Something failed.
    Red,
    /// Something is running or needs attention.
    Yellow,
    Green,
}

/// Why nothing is being monitored.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GrayReason {
    Paused,
    Starting,
    /// None of the schedulers Crontray knows is on this computer.
    NoScheduler,
    /// There are schedulers, but none can be reached.
    Unavailable,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct StatusCounts {
    pub total: usize,
    pub failed: usize,
    pub running: usize,
    pub attention: usize,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MonitorFlags {
    pub paused: bool,
    pub starting: bool,
}

/// The status of everything.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OverallStatus {
    pub level: StatusLevel,
    /// Set exactly when the level is gray.
    pub gray: Option<GrayReason>,
    pub counts: StatusCounts,
    /// Integrations that work without some of what they could observe. They do
    /// not change the level, and must always be named.
    pub degraded: Vec<SchedulerKind>,
    /// Integrations that do not work.
    pub unavailable: Vec<SchedulerKind>,
}

impl OverallStatus {
    pub fn derive(
        tasks: &[TaskView],
        providers: &BTreeMap<SchedulerKind, ProviderState>,
        flags: MonitorFlags,
    ) -> Self {
        let count = |is: fn(TaskStatus) -> bool| tasks.iter().filter(|t| is(t.status)).count();
        let counts = StatusCounts {
            total: tasks.len(),
            failed: count(|status| status == TaskStatus::LastFailed),
            running: count(|status| status == TaskStatus::Running),
            attention: count(|status| matches!(status, TaskStatus::Attention(_))),
        };
        let with = |is: fn(&ProviderHealth) -> bool| -> Vec<_> {
            providers
                .iter()
                .filter(|(_, provider)| provider.health.as_ref().is_some_and(is))
                .map(|(kind, _)| *kind)
                .collect()
        };
        let unavailable = with(ProviderHealth::is_failure);

        let gray = if flags.paused {
            Some(GrayReason::Paused)
        } else if flags.starting {
            Some(GrayReason::Starting)
        } else if !with(ProviderHealth::is_working).is_empty() {
            None
        } else if unavailable.is_empty() {
            Some(GrayReason::NoScheduler)
        } else {
            Some(GrayReason::Unavailable)
        };
        let level = if gray.is_some() {
            StatusLevel::Gray
        } else if counts.failed > 0 {
            StatusLevel::Red
        } else if counts.running > 0 || counts.attention > 0 {
            StatusLevel::Yellow
        } else {
            StatusLevel::Green
        };

        Self {
            level,
            gray,
            counts,
            degraded: with(|health| matches!(health, ProviderHealth::Degraded { .. })),
            unavailable,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::{
        core::ids::{IdGenerator, SequentialIdGenerator},
        scheduler::{
            capabilities::Capability,
            models::{
                Attribution, ExecutionSubject, ExitStatus, Origin, ScheduledTask, Unavailable,
                tests::{ending, instant, task},
            },
        },
    };

    pub(crate) fn view(name: &str, status: TaskStatus) -> TaskView {
        TaskView {
            entry: Arc::new(TaskEntry::new(task(name))),
            status,
        }
    }

    pub(crate) fn provider(health: ProviderHealth) -> BTreeMap<SchedulerKind, ProviderState> {
        let state = ProviderState {
            health: Some(health),
            discovered: true,
            ..ProviderState::default()
        };
        [(SchedulerKind::Mock, state)].into()
    }

    fn degraded() -> ProviderHealth {
        ProviderHealth::Degraded {
            missing: vec![Capability::ExitStatus],
        }
    }

    #[test]
    fn ct_try_01_overall_status_precedence() {
        use StatusLevel::{Gray, Green, Red, Yellow};
        use TaskStatus::{
            Attention, Disabled, Idle, LastFailed, LastSucceeded, NeverRun, Running, Unverified,
        };
        let active = || provider(ProviderHealth::Active);
        let paused = MonitorFlags {
            paused: true,
            starting: false,
        };
        let starting = MonitorFlags {
            paused: false,
            starting: true,
        };
        let on = MonitorFlags::default();
        let unavailable = ProviderHealth::Unavailable(Unavailable::NotProvided);
        let not_running = Attention(AttentionReason::SchedulerNotRunning);

        for (statuses, providers, flags, expected) in [
            (vec![LastFailed], active(), paused, Gray),
            (vec![], active(), starting, Gray),
            (vec![], provider(unavailable), on, Gray),
            (vec![], provider(ProviderHealth::NotInstalled), on, Gray),
            (vec![LastFailed, Running], active(), on, Red),
            (vec![Running, Idle], active(), on, Yellow),
            (vec![not_running], active(), on, Yellow),
            (
                vec![Idle, Disabled, NeverRun, Unverified, LastSucceeded],
                active(),
                on,
                Green,
            ),
            (vec![], active(), on, Green),
        ] {
            let tasks: Vec<_> = statuses.iter().map(|status| view("t", *status)).collect();

            let overall = OverallStatus::derive(&tasks, &providers, flags);

            assert_eq!(overall.level, expected, "{statuses:?} {providers:?}");
            assert_eq!(overall.gray.is_some(), expected == Gray);
        }
    }

    #[test]
    fn ct_try_03_degraded_keeps_color() {
        let tasks = [view("report", TaskStatus::Unverified)];

        let overall = OverallStatus::derive(&tasks, &provider(degraded()), MonitorFlags::default());

        assert_eq!(overall.level, StatusLevel::Green);
        assert_eq!(overall.degraded, [SchedulerKind::Mock]);
    }

    /// Runs of one task, each one minute after the previous.
    struct Runs {
        ids: SequentialIdGenerator,
        entry: TaskEntry,
        minute: u32,
    }

    impl Runs {
        fn new() -> Self {
            Self {
                ids: SequentialIdGenerator::default(),
                entry: TaskEntry::new(task("backup")),
                minute: 0,
            }
        }

        fn next(&mut self) -> (String, TaskExecution) {
            self.minute += 1;
            let at = format!("2026-03-01T02:{:02}:00Z", self.minute);
            let run = TaskExecution::new(ExecutionSubject {
                id: self.ids.new_execution_id().into(),
                task: Attribution::Exact(self.entry.task.id.clone()),
                task_name: "backup".into(),
                kind: SchedulerKind::Mock,
                account: Availability::not_provided(),
                run: None,
                first_seen: instant(&at),
                origin: Origin::Live,
            });
            (at, run)
        }

        fn ended(&mut self, exit: Option<ExitStatus>) {
            let (at, mut run) = self.next();
            run.finish(ending(&at, exit, None));
            self.entry.executions.push(run);
        }

        fn failed(&mut self) {
            self.ended(Some(ExitStatus::Code(1)));
        }

        fn started(&mut self) {
            let (at, mut run) = self.next();
            run.start(instant(&at));
            self.entry.executions.push(run);
        }

        fn missed(&mut self) {
            let (at, mut run) = self.next();
            run.miss(Availability::Known(instant(&at)), None);
            self.entry.executions.push(run);
        }

        fn ambiguous(&mut self) -> TaskExecution {
            let (at, mut run) = self.next();
            run.task = Attribution::Ambiguous(vec![self.entry.task.id.clone()]);
            run.finish(ending(&at, None, None));
            run
        }

        fn status(&self, ambiguous: &[TaskExecution]) -> TaskStatus {
            task_status(&self.entry, ambiguous.iter())
        }
    }

    #[test]
    fn ct_mon_05_task_status_table() {
        let mut disabled = Runs::new();
        disabled.failed();
        disabled.entry.task = ScheduledTask {
            enabled: Availability::Known(EnabledState::Disabled),
            ..task("backup")
        };
        assert_eq!(disabled.status(&[]), TaskStatus::Disabled);

        let mut running = Runs::new();
        running.failed();
        running.started();
        assert_eq!(running.status(&[]), TaskStatus::Running);

        let mut failed = Runs::new();
        failed.failed();
        assert_eq!(failed.status(&[]), TaskStatus::LastFailed);
        let newer = failed.ambiguous();
        assert_eq!(failed.status(&[newer]), TaskStatus::LastFailed);
        failed.entry.acknowledged = [failed.entry.executions[0].id].into();
        assert_eq!(failed.status(&[]), TaskStatus::Idle);

        let mut missed = Runs::new();
        missed.missed();
        assert_eq!(
            missed.status(&[]),
            TaskStatus::Attention(AttentionReason::MissedRun)
        );

        let mut never = Runs::new();
        assert_eq!(never.status(&[]), TaskStatus::NeverRun);
        let only = never.ambiguous();
        assert_eq!(never.status(&[only]), TaskStatus::Unverified);

        let mut unknown = Runs::new();
        unknown.ended(None);
        assert_eq!(unknown.status(&[]), TaskStatus::Unverified);

        let mut succeeded = Runs::new();
        let older = succeeded.ambiguous();
        succeeded.ended(Some(ExitStatus::Code(0)));
        assert_eq!(succeeded.status(&[]), TaskStatus::LastSucceeded);
        assert_eq!(succeeded.status(&[older]), TaskStatus::LastSucceeded);
        let newer = succeeded.ambiguous();
        assert_eq!(succeeded.status(&[newer]), TaskStatus::Unverified);
    }

    #[test]
    fn ct_try_02_later_success_clears_red() {
        let mut backup = Runs::new();
        backup.failed();
        backup.ended(Some(ExitStatus::Code(0)));
        let tasks = [view("backup", backup.status(&[]))];

        let active = provider(ProviderHealth::Active);
        let overall = OverallStatus::derive(&tasks, &active, MonitorFlags::default());

        assert_eq!(overall.level, StatusLevel::Green);
    }

    #[test]
    fn ct_sch_18_ambiguous_attribution_no_last_result() {
        let mut one = Runs::new();
        let mut run = one.ambiguous();
        let other = task("backup-copy").id;
        run.task = Attribution::Ambiguous(vec![one.entry.task.id.clone(), other.clone()]);
        run.finish(ending(
            "2026-03-01T02:05:00Z",
            Some(ExitStatus::Code(1)),
            None,
        ));

        assert!(matches!(&run.task, Attribution::Ambiguous(tasks) if tasks.len() == 2));
        assert_eq!(one.status(&[run]), TaskStatus::Unverified);
        assert_eq!(one.entry.latest_concluded(), None);
    }
}
