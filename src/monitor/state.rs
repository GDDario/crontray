//! The state of the monitor, and the snapshot of it that is shown.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use super::status::{MonitorFlags, OverallStatus, task_status};
use crate::scheduler::{
    capabilities::{ProviderCapabilities, ProviderHealth, Restriction, Support},
    models::{
        Attribution, ExecutionId, Remedy, ScheduledTask, SchedulerKind, TaskExecution, TaskId,
        Unavailable,
    },
};

/// How many concluded executions of a task are kept in memory.
pub const KEPT_EXECUTIONS: usize = 50;

/// Everything the reducer decides from. Cheap to clone.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct MonitorState {
    pub tasks: BTreeMap<TaskId, Arc<TaskEntry>>,
    pub providers: BTreeMap<SchedulerKind, ProviderState>,
    /// Executions that belong to no single task that is known: ambiguous ones,
    /// and those of tasks that were removed.
    pub loose: Arc<Vec<TaskExecution>>,
}

/// A task with what is known of its runs.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TaskEntry {
    pub task: ScheduledTask,
    /// In event order, oldest first.
    pub executions: Vec<TaskExecution>,
    /// The failures that the user has seen.
    pub acknowledged: BTreeSet<ExecutionId>,
}

impl TaskEntry {
    pub fn new(task: ScheduledTask) -> Self {
        Self {
            task,
            executions: Vec::new(),
            acknowledged: BTreeSet::new(),
        }
    }

    pub fn running(&self) -> Option<&TaskExecution> {
        self.executions.iter().rfind(|run| run.is_in_progress())
    }

    pub fn latest_concluded(&self) -> Option<&TaskExecution> {
        self.executions.iter().rfind(|run| !run.is_in_progress())
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ProviderState {
    /// `None` until the integration has reported anything.
    pub health: Option<ProviderHealth>,
    pub capabilities: Option<ProviderCapabilities>,
    pub unreadable: Vec<Restriction>,
    /// It has delivered its tasks at least once.
    pub discovered: bool,
}

impl MonitorState {
    /// The executions that may be of `task` but may be of another.
    pub fn ambiguous<'a>(&'a self, task: &'a TaskId) -> impl Iterator<Item = &'a TaskExecution> {
        self.loose.iter().filter(
            move |run| matches!(&run.task, Attribution::Ambiguous(tasks) if tasks.contains(task)),
        )
    }

    /// The view of this state. `expected` are the integrations that were
    /// started: until each has reported, Crontray is still starting.
    pub fn snapshot(&self, expected: &[SchedulerKind], refreshing: bool) -> MonitorSnapshot {
        let tasks: Vec<_> = self
            .tasks
            .values()
            .map(|entry| TaskView {
                status: task_status(entry, self.ambiguous(&entry.task.id)),
                entry: entry.clone(),
            })
            .collect();
        let starting = expected.iter().any(|kind| {
            let Some(provider) = self.providers.get(kind) else {
                return true;
            };
            match &provider.health {
                None => true,
                Some(health) => health.is_working() && !provider.discovered,
            }
        });
        let flags = MonitorFlags {
            paused: false,
            starting,
        };

        MonitorSnapshot {
            overall: OverallStatus::derive(&tasks, &self.providers, flags),
            tasks: tasks.into(),
            providers: self.providers.clone(),
            refreshing,
        }
    }
}

/// What the tray and the window show. Cheap to clone.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MonitorSnapshot {
    pub overall: OverallStatus,
    pub tasks: Arc<[TaskView]>,
    pub providers: BTreeMap<SchedulerKind, ProviderState>,
    /// A full resynchronization that the user asked for is running.
    pub refreshing: bool,
}

impl MonitorSnapshot {
    /// Whether an integration could observe more with `remedy`.
    pub fn offers(&self, remedy: Remedy) -> bool {
        let capabilities = self
            .providers
            .values()
            .filter_map(|one| one.capabilities.as_ref());
        capabilities
            .flat_map(ProviderCapabilities::iter)
            .any(|(_, support)| {
                matches!(
                    support,
                    Support::Unavailable(Unavailable::PermissionRequired { hint: Some(hint) })
                        if hint.remedy == Some(remedy)
                )
            })
    }
}

impl Default for MonitorSnapshot {
    /// Before anything is known.
    fn default() -> Self {
        let flags = MonitorFlags {
            paused: false,
            starting: true,
        };

        Self {
            overall: OverallStatus::derive(&[], &BTreeMap::new(), flags),
            tasks: Arc::new([]),
            providers: BTreeMap::new(),
            refreshing: false,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TaskView {
    pub entry: Arc<TaskEntry>,
    pub status: crate::scheduler::models::TaskStatus,
}
