//! Placeholder for operating systems without termination signals.

use std::{future, io};

pub(super) struct TerminationSignals;

impl TerminationSignals {
    pub(super) fn install() -> io::Result<Self> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub(super) async fn received(&mut self) {
        future::pending().await
    }
}
