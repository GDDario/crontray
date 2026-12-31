//! A scheduler that replays a script, for tests. It does not exist in a release
//! build: see `scheduler/mod.rs`.

use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

use super::{
    capabilities::{Discovery, ProviderCapabilities, ProviderHealth},
    models::SchedulerKind,
    traits::{EventSink, ProviderError, SchedulerProvider},
};
use crate::monitor::events::SchedulerEvent;

/// Serves `discovery`, then `events` in order, then nothing until cancelled.
pub struct MockProvider {
    pub capabilities: ProviderCapabilities,
    pub discovery: Discovery,
    pub events: Vec<SchedulerEvent>,
    /// Makes every start fail with this.
    pub failure: Option<ProviderError>,
}

impl MockProvider {
    pub fn new(discovery: Discovery, events: Vec<SchedulerEvent>) -> Self {
        Self {
            capabilities: ProviderCapabilities::declare([]),
            discovery,
            events,
            failure: None,
        }
    }
}

#[async_trait]
impl SchedulerProvider for MockProvider {
    fn kind(&self) -> SchedulerKind {
        SchedulerKind::Mock
    }

    async fn capabilities(&self) -> ProviderCapabilities {
        self.capabilities.clone()
    }

    async fn health(&self) -> ProviderHealth {
        self.capabilities.health()
    }

    async fn list_tasks(&self) -> Result<Discovery, ProviderError> {
        Ok(self.discovery.clone())
    }

    async fn resync(&self, sink: &dyn EventSink) -> Result<(), ProviderError> {
        if let Some(failure) = &self.failure {
            return Err(failure.clone());
        }
        let discovery = self.discovery.clone();
        sink.send(SchedulerEvent::Resync(self.kind(), discovery))
            .await
    }

    async fn start_monitoring(
        &self,
        sink: &dyn EventSink,
        cancel: CancellationToken,
    ) -> Result<(), ProviderError> {
        self.resync(sink).await?;
        for event in &self.events {
            sink.send(event.clone()).await?;
        }
        cancel.cancelled().await;

        Ok(())
    }
}
