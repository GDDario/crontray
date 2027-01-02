//! The page with all scheduled tasks.

use jiff::tz::TimeZone;

use super::labels;
use crate::{
    app::state::AppState,
    monitor::state::{ProviderState, TaskView},
    scheduler::{
        capabilities::{Capability, Support},
        models::{Availability, ExecutionId, SchedulerKind, TaskId, TaskStatus, Unavailable},
    },
};

const NO_NOTIFICATIONS: &str = "Notifications cannot be shown at the moment, so problems are only visible here and in the \
     Crontray icon.";

/// Everything on the page, as plain text.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TaskListViewModel {
    pub summary: String,
    /// What Crontray cannot see, and why.
    pub notices: Vec<String>,
    /// Those that need the user first, then by name.
    pub rows: Vec<TaskRow>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TaskRow {
    pub id: TaskId,
    pub name: String,
    /// Where the scheduler keeps it.
    pub source: String,
    pub scheduler: &'static str,
    pub owner: String,
    pub schedule: String,
    pub next_run: String,
    pub last_run: String,
    pub status: &'static str,
    /// How the last run ended. Empty when there was none.
    pub last_result: String,
    /// The failure that the user can mark as seen.
    pub failure: Option<ExecutionId>,
}

impl TaskListViewModel {
    pub fn new(state: &AppState, zone: &TimeZone) -> Self {
        let monitor = &state.monitor;
        let mut views: Vec<_> = monitor.tasks.iter().collect();
        views.sort_by_cached_key(|view| {
            let task = &view.entry.task;
            (
                urgency(view.status),
                task.name.text.to_lowercase(),
                task.id.clone(),
            )
        });

        Self {
            summary: labels::summary(&monitor.overall),
            notices: monitor
                .providers
                .iter()
                .flat_map(|(kind, provider)| notices(*kind, provider))
                .chain(state.notifications_fail.then(|| NO_NOTIFICATIONS.into()))
                .collect(),
            rows: views.into_iter().map(|view| row(view, zone)).collect(),
        }
    }
}

fn urgency(status: TaskStatus) -> u8 {
    match status {
        TaskStatus::LastFailed => 0,
        TaskStatus::Attention(_) => 1,
        TaskStatus::Running => 2,
        TaskStatus::Idle
        | TaskStatus::LastSucceeded
        | TaskStatus::Unverified
        | TaskStatus::NeverRun => 3,
        TaskStatus::Disabled => 4,
    }
}

fn row(view: &TaskView, zone: &TimeZone) -> TaskRow {
    let task = &view.entry.task;
    let latest = view.entry.latest_concluded();
    let failure = (view.status == TaskStatus::LastFailed)
        .then(|| latest.map(|run| run.id))
        .flatten();

    TaskRow {
        id: task.id.clone(),
        name: task.name.text.clone(),
        source: task.source.0.clone(),
        scheduler: labels::scheduler(task.kind),
        owner: labels::value(&task.owner, String::clone),
        schedule: task.schedule.expression.clone(),
        next_run: labels::value(&task.next_run, |next| {
            let about = if next.approximate { "about " } else { "" };
            format!("{about}{}", labels::time(next.at, zone))
        }),
        last_run: match (&task.last_run, view.status) {
            (Availability::Unavailable(_), TaskStatus::NeverRun) => "Never".into(),
            (last_run, _) => labels::value(last_run, |at| labels::time(*at, zone)),
        },
        status: labels::status(view.status),
        last_result: latest.map(labels::result).unwrap_or_default(),
        failure,
    }
}

/// What one integration cannot do, in sentences.
fn notices(kind: SchedulerKind, provider: &ProviderState) -> Vec<String> {
    let name = labels::scheduler(kind);
    let mut notices = Vec::new();
    if let Some(health) = &provider.health
        && health.is_failure()
    {
        notices.push(format!("{name} cannot be read at the moment."));
    }
    if let Some(capabilities) = &provider.capabilities {
        if let Support::Unavailable(Unavailable::PermissionRequired { hint: Some(hint) }) =
            capabilities.support(Capability::PastHistory)
        {
            notices.push(hint.text.into());
        }
        if let Support::Poll { interval } = capabilities.support(Capability::Running) {
            notices.push(format!(
                "Runs of {name} are checked every {} seconds. Only the last run and its result \
                 are visible, so shorter runs in between can be missed.",
                interval.as_secs()
            ));
        }
    }
    notices.extend(provider.unreadable.iter().map(|restriction| {
        let reason = labels::unavailable(&restriction.reason);
        format!(
            "Not readable: {} ({})",
            restriction.place,
            reason.to_lowercase()
        )
    }));

    notices
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::{
        monitor::{
            state::{MonitorSnapshot, TaskEntry},
            status::{MonitorFlags, OverallStatus, tests::provider},
        },
        scheduler::{
            capabilities::{ProviderHealth, Restriction},
            models::{
                NextRun, ScheduledTask,
                tests::{instant, task},
            },
        },
    };

    fn page(tasks: Vec<TaskView>, unreadable: Vec<Restriction>) -> TaskListViewModel {
        let mut providers = provider(ProviderHealth::Active);
        for provider in providers.values_mut() {
            provider.unreadable.clone_from(&unreadable);
        }
        let monitor = MonitorSnapshot {
            overall: OverallStatus::derive(&tasks, &providers, MonitorFlags::default()),
            tasks: Arc::from(tasks),
            providers,
            refreshing: false,
        };

        let state = AppState {
            monitor,
            ..AppState::default()
        };
        TaskListViewModel::new(&state, &TimeZone::get("America/Sao_Paulo").unwrap())
    }

    fn view(task: ScheduledTask, status: TaskStatus) -> TaskView {
        TaskView {
            entry: Arc::new(TaskEntry::new(task)),
            status,
        }
    }

    #[test]
    fn ct_try_16_task_list_honest_values() {
        let logrotate = ScheduledTask {
            kind: SchedulerKind::SystemdTimer,
            next_run: Availability::Known(NextRun {
                at: instant("2026-03-02T03:00:00Z"),
                approximate: false,
            }),
            last_run: Availability::Known(instant("2026-03-01T03:00:00Z")),
            ..task("logrotate")
        };
        let report = ScheduledTask {
            kind: SchedulerKind::Cron,
            ..task("report")
        };
        let crontabs = Restriction {
            place: "/var/spool/cron/crontabs".into(),
            reason: Unavailable::PermissionRequired { hint: None },
        };

        let page = page(
            vec![
                view(report, TaskStatus::Unverified),
                view(logrotate, TaskStatus::LastSucceeded),
            ],
            vec![crontabs],
        );

        let [logrotate, report] = page.rows.as_slice() else {
            panic!("two rows expected");
        };
        assert_eq!(logrotate.name, "logrotate");
        assert_eq!(logrotate.scheduler, "systemd timers");
        assert_eq!(logrotate.owner, "root");
        assert_eq!(logrotate.schedule, "0 2 * * *");
        assert_eq!(logrotate.next_run, "2026-03-02 00:00:00");
        assert_eq!(logrotate.last_run, "2026-03-01 00:00:00");
        assert_eq!(logrotate.status, "Succeeded");
        assert_eq!(report.last_run, "Not provided by scheduler");
        assert_eq!(
            page.notices,
            ["Not readable: /var/spool/cron/crontabs (permission required)"]
        );
    }

    #[test]
    fn ct_try_13_plain_text_rendering() {
        let name = "R&amp;D &lt;nightly&gt;";

        let page = page(vec![view(task(name), TaskStatus::LastFailed)], Vec::new());

        assert_eq!(page.rows[0].name, name);
    }

    #[test]
    fn missing_notifications_are_named() {
        let state = AppState {
            notifications_fail: true,
            ..AppState::default()
        };

        let page = TaskListViewModel::new(&state, &TimeZone::UTC);

        assert_eq!(page.notices, [NO_NOTIFICATIONS]);
    }

    #[test]
    fn tasks_that_need_the_user_come_first() {
        let page = page(
            vec![
                view(task("a"), TaskStatus::Disabled),
                view(task("b"), TaskStatus::LastSucceeded),
                view(task("c"), TaskStatus::LastFailed),
            ],
            Vec::new(),
        );

        let names: Vec<_> = page.rows.iter().map(|row| row.name.as_str()).collect();
        assert_eq!(names, ["c", "b", "a"]);
    }
}
