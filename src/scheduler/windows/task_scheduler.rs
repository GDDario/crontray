//! The integration of Task Scheduler.

use std::{sync::Arc, time::Duration};

use async_trait::async_trait;
use jiff::tz::TimeZone;
use thiserror::Error;
use tokio::{sync::Mutex, time::sleep};
use tokio_util::sync::CancellationToken;

use super::{
    event_log::{ChannelStatus, EventChannel},
    fallback::{Look, RunFacts, new_evidence},
    result_codes::interpret,
    task_map::{TaskFacts, map_task},
};
use crate::{
    monitor::events::SchedulerEvent,
    scheduler::{
        capabilities::{
            Capability, Discovery, ProviderCapabilities, ProviderHealth, Restriction, Support,
        },
        models::{AccessHint, SchedulerKind, Unavailable},
        traits::{EventSink, ProviderError, SchedulerProvider},
    },
};

/// How often the tasks are looked at. Polling because Task Scheduler reports
/// runs only through its event channel, which most computers have turned off
/// and which Crontray does not read yet (Feature 14, Task 4).
pub const POLL_INTERVAL: Duration = Duration::from_secs(30);

/// Windows leaves them out without an error, so there is nothing to detect.
const PROTECTED_TASKS: &str = "tasks that Windows protects, which it does not list";
const HISTORY_OFF: AccessHint = AccessHint(
    "Task history is turned off in Windows. An administrator can turn it on in Task Scheduler, \
     but this version of Crontray does not read it yet.",
);

/// Why Task Scheduler did not answer.
#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
pub enum ApiError {
    #[error("access is denied")]
    AccessDenied,

    /// The code is an `HRESULT`.
    #[error("Task Scheduler reported {0:#010x}")]
    Failed(u32),

    #[error("Task Scheduler did not answer in time")]
    Timeout,
}

impl From<ApiError> for ProviderError {
    fn from(error: ApiError) -> Self {
        match error {
            ApiError::AccessDenied => Self::PermissionDenied(None),
            ApiError::Failed(code) => Self::Protocol(code),
            ApiError::Timeout => Self::Timeout,
        }
    }
}

/// Every folder and task that the user may see.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TaskTree {
    pub tasks: Vec<TaskFacts>,
    pub unreadable: Vec<UnreadablePlace>,
}

/// A folder or task that reported an error instead of what is in it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UnreadablePlace {
    pub path: String,
    pub error: ApiError,
}

/// Task Scheduler itself.
pub trait TaskSchedulerApi: Send + Sync {
    /// Blocks until everything is read, or for a limited time.
    fn list(&self) -> Result<TaskTree, ApiError>;
}

pub struct TaskSchedulerProvider {
    api: Arc<dyn TaskSchedulerApi>,
    channel: Arc<dyn EventChannel>,
    zone: Box<dyn Fn() -> TimeZone + Send + Sync>,
    /// The previous look. Held during a look, so that two never overlap.
    previous: Mutex<Look>,
}

impl TaskSchedulerProvider {
    /// `zone` gives the zone of the computer, which can change at any time.
    pub fn new(
        api: Arc<dyn TaskSchedulerApi>,
        channel: Arc<dyn EventChannel>,
        zone: impl Fn() -> TimeZone + Send + Sync + 'static,
    ) -> Self {
        Self {
            api,
            channel,
            zone: Box::new(zone),
            previous: Mutex::new(Look::new()),
        }
    }

    /// The tasks and what is known of their runs.
    async fn look(&self) -> Result<(Discovery, Look), ProviderError> {
        let api = self.api.clone();
        let tree = tokio::task::spawn_blocking(move || api.list())
            .await
            .map_err(|_| ProviderError::Protocol(0))??;

        let zone = (self.zone)();
        let mut look = Look::new();
        let mut discovery = Discovery {
            tasks: Vec::with_capacity(tree.tasks.len()),
            unreadable: vec![Restriction {
                place: PROTECTED_TASKS.into(),
                reason: Unavailable::PermissionRequired { hint: None },
            }],
        };
        discovery
            .unreadable
            .extend(tree.unreadable.into_iter().map(|place| Restriction {
                place: place.path,
                reason: match place.error {
                    ApiError::AccessDenied => Unavailable::PermissionRequired { hint: None },
                    ApiError::Failed(_) | ApiError::Timeout => Unavailable::NotProvided,
                },
            }));
        for facts in tree.tasks {
            let (running, result) = (facts.running, interpret(facts.last_result));
            let (path, missed) = (facts.path.clone(), facts.missed_runs);
            let Ok(task) = map_task(facts, &zone) else {
                discovery.unreadable.push(Restriction {
                    place: path.escape_debug().to_string(),
                    reason: Unavailable::NotSupported,
                });
                continue;
            };
            let runs = RunFacts {
                last_run: task.last_run.known().copied(),
                running,
                result,
                missed,
            };
            look.insert(task.id.clone(), runs);
            discovery.tasks.push(task);
        }

        Ok((discovery, look))
    }
}

/// What can be observed by looking every [`POLL_INTERVAL`].
fn polled(channel: ChannelStatus) -> ProviderCapabilities {
    let poll = || Support::Poll {
        interval: POLL_INTERVAL,
    };
    let history = match channel {
        ChannelStatus::Disabled => Unavailable::PermissionRequired {
            hint: Some(HISTORY_OFF),
        },
        ChannelStatus::AccessDenied => Unavailable::PermissionRequired { hint: None },
        // It is there, but Crontray does not read it yet.
        ChannelStatus::Enabled | ChannelStatus::Missing => Unavailable::NotSupported,
    };
    let restricted = Unavailable::PermissionRequired { hint: None };

    ProviderCapabilities::declare([
        (Capability::ListOwnTasks, poll()),
        // See `PROTECTED_TASKS`.
        (
            Capability::ListSystemTasks,
            Support::Unavailable(restricted),
        ),
        (Capability::ListOtherUsersTasks, poll()),
        (Capability::NextRun, poll()),
        (Capability::Triggered, Support::Unavailable(history.clone())),
        (Capability::Running, poll()),
        (Capability::Completed, poll()),
        (Capability::ExitStatus, poll()),
        (Capability::ConfirmedSuccess, poll()),
        (Capability::Missed, poll()),
        (Capability::PastHistory, Support::Unavailable(history)),
        (Capability::DefinitionChanges, poll()),
    ])
}

#[async_trait]
impl SchedulerProvider for TaskSchedulerProvider {
    fn kind(&self) -> SchedulerKind {
        SchedulerKind::WindowsTaskScheduler
    }

    async fn capabilities(&self) -> ProviderCapabilities {
        let channel = self.channel.clone();
        let status = tokio::task::spawn_blocking(move || channel.status()).await;

        polled(status.unwrap_or(ChannelStatus::Missing))
    }

    async fn health(&self) -> ProviderHealth {
        self.capabilities().await.health()
    }

    async fn list_tasks(&self) -> Result<Discovery, ProviderError> {
        Ok(self.look().await?.0)
    }

    async fn resync(&self, sink: &dyn EventSink) -> Result<(), ProviderError> {
        let mut previous = self.previous.lock().await;
        let (discovery, look) = self.look().await?;
        let evidence = new_evidence(&previous, &look);
        let kind = self.kind();

        let capabilities = self.capabilities().await;
        sink.send(SchedulerEvent::CapabilitiesChanged(kind, capabilities))
            .await?;
        sink.send(SchedulerEvent::Resync(kind, discovery)).await?;
        for observation in evidence {
            sink.send(SchedulerEvent::Observation(observation)).await?;
        }
        *previous = look;

        Ok(())
    }

    async fn start_monitoring(
        &self,
        sink: &dyn EventSink,
        cancel: CancellationToken,
    ) -> Result<(), ProviderError> {
        loop {
            tokio::select! {
                () = cancel.cancelled() => return Ok(()),
                looked = self.resync(sink) => looked?,
            }
            tokio::select! {
                () = cancel.cancelled() => return Ok(()),
                () = sleep(POLL_INTERVAL) => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Mutex as StdMutex, mpsc};

    use super::{
        super::task_map::{
            DefinitionFacts,
            tests::{FIRST_OF_MARCH, HALF_PAST_TWO, backup, definition},
        },
        *,
    };
    use crate::{
        core::ids::SequentialIdGenerator,
        monitor::{
            reducer::{EngineInput, reduce},
            state::MonitorState,
        },
        scheduler::models::{
            Availability, ExecutionResult, FailureReason, Origin, TaskExecution, TaskStatus,
            tests::instant,
        },
    };

    /// Answers with whatever the test last put here.
    #[derive(Default)]
    struct FakeApi(StdMutex<TaskTree>);

    impl TaskSchedulerApi for FakeApi {
        fn list(&self) -> Result<TaskTree, ApiError> {
            Ok(self.0.lock().unwrap().clone())
        }
    }

    struct FakeChannel(ChannelStatus);

    impl EventChannel for FakeChannel {
        fn status(&self) -> ChannelStatus {
            self.0
        }
    }

    struct Sink(StdMutex<mpsc::Sender<SchedulerEvent>>);

    #[async_trait]
    impl EventSink for Sink {
        async fn send(&self, event: SchedulerEvent) -> Result<(), ProviderError> {
            let sent = self.0.lock().unwrap().send(event);
            sent.map_err(|_| ProviderError::SinkClosed)
        }
    }

    /// A monitor that looks when the test says so.
    struct Fixture {
        api: Arc<FakeApi>,
        provider: TaskSchedulerProvider,
        sink: Sink,
        events: mpsc::Receiver<SchedulerEvent>,
        state: MonitorState,
        ids: SequentialIdGenerator,
    }

    impl Fixture {
        fn new(channel: ChannelStatus) -> Self {
            let api = Arc::new(FakeApi::default());
            let (sender, events) = mpsc::channel();
            Self {
                provider: TaskSchedulerProvider::new(
                    api.clone(),
                    Arc::new(FakeChannel(channel)),
                    || TimeZone::UTC,
                ),
                api,
                sink: Sink(StdMutex::new(sender)),
                events,
                state: MonitorState::default(),
                ids: SequentialIdGenerator::default(),
            }
        }

        async fn look(&mut self, tasks: Vec<TaskFacts>) {
            self.api.0.lock().unwrap().tasks = tasks;
            self.provider.resync(&self.sink).await.unwrap();
            let now = instant("2026-03-02T03:00:00Z");
            for event in self.events.try_iter() {
                let input = EngineInput::Scheduler(event);
                self.state = reduce(&self.state, input, now, &self.ids).0;
            }
        }

        fn executions(&self) -> &[TaskExecution] {
            let entry = self.state.tasks.values().next().unwrap();
            &entry.executions
        }

        fn status(&self) -> TaskStatus {
            self.state.snapshot(&[], false).tasks[0].status
        }
    }

    const FAILED: ExecutionResult = ExecutionResult::Failed(FailureReason::SchedulerReported);

    #[tokio::test]
    async fn ct_win_01_all_folders_hidden_tasks() {
        let fixture = Fixture::new(ChannelStatus::Disabled);
        let updater = TaskFacts {
            path: r"\Vendor\Updater".into(),
            name: "Updater".into(),
            definition: Some(DefinitionFacts {
                hidden: true,
                ..definition()
            }),
            ..backup()
        };
        fixture.api.0.lock().unwrap().tasks = vec![updater, backup()];

        let found = fixture.provider.list_tasks().await.unwrap();

        let names: Vec<_> = found.tasks.iter().map(|t| t.name.text.as_str()).collect();
        assert_eq!(names, ["Updater", "Backup"]);
        assert_eq!(found.tasks[0].owner, Availability::Known("SYSTEM".into()));
        assert_eq!(found.tasks[0].source.0, r"\Vendor");
    }

    #[tokio::test]
    async fn ct_win_02_protected_tasks_disclosed() {
        let fixture = Fixture::new(ChannelStatus::Disabled);
        *fixture.api.0.lock().unwrap() = TaskTree {
            tasks: vec![backup()],
            unreadable: vec![UnreadablePlace {
                path: r"\Vendor\Locked".into(),
                error: ApiError::AccessDenied,
            }],
        };

        let found = fixture.provider.list_tasks().await.unwrap();

        let reason = Unavailable::PermissionRequired { hint: None };
        let places = [PROTECTED_TASKS, r"\Vendor\Locked"];
        let expected = places.map(|place| Restriction {
            place: place.into(),
            reason: reason.clone(),
        });
        assert_eq!(found.unreadable, expected);
        assert_eq!(found.tasks.len(), 1);
    }

    #[tokio::test]
    async fn ct_win_07_history_disabled_disclosed() {
        let fixture = Fixture::new(ChannelStatus::Disabled);

        let capabilities = fixture.provider.capabilities().await;

        let interval = Duration::from_secs(30);
        let running = capabilities.support(Capability::Running);
        assert_eq!(running, &Support::Poll { interval });
        let history = capabilities.support(Capability::PastHistory);
        let hint = Some(HISTORY_OFF);
        let restricted = Unavailable::PermissionRequired { hint };
        assert_eq!(history, &Support::Unavailable(restricted));
        assert!(HISTORY_OFF.0.contains("turned off"));
        assert!(HISTORY_OFF.0.contains("administrator"));
        assert!(matches!(
            fixture.provider.health().await,
            ProviderHealth::Degraded { .. }
        ));
    }

    #[tokio::test]
    async fn ct_win_08_fallback_execution() {
        let mut fixture = Fixture::new(ChannelStatus::Disabled);
        fixture.look(vec![backup()]).await;
        let failed = TaskFacts {
            last_run: FIRST_OF_MARCH + 1.0 + HALF_PAST_TWO,
            last_result: 1,
            ..backup()
        };

        fixture.look(vec![failed.clone()]).await;
        // Another look at the same run is no other run.
        fixture.look(vec![failed]).await;

        let [_, run] = fixture.executions() else {
            panic!("two executions expected");
        };
        let start = instant("2026-03-02T02:30:00Z");
        assert_eq!(run.started_at, Availability::Known(start));
        assert_eq!(run.finished_at, Availability::not_provided());
        assert_eq!(run.result(), FAILED);
        assert_eq!(run.scheduler_result.known().unwrap().code, 1);
        assert_eq!(run.origin, Origin::Live);
    }

    #[tokio::test]
    async fn ct_win_09_missed_runs() {
        let mut fixture = Fixture::new(ChannelStatus::Disabled);
        fixture.look(vec![backup()]).await;

        let missed = TaskFacts {
            missed_runs: 2,
            ..backup()
        };
        fixture.look(vec![missed]).await;

        let runs = fixture.executions().iter();
        let missed = runs.filter(|run| run.result() == ExecutionResult::Missed);
        assert_eq!(missed.count(), 2);
    }

    #[tokio::test]
    async fn ct_win_16_last_run_backfilled() {
        let mut fixture = Fixture::new(ChannelStatus::Disabled);
        let failed = TaskFacts {
            last_result: 1,
            ..backup()
        };

        fixture.look(vec![failed]).await;

        let [run] = fixture.executions() else {
            panic!("one execution expected");
        };
        let start = instant("2026-03-01T02:30:00Z");
        assert_eq!(run.started_at, Availability::Known(start));
        assert_eq!(run.result(), FAILED);
        assert_eq!(run.scheduler_result.known().unwrap().code, 1);
        assert_eq!(run.origin, Origin::Backfilled);
        assert_eq!(fixture.status(), TaskStatus::LastFailed);
    }

    #[tokio::test(start_paused = true)]
    async fn a_scheduler_that_stops_answering_ends_the_monitoring() {
        struct Broken;
        impl TaskSchedulerApi for Broken {
            fn list(&self) -> Result<TaskTree, ApiError> {
                Err(ApiError::Failed(0x8004_1315))
            }
        }
        let channel = Arc::new(FakeChannel(ChannelStatus::Enabled));
        let provider = TaskSchedulerProvider::new(Arc::new(Broken), channel, || TimeZone::UTC);
        let (sender, _events) = mpsc::channel();
        let sink = Sink(StdMutex::new(sender));

        let ended = provider
            .start_monitoring(&sink, CancellationToken::new())
            .await;

        assert!(matches!(ended, Err(ProviderError::Protocol(0x8004_1315))));
    }
}
