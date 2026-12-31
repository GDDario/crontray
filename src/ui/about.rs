//! The page about Crontray itself.

use super::labels;
use crate::monitor::state::MonitorSnapshot;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AboutViewModel {
    pub name: &'static str,
    pub version: &'static str,
    pub license: &'static str,
    /// The system and processor it was built for.
    pub target: String,
    /// The name of each scheduler integration and how it is doing.
    pub integrations: Vec<(&'static str, &'static str)>,
}

impl AboutViewModel {
    pub fn new(monitor: &MonitorSnapshot) -> Self {
        Self {
            name: "Crontray",
            version: env!("CARGO_PKG_VERSION"),
            license: env!("CARGO_PKG_LICENSE"),
            target: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
            integrations: monitor
                .providers
                .iter()
                .map(|(kind, provider)| {
                    let health = labels::health(provider.health.as_ref());
                    (labels::scheduler(*kind), health)
                })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        monitor::state::ProviderState,
        scheduler::{
            capabilities::{Capability, ProviderHealth},
            models::SchedulerKind,
        },
    };

    #[test]
    fn ct_try_17_about_health() {
        let degraded = ProviderHealth::Degraded {
            missing: vec![Capability::ExitStatus],
        };
        let providers = [
            (SchedulerKind::Cron, degraded),
            (SchedulerKind::SystemdTimer, ProviderHealth::Active),
            (SchedulerKind::Anacron, ProviderHealth::NotInstalled),
        ]
        .map(|(kind, health)| {
            let provider = ProviderState {
                health: Some(health),
                ..ProviderState::default()
            };
            (kind, provider)
        });

        let about = AboutViewModel::new(&MonitorSnapshot {
            providers: providers.into(),
            ..MonitorSnapshot::default()
        });

        assert_eq!(about.name, "Crontray");
        assert_eq!(about.version, env!("CARGO_PKG_VERSION"));
        assert_eq!(about.license, "MIT");
        assert!(about.target.contains(std::env::consts::OS));
        assert_eq!(
            about.integrations,
            [
                ("cron", "Limited"),
                ("anacron", "Not installed"),
                ("systemd timers", "Active")
            ]
        );
    }
}
