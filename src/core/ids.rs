//! New identifiers, behind a replaceable provider.

use std::sync::atomic::{AtomicU64, Ordering};

use uuid::Uuid;

/// A version 7 UUID, standing in for the execution and gap identifier types
/// until their features define them.
///
/// Only the providers in this module create one, so the version always holds:
///
/// ```compile_fail
/// use crontray::core::ids::Uuid7;
///
/// let _ = Uuid7(uuid::Uuid::nil());
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Uuid7(Uuid);

impl Uuid7 {
    /// Returns the underlying UUID.
    pub fn as_uuid(&self) -> Uuid {
        self.0
    }
}

/// Source of new identifiers.
///
/// Code that creates records receives an `IdGenerator`, so that tests can
/// predict the identifiers.
pub trait IdGenerator: Send + Sync {
    /// Returns the identifier for a new execution.
    fn new_execution_id(&self) -> Uuid7;

    /// Returns the identifier for a new monitoring gap.
    fn new_gap_id(&self) -> Uuid7;
}

/// Generates identifiers from the system time and random data.
pub struct UuidV7Generator;

impl IdGenerator for UuidV7Generator {
    fn new_execution_id(&self) -> Uuid7 {
        Uuid7(Uuid::now_v7())
    }

    fn new_gap_id(&self) -> Uuid7 {
        Uuid7(Uuid::now_v7())
    }
}

/// Deterministic provider for tests: counts from 1.
///
/// Both kinds of identifier come from the same sequence. Each one is
/// `00000000-0000-7000-8000-` followed by the count.
#[derive(Default)]
pub struct SequentialIdGenerator {
    issued: AtomicU64,
}

impl SequentialIdGenerator {
    /// All bits zero except those that mark the version (7) and the variant.
    const BASE: u128 = 0x00000000_0000_7000_8000_000000000000;

    fn next(&self) -> Uuid7 {
        // Only the count itself is shared, so no ordering is needed.
        let count = self.issued.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
        Uuid7(Uuid::from_u128(Self::BASE | u128::from(count)))
    }
}

impl IdGenerator for SequentialIdGenerator {
    fn new_execution_id(&self) -> Uuid7 {
        self.next()
    }

    fn new_gap_id(&self) -> Uuid7 {
        self.next()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ct_fnd_14_system_ids_are_distinct_uuid_v7() {
        let generator = UuidV7Generator;

        let execution = generator.new_execution_id().as_uuid();
        let gap = generator.new_gap_id().as_uuid();

        assert_eq!(execution.get_version_num(), 7);
        assert_eq!(gap.get_version_num(), 7);
        assert_ne!(execution, gap);
    }
}
