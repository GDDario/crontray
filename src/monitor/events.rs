//! What scheduler integrations report, in one form for all of them.

use std::collections::BTreeSet;

use crate::{
    core::clock::UtcTimestamp,
    scheduler::{
        capabilities::{Discovery, ProviderCapabilities, ProviderHealth},
        models::{
            Attribution, Availability, Ending, EvidenceRef, Origin, RunKey, SchedulerKind,
            SkipReason, TaskId,
        },
    },
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SchedulerEvent {
    /// Everything there is now. What is not in it is gone.
    Resync(SchedulerKind, Discovery),
    /// The integration works, and this is what it can observe.
    CapabilitiesChanged(SchedulerKind, ProviderCapabilities),
    /// The integration does not work, or its scheduler is not there.
    HealthChanged(SchedulerKind, ProviderHealth),
    Observation(ExecutionObservation),
}

/// Evidence of one step of one execution.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExecutionObservation {
    pub scheduler: SchedulerKind,
    pub task: Attribution,
    /// Unavailable when the scheduler does not identify its runs.
    pub run: Option<RunKey>,
    pub step: Step,
    pub evidence: EvidenceRef,
    pub origin: Origin,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Step {
    Triggered {
        at: UtcTimestamp,
    },
    Started {
        at: UtcTimestamp,
    },
    Finished {
        /// Set when the source reports the start together with the end.
        started_at: Option<UtcTimestamp>,
        ending: Ending,
    },
    Missed {
        expected_at: Availability<UtcTimestamp>,
    },
    Skipped {
        at: UtcTimestamp,
        reason: SkipReason,
    },
}

/// A difference between two discoveries.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TaskChange {
    pub task: TaskId,
    /// When Crontray saw it, which may be later than it happened.
    pub at: UtcTimestamp,
    pub kind: TaskChangeKind,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TaskChangeKind {
    Added,
    Removed,
    /// Says what changed, never from what to what.
    Changed(BTreeSet<ChangedAspect>),
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ChangedAspect {
    Schedule,
    Command,
    EnabledState,
    Account,
    Other,
}
