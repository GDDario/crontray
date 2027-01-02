//! Runs the scheduler integrations and feeds what they observe to the reducer.

use std::{sync::Arc, time::Duration};

use async_trait::async_trait;
use tokio::{
    sync::mpsc,
    task::JoinSet,
    time::{Instant, sleep, sleep_until},
};
use tokio_util::sync::CancellationToken;

use super::{
    events::{Candidate, SchedulerEvent},
    reducer::{Effect, EngineInput, reduce},
    state::{MonitorSnapshot, MonitorState},
};
use crate::{
    core::{clock::Clock, ids::IdGenerator},
    scheduler::{
        capabilities::ProviderHealth,
        models::{ExecutionId, Unavailable},
        traits::{EventSink, ProviderError, SchedulerProvider},
    },
};

/// Observations waiting to be processed. An integration waits while it is full.
const QUEUE: usize = 1024;
/// Changes this close together are shown at once.
const PUBLISH_DELAY: Duration = Duration::from_millis(100);
/// Between two starts of an integration that fails, doubled each time.
const FIRST_RETRY: Duration = Duration::from_secs(1);
const LAST_RETRY: Duration = Duration::from_secs(5 * 60);

/// What the user can ask of the monitor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MonitorRequest {
    /// Look at everything again now. Ignored while that is going on.
    Refresh,
    Acknowledge(ExecutionId),
}

pub struct EngineDeps {
    pub providers: Vec<Arc<dyn SchedulerProvider>>,
    pub clock: Arc<dyn Clock>,
    pub ids: Arc<dyn IdGenerator>,
    /// Is given every new snapshot. Must not block.
    pub publish: Box<dyn Fn(MonitorSnapshot) + Send + Sync>,
    /// Is given every problem that has just happened. Must not block.
    pub notify: Box<dyn Fn(Candidate) + Send + Sync>,
}

struct ChannelSink(mpsc::Sender<SchedulerEvent>);

#[async_trait]
impl EventSink for ChannelSink {
    async fn send(&self, event: SchedulerEvent) -> Result<(), ProviderError> {
        let sent = self.0.send(event).await;
        sent.map_err(|_| ProviderError::SinkClosed)
    }
}

/// Monitors until cancelled. What it started is stopped when it returns or is
/// dropped.
pub async fn run(
    deps: EngineDeps,
    mut requests: mpsc::Receiver<MonitorRequest>,
    cancel: CancellationToken,
) {
    let kinds: Vec<_> = deps.providers.iter().map(|p| p.kind()).collect();
    let (events, mut observed) = mpsc::channel(QUEUE);
    let sink = Arc::new(ChannelSink(events));
    let mut integrations = JoinSet::new();
    for provider in &deps.providers {
        integrations.spawn(supervise(provider.clone(), sink.clone(), cancel.clone()));
    }

    let mut refreshes: JoinSet<()> = JoinSet::new();
    let mut state = MonitorState::default();
    let mut shown = MonitorSnapshot::default();
    let mut publish_at: Option<Instant> = None;
    loop {
        let input = tokio::select! {
            biased;
            () = cancel.cancelled() => return,
            () = async { sleep_until(publish_at.unwrap_or_else(Instant::now)).await },
                if publish_at.is_some() =>
            {
                publish_at = None;
                let snapshot = state.snapshot(&kinds, !refreshes.is_empty());
                if snapshot != shown {
                    shown = snapshot.clone();
                    (deps.publish)(snapshot);
                }
                continue;
            }
            // The sink is held here, so the channel stays open.
            Some(event) = observed.recv() => EngineInput::Scheduler(event),
            Some(_) = refreshes.join_next(), if !refreshes.is_empty() => {
                publish_at.get_or_insert(Instant::now());
                continue;
            }
            Some(request) = requests.recv() => match request {
                MonitorRequest::Acknowledge(execution) => EngineInput::Acknowledge(execution),
                MonitorRequest::Refresh => {
                    if refreshes.is_empty() {
                        for provider in &deps.providers {
                            refreshes.spawn(refresh(provider.clone(), sink.clone()));
                        }
                        publish_at.get_or_insert(Instant::now());
                    }
                    continue;
                }
            },
        };

        let (next, effects) = reduce(&state, input, deps.clock.now(), &*deps.ids);
        state = next;
        // Records go to the history log once Feature 8 provides it.
        for effect in effects {
            match effect {
                Effect::Publish => {
                    publish_at.get_or_insert_with(|| Instant::now() + PUBLISH_DELAY);
                }
                Effect::Notify(candidate) => (deps.notify)(candidate),
                Effect::RecordExecution(_) | Effect::RecordTaskChange(_) => {}
            }
        }
    }
}

async fn refresh(provider: Arc<dyn SchedulerProvider>, sink: Arc<ChannelSink>) {
    // What fails here also fails, and is reported, where it is supervised.
    if let Err(error) = provider.resync(&*sink).await {
        tracing::warn!(
            scheduler = provider.kind().name(),
            error.kind = error.kind(),
            "refresh failed"
        );
    }
}

/// Runs one integration, and starts it again when it ends or panics.
async fn supervise(
    provider: Arc<dyn SchedulerProvider>,
    sink: Arc<ChannelSink>,
    cancel: CancellationToken,
) {
    let kind = provider.kind();
    let mut retry = FIRST_RETRY;
    loop {
        let started = Instant::now();
        // In a task of its own, so that a panic ends only this attempt.
        let mut attempt = JoinSet::new();
        let (integration, events, stop) = (provider.clone(), sink.clone(), cancel.clone());
        attempt.spawn(async move { integration.start_monitoring(&*events, stop).await });
        let ended = attempt.join_next().await;
        if cancel.is_cancelled() {
            return;
        }

        let health = match ended {
            Some(Ok(Err(error))) => {
                tracing::warn!(
                    scheduler = kind.name(),
                    error.kind = error.kind(),
                    "scheduler integration stopped"
                );
                health_after(&error)
            }
            _ => {
                tracing::error!(
                    scheduler = kind.name(),
                    "scheduler integration ended unexpectedly"
                );
                ProviderHealth::Unavailable(Unavailable::NotProvided)
            }
        };
        let reported = sink.send(SchedulerEvent::HealthChanged(kind, health)).await;
        if reported.is_err() {
            return;
        }

        // One that worked for a while starts over with short waits.
        if started.elapsed() > LAST_RETRY {
            retry = FIRST_RETRY;
        }
        tokio::select! {
            () = cancel.cancelled() => return,
            () = sleep(retry) => {}
        }
        retry = (retry * 2).min(LAST_RETRY);
    }
}

fn health_after(error: &ProviderError) -> ProviderHealth {
    match error {
        ProviderError::NotInstalled => ProviderHealth::NotInstalled,
        ProviderError::PermissionDenied(hint) => {
            ProviderHealth::Unavailable(Unavailable::PermissionRequired { hint: *hint })
        }
        ProviderError::Unsupported => ProviderHealth::Unavailable(Unavailable::NotSupported),
        ProviderError::Protocol(_) | ProviderError::Timeout | ProviderError::SinkClosed => {
            ProviderHealth::Unavailable(Unavailable::NotProvided)
        }
    }
}
