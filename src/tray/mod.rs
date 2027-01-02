//! The tray icon: what it shows is decided here, how it is shown by the binding
//! of each operating system.

use std::sync::Arc;

use crate::{
    app::{events::DELIVERED_PAGES, lifecycle::StateReceiver, state::AppState},
    monitor::status::StatusLevel,
};

pub mod icon;
pub mod menu;
#[cfg(target_os = "windows")]
pub mod windows;

use menu::MenuModel;

/// Everything about the tray icon that can be seen.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TrayView {
    pub level: StatusLevel,
    /// Plain text.
    pub tooltip: String,
    pub menu: MenuModel,
}

impl TrayView {
    pub fn of(state: &AppState) -> Self {
        let monitor = &state.monitor;
        Self {
            level: monitor.overall.level,
            tooltip: icon::tooltip(monitor),
            menu: menu::build(state, DELIVERED_PAGES),
        }
    }
}

/// The place that shows the icon.
pub trait TrayHost: Send + Sync {
    /// Shows `view` in place of what was shown. Must not block.
    fn show(&self, view: TrayView);

    /// Takes the icon away. May block for a short time.
    fn close(&self);
}

/// Shows every change of the state until the application ends, and nothing
/// when what can be seen stays the same.
pub async fn follow(mut state: StateReceiver, host: Arc<dyn TrayHost>) {
    let mut shown = None;
    loop {
        let view = TrayView::of(&state.snapshot());
        if shown.as_ref() != Some(&view) {
            host.show(view.clone());
            shown = Some(view);
        }
        if state.changed().await.is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        sync::{Mutex, mpsc},
        time::Duration,
    };

    use tokio::sync::watch;

    use super::*;
    use crate::{
        app::state::{AppWarning, AppWarningKind, WarningSubject},
        monitor::{
            state::MonitorSnapshot,
            status::{
                MonitorFlags, OverallStatus,
                tests::{provider, view},
            },
        },
        scheduler::{capabilities::ProviderHealth, models::TaskStatus},
    };

    struct FakeHost(Mutex<mpsc::Sender<TrayView>>);

    impl TrayHost for FakeHost {
        fn show(&self, view: TrayView) {
            self.0.lock().unwrap().send(view).unwrap();
        }

        fn close(&self) {}
    }

    fn snapshot(status: TaskStatus) -> MonitorSnapshot {
        let tasks = [view("backup", status)];
        let providers = provider(ProviderHealth::Active);

        MonitorSnapshot {
            overall: OverallStatus::derive(&tasks, &providers, MonitorFlags::default()),
            tasks: Arc::new(tasks),
            providers,
            refreshing: false,
        }
    }

    /// Shows a tray for `state` and returns what it is sent.
    async fn tray(state: &watch::Sender<AppState>) -> mpsc::Receiver<TrayView> {
        let (sender, shown) = mpsc::channel();
        let host = Arc::new(FakeHost(Mutex::new(sender)));
        tokio::spawn(follow(StateReceiver::new(state.subscribe()), host));
        settle().await;
        shown
    }

    /// Lets the other task run until it waits.
    async fn settle() {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }

    #[tokio::test(start_paused = true)]
    async fn ct_try_06_icon_updates_within_second() {
        let state = watch::Sender::new(AppState {
            monitor: snapshot(TaskStatus::LastSucceeded),
            ..AppState::default()
        });
        let shown = tray(&state).await;
        assert_eq!(shown.try_recv().unwrap().level, StatusLevel::Green);

        state.send_modify(|state| state.monitor = snapshot(TaskStatus::LastFailed));
        settle().await;

        assert_eq!(shown.try_recv().unwrap().level, StatusLevel::Red);
    }

    #[tokio::test(start_paused = true)]
    async fn ct_try_07_no_redundant_updates() {
        let state = watch::Sender::new(AppState {
            monitor: snapshot(TaskStatus::LastSucceeded),
            ..AppState::default()
        });
        let shown = tray(&state).await;
        shown.try_recv().unwrap();

        state.send_modify(|state| {
            state.warnings.push(AppWarning {
                kind: AppWarningKind::SettingsInvalid,
                subject: WarningSubject::LogDirectory,
            });
            // Neither state is visible in the tray.
            state.monitor = snapshot(TaskStatus::Idle);
        });
        settle().await;

        assert!(shown.try_recv().is_err());
    }
}
