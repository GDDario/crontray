//! Requests to the running application.

use crate::scheduler::models::{ExecutionId, TaskId};

/// What the application can be asked to do.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AppCommand {
    /// Stop everything and end the process.
    Exit,
    /// Bring the application forward.
    Activate,
    /// Show the window on this page.
    OpenPage(Page),
    /// Show the window with this task.
    OpenTask(TaskId),
    /// Look at every scheduler again now.
    Refresh,
    /// The user has seen this failure, which then no longer counts.
    Acknowledge(ExecutionId),
    /// Ask the system to record the runs of tasks, which needs an administrator.
    TurnOnTaskHistory,
    SetStartAtLogin(bool),
}

/// The pages of the window, in the order of the menu.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Page {
    Dashboard,
    AllTasks,
    Running,
    Failed,
    History,
    Logs,
    Settings,
    About,
}

/// The pages that exist so far. No other is offered.
pub const DELIVERED_PAGES: &[Page] = &[Page::AllTasks, Page::About];
