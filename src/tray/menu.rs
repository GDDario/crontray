//! The entries of the tray menu.

use crate::{
    app::events::{AppCommand, Page},
    monitor::state::MonitorSnapshot,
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
    Separator,
}

/// The menu for what is monitored now. Pages that are not in `delivered` are
/// left out rather than shown inactive.
pub fn build(monitor: &MonitorSnapshot, delivered: &[Page]) -> MenuModel {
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
    entries.extend([Page::Settings, Page::About].iter().filter_map(page));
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
        monitor::status::tests::view, scheduler::models::TaskStatus, tray::icon::tests::degraded,
    };

    fn labels(menu: &MenuModel) -> Vec<&str> {
        menu.0
            .iter()
            .map(|entry| match entry {
                MenuEntry::Text(text) => text.as_str(),
                MenuEntry::Action { label, .. } => label,
                MenuEntry::Separator => "-",
            })
            .collect()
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

        let menu = build(&monitor, &every);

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

        let menu = build(&monitor, &[Page::AllTasks, Page::About]);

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

        let menu = build(&monitor, &[]);

        assert!(menu.0.contains(&MenuEntry::Text("Refreshing…".into())));
        assert!(!labels(&menu).contains(&"Refresh"));
    }
}
