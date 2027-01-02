//! Finds runs by comparing two looks at the last run and result of each task,
//! for when the event channel cannot tell. Two runs between looks count as one,
//! which is why this way of monitoring is always disclosed.

use std::collections::BTreeMap;

use crate::{
    core::clock::UtcTimestamp,
    monitor::events::{ExecutionObservation, Step},
    scheduler::models::{
        Attribution, Availability, Ending, EvidenceRef, Origin, ResultMeaning, RunKey,
        SchedulerKind, SchedulerResult, SchedulerVerdict, SkipReason, TaskId, TaskResultCode,
    },
};

/// What one look says about the runs of a task.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RunFacts {
    pub last_run: Option<UtcTimestamp>,
    pub running: bool,
    pub result: TaskResultCode,
    pub missed: u32,
}

pub type Look = BTreeMap<TaskId, RunFacts>;

/// The evidence in `current` that was not in `previous`. For a task that was
/// not there before, its last run is evidence of the past.
pub fn new_evidence(previous: &Look, current: &Look) -> Vec<ExecutionObservation> {
    let mut found = Vec::new();
    for (task, now) in current {
        let before = previous.get(task);
        let changed = before.is_none_or(|before| {
            (before.last_run, before.running, before.result)
                != (now.last_run, now.running, now.result)
        });
        if changed && let Some(at) = now.last_run {
            let origin = if before.is_none() && !now.running {
                Origin::Backfilled
            } else {
                Origin::Live
            };
            found.extend(step(at, now).map(|step| observation(task, step, Some(at), origin)));
        }

        let missed = before.map_or(0, |before| now.missed.saturating_sub(before.missed));
        for _ in 0..missed {
            let expected_at = Availability::not_provided();
            found.push(observation(
                task,
                Step::Missed {
                    expected_at,
                    noticed_at: None,
                },
                None,
                Origin::Live,
            ));
        }
    }

    found
}

fn observation(
    task: &TaskId,
    step: Step,
    started_at: Option<UtcTimestamp>,
    origin: Origin,
) -> ExecutionObservation {
    ExecutionObservation {
        scheduler: SchedulerKind::WindowsTaskScheduler,
        task: Attribution::Exact(task.clone()),
        run: started_at.map(RunKey::LastRun),
        step,
        evidence: EvidenceRef::LastRunRecord,
        origin,
    }
}

/// What the last run, started at `at`, is known to have come to.
fn step(at: UtcTimestamp, now: &RunFacts) -> Option<Step> {
    if now.running {
        return Some(Step::Started { at });
    }

    let verdict = match now.result.meaning {
        ResultMeaning::Success => SchedulerVerdict::Success,
        ResultMeaning::Failure(reason) => SchedulerVerdict::Failed(reason),
        ResultMeaning::StoppedByUser => SchedulerVerdict::Stopped,
        // Not running any more, and nothing says how it ended.
        ResultMeaning::Running | ResultMeaning::NotAResult => SchedulerVerdict::Unclear,
        ResultMeaning::AlreadyRunning => {
            let reason = SkipReason::AlreadyRunning;
            return Some(Step::Skipped { at, reason });
        }
        ResultMeaning::NeverRun => return None,
    };

    Some(Step::Finished {
        started_at: Some(at),
        ending: Ending {
            // Only the start is reported.
            at: Availability::not_provided(),
            exit: Availability::not_provided(),
            scheduler_result: Availability::Known(SchedulerResult {
                code: now.result.code,
                verdict,
                description: now.result.description,
            }),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::super::{result_codes::interpret, task_map::task_id};
    use super::*;
    use crate::scheduler::models::tests::instant;

    const MARCH_1: &str = "2026-03-01T02:30:00Z";
    const MARCH_2: &str = "2026-03-02T02:30:00Z";

    fn look(last_run: Option<&str>, running: bool, code: u32) -> Look {
        let facts = RunFacts {
            last_run: last_run.map(instant),
            running,
            result: interpret(code),
            missed: 0,
        };
        [(task_id(r"\Backup").unwrap(), facts)].into()
    }

    #[test]
    fn nothing_new_is_no_evidence() {
        let same = look(Some(MARCH_1), false, 1);

        assert_eq!(new_evidence(&same, &same), []);
        let never = look(None, false, 0x41303);
        assert_eq!(new_evidence(&Look::new(), &never), []);
    }

    #[test]
    fn a_run_in_progress_is_started_and_later_finished() {
        let before = look(Some(MARCH_1), false, 0);
        let during = look(Some(MARCH_2), true, 0x41301);
        let after = look(Some(MARCH_2), false, 0);

        let started = new_evidence(&before, &during);
        let finished = new_evidence(&during, &after);

        let at = instant(MARCH_2);
        assert_eq!(started[0].step, Step::Started { at });
        assert!(matches!(finished[0].step, Step::Finished { .. }));
        assert_eq!(started[0].run, finished[0].run);
        assert_eq!(finished[0].origin, Origin::Live);
    }

    #[test]
    fn a_run_that_was_not_started_is_skipped() {
        let before = look(Some(MARCH_1), false, 0);
        let after = look(Some(MARCH_2), false, 0x8004131F);

        let found = new_evidence(&before, &after);

        assert!(matches!(found[0].step, Step::Skipped { .. }));
    }
}
