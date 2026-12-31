//! Placeholder for operating systems without a lock watch or an activation
//! channel.

use std::{fs::File, io, mem::ManuallyDrop, sync::Arc};

use tokio::sync::mpsc;

use super::LockEvent;
use crate::app::{events::AppCommand, lifecycle::StopSignal, paths::PrivateDirs};

/// Never constructed on this operating system.
pub(in crate::app) struct LockWatch;

impl LockWatch {
    pub(in crate::app) fn new(_dirs: &PrivateDirs, _notified: bool) -> Self {
        Self
    }

    pub(super) fn start(
        self,
        _held: ManuallyDrop<File>,
        _dirs: Arc<PrivateDirs>,
        _events: mpsc::UnboundedSender<LockEvent>,
    ) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

pub(in crate::app) async fn serve_activation(
    _dirs: Arc<PrivateDirs>,
    _commands: mpsc::Sender<AppCommand>,
    mut stop: StopSignal,
) {
    stop.stopped().await;
}

pub(in crate::app) fn request_activation(_dirs: &PrivateDirs) {}
