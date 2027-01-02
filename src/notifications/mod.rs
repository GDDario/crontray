//! Which problems the user is told of at once, and how often. Nothing here
//! shows anything: that is the work of the [`Notifier`] of each system.

use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

use thiserror::Error;

use crate::{
    core::clock::UtcTimestamp,
    monitor::events::Candidate,
    scheduler::models::{Attribution, ExecutionResult, SchedulerKind, TaskId},
};

#[cfg(target_os = "windows")]
pub mod windows;

/// The same problem is told of once in this time, and then with a count.
const FOLD: Duration = Duration::from_secs(15 * 60);
/// At most [`BURST`] notifications are shown in this time.
const MINUTE: Duration = Duration::from_secs(60);
const BURST: u32 = 5;

/// What is shown. Plain text, whatever the system makes of markup.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Notification {
    pub title: String,
    pub body: String,
    /// Where the user gets by choosing it.
    pub target: Target,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Target {
    Task(TaskId),
    /// The list of all tasks.
    Tasks,
}

/// The place that shows notifications.
pub trait Notifier: Send + Sync {
    /// May block for a short time.
    fn show(&self, notification: &Notification) -> Result<(), NotifyError>;
}

/// The system shows no notifications at the moment.
#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
#[error("notifications cannot be shown")]
pub struct NotifyError;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Problem {
    Failure,
    /// The program was ended by something outside it.
    Termination,
    Missed,
    Scheduler,
}

impl Problem {
    pub fn of(candidate: &Candidate) -> Self {
        match candidate {
            Candidate::Scheduler(_) => Self::Scheduler,
            Candidate::Run(run) if run.result() == ExecutionResult::Missed => Self::Missed,
            Candidate::Run(run) if run.is_unexpected_termination() => Self::Termination,
            Candidate::Run(_) => Self::Failure,
        }
    }
}

/// What the user wants to be told of.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Preferences {
    pub failure: bool,
    pub termination: bool,
    pub missed: bool,
    pub scheduler: bool,
    pub muted: BTreeSet<TaskId>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            failure: true,
            termination: true,
            missed: true,
            scheduler: true,
            muted: BTreeSet::new(),
        }
    }
}

impl Preferences {
    fn want(&self, problem: Problem, subject: &Subject) -> bool {
        let wanted = match problem {
            Problem::Failure => self.failure,
            Problem::Termination => self.termination,
            Problem::Missed => self.missed,
            Problem::Scheduler => self.scheduler,
        };
        let muted = matches!(subject, Subject::Task(task) if self.muted.contains(task));

        wanted && !muted
    }
}

/// What a problem is about.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Subject {
    Task(TaskId),
    Scheduler(SchedulerKind),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Decision {
    /// `count` is more than 1 when the same happened since the last
    /// notification about it, which was shown at `since`.
    Show {
        count: u32,
        since: UtcTimestamp,
    },
    /// It counts for a later notification.
    Fold,
    Drop,
}

#[derive(Clone, Copy, Debug)]
struct Told {
    at: UtcTimestamp,
    folded: u32,
}

/// What was told of recently. Forgotten at exit, as only what happens while
/// Crontray runs is told of.
#[derive(Debug, Default)]
pub struct Ledger {
    told: BTreeMap<(Subject, Problem), Told>,
    /// Since when notifications are counted, and how many were shown.
    minute: Option<(UtcTimestamp, u32)>,
    /// Problems of this minute that were not shown.
    surplus: u32,
}

impl Ledger {
    /// Decides about `candidate`, and remembers it.
    pub fn decide(
        &mut self,
        candidate: &Candidate,
        preferences: &Preferences,
        now: UtcTimestamp,
    ) -> Decision {
        let subject = match candidate {
            Candidate::Scheduler(kind) => Subject::Scheduler(*kind),
            Candidate::Run(run) => match &run.task {
                Attribution::Exact(task) => Subject::Task(task.clone()),
                Attribution::Ambiguous(_) => return Decision::Drop,
            },
        };
        let problem = Problem::of(candidate);
        let wanted = preferences.want(problem, &subject);
        let key = (subject, problem);
        if !wanted {
            // What was counted until now is not wanted either.
            self.told.remove(&key);
            return Decision::Drop;
        }

        let before = self.told.get_mut(&key);
        if let Some(told) = before
            && within(told.at, now, FOLD)
        {
            told.folded += 1;
            return Decision::Fold;
        }
        let before = self.told.insert(key, Told { at: now, folded: 0 });
        self.told
            .retain(|_, told| told.folded > 0 || within(told.at, now, FOLD));

        let shown = match &mut self.minute {
            Some((since, shown)) if within(*since, now, MINUTE) => shown,
            minute => &mut minute.insert((now, 0)).1,
        };
        if *shown == BURST {
            self.surplus += 1;
            return Decision::Fold;
        }
        *shown += 1;

        match before {
            Some(told) if told.folded > 0 => Decision::Show {
                count: told.folded + 1,
                since: told.at,
            },
            _ => Decision::Show {
                count: 1,
                since: now,
            },
        }
    }

    /// How long after `now` the problems that were too many are summed up.
    pub fn summary_due(&self, now: UtcTimestamp) -> Option<Duration> {
        let (since, _) = self.minute.filter(|_| self.surplus > 0)?;
        let passed = now.since(since).unwrap_or(MINUTE);

        Some(MINUTE.saturating_sub(passed))
    }

    /// The number of problems that were too many. They count from anew then.
    pub fn sum_up(&mut self) -> u32 {
        self.minute = None;
        std::mem::take(&mut self.surplus)
    }
}

/// Whether `now` is less than `limit` after `earlier`. Not when the clock was
/// set back, so that nothing is held back for longer than it should be.
fn within(earlier: UtcTimestamp, now: UtcTimestamp, limit: Duration) -> bool {
    now.since(earlier).is_some_and(|passed| passed < limit)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{
        core::ids::{IdGenerator, SequentialIdGenerator},
        scheduler::models::{
            Availability, ExecutionSubject, ExitStatus, Origin, TaskExecution,
            tests::{ending, instant, task},
        },
    };

    /// A run of `name` that ended at 10:`minute` with `exit`.
    pub(crate) fn ended(name: &str, minute: u8, exit: ExitStatus) -> Candidate {
        let at = format!("2026-03-01T10:{minute:02}:00Z");
        let mut run = TaskExecution::new(ExecutionSubject {
            id: SequentialIdGenerator::default().new_execution_id().into(),
            task: Attribution::Exact(task(name).id),
            task_name: name.into(),
            kind: SchedulerKind::SystemdTimer,
            account: Availability::not_provided(),
            run: None,
            first_seen: instant(&at),
            origin: Origin::Live,
        });
        run.finish(ending(&at, Some(exit), None));
        Candidate::Run(Box::new(run))
    }

    const FAILED: ExitStatus = ExitStatus::Code(1);

    fn at(time: &str) -> UtcTimestamp {
        instant(&format!("2026-03-01T{time}Z"))
    }

    fn is_shown(decision: Decision) -> bool {
        matches!(decision, Decision::Show { count: 1, .. })
    }

    #[test]
    fn ct_ntf_02_disabled_type() {
        let preferences = Preferences {
            failure: false,
            ..Preferences::default()
        };
        let mut ledger = Ledger::default();
        let mut decide = |candidate| ledger.decide(&candidate, &preferences, at("10:00:00"));

        assert_eq!(decide(ended("backup", 0, FAILED)), Decision::Drop);
        // Another type is another choice.
        let killed = ended("backup", 0, ExitStatus::Signal(9));
        assert!(is_shown(decide(killed)));
    }

    #[test]
    fn a_disabled_type_drops_what_was_counted() {
        let mut ledger = Ledger::default();
        let failed = ended("backup", 0, FAILED);
        let all = Preferences::default();
        let none = Preferences {
            failure: false,
            ..Preferences::default()
        };
        ledger.decide(&failed, &all, at("10:00:00"));
        ledger.decide(&failed, &all, at("10:01:00"));
        ledger.decide(&failed, &none, at("10:02:00"));

        let later = ledger.decide(&failed, &all, at("10:20:00"));

        assert!(is_shown(later), "{later:?}");
    }

    #[test]
    fn ct_ntf_03_muted_task() {
        let preferences = Preferences {
            muted: [task("backup").id].into(),
            ..Preferences::default()
        };
        let mut ledger = Ledger::default();
        let mut decide =
            |name| ledger.decide(&ended(name, 0, FAILED), &preferences, at("10:00:00"));

        assert_eq!(decide("backup"), Decision::Drop);
        assert!(is_shown(decide("report")));
    }

    #[test]
    fn ct_ntf_05_fold_repeats() {
        let mut ledger = Ledger::default();
        let failed = ended("backup", 0, FAILED);
        let mut fail = |time| ledger.decide(&failed, &Preferences::default(), at(time));
        assert!(is_shown(fail("10:00:00")));
        for time in ["10:01:00", "10:02:00", "10:03:00"] {
            assert_eq!(fail(time), Decision::Fold);
        }

        let since = at("10:00:00");
        assert_eq!(fail("10:15:00"), Decision::Show { count: 4, since });
        assert_eq!(fail("10:16:00"), Decision::Fold);
    }

    #[test]
    fn ct_ntf_06_burst_summary() {
        let mut ledger = Ledger::default();
        let preferences = Preferences::default();
        let shown = (0..40_u8)
            .filter(|n| {
                let failed = ended(&format!("task {n}"), 0, FAILED);
                let now = at(&format!("10:00:{n:02}"));
                is_shown(ledger.decide(&failed, &preferences, now))
            })
            .count();

        assert_eq!(shown, 5);
        let due = ledger.summary_due(at("10:00:40"));
        assert_eq!(due, Some(Duration::from_secs(20)));
        assert_eq!(ledger.sum_up(), 35);
        assert_eq!(ledger.summary_due(at("10:01:00")), None);
        let next = ended("another", 1, FAILED);
        assert!(is_shown(ledger.decide(&next, &preferences, at("10:01:00"))));
    }

    #[test]
    fn a_clock_that_was_set_back_holds_nothing_back() {
        let mut ledger = Ledger::default();
        let failed = ended("backup", 0, FAILED);
        ledger.decide(&failed, &Preferences::default(), at("10:00:00"));

        let earlier = ledger.decide(&failed, &Preferences::default(), at("09:00:00"));

        assert!(is_shown(earlier));
    }
}
