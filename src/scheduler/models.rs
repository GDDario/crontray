//! The normalized model of tasks and executions.
//!
//! It owns the truthfulness rules (constitution §4): what is unknown is said to
//! be unknown and why, and success exists only with evidence of success.

use std::fmt;

use serde::{Serialize, Serializer};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::core::ids::Uuid7;

mod execution;
mod task;

pub use execution::*;
pub use task::*;

/// A value that a scheduler may not provide.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub enum Availability<T> {
    Known(T),
    /// Only for values of an execution that may still arrive, such as the end
    /// of a run in progress.
    NotYetKnown,
    Unavailable(Unavailable),
}

/// Why a value is missing.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub enum Unavailable {
    /// The scheduler could report it but did not.
    NotProvided,
    /// The scheduler has no such information.
    NotSupported,
    /// The current user may not read it.
    PermissionRequired { hint: Option<AccessHint> },
    /// Known, but kept from view for privacy.
    Hidden,
}

/// What would grant access.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct AccessHint {
    /// In words for the user.
    pub text: &'static str,
    /// What Crontray itself can do about it when the user asks for it.
    pub remedy: Option<Remedy>,
}

/// Something that Crontray can turn on for the user.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum Remedy {
    /// The history that Windows keeps of the runs of tasks (ADR 0008).
    TaskHistory,
}

impl<T> Availability<T> {
    /// A value that the scheduler did not report.
    pub const fn not_provided() -> Self {
        Self::Unavailable(Unavailable::NotProvided)
    }

    /// The value, if there is one.
    pub fn known(&self) -> Option<&T> {
        match self {
            Self::Known(value) => Some(value),
            Self::NotYetKnown | Self::Unavailable(_) => None,
        }
    }
}

impl<T> From<Option<T>> for Availability<T> {
    /// `None` is a value that the scheduler did not provide.
    fn from(value: Option<T>) -> Self {
        value.map_or_else(Self::not_provided, Self::Known)
    }
}

impl Unavailable {
    /// The reason to give when both apply. Not supported wins, because
    /// permission would not help.
    pub fn or(self, other: Self) -> Self {
        if other == Self::NotSupported {
            other
        } else {
            self
        }
    }
}

/// The schedulers Crontray can describe.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub enum SchedulerKind {
    Cron,
    Anacron,
    SystemdTimer,
    WindowsTaskScheduler,
    /// Exists only for tests.
    Mock,
}

impl SchedulerKind {
    /// The fixed name used in identifiers and in the diagnostic log.
    pub fn name(self) -> &'static str {
        match self {
            Self::Cron => "cron",
            Self::Anacron => "anacron",
            Self::SystemdTimer => "systemd",
            Self::WindowsTaskScheduler => "windows_task",
            Self::Mock => "mock",
        }
    }
}

/// `<kind>:<scope>:<native key>`: the same for a task on every discovery, and
/// different for every task of every scheduler.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct TaskId(String);

/// The parts do not make an identifier.
#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
#[error("the parts do not make a task identifier")]
pub struct InvalidTaskId;

impl TaskId {
    /// `native_key` is the scheduler's own identity of the task. It must not be
    /// a command: use [`TaskId::for_entry`] when there is nothing else.
    pub fn new(kind: SchedulerKind, scope: &str, native_key: &str) -> Result<Self, InvalidTaskId> {
        let unusable = |part: &str| part.is_empty() || part.contains(char::is_control);
        if unusable(scope) || unusable(native_key) || scope.contains(':') {
            return Err(InvalidTaskId);
        }

        Ok(Self(format!("{}:{scope}:{native_key}", kind.name())))
    }

    /// For a scheduler that does not name its tasks: `source` is the file, and
    /// `occurrence` tells apart identical entries in it.
    pub fn for_entry(
        kind: SchedulerKind,
        scope: &str,
        source: &str,
        fingerprint: &DefinitionFingerprint,
        occurrence: usize,
    ) -> Result<Self, InvalidTaskId> {
        let entry = &fingerprint.as_str()[..16];
        Self::new(kind, scope, &format!("{source}#{entry}.{occurrence}"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for TaskId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Identifies one execution.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ExecutionId(Uuid7);

impl From<Uuid7> for ExecutionId {
    fn from(id: Uuid7) -> Self {
        Self(id)
    }
}

/// SHA-256 of a normalized definition. Tells that a definition changed without
/// keeping what it says.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct DefinitionFingerprint(String);

impl DefinitionFingerprint {
    /// Each part is hashed with its length, so that moving text from one part
    /// to the next changes the result.
    pub fn of<'a>(parts: impl IntoIterator<Item = &'a str>) -> Self {
        let mut hash = Sha256::new();
        for part in parts {
            hash.update((part.len() as u64).to_le_bytes());
            hash.update(part);
        }
        let digest = hash.finalize();

        Self(digest.iter().map(|byte| format!("{byte:02x}")).collect())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Text that may hold a secret. Every form of output prints a placeholder; only
/// [`SensitiveText::reveal`] gives the text.
#[derive(Clone, Eq, PartialEq)]
pub struct SensitiveText(String);

impl SensitiveText {
    const PLACEHOLDER: &str = "<redacted>";

    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }

    /// The text itself, for a user who asked to see that of a single task.
    pub fn reveal(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SensitiveText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(Self::PLACEHOLDER)
    }
}

impl fmt::Display for SensitiveText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(Self::PLACEHOLDER)
    }
}

impl Serialize for SensitiveText {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(Self::PLACEHOLDER)
    }
}

/// The names of environment assignments, `NAME=value`. The values are dropped.
pub fn environment_names<'a>(assignments: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    assignments
        .into_iter()
        .filter_map(|assignment| assignment.split_once('='))
        .map(|(name, _)| name.trim().to_owned())
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::core::clock::UtcTimestamp;

    pub(crate) use super::execution::tests::ending;
    pub(crate) use super::task::tests::task;

    pub(crate) fn instant(text: &str) -> UtcTimestamp {
        UtcTimestamp::new(text.parse().unwrap())
    }

    #[test]
    fn ct_sch_03_unavailable_not_confusable() {
        for reason in [
            Unavailable::NotProvided,
            Unavailable::NotSupported,
            Unavailable::PermissionRequired { hint: None },
            Unavailable::Hidden,
        ] {
            let text = Availability::<String>::Unavailable(reason.clone());
            assert_eq!(text, Availability::Unavailable(reason.clone()));
            assert_ne!(text, Availability::Known(String::new()));
            assert_ne!(text, Availability::NotYetKnown);
            assert_eq!(text.known(), None);

            let time = Availability::Unavailable(reason.clone());
            assert_ne!(time, Availability::Known(instant("1970-01-01T00:00:00Z")));
            let flag = Availability::Unavailable(reason);
            assert_ne!(flag, Availability::Known(EnabledState::Disabled));
        }
    }

    #[test]
    fn ct_sch_04_not_supported_wins() {
        let restricted = Unavailable::PermissionRequired { hint: None };

        for reason in [
            restricted.clone().or(Unavailable::NotSupported),
            Unavailable::NotSupported.or(restricted),
        ] {
            assert_eq!(reason, Unavailable::NotSupported);
        }
    }

    #[test]
    fn ct_sch_10_stable_identity_without_command() {
        let discover = || {
            let fingerprint =
                DefinitionFingerprint::of(["15 3 * * *", "/usr/local/bin/sync --token=abc"]);
            let source = "/etc/cron.d/sync";
            TaskId::for_entry(SchedulerKind::Cron, "system", source, &fingerprint, 0).unwrap()
        };

        assert_eq!(discover(), discover());
        assert!(!discover().as_str().contains("sync --token=abc"));
    }

    #[test]
    fn ct_sch_11_identity_unique_across_kinds() {
        let timer = TaskId::new(SchedulerKind::SystemdTimer, "system", "backup").unwrap();
        let task = TaskId::new(SchedulerKind::WindowsTaskScheduler, "system", "backup").unwrap();

        assert_ne!(timer, task);
    }

    #[test]
    fn an_identifier_needs_every_part_and_no_control_characters() {
        for (scope, key) in [("", "a"), ("system", ""), ("a:b", "c"), ("system", "a\nb")] {
            assert_eq!(
                TaskId::new(SchedulerKind::Mock, scope, key),
                Err(InvalidTaskId)
            );
        }
    }

    #[test]
    fn a_fingerprint_depends_on_where_each_part_ends() {
        assert_ne!(
            DefinitionFingerprint::of(["ab", "c"]),
            DefinitionFingerprint::of(["a", "bc"])
        );
    }

    #[test]
    fn ct_sch_14_command_revealed_explicitly() {
        let command = SensitiveText::new("pg_dump --password=s3cret prod");

        assert_eq!(command.reveal(), "pg_dump --password=s3cret prod");
    }
}
