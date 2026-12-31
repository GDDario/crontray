//! The current time, behind a replaceable provider.

use std::time::Duration;

use jiff::Timestamp;
use serde::{Serialize, Serializer};

/// An instant in UTC, the only form in which time is kept internally.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct UtcTimestamp(Timestamp);

impl UtcTimestamp {
    /// Wraps an instant, which carries no time zone of its own.
    pub fn new(instant: Timestamp) -> Self {
        Self(instant)
    }

    /// The instant, for a view model to show in the local time zone.
    pub fn as_timestamp(self) -> Timestamp {
        self.0
    }

    /// The time passed since `earlier`, or `None` when that is later.
    pub fn since(self, earlier: Self) -> Option<Duration> {
        self.0.duration_since(earlier.0).try_into().ok()
    }
}

impl Serialize for UtcTimestamp {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&self.0)
    }
}

/// Source of the current time.
///
/// Code that needs the time receives a `Clock`, so that tests can choose it.
pub trait Clock: Send + Sync {
    /// Returns the current instant.
    fn now(&self) -> UtcTimestamp;
}

/// The operating system clock.
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> UtcTimestamp {
        UtcTimestamp::new(Timestamp::now())
    }
}

/// Deterministic provider for tests: always returns the instant it holds.
pub struct FixedClock(pub UtcTimestamp);

impl Clock for FixedClock {
    fn now(&self) -> UtcTimestamp {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;
    use crate::core::ids::{IdGenerator, SequentialIdGenerator};

    #[test]
    fn ct_fnd_14_fixed_clock_and_sequential_ids() {
        let instant = UtcTimestamp::new("2026-03-01T10:00:00Z".parse().unwrap());
        let clock = FixedClock(instant);
        let ids = SequentialIdGenerator::default();

        let first = ids.new_execution_id().as_uuid();
        let second = ids.new_gap_id().as_uuid();
        let now = clock.now();

        assert_eq!(now, instant);
        assert_eq!(
            first,
            Uuid::from_u128(0x00000000_0000_7000_8000_000000000001)
        );
        assert_eq!(
            second,
            Uuid::from_u128(0x00000000_0000_7000_8000_000000000002)
        );

        // A new provider starts the same sequence again.
        let replay = SequentialIdGenerator::default();
        assert_eq!(replay.new_execution_id().as_uuid(), first);
        assert_eq!(replay.new_gap_id().as_uuid(), second);
    }

    #[test]
    fn ct_fnd_14_system_clock_reads_the_current_time() {
        let before = UtcTimestamp::new(Timestamp::now());
        let now = SystemClock.now();
        let after = UtcTimestamp::new(Timestamp::now());

        assert!(before <= now && now <= after);
    }
}
