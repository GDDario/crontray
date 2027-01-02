//! The entries of the tray menu.

use crate::{
    app::{
        events::{AppCommand, Page},
        state::AppState,
    },
    scheduler::models::Remedy,
    ui::labels,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MenuModel(pub Vec<MenuEntry>);

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MenuEntry {
    /// Text that cannot be chosen.
    Text(String),
    Action {
        label: &'static str,
        command: AppCommand,
    },
    /// Something that is on or off. Choosing it gives `command`.
    Check {
        label: &'static str,
        checked: bool,
        command: AppCommand,
    },
    Separator,
}

/// The menu for what is monitored now. Pages that are not in `delivered` are
/// left out rather than shown inactive.
pub fn build(state: &AppState, delivered: &[Page]) -> MenuModel {
    let monitor = &state.monitor;
    let page = |page: &Page| {
        delivered.contains(page).then_some(MenuEntry::Action {
            label: labels::page(*page),
            command: AppCommand::OpenPage(*page),
        })
    };
    let refresh = if monitor.refreshing {
        MenuEntry::Text("Refreshing…".into())
    } else {
        MenuEntry::Action {
            label: "Refresh",
            command: AppCommand::Refresh,
        }
    };

    let mut entries = vec![MenuEntry::Text(labels::summary(&monitor.overall))];
    entries.extend(labels::limitations(&monitor.overall).map(MenuEntry::Text));
    let views = [
        Page::Dashboard,
        Page::AllTasks,
        Page::Running,
        Page::Failed,
        Page::History,
        Page::Logs,
    ];
    entries.extend(views.iter().filter_map(page));
    entries.extend([MenuEntry::Separator, refresh]);
    // Only while it would help, and nothing else draws attention to it.
    if monitor.offers(Remedy::TaskHistory) {
        entries.push(MenuEntry::Action {
            label: "Turn on task history…",
            command: AppCommand::TurnOnTaskHistory,
        });
    }
    entries.extend(page(&Page::Settings));
    entries.extend(state.start_at_login.map(|on| MenuEntry::Check {
        label: "Start at login",
        checked: on,
        command: AppCommand::SetStartAtLogin(!on),
    }));
    entries.extend(page(&Page::About));
    entries.push(MenuEntry::Separator);
    entries.push(MenuEntry::Action {
        label: "Exit",
        command: AppCommand::Exit,
    });

    MenuModel(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        monitor::{state::MonitorSnapshot, status::tests::view},
        scheduler::{
            capabilities::{Capability, ProviderCapabilities, Support},
            models::{AccessHint, SchedulerKind, TaskStatus, Unavailable},
        },
        tray::icon::tests::degraded,
    };

    fn labels(menu: &MenuModel) -> Vec<&str> {
        menu.0
            .iter()
            .map(|entry| match entry {
                MenuEntry::Text(text) => text.as_str(),
                MenuEntry::Action { label, .. } | MenuEntry::Check { label, .. } => label,
                MenuEntry::Separator => "-",
            })
            .collect()
    }

    fn state(monitor: MonitorSnapshot) -> AppState {
        AppState {
            monitor,
            ..AppState::default()
        }
    }

    #[test]
    fn ct_win_19_history_offered_while_off() {
        let hint = AccessHint {
            text: "",
            remedy: Some(Remedy::TaskHistory),
        };
        let off = Support::Unavailable(Unavailable::PermissionRequired { hint: Some(hint) });
        for (support, offered) in [(off, true), (Support::Event, false)] {
            let mut monitor = degraded(Vec::new());
            let provider = monitor.providers.entry(SchedulerKind::Mock).or_default();
            let declared = [(Capability::PastHistory, support)];
            provider.capabilities = Some(ProviderCapabilities::declare(declared));

            let menu = build(&state(monitor), &[]);

            let turn_on = |entry: &&MenuEntry| {
                let command = AppCommand::TurnOnTaskHistory;
                matches!(entry, MenuEntry::Action { command: one, .. } if *one == command)
            };
            assert_eq!(menu.0.iter().filter(turn_on).count(), usize::from(offered));
        }
    }

    #[test]
    fn start_at_login_can_be_switched_where_there_is_a_choice() {
        for on in [false, true] {
            let menu = build(
                &AppState {
                    start_at_login: Some(on),
                    ..AppState::default()
                },
                &[],
            );

            assert!(menu.0.contains(&MenuEntry::Check {
                label: "Start at login",
                checked: on,
                command: AppCommand::SetStartAtLogin(!on),
            }));
        }
        let menu = build(&AppState::default(), &[]);
        assert!(!labels(&menu).contains(&"Start at login"));
    }

    #[test]
    fn every_page_has_its_place() {
        let every = [
            Page::Dashboard,
            Page::AllTasks,
            Page::Running,
            Page::Failed,
            Page::History,
            Page::Logs,
            Page::Settings,
            Page::About,
        ];
        let monitor = degraded(vec![view("backup", TaskStatus::LastFailed)]);

        let menu = build(&state(monitor), &every);

        assert_eq!(
            labels(&menu),
            [
                "1 failed",
                "Limited: Mock scheduler",
                "Dashboard",
                "All scheduled tasks",
                "Currently running tasks",
                "Failed tasks",
                "Execution history",
                "Logs",
                "-",
                "Refresh",
                "Settings",
                "About",
                "-",
                "Exit"
            ]
        );
        assert!(matches!(menu.0[0], MenuEntry::Text(_)));
    }

    #[test]
    fn ct_try_09_undelivered_pages_omitted() {
        let monitor = MonitorSnapshot::default();

        let menu = build(&state(monitor), &[Page::AllTasks, Page::About]);

        assert_eq!(
            labels(&menu),
            [
                "Starting…",
                "All scheduled tasks",
                "-",
                "Refresh",
                "About",
                "-",
                "Exit"
            ]
        );
    }

    #[test]
    fn refresh_cannot_be_chosen_while_it_runs() {
        let monitor = MonitorSnapshot {
            refreshing: true,
            ..MonitorSnapshot::default()
        };

        let menu = build(&state(monitor), &[]);

        assert!(menu.0.contains(&MenuEntry::Text("Refreshing…".into())));
        assert!(!labels(&menu).contains(&"Refresh"));
    }
}
