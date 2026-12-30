//! REQ-FND-006: only Crontray's own events are logged. This file is a crate of
//! its own, so its events stand for those of a dependency.

use std::{fs, io};

use crontray::core::logging::{self, LogLevel};

#[test]
fn a_dependency_event_does_not_reach_the_log() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("log");
    let file = fs::File::create(&path).unwrap();
    let (subscriber, guard) = logging::subscriber(LogLevel::Trace, Some(file), None::<io::Sink>);

    tracing::subscriber::with_default(subscriber, || {
        tracing::error!("dependency error");
        tracing::warn!("dependency warning");
        tracing::error!(target: "crontray", "own error");
    });
    drop(guard);

    let text = fs::read_to_string(path).unwrap();
    assert!(text.contains("own error"), "{text}");
    assert!(!text.contains("dependency"), "{text}");
}
