//! The words for what the monitor knows, shared by the tray and the window.

use jiff::tz::TimeZone;

use crate::{
    app::events::Page,
    core::clock::UtcTimestamp,
    monitor::status::{GrayReason, OverallStatus, StatusCounts, StatusLevel},
    scheduler::{
        capabilities::ProviderHealth,
        models::{
            AttentionReason, Availability, ExecutionResult, ExitStatus, FailureReason,
            SchedulerKind, SkipReason, TaskExecution, TaskStatus, Unavailable, UnknownReason,
        },
    },
};

pub fn page(page: Page) -> &'static str {
    match page {
        Page::Dashboard => "Dashboard",
        Page::AllTasks => "All scheduled tasks",
        Page::Running => "Currently running tasks",
        Page::Failed => "Failed tasks",
        Page::History => "Execution history",
        Page::Logs => "Logs",
        Page::Settings => "Settings",
        Page::About => "About",
    }
}

pub fn scheduler(kind: SchedulerKind) -> &'static str {
    match kind {
        SchedulerKind::Cron => "cron",
        SchedulerKind::Anacron => "anacron",
        SchedulerKind::SystemdTimer => "systemd timers",
        SchedulerKind::WindowsTaskScheduler => "Task Scheduler",
        SchedulerKind::Mock => "Mock scheduler",
    }
}

pub fn health(health: Option<&ProviderHealth>) -> &'static str {
    match health {
        None => "Starting",
        Some(ProviderHealth::Active) => "Active",
        Some(ProviderHealth::Degraded { .. }) => "Limited",
        Some(ProviderHealth::Unavailable(_)) => "Unavailable",
        Some(ProviderHealth::NotInstalled) => "Not installed",
    }
}

/// The overall status in one or a few words.
pub fn overall(status: &OverallStatus) -> &'static str {
    match (status.level, status.gray) {
        (_, Some(GrayReason::Paused)) => "paused",
        (_, Some(GrayReason::Starting)) => "starting",
        (_, Some(GrayReason::NoScheduler)) => "no supported scheduler found",
        (_, Some(GrayReason::Unavailable)) => "the scheduler cannot be read",
        (StatusLevel::Red, None) => "failed",
        (StatusLevel::Yellow, None) if status.counts.attention > 0 => "needs attention",
        (StatusLevel::Yellow, None) => "running",
        (StatusLevel::Green | StatusLevel::Gray, None) => "healthy",
    }
}

/// The numbers that are not zero, or `None` when all are.
pub fn counts(counts: &StatusCounts) -> Option<String> {
    let need = if counts.attention == 1 {
        "needs"
    } else {
        "need"
    };
    let parts: Vec<_> = [
        (counts.failed, "failed".to_owned()),
        (counts.running, "running".to_owned()),
        (counts.attention, format!("{need} attention")),
    ]
    .into_iter()
    .filter(|(count, _)| *count > 0)
    .map(|(count, what)| format!("{count} {what}"))
    .collect();

    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// The first line of the menu.
pub fn summary(status: &OverallStatus) -> String {
    match status.gray {
        Some(GrayReason::Paused) => "Monitoring is paused".into(),
        Some(GrayReason::Starting) => "Starting…".into(),
        Some(GrayReason::NoScheduler) => "No supported scheduler found".into(),
        Some(GrayReason::Unavailable) => "The scheduler cannot be read".into(),
        None => counts(&status.counts).unwrap_or_else(|| match status.counts.total {
            0 => "No scheduled tasks found".into(),
            1 => "The task is healthy".into(),
            total => format!("All {total} tasks healthy"),
        }),
    }
}

/// The integrations that do not observe everything, or nothing at all.
pub fn limitations(status: &OverallStatus) -> Option<String> {
    let names = |kinds: &[SchedulerKind]| {
        let names: Vec<_> = kinds.iter().map(|kind| scheduler(*kind)).collect();
        names.join(", ")
    };
    let mut parts = Vec::new();
    if !status.degraded.is_empty() {
        parts.push(format!("Limited: {}", names(&status.degraded)));
    }
    if !status.unavailable.is_empty() {
        parts.push(format!("Unavailable: {}", names(&status.unavailable)));
    }

    (!parts.is_empty()).then(|| parts.join(" · "))
}

pub fn status(status: TaskStatus) -> &'static str {
    match status {
        TaskStatus::Idle => "Idle",
        TaskStatus::Running => "Running",
        TaskStatus::LastSucceeded => "Succeeded",
        TaskStatus::LastFailed => "Failed",
        TaskStatus::Unverified => "Result unknown",
        TaskStatus::Disabled => "Disabled",
        TaskStatus::NeverRun => "Never run",
        TaskStatus::Attention(AttentionReason::MissedRun) => "Missed a run",
        TaskStatus::Attention(AttentionReason::SchedulerNotRunning) => "Scheduler not running",
        TaskStatus::Attention(AttentionReason::DefinitionProblem) => "Definition problem",
        TaskStatus::Attention(AttentionReason::MonitoringInterrupted) => "Monitoring interrupted",
    }
}

pub fn unavailable(reason: &Unavailable) -> &'static str {
    match reason {
        Unavailable::NotProvided => "Not provided by scheduler",
        Unavailable::NotSupported => "Not supported",
        Unavailable::PermissionRequired { .. } => "Permission required",
        Unavailable::Hidden => "Hidden",
    }
}

/// The value as `show` writes it, or why there is none.
pub fn value<T>(value: &Availability<T>, show: impl FnOnce(&T) -> String) -> String {
    match value {
        Availability::Known(value) => show(value),
        Availability::NotYetKnown => "Not known yet".into(),
        Availability::Unavailable(reason) => unavailable(reason).into(),
    }
}

/// The time on the user's clock.
pub fn time(at: UtcTimestamp, zone: &TimeZone) -> String {
    let local = at.as_timestamp().to_zoned(zone.clone());
    local.strftime("%Y-%m-%d %H:%M:%S").to_string()
}

/// How a run ended, with the code that its scheduler gave.
pub fn result(run: &TaskExecution) -> String {
    if let Some(ExitStatus::Signal(number)) = run.exit.known()
        && run.is_unexpected_termination()
    {
        return match signal(*number) {
            Some(name) => format!("Killed by signal {number} ({name})"),
            None => format!("Killed by signal {number}"),
        };
    }
    let text = match run.result() {
        ExecutionResult::InProgress => "Running",
        ExecutionResult::ConfirmedSuccess(_) => return "Succeeded".into(),
        ExecutionResult::Failed(FailureReason::LaunchFailed) => "Could not start",
        ExecutionResult::Failed(FailureReason::Timeout) => "Timed out",
        ExecutionResult::Failed(reason) if reason.is_unexpected_termination() => {
            "Ended unexpectedly"
        }
        ExecutionResult::Failed(_) => "Failed",
        ExecutionResult::ResultUnknown(UnknownReason::NotReported) => "Result unknown",
        ExecutionResult::ResultUnknown(UnknownReason::MonitoringInterrupted) => {
            "Result unknown, monitoring was interrupted"
        }
        ExecutionResult::Missed => "Missed",
        ExecutionResult::Skipped(SkipReason::AlreadyRunning) => "Skipped, it was still running",
        ExecutionResult::Stopped => "Stopped",
    };
    let Some(reported) = run.scheduler_result.known() else {
        return text.into();
    };

    match reported.description {
        Some(description) => format!("{text}: {description} ({:#010X})", reported.code),
        None => format!("{text} with code {:#010X}", reported.code),
    }
    .replace("0X", "0x")
}

/// The names of the signals that end programs, whose numbers are the same on
/// every Linux.
fn signal(number: i32) -> Option<&'static str> {
    Some(match number {
        1 => "SIGHUP",
        2 => "SIGINT",
        3 => "SIGQUIT",
        4 => "SIGILL",
        5 => "SIGTRAP",
        6 => "SIGABRT",
        8 => "SIGFPE",
        9 => "SIGKILL",
        11 => "SIGSEGV",
        13 => "SIGPIPE",
        14 => "SIGALRM",
        15 => "SIGTERM",
        _ => return None,
    })
}
