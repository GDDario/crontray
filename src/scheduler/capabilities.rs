//! What an integration can observe, how well it is doing, and what it found.

use std::{collections::BTreeMap, time::Duration};

use super::models::{ScheduledTask, Unavailable};

/// Something an integration may be able to observe.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Capability {
    ListOwnTasks,
    ListSystemTasks,
    ListOtherUsersTasks,
    NextRun,
    Triggered,
    Running,
    Completed,
    ExitStatus,
    ConfirmedSuccess,
    Missed,
    PastHistory,
    DefinitionChanges,
}

impl Capability {
    pub const ALL: [Self; 12] = [
        Self::ListOwnTasks,
        Self::ListSystemTasks,
        Self::ListOtherUsersTasks,
        Self::NextRun,
        Self::Triggered,
        Self::Running,
        Self::Completed,
        Self::ExitStatus,
        Self::ConfirmedSuccess,
        Self::Missed,
        Self::PastHistory,
        Self::DefinitionChanges,
    ];
}

/// How a capability is provided.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Support {
    /// The system reports it when it happens.
    Event,
    /// Crontray looks every so often, and can miss what happens in between.
    Poll {
        interval: Duration,
    },
    /// Computed from other information.
    Derived,
    Unavailable(Unavailable),
}

/// The support for every capability.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProviderCapabilities(BTreeMap<Capability, Support>);

impl ProviderCapabilities {
    /// A capability that is not declared is not supported.
    pub fn declare(declared: impl IntoIterator<Item = (Capability, Support)>) -> Self {
        let mut all: BTreeMap<_, _> = Capability::ALL
            .map(|capability| (capability, Support::Unavailable(Unavailable::NotSupported)))
            .into();
        all.extend(declared);

        Self(all)
    }

    pub fn support(&self, capability: Capability) -> &Support {
        &self.0[&capability]
    }

    pub fn iter(&self) -> impl Iterator<Item = (Capability, &Support)> {
        self.0
            .iter()
            .map(|(capability, support)| (*capability, support))
    }

    /// The health of an integration that can be reached: degraded when a
    /// permission keeps something from it.
    pub fn health(&self) -> ProviderHealth {
        let missing: Vec<_> = self
            .iter()
            .filter(|(_, support)| {
                matches!(
                    support,
                    Support::Unavailable(Unavailable::PermissionRequired { .. })
                )
            })
            .map(|(capability, _)| capability)
            .collect();

        if missing.is_empty() {
            ProviderHealth::Active
        } else {
            ProviderHealth::Degraded { missing }
        }
    }
}

/// How an integration is doing.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProviderHealth {
    Active,
    /// It works, without these.
    Degraded {
        missing: Vec<Capability>,
    },
    Unavailable(Unavailable),
    /// There is no such scheduler here, which is no failure.
    NotInstalled,
}

impl ProviderHealth {
    pub fn is_failure(&self) -> bool {
        matches!(self, Self::Unavailable(_))
    }

    /// Whether it delivers anything at all.
    pub fn is_working(&self) -> bool {
        matches!(self, Self::Active | Self::Degraded { .. })
    }
}

/// A place that could not be read.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Restriction {
    /// The file or folder, or a description when the system does not name it.
    pub place: String,
    pub reason: Unavailable,
}

/// The tasks that were found, and where there may be more.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Discovery {
    pub tasks: Vec<ScheduledTask>,
    pub unreadable: Vec<Restriction>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scheduler::models::{AccessHint, tests::task};

    fn needs_permission(hint: Option<AccessHint>) -> Support {
        Support::Unavailable(Unavailable::PermissionRequired { hint })
    }

    #[test]
    fn ct_sch_12_capabilities_complete() {
        let hint = AccessHint {
            text: "join the systemd-journal group",
            remedy: None,
        };
        let capabilities = ProviderCapabilities::declare([
            (Capability::Triggered, Support::Event),
            (Capability::ExitStatus, needs_permission(Some(hint))),
            (Capability::NextRun, Support::Derived),
        ]);

        let declared: Vec<_> = capabilities.iter().map(|(c, _)| c).collect();
        assert_eq!(declared, Capability::ALL);
        assert_eq!(
            capabilities.support(Capability::ExitStatus),
            &needs_permission(Some(hint))
        );
        assert_eq!(
            capabilities.support(Capability::Missed),
            &Support::Unavailable(Unavailable::NotSupported)
        );
    }

    #[test]
    fn ct_sch_16_health_levels() {
        let all = Capability::ALL.map(|capability| (capability, Support::Event));
        let complete = ProviderCapabilities::declare(all.clone());
        let mut restricted = all;
        restricted[7].1 = needs_permission(None);
        let restricted = ProviderCapabilities::declare(restricted);

        for (health, expected, failure) in [
            (
                ProviderHealth::NotInstalled,
                ProviderHealth::NotInstalled,
                false,
            ),
            (complete.health(), ProviderHealth::Active, false),
            (
                restricted.health(),
                ProviderHealth::Degraded {
                    missing: vec![Capability::ExitStatus],
                },
                false,
            ),
            (
                ProviderHealth::Unavailable(Unavailable::NotProvided),
                ProviderHealth::Unavailable(Unavailable::NotProvided),
                true,
            ),
        ] {
            assert_eq!(health, expected);
            assert_eq!(health.is_failure(), failure, "{health:?}");
        }
    }

    #[test]
    fn ct_sch_17_partial_discovery_reported() {
        let discovery = Discovery {
            tasks: ["a", "b", "c"].map(task).into(),
            unreadable: vec![Restriction {
                place: "/var/spool/cron/crontabs".into(),
                reason: Unavailable::PermissionRequired { hint: None },
            }],
        };

        assert_eq!(discovery.tasks.len(), 3);
        assert_eq!(discovery.unreadable[0].place, "/var/spool/cron/crontabs");
        assert_eq!(
            discovery.unreadable[0].reason,
            Unavailable::PermissionRequired { hint: None }
        );
    }
}
