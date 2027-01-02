//! Tells the user of problems as they happen.

use std::sync::Arc;

use jiff::tz::TimeZone;
use tokio::{
    sync::mpsc,
    time::{Instant, sleep_until},
};

use super::{events::AppCommand, lifecycle::StateWriter};
use crate::{
    core::clock::{Clock, UtcTimestamp},
    monitor::events::Candidate,
    notifications::{Decision, Ledger, Notification, Notifier, Preferences, Problem, Target},
    scheduler::models::Attribution,
    ui::labels,
};

/// Something to tell the user of.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Notice {
    /// Shown if the user wants to know of such problems.
    Problem(Candidate),
    /// The answer to something the user has just done. Always shown.
    Answer(Notification),
}

/// What the notifications are made with.
pub struct NotifyDeps {
    pub notifier: Arc<dyn Notifier>,
    pub clock: Arc<dyn Clock>,
    /// Of the user, which can change at any time.
    pub zone: Box<dyn Fn() -> TimeZone + Send + Sync>,
    pub preferences: Preferences,
}

impl From<Target> for AppCommand {
    fn from(target: Target) -> Self {
        match target {
            Target::Task(task) => Self::OpenTask(task),
            Target::Tasks => Self::OpenPage(super::events::Page::AllTasks),
        }
    }
}

/// Shows what `notices` are worth telling, until there can be no more.
pub(super) async fn serve(
    deps: NotifyDeps,
    mut notices: mpsc::Receiver<Notice>,
    state: StateWriter,
) {
    let mut ledger = Ledger::default();
    let mut summary_at: Option<Instant> = None;
    loop {
        let notification = tokio::select! {
            notice = notices.recv() => match notice {
                None => return,
                Some(Notice::Answer(notification)) => Some(notification),
                Some(Notice::Problem(candidate)) => {
                    let now = deps.clock.now();
                    let decision = ledger.decide(&candidate, &deps.preferences, now);
                    let due = ledger.summary_due(now);
                    summary_at = due.map(|due| Instant::now() + due);
                    describe(&candidate, decision, &(deps.zone)())
                }
            },
            () = async { sleep_until(summary_at.unwrap_or_else(Instant::now)).await },
                if summary_at.is_some() =>
            {
                summary_at = None;
                Some(summary(ledger.sum_up()))
            }
        };
        let Some(notification) = notification else {
            continue;
        };

        let notifier = deps.notifier.clone();
        let shown = tokio::task::spawn_blocking(move || notifier.show(&notification)).await;
        let fails = !matches!(shown, Ok(Ok(())));
        // Tried again with the next one.
        if state.set_notifications_fail(fails) && fails {
            tracing::warn!("notifications cannot be shown");
        }
    }
}

fn describe(candidate: &Candidate, decision: Decision, zone: &TimeZone) -> Option<Notification> {
    let Decision::Show { count, since } = decision else {
        return None;
    };
    let run = match candidate {
        Candidate::Scheduler(kind) => {
            let name = labels::scheduler(*kind);
            return Some(Notification {
                title: format!("{name} cannot be read"),
                body: "Runs of its tasks are not seen until it can be read again.".into(),
                target: Target::Tasks,
            });
        }
        Candidate::Run(run) => run,
    };

    let problem = Problem::of(candidate);
    let name = &run.task_name;
    let time = |at: UtcTimestamp| labels::time(at, zone);
    let (title, what) = match problem {
        Problem::Missed => (format!("{name} missed a run"), "Missed"),
        Problem::Termination => (format!("{name} ended unexpectedly"), "Ended unexpectedly"),
        Problem::Failure | Problem::Scheduler => (format!("{name} failed"), "Failed"),
    };
    let detail = match (problem, run.triggered_at.known()) {
        (Problem::Missed, Some(expected)) => format!("Expected at {}", time(*expected)),
        (Problem::Missed, None) => "The scheduler does not say when it was expected.".into(),
        _ => labels::result(run),
    };
    let mut body = format!(
        "{} · {}\n{detail}",
        labels::scheduler(run.kind),
        time(run.event_time())
    );
    if count > 1 {
        body.push_str(&format!("\n{what} {count} times since {}", time(since)));
    }

    Some(Notification {
        title,
        body,
        target: match &run.task {
            Attribution::Exact(task) => Target::Task(task.clone()),
            Attribution::Ambiguous(_) => Target::Tasks,
        },
    })
}

fn summary(more: u32) -> Notification {
    let problems = if more == 1 { "problem" } else { "problems" };

    Notification {
        title: format!("{more} more {problems}"),
        body: "Open Crontray to see every task that needs attention.".into(),
        target: Target::Tasks,
    }
}

/// Notices that wait to be shown. More at once are only counted by the log.
pub(super) const QUEUE: usize = 1024;

#[cfg(test)]
mod tests {
    use std::{
        sync::{
            Mutex,
            atomic::{AtomicBool, Ordering},
        },
        time::Duration,
    };

    use tokio::{sync::watch, time::sleep};
    use tokio_util::sync::CancellationToken;

    use super::*;
    use crate::{
        app::state::AppState,
        core::{clock::FixedClock, ids::SequentialIdGenerator},
        monitor::{
            engine::{self, EngineDeps},
            events::{ExecutionObservation, SchedulerEvent, Step},
            status::StatusLevel,
        },
        notifications::{NotifyError, tests::ended},
        scheduler::{
            capabilities::{Discovery, ProviderCapabilities},
            mock::MockProvider,
            models::{
                Availability, EvidenceRef, ExitStatus, Origin, ScheduledTask, SchedulerKind,
                SensitiveText,
                tests::{ending, instant, task},
            },
        },
    };

    const NOW: &str = "2026-03-01T10:00:03Z";

    #[derive(Default)]
    struct Recorder {
        shown: Mutex<Vec<Notification>>,
        broken: AtomicBool,
    }

    impl Notifier for Recorder {
        fn show(&self, notification: &Notification) -> Result<(), NotifyError> {
            if self.broken.load(Ordering::SeqCst) {
                return Err(NotifyError);
            }
            self.shown.lock().unwrap().push(notification.clone());
            Ok(())
        }
    }

    struct Fixture {
        recorder: Arc<Recorder>,
        notices: mpsc::Sender<Notice>,
        state: watch::Receiver<AppState>,
        writer: StateWriter,
    }

    impl Fixture {
        fn new() -> Self {
            let recorder = Arc::new(Recorder::default());
            let (notices, received) = mpsc::channel(QUEUE);
            let (sender, state) = watch::channel(AppState::default());
            let writer = StateWriter::new(sender);
            let deps = NotifyDeps {
                notifier: recorder.clone(),
                clock: Arc::new(FixedClock(instant(NOW))),
                zone: Box::new(|| TimeZone::UTC),
                preferences: Preferences::default(),
            };
            tokio::spawn(serve(deps, received, writer.clone()));

            Self {
                recorder,
                notices,
                state,
                writer,
            }
        }

        async fn tell(&self, candidate: Candidate) {
            self.notices.send(Notice::Problem(candidate)).await.unwrap();
            sleep(Duration::from_millis(1)).await;
        }

        fn shown(&self) -> Vec<Notification> {
            self.recorder.shown.lock().unwrap().clone()
        }

        /// Runs the whole monitor on `steps` of `backup`.
        async fn monitor(&self, backup: ScheduledTask, steps: Vec<(Origin, Step)>) {
            let id = backup.id.clone();
            let discovery = Discovery {
                tasks: vec![backup],
                unreadable: Vec::new(),
            };
            let events = steps
                .into_iter()
                .enumerate()
                .map(|(number, (origin, step))| {
                    SchedulerEvent::Observation(ExecutionObservation {
                        scheduler: SchedulerKind::Mock,
                        task: Attribution::Exact(id.clone()),
                        run: None,
                        step,
                        evidence: EvidenceRef::Script(number as u64),
                        origin,
                    })
                });
            let works = ProviderCapabilities::declare([]);
            let works = SchedulerEvent::CapabilitiesChanged(SchedulerKind::Mock, works);
            let events = std::iter::once(works).chain(events).collect();
            let notices = self.notices.clone();
            let writer = self.writer.clone();
            let deps = EngineDeps {
                providers: vec![Arc::new(MockProvider::new(discovery, events))],
                clock: Arc::new(FixedClock(instant(NOW))),
                ids: Arc::new(SequentialIdGenerator::default()),
                publish: Box::new(move |monitor| writer.set_monitor(monitor)),
                notify: Box::new(move |candidate| {
                    notices.try_send(Notice::Problem(candidate)).unwrap();
                }),
            };
            let (_requests, received) = mpsc::channel(1);
            let monitoring = engine::run(deps, received, CancellationToken::new());
            let _ = tokio::time::timeout(Duration::from_secs(1), monitoring).await;
        }
    }

    fn end(exit: Option<ExitStatus>) -> Step {
        Step::Finished {
            started_at: None,
            ending: ending("2026-03-01T10:00:00Z", exit, None),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn ct_ntf_01_live_problems_notify() {
        let missed = Step::Missed {
            expected_at: Availability::Known(instant("2026-03-01T09:59:00Z")),
            noticed_at: None,
        };
        for (step, title) in [
            (end(Some(ExitStatus::Code(1))), "backup failed"),
            (
                end(Some(ExitStatus::Signal(9))),
                "backup ended unexpectedly",
            ),
            (missed, "backup missed a run"),
        ] {
            let fixture = Fixture::new();

            fixture
                .monitor(task("backup"), vec![(Origin::Live, step)])
                .await;

            let titles: Vec<_> = fixture.shown().into_iter().map(|n| n.title).collect();
            assert_eq!(titles, [title]);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn ct_ntf_04_non_problems_silent() {
        for step in [end(None), end(Some(ExitStatus::Code(0)))] {
            let fixture = Fixture::new();

            fixture
                .monitor(task("backup"), vec![(Origin::Live, step)])
                .await;

            assert_eq!(fixture.shown(), []);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn ct_ntf_12_no_startup_notifications() {
        let fixture = Fixture::new();
        let failed = end(Some(ExitStatus::Code(1)));

        fixture
            .monitor(task("backup"), vec![(Origin::Backfilled, failed)])
            .await;

        assert_eq!(fixture.shown(), []);
        let level = fixture.state.borrow().monitor.overall.level;
        assert_eq!(level, StatusLevel::Red);
    }

    #[tokio::test(start_paused = true)]
    async fn ct_ntf_07_failure_content() {
        let fixture = Fixture::new();

        fixture
            .tell(ended("backup", 0, ExitStatus::Signal(9)))
            .await;

        let [shown] = &fixture.shown()[..] else {
            panic!("one notification expected");
        };
        assert!(shown.title.contains("backup"));
        assert!(shown.body.contains("systemd timer"), "{}", shown.body);
        assert!(shown.body.contains("10:00"), "{}", shown.body);
        let reason = "Killed by signal 9 (SIGKILL)";
        assert!(shown.body.contains(reason), "{}", shown.body);
        assert_eq!(shown.target, Target::Task(task("backup").id));
    }

    #[tokio::test(start_paused = true)]
    async fn ct_ntf_08_no_command_or_log() {
        let fixture = Fixture::new();
        let backup = ScheduledTask {
            command: Availability::Known(SensitiveText::new("/bin/backup ZZSECRET42")),
            ..task("backup")
        };
        let failed = end(Some(ExitStatus::Code(1)));

        fixture.monitor(backup, vec![(Origin::Live, failed)]).await;

        let shown = fixture.shown();
        assert_eq!(shown.len(), 1);
        assert!(!format!("{shown:?}").contains("ZZ"));
    }

    #[tokio::test(start_paused = true)]
    async fn a_burst_is_summed_up_after_its_minute() {
        let fixture = Fixture::new();
        for n in 0..40 {
            let failed = ended(&format!("task {n}"), 0, ExitStatus::Code(1));
            fixture.tell(failed).await;
        }
        assert_eq!(fixture.shown().len(), 5);

        sleep(Duration::from_secs(61)).await;

        let shown = fixture.shown();
        assert_eq!(shown.len(), 6);
        assert_eq!(shown[5].title, "35 more problems");
    }

    #[tokio::test(start_paused = true)]
    async fn ct_ntf_11_service_missing_retry() {
        let fixture = Fixture::new();
        fixture.recorder.broken.store(true, Ordering::SeqCst);

        fixture.tell(ended("backup", 0, ExitStatus::Code(1))).await;

        assert!(fixture.state.borrow().notifications_fail);
        assert!(!fixture.notices.is_closed());
    }

    #[tokio::test(start_paused = true)]
    async fn ct_ntf_13_notifications_resume() {
        let fixture = Fixture::new();
        fixture.recorder.broken.store(true, Ordering::SeqCst);
        fixture.tell(ended("report", 0, ExitStatus::Code(1))).await;
        fixture.recorder.broken.store(false, Ordering::SeqCst);

        fixture.tell(ended("backup", 0, ExitStatus::Code(1))).await;

        assert_eq!(fixture.shown().len(), 1);
        assert!(!fixture.state.borrow().notifications_fail);
    }
}
