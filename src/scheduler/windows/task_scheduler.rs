//! The integration of Task Scheduler.

use std::{
    collections::{BTreeSet, VecDeque},
    sync::Arc,
    time::Duration,
};

use async_trait::async_trait;
use jiff::tz::TimeZone;
use thiserror::Error;
use tokio::{
    sync::{Mutex, Notify},
    time::{Instant, sleep, sleep_until, timeout},
};
use tokio_util::sync::CancellationToken;

use super::{
    event_log::{Bookmark, ChannelStatus, EventBatch, EventChannel, EventStream},
    event_map::{EventFacts, RunTracker},
    fallback::{Look, RunFacts, new_evidence},
    result_codes::interpret,
    task_map::{TaskFacts, map_task},
};
use crate::{
    monitor::events::{ExecutionObservation, SchedulerEvent, Step},
    scheduler::{
        capabilities::{
            Capability, Discovery, ProviderCapabilities, ProviderHealth, Restriction, Support,
        },
        models::{AccessHint, Attribution, Origin, Remedy, SchedulerKind, TaskId, Unavailable},
        traits::{EventSink, ProviderError, SchedulerProvider},
    },
};

/// How often the tasks are looked at while the event channel cannot be read.
/// Polling because Task Scheduler reports runs only there, and most computers
/// have it turned off.
pub const POLL_INTERVAL: Duration = Duration::from_secs(30);

/// How often they are looked at while it can be read. Polling because no event
/// tells that the next run of a task is another one, or that the channel was
/// turned off.
const CHECK_INTERVAL: Duration = Duration::from_secs(5 * 60);
/// After an event of a run, to read the next run and the last result, which
/// Task Scheduler changes a moment later.
const AFTER_RUN: Duration = Duration::from_secs(2);
/// After a task was changed.
const AFTER_CHANGE: Duration = Duration::from_secs(1);
/// At least this long between two looks, however many events there are.
const RUNS_APART: Duration = Duration::from_secs(30);
const CHANGES_APART: Duration = Duration::from_secs(5);

/// For the events from before the start to be read.
const CATCH_UP: Duration = Duration::from_secs(30);
/// Events of the past that are used. The oldest are left out.
const BACKLOG: usize = 50_000;
/// Observations that wait for their task to be found.
const HELD: usize = 1000;

/// Windows leaves them out without an error, so there is nothing to detect.
const PROTECTED_TASKS: &str = "tasks that Windows protects, which it does not list";
const HISTORY_OFF: AccessHint = AccessHint {
    text: "Task history is turned off in Windows. You can turn it on in the menu of the Crontray \
           icon, which needs an administrator.",
    remedy: Some(Remedy::TaskHistory),
};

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
    /// Held during a look, so that two never overlap.
    known: Mutex<Known>,
    /// The channel was found to be turned on or off.
    switched: Notify,
}

/// What was seen so far.
#[derive(Default)]
struct Known {
    /// The previous look.
    look: Look,
    /// Every task that was ever in a look. Events of others are not shown.
    tasks: BTreeSet<TaskId>,
    runs: RunTracker,
    /// The last event.
    last: Option<Bookmark>,
    /// Runs are read from events at the moment.
    following: bool,
    /// Observations of tasks that were in no look yet.
    held: VecDeque<ExecutionObservation>,
    /// Tasks with events that were not in the look after them.
    hidden: BTreeSet<TaskId>,
}

/// What has to be looked at after some events.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Stale {
    Nothing,
    Runs,
    Tasks,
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
            known: Mutex::new(Known::default()),
            switched: Notify::new(),
        }
    }

    async fn status(&self) -> ChannelStatus {
        let channel = self.channel.clone();
        let status = tokio::task::spawn_blocking(move || channel.status()).await;

        status.unwrap_or(ChannelStatus::Missing)
    }

    async fn subscribe(&self, last: Option<Bookmark>) -> Option<EventStream> {
        let channel = self.channel.clone();
        let subscribed = tokio::task::spawn_blocking(move || channel.subscribe(last)).await;

        subscribed.ok()?.ok()
    }

    /// Follows the events for as long as they can be read, and looks at the
    /// tasks at intervals otherwise.
    async fn monitor(&self, sink: &dyn EventSink) -> Result<(), ProviderError> {
        // A channel that could not be read is left alone for a while.
        let mut again = Instant::now();
        loop {
            if self.status().await == ChannelStatus::Enabled && Instant::now() >= again {
                let followed = self.follow(sink).await;
                self.known.lock().await.following = false;
                followed?;
                if self.status().await == ChannelStatus::Enabled {
                    again = Instant::now() + CHECK_INTERVAL;
                }
            }
            self.update(sink).await?;
            tokio::select! {
                () = sleep(POLL_INTERVAL) => {}
                () = self.switched.notified() => again = Instant::now(),
            }
        }
    }

    /// Returns when the channel can no longer be read.
    async fn follow(&self, sink: &dyn EventSink) -> Result<(), ProviderError> {
        let last = self.known.lock().await.last;
        let Some(mut stream) = self.subscribe(last).await else {
            return Ok(());
        };
        let Ok(Some(backlog)) = timeout(CATCH_UP, backlog(&mut stream)).await else {
            return Ok(());
        };
        self.catch_up(sink, backlog).await?;

        let mut looked = Instant::now();
        let mut next = looked + CHECK_INTERVAL;
        loop {
            tokio::select! {
                batch = stream.next() => {
                    let Some(batch) = batch else { return Ok(()) };
                    let EventBatch::Events(events) = batch else { continue };
                    let now = Instant::now();
                    let due = match self.read(sink, &events).await? {
                        Stale::Nothing => continue,
                        Stale::Runs => (now + AFTER_RUN).max(looked + RUNS_APART),
                        Stale::Tasks => (now + AFTER_CHANGE).max(looked + CHANGES_APART),
                    };
                    next = next.min(due);
                }
                () = sleep_until(next) => {
                    if self.status().await != ChannelStatus::Enabled {
                        return Ok(());
                    }
                    self.update(sink).await?;
                    looked = Instant::now();
                    next = looked + CHECK_INTERVAL;
                }
                () = self.switched.notified() => {
                    if self.status().await != ChannelStatus::Enabled {
                        return Ok(());
                    }
                }
            }
        }
    }

    /// Looks at the tasks, and adds what happened to them before.
    async fn catch_up(
        &self,
        sink: &dyn EventSink,
        backlog: VecDeque<EventFacts>,
    ) -> Result<(), ProviderError> {
        let mut known = self.known.lock().await;
        // After an interruption they have only just happened.
        let origin = match known.last {
            None => Origin::Backfilled,
            Some(_) => Origin::Live,
        };
        let (discovery, look) = self.look().await?;
        known.following = true;
        known.tasks.extend(look.keys().cloned());
        self.report(sink, events_read(), discovery).await?;

        let mut seen = Vec::new();
        for event in &backlog {
            seen.extend(known.runs.read(event, origin));
        }
        known.remember(backlog.back());
        seen.extend(known.runs.end_lost(&running(&look), true, origin));
        seen.retain(|observation| known.shows(observation));
        // The last run of each task from before the events.
        let older = new_evidence(&known.look, &look);
        let older = older.into_iter().filter(|observation| {
            !matches!(observation.step, Step::Missed { .. }) && !known.covers(observation, &look)
        });
        for observation in older.chain(seen) {
            sink.send(SchedulerEvent::Observation(observation)).await?;
        }
        known.take(sink, look).await
    }

    /// Looks at the tasks. Returns whether runs should be observed in another
    /// way from now on, as the channel was turned on or off.
    async fn update(&self, sink: &dyn EventSink) -> Result<bool, ProviderError> {
        let mut known = self.known.lock().await;
        let status = self.status().await;
        let (discovery, look) = self.look().await?;
        let evidence = if known.following {
            self.report(sink, events_read(), discovery).await?;
            known.runs.end_lost(&running(&look), false, Origin::Live)
        } else {
            self.report(sink, polled(status), discovery).await?;
            let mut evidence = new_evidence(&known.look, &look);
            evidence.retain(|observation| !known.covers(observation, &look));
            evidence
        };
        for observation in evidence {
            sink.send(SchedulerEvent::Observation(observation)).await?;
        }
        known.take(sink, look).await?;

        Ok(known.following != (status == ChannelStatus::Enabled))
    }

    /// Reports what `events` tell of runs.
    async fn read(
        &self,
        sink: &dyn EventSink,
        events: &[EventFacts],
    ) -> Result<Stale, ProviderError> {
        let mut known = self.known.lock().await;
        let mut stale = Stale::Nothing;
        for event in events.iter().filter(|event| event.is_relevant()) {
            if event.changes_tasks() {
                known.hidden.clear();
                stale = Stale::Tasks;
            }
            for observation in known.runs.read(event, Origin::Live) {
                if known.shows(&observation) {
                    stale = stale.max(Stale::Runs);
                    sink.send(SchedulerEvent::Observation(observation)).await?;
                } else if known.hold(observation) {
                    stale = Stale::Tasks;
                }
            }
        }
        known.remember(events.last());

        Ok(stale)
    }

    async fn report(
        &self,
        sink: &dyn EventSink,
        capabilities: ProviderCapabilities,
        discovery: Discovery,
    ) -> Result<(), ProviderError> {
        let kind = self.kind();
        sink.send(SchedulerEvent::CapabilitiesChanged(kind, capabilities))
            .await?;
        sink.send(SchedulerEvent::Resync(kind, discovery)).await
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

impl Known {
    fn remember(&mut self, event: Option<&EventFacts>) {
        if let Some(event) = event {
            self.last = Some(Bookmark {
                record: event.record,
                at: event.at,
            });
        }
    }

    fn shows(&self, observation: &ExecutionObservation) -> bool {
        matches!(&observation.task, Attribution::Exact(task) if self.tasks.contains(task))
    }

    /// Keeps it until the next look finds the task. Returns whether that is
    /// worth a look.
    fn hold(&mut self, observation: ExecutionObservation) -> bool {
        let Attribution::Exact(task) = &observation.task else {
            return false;
        };
        if self.hidden.contains(task) {
            return false;
        }
        if self.held.len() == HELD {
            self.held.pop_front();
        }
        self.held.push_back(observation);

        true
    }

    /// Whether events told of the last run that `observation` is about.
    fn covers(&self, observation: &ExecutionObservation, look: &Look) -> bool {
        let Attribution::Exact(task) = &observation.task else {
            return false;
        };
        let last_run = look.get(task).and_then(|facts| facts.last_run);

        last_run.is_some_and(|at| self.runs.covers(task, at))
    }

    /// Completes the events by what the tasks look like now, and keeps it.
    async fn take(&mut self, sink: &dyn EventSink, look: Look) -> Result<(), ProviderError> {
        self.tasks.extend(look.keys().cloned());
        let mut seen = Vec::new();
        for observation in std::mem::take(&mut self.held) {
            if self.shows(&observation) {
                seen.push(observation);
            } else if let Attribution::Exact(task) = observation.task {
                self.hidden.insert(task);
            }
        }
        for (task, facts) in &look {
            if let Some(at) = facts.last_run
                && !facts.running
            {
                seen.extend(self.runs.settle(task, at, facts.result.code));
            }
        }
        for observation in seen {
            sink.send(SchedulerEvent::Observation(observation)).await?;
        }
        self.look = look;

        Ok(())
    }
}

fn running(look: &Look) -> BTreeSet<TaskId> {
    let running = look.iter().filter(|(_, facts)| facts.running);
    running.map(|(task, _)| task.clone()).collect()
}

/// Everything from before the subscription, or `None` when it cannot be read.
async fn backlog(stream: &mut EventStream) -> Option<VecDeque<EventFacts>> {
    let mut backlog = VecDeque::new();
    loop {
        match stream.next().await? {
            EventBatch::CaughtUp => return Some(backlog),
            EventBatch::Events(events) => {
                backlog.extend(events.into_iter().filter(EventFacts::is_relevant));
                let surplus = backlog.len().saturating_sub(BACKLOG);
                backlog.drain(..surplus);
            }
        }
    }
}

/// What can be observed while the event channel is read.
fn events_read() -> ProviderCapabilities {
    use Capability::*;

    let restricted = Unavailable::PermissionRequired { hint: None };
    let told = [
        ListOwnTasks,
        ListOtherUsersTasks,
        Triggered,
        Running,
        Completed,
        ExitStatus,
        ConfirmedSuccess,
        Missed,
        PastHistory,
        DefinitionChanges,
    ];
    let other = [
        // See `PROTECTED_TASKS`.
        (ListSystemTasks, Support::Unavailable(restricted)),
        (
            NextRun,
            Support::Poll {
                interval: CHECK_INTERVAL,
            },
        ),
    ];

    ProviderCapabilities::declare(
        told.map(|one| (one, Support::Event))
            .into_iter()
            .chain(other),
    )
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
        // It is there, but could not be read.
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
        if self.known.lock().await.following {
            return events_read();
        }

        polled(self.status().await)
    }

    async fn health(&self) -> ProviderHealth {
        self.capabilities().await.health()
    }

    async fn list_tasks(&self) -> Result<Discovery, ProviderError> {
        Ok(self.look().await?.0)
    }

    async fn resync(&self, sink: &dyn EventSink) -> Result<(), ProviderError> {
        if self.update(sink).await? {
            self.switched.notify_one();
        }

        Ok(())
    }

    async fn start_monitoring(
        &self,
        sink: &dyn EventSink,
        cancel: CancellationToken,
    ) -> Result<(), ProviderError> {
        tokio::select! {
            () = cancel.cancelled() => Ok(()),
            ended = self.monitor(sink) => ended,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Mutex as StdMutex, mpsc};

    use tokio::{sync::mpsc as queue, task::JoinHandle};

    use super::{
        super::{
            event_map::tests::event,
            task_map::{
                DefinitionFacts,
                tests::{FIRST_OF_MARCH, HALF_PAST_TWO, backup, definition},
            },
        },
        *,
    };
    use crate::{
        core::ids::SequentialIdGenerator,
        monitor::{
            events::Candidate,
            reducer::{Effect, EngineInput, reduce},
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

    /// Gives each subscriber what the test put here.
    struct FakeChannel {
        status: StdMutex<ChannelStatus>,
        streams: StdMutex<VecDeque<EventStream>>,
        bookmarks: StdMutex<Vec<Option<Bookmark>>>,
    }

    impl FakeChannel {
        fn new(status: ChannelStatus) -> Arc<Self> {
            Arc::new(Self {
                status: StdMutex::new(status),
                streams: StdMutex::default(),
                bookmarks: StdMutex::default(),
            })
        }

        /// A channel that is turned on and has `events` from before.
        fn record(&self, events: Vec<EventFacts>) -> queue::Sender<EventBatch> {
            let (sender, batches) = queue::channel(16);
            sender.try_send(EventBatch::Events(events)).unwrap();
            sender.try_send(EventBatch::CaughtUp).unwrap();
            let stream = EventStream::new(batches, ());
            self.streams.lock().unwrap().push_back(stream);
            *self.status.lock().unwrap() = ChannelStatus::Enabled;
            sender
        }
    }

    impl EventChannel for FakeChannel {
        fn status(&self) -> ChannelStatus {
            *self.status.lock().unwrap()
        }

        fn subscribe(&self, last: Option<Bookmark>) -> Result<EventStream, ChannelStatus> {
            self.bookmarks.lock().unwrap().push(last);
            let stream = self.streams.lock().unwrap().pop_front();
            stream.ok_or(ChannelStatus::Missing)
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
        channel: Arc<FakeChannel>,
        provider: Arc<TaskSchedulerProvider>,
        sink: Arc<Sink>,
        events: mpsc::Receiver<SchedulerEvent>,
        state: MonitorState,
        ids: SequentialIdGenerator,
        candidates: Vec<Candidate>,
    }

    impl Fixture {
        fn new(channel: ChannelStatus) -> Self {
            let api = Arc::new(FakeApi::default());
            let (sender, events) = mpsc::channel();
            let channel = FakeChannel::new(channel);
            let zone = || TimeZone::UTC;
            let provider = TaskSchedulerProvider::new(api.clone(), channel.clone(), zone);
            Self {
                provider: Arc::new(provider),
                api,
                channel,
                sink: Arc::new(Sink(StdMutex::new(sender))),
                events,
                state: MonitorState::default(),
                ids: SequentialIdGenerator::default(),
                candidates: Vec::new(),
            }
        }

        /// Monitors in the background until the fixture is gone.
        async fn start(&mut self, tasks: Vec<TaskFacts>) -> JoinHandle<()> {
            self.api.0.lock().unwrap().tasks = tasks;
            let (provider, sink) = (self.provider.clone(), self.sink.clone());
            let monitoring = tokio::spawn(async move {
                let never = CancellationToken::new();
                // Ends with an error when the fixture is gone.
                let _ = provider.start_monitoring(&*sink, never).await;
            });
            self.wait(Duration::from_millis(1)).await;
            monitoring
        }

        async fn wait(&mut self, time: Duration) {
            sleep(time).await;
            self.receive();
        }

        fn receive(&mut self) {
            let now = instant("2026-03-01T02:31:00Z");
            for event in self.events.try_iter() {
                let input = EngineInput::Scheduler(event);
                let (state, effects) = reduce(&self.state, input, now, &self.ids);
                self.state = state;
                let candidates = effects.into_iter().filter_map(|effect| match effect {
                    Effect::Notify(candidate) => Some(candidate),
                    _ => None,
                });
                self.candidates.extend(candidates);
            }
        }

        fn support(&self, capability: Capability) -> &Support {
            let provider = &self.state.providers[&SchedulerKind::WindowsTaskScheduler];
            provider.capabilities.as_ref().unwrap().support(capability)
        }

        async fn look(&mut self, tasks: Vec<TaskFacts>) {
            self.api.0.lock().unwrap().tasks = tasks;
            self.provider.resync(&*self.sink).await.unwrap();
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

    /// A task of which Task Scheduler knows no run.
    fn never_run() -> TaskFacts {
        TaskFacts {
            last_run: 0.0,
            last_result: 0x41303,
            ..backup()
        }
    }

    const A: Option<u128> = Some(0xA1);
    const B: Option<u128> = Some(0xB2);

    #[tokio::test(start_paused = true)]
    async fn ct_win_05_event_runs() {
        let mut fixture = Fixture::new(ChannelStatus::Disabled);
        let events = fixture.channel.record(Vec::new());
        let _monitoring = fixture.start(vec![never_run()]).await;
        assert_eq!(fixture.support(Capability::Completed), &Support::Event);

        let started = vec![event(100, 0, A, None), event(201, 9, A, Some(0))];
        events.send(EventBatch::Events(started)).await.unwrap();
        fixture.wait(Duration::from_millis(1)).await;
        assert!(fixture.executions()[0].is_in_progress());
        let completed = vec![event(102, 10, A, None)];
        events.send(EventBatch::Events(completed)).await.unwrap();
        fixture.wait(Duration::from_millis(1)).await;

        let [run] = fixture.executions() else {
            panic!("one execution expected");
        };
        let at = |second| Availability::Known(instant(&format!("2026-03-01T02:30:{second}Z")));
        assert_eq!(run.started_at, at("00"));
        assert_eq!(run.finished_at, at("10"));
        assert!(matches!(run.result(), ExecutionResult::ConfirmedSuccess(_)));
    }

    #[tokio::test(start_paused = true)]
    async fn ct_win_06_history_backfilled() {
        let mut fixture = Fixture::new(ChannelStatus::Disabled);
        let _events = fixture.channel.record(vec![
            event(100, 0, A, None),
            event(201, 1, A, Some(0x8007_0001)),
            event(102, 1, A, None),
            event(100, 10, B, None),
            event(201, 11, B, Some(0x8007_0001)),
            event(102, 11, B, None),
        ]);

        // Its last run is the second one.
        let failed = TaskFacts {
            last_run: FIRST_OF_MARCH + HALF_PAST_TWO + 10.0 / 86400.0,
            last_result: 1,
            ..backup()
        };
        let _monitoring = fixture.start(vec![failed]).await;

        let [first, second] = fixture.executions() else {
            panic!("two executions expected");
        };
        assert_eq!(first.result(), FAILED);
        assert_eq!(second.result(), FAILED);
        assert_eq!(first.origin, Origin::Backfilled);
        assert_eq!(second.origin, Origin::Backfilled);
        assert_eq!(fixture.candidates, []);
    }

    #[tokio::test(start_paused = true)]
    async fn a_run_from_before_the_events_is_added_once() {
        let mut fixture = Fixture::new(ChannelStatus::Disabled);
        let other = EventFacts {
            task: Some(r"\Other".into()),
            ..event(100, 0, A, None)
        };
        let events = fixture.channel.record(vec![other]);
        let _monitoring = fixture.start(vec![backup()]).await;

        // Neither the other task, which is not listed, nor the same run again.
        fixture.wait(CHECK_INTERVAL * 2).await;

        assert_eq!(fixture.executions().len(), 1);
        assert!(fixture.state.loose.is_empty());
        drop(events);
    }

    #[tokio::test(start_paused = true)]
    async fn ct_win_20_history_used_without_restart() {
        let mut fixture = Fixture::new(ChannelStatus::Disabled);
        let _monitoring = fixture.start(vec![backup()]).await;
        let interval = POLL_INTERVAL;
        let running = Capability::Running;
        assert_eq!(fixture.support(running), &Support::Poll { interval });
        assert!(
            fixture
                .state
                .snapshot(&[], false)
                .offers(Remedy::TaskHistory)
        );

        let _events = fixture.channel.record(Vec::new());
        // As the application does once it was turned on.
        fixture.provider.resync(&*fixture.sink).await.unwrap();
        fixture.wait(Duration::from_millis(1)).await;

        assert_eq!(fixture.support(running), &Support::Event);
        assert!(
            !fixture
                .state
                .snapshot(&[], false)
                .offers(Remedy::TaskHistory)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn history_that_is_turned_off_is_noticed() {
        let mut fixture = Fixture::new(ChannelStatus::Disabled);
        let events = fixture.channel.record(vec![event(140, 3, None, None)]);
        let _monitoring = fixture.start(vec![backup()]).await;

        *fixture.channel.status.lock().unwrap() = ChannelStatus::Disabled;
        fixture.wait(CHECK_INTERVAL + AFTER_RUN).await;

        let interval = POLL_INTERVAL;
        let running = fixture.support(Capability::Running);
        assert_eq!(running, &Support::Poll { interval });
        drop(events);

        // Turned on again, it goes on after the last event.
        let _events = fixture.channel.record(Vec::new());
        fixture.wait(POLL_INTERVAL).await;
        let last = Bookmark {
            record: 3140,
            at: instant("2026-03-01T02:30:03Z"),
        };
        let bookmarks = fixture.channel.bookmarks.lock().unwrap().clone();
        assert_eq!(bookmarks, [None, Some(last)]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_channel_that_cannot_be_read_is_left_alone() {
        let mut fixture = Fixture::new(ChannelStatus::Enabled);
        let _monitoring = fixture.start(vec![backup()]).await;

        fixture.wait(CHECK_INTERVAL - Duration::from_secs(1)).await;
        assert_eq!(fixture.channel.bookmarks.lock().unwrap().len(), 1);
        fixture.wait(POLL_INTERVAL * 2).await;
        assert_eq!(fixture.channel.bookmarks.lock().unwrap().len(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn a_new_task_is_found_before_its_first_run_is_shown() {
        let mut fixture = Fixture::new(ChannelStatus::Disabled);
        let events = fixture.channel.record(Vec::new());
        let _monitoring = fixture.start(Vec::new()).await;
        assert!(fixture.state.tasks.is_empty());

        fixture.api.0.lock().unwrap().tasks = vec![never_run()];
        let registered = vec![event(106, 0, None, None), event(100, 1, A, None)];
        events.send(EventBatch::Events(registered)).await.unwrap();
        fixture.wait(CHANGES_APART + AFTER_CHANGE).await;

        assert_eq!(fixture.executions().len(), 1);
        assert_eq!(fixture.status(), TaskStatus::Running);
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
        assert!(HISTORY_OFF.text.contains("turned off"));
        assert!(HISTORY_OFF.text.contains("administrator"));
        assert_eq!(HISTORY_OFF.remedy, Some(Remedy::TaskHistory));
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
        let channel = FakeChannel::new(ChannelStatus::Enabled);
        let provider = TaskSchedulerProvider::new(Arc::new(Broken), channel, || TimeZone::UTC);
        let (sender, _events) = mpsc::channel();
        let sink = Sink(StdMutex::new(sender));

        let ended = provider
            .start_monitoring(&sink, CancellationToken::new())
            .await;

        assert!(matches!(ended, Err(ProviderError::Protocol(0x8004_1315))));
    }
}
