//! The ports that scheduler integrations implement.

use async_trait::async_trait;
use thiserror::Error;
use tokio_util::sync::CancellationToken;

use super::{
    capabilities::{Discovery, ProviderCapabilities, ProviderHealth},
    models::{AccessHint, SchedulerKind},
};
use crate::monitor::events::SchedulerEvent;

/// Why an integration could not do what it was asked. The first three are
/// expected conditions, the others failures.
#[derive(Clone, Debug, Eq, Error, PartialEq)]
pub enum ProviderError {
    #[error("permission is required")]
    PermissionDenied(Option<AccessHint>),

    #[error("the scheduler is not installed")]
    NotInstalled,

    #[error("the scheduler does not support this")]
    Unsupported,

    /// The code is the system's own; its text may name a task.
    #[error("the scheduler reported error {0:#010x}")]
    Protocol(u32),

    #[error("the scheduler did not answer in time")]
    Timeout,

    /// Nothing receives what the integration observes any more.
    #[error("the monitor does not accept more observations")]
    SinkClosed,
}

impl ProviderError {
    /// The name of the failure in the diagnostic log.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::PermissionDenied(_) => "PermissionDenied",
            Self::NotInstalled => "NotInstalled",
            Self::Unsupported => "Unsupported",
            Self::Protocol(_) => "Protocol",
            Self::Timeout => "Timeout",
            Self::SinkClosed => "SinkClosed",
        }
    }
}

/// Where an integration delivers what it observes, in order.
#[async_trait]
pub trait EventSink: Send + Sync {
    /// Waits while the monitor is busy, so that nothing is lost.
    async fn send(&self, event: SchedulerEvent) -> Result<(), ProviderError>;
}

/// One native scheduler.
#[async_trait]
pub trait SchedulerProvider: Send + Sync {
    fn kind(&self) -> SchedulerKind;

    /// What can be observed at the moment.
    async fn capabilities(&self) -> ProviderCapabilities;

    async fn health(&self) -> ProviderHealth;

    /// Every task the user may see, and where there may be others.
    async fn list_tasks(&self) -> Result<Discovery, ProviderError>;

    /// Looks at everything once: sends a full discovery, then the executions
    /// that are new since the previous look. Two looks never overlap.
    async fn resync(&self, sink: &dyn EventSink) -> Result<(), ProviderError>;

    /// Observes until cancelled, starting with a [`SchedulerProvider::resync`].
    async fn start_monitoring(
        &self,
        sink: &dyn EventSink,
        cancel: CancellationToken,
    ) -> Result<(), ProviderError>;
}
