//! A scheduled task as every scheduler describes it.

use serde::Serialize;

use super::{
    Availability, DefinitionFingerprint, FailureReason, SchedulerKind, SensitiveText, TaskId,
};
use crate::core::clock::UtcTimestamp;

/// A task as last discovered. How it is doing is derived from its executions
/// and is not part of it.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ScheduledTask {
    pub id: TaskId,
    pub kind: SchedulerKind,
    pub scope: TaskScope,
    pub name: TaskName,
    /// Unavailable when the task has none.
    pub description: Availability<String>,
    /// The account the task runs as.
    pub owner: Availability<String>,
    pub command: Availability<SensitiveText>,
    pub arguments: Availability<Vec<SensitiveText>>,
    /// Environment assignments of the definition, without their values.
    pub environment_names: Vec<String>,
    pub schedule: Schedule,
    pub enabled: Availability<EnabledState>,
    /// When the scheduler says it last started. Not evidence of any result.
    pub last_run: Availability<UtcTimestamp>,
    pub next_run: Availability<NextRun>,
    pub source: SourceLocation,
    pub fingerprint: DefinitionFingerprint,
    pub metadata: PlatformMetadata,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub enum TaskScope {
    System,
    User { account: String },
    OtherUser { account: String },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct TaskName {
    pub text: String,
    /// The scheduler has no name for the task, so this comes from its key.
    pub derived: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum EnabledState {
    Enabled,
    Disabled,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Schedule {
    /// In the scheduler's own syntax, or in words where it has none.
    pub expression: String,
    pub kind: ScheduleKind,
    /// The zone the scheduler evaluates the expression in.
    pub time_zone: Availability<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum ScheduleKind {
    Calendar,
    Interval,
    Boot,
    Monotonic,
    Periodic,
    OnDemand,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct NextRun {
    pub at: UtcTimestamp,
    /// The task may run at a somewhat different time.
    pub approximate: bool,
}

/// What a task is doing, or how it last ended.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum TaskStatus {
    Idle,
    Running,
    LastSucceeded,
    LastFailed,
    /// It ran, but nothing says how it ended. Neither good nor bad.
    Unverified,
    Disabled,
    NeverRun,
    Attention(AttentionReason),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum AttentionReason {
    MissedRun,
    SchedulerNotRunning,
    DefinitionProblem,
    MonitoringInterrupted,
}

/// Where the definition is: a file, a unit or a folder of the scheduler.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct SourceLocation(pub String);

/// What only one kind of scheduler knows about a task.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub enum PlatformMetadata {
    Systemd(SystemdMeta),
    Windows(WinMeta),
    Mock,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct SystemdMeta {
    /// Runs missed while the computer was off are caught up.
    pub persistent: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct WinMeta {
    /// The full path of the task in Task Scheduler.
    pub path: String,
    pub author: Availability<String>,
    pub hidden: bool,
    /// As counted by Task Scheduler.
    pub missed_runs: u32,
    /// Actions that are not programs, by type.
    pub other_actions: Vec<&'static str>,
    pub last_result: TaskResultCode,
}

/// A last result of Task Scheduler and what it means.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct TaskResultCode {
    pub code: u32,
    pub meaning: ResultMeaning,
    /// What the code is known to say, if Crontray knows it.
    pub description: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum ResultMeaning {
    Success,
    NeverRun,
    Running,
    StoppedByUser,
    /// The run was not started because another one was still going.
    AlreadyRunning,
    /// A status of the task that says nothing about how a run ended.
    NotAResult,
    Failure(FailureReason),
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::{environment_names, tests::instant};
    use super::*;

    /// An enabled daily task of the mock scheduler.
    pub(crate) fn task(name: &str) -> ScheduledTask {
        ScheduledTask {
            id: TaskId::new(SchedulerKind::Mock, "system", name).unwrap(),
            kind: SchedulerKind::Mock,
            scope: TaskScope::System,
            name: TaskName {
                text: name.into(),
                derived: false,
            },
            description: Availability::not_provided(),
            owner: Availability::Known("root".into()),
            command: Availability::Known(SensitiveText::new("/bin/true")),
            arguments: Availability::Known(Vec::new()),
            environment_names: Vec::new(),
            schedule: Schedule {
                expression: "0 2 * * *".into(),
                kind: ScheduleKind::Calendar,
                time_zone: Availability::Known("UTC".into()),
            },
            enabled: Availability::Known(EnabledState::Enabled),
            last_run: Availability::not_provided(),
            next_run: Availability::not_provided(),
            source: SourceLocation("mock".into()),
            fingerprint: DefinitionFingerprint::of(["0 2 * * *", "/bin/true"]),
            metadata: PlatformMetadata::Mock,
        }
    }

    #[test]
    fn ct_sch_01_task_keeps_common_and_specific_fields() {
        let next = instant("2026-03-02T02:00:00Z");
        let task = ScheduledTask {
            id: TaskId::new(SchedulerKind::SystemdTimer, "system", "backup.timer").unwrap(),
            kind: SchedulerKind::SystemdTimer,
            last_run: Availability::Known(instant("2026-03-01T02:00:00Z")),
            next_run: Availability::Known(NextRun {
                at: next,
                approximate: false,
            }),
            source: SourceLocation("/etc/systemd/system/backup.timer".into()),
            metadata: PlatformMetadata::Systemd(SystemdMeta { persistent: true }),
            ..task("backup.timer")
        };

        assert_eq!(task.name.text, "backup.timer");
        assert_eq!(task.next_run.known().unwrap().at, next);
        assert_eq!(
            task.metadata,
            PlatformMetadata::Systemd(SystemdMeta { persistent: true })
        );
        // The only place that mentions persistence is the systemd detail.
        let common = ScheduledTask {
            metadata: PlatformMetadata::Mock,
            ..task
        };
        assert!(!format!("{common:?}").contains("persistent"));
    }

    #[test]
    fn ct_sch_13_command_redacted_everywhere() {
        let task = ScheduledTask {
            command: Availability::Known(SensitiveText::new("pg_dump")),
            arguments: Availability::Known(vec![SensitiveText::new("--password=s3cret prod")]),
            ..task("nightly export")
        };

        let displayed = task.command.known().unwrap().to_string();
        let stored = toml::to_string(&task).unwrap();
        for output in [format!("{task:?}"), displayed, stored] {
            assert!(!output.contains("s3cret"), "{output}");
            assert!(!output.contains("pg_dump"), "{output}");
        }
    }

    #[test]
    fn ct_sch_15_env_names_only() {
        let task = ScheduledTask {
            environment_names: environment_names(["API_KEY=xyz123", "PATH=/usr/bin"]),
            ..task("report")
        };

        assert_eq!(task.environment_names, ["API_KEY", "PATH"]);
        assert!(!format!("{task:?}").contains("xyz123"));
    }

    #[test]
    fn ct_sch_19_utc_with_schedule_zone() {
        // 09:00 in São Paulo, as the scheduler would compute it.
        let next = instant("2026-05-01T09:00:00-03:00");
        let task = ScheduledTask {
            schedule: Schedule {
                expression: "0 9 * * *".into(),
                kind: ScheduleKind::Calendar,
                time_zone: Availability::Known("America/Sao_Paulo".into()),
            },
            next_run: Availability::Known(NextRun {
                at: next,
                approximate: false,
            }),
            ..task("report")
        };

        let expected = instant("2026-05-01T12:00:00Z");
        assert_eq!(task.next_run.known().unwrap().at, expected);
        assert_eq!(
            task.schedule.time_zone,
            Availability::Known("America/Sao_Paulo".into())
        );
    }
}
