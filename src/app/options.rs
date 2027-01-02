//! What the user turns on and off from the tray menu.

use std::sync::Arc;

use tokio::{
    sync::mpsc,
    task::{JoinSet, spawn_blocking},
};

use super::{
    autostart::{Autostart, AutostartError},
    events::AppCommand,
    lifecycle::StateWriter,
    notify::Notice,
};
use crate::{
    admin::{SwitchError, TaskHistorySwitch},
    notifications::{Notification, Target},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OptionRequest {
    TurnOnTaskHistory,
    SetStartAtLogin(bool),
}

/// The options of this system, each if there is one.
#[derive(Clone, Default)]
pub struct Options {
    pub history: Option<Arc<dyn TaskHistorySwitch>>,
    pub autostart: Option<Arc<dyn Autostart>>,
}

/// Where the results go.
pub(super) struct Outcomes {
    pub state: StateWriter,
    pub commands: mpsc::Sender<AppCommand>,
    pub notices: mpsc::Sender<Notice>,
}

/// Turns task history on when Crontray has the rights for it anyway, and
/// `is_off` says that it is not on. Blocks for a limited time, as Windows does
/// not ask the user then.
pub(super) fn turn_on_if_elevated(switch: &dyn TaskHistorySwitch, is_off: impl FnOnce() -> bool) {
    if !switch.is_elevated() || !is_off() {
        return;
    }
    match switch.turn_on() {
        Ok(()) => tracing::info!("task history was turned on"),
        Err(error) => {
            tracing::warn!(error.kind = error.kind(), "task history is still off");
        }
    }
}

/// Carries out `requests` until there can be no more.
pub(super) async fn serve(
    options: Options,
    mut requests: mpsc::Receiver<OptionRequest>,
    outcomes: Outcomes,
) {
    if let Some(autostart) = options.autostart.clone() {
        show_autostart(autostart, &outcomes.state).await;
    }

    // Windows may ask the user for a long time, once.
    let mut switching = JoinSet::new();
    loop {
        tokio::select! {
            request = requests.recv() => match request {
                None => return,
                Some(OptionRequest::TurnOnTaskHistory) => {
                    if let Some(switch) = options.history.clone()
                        && switching.is_empty()
                    {
                        switching.spawn_blocking(move || switch.turn_on());
                    }
                }
                Some(OptionRequest::SetStartAtLogin(on)) => {
                    if let Some(autostart) = options.autostart.clone() {
                        set_autostart(autostart, on, &outcomes).await;
                    }
                }
            },
            Some(switched) = switching.join_next(), if !switching.is_empty() => {
                match switched.unwrap_or(Err(SwitchError::Failed(0))) {
                    Ok(()) => {
                        tracing::info!("task history was turned on");
                        // So that it is used at once.
                        let _ = outcomes.commands.send(AppCommand::Refresh).await;
                    }
                    Err(SwitchError::Declined) => {}
                    Err(error) => {
                        tracing::warn!(
                            error.kind = error.kind(),
                            "task history was not turned on"
                        );
                        tell(&outcomes, "Task history could not be turned on", match error {
                            SwitchError::Timeout => "Windows did not answer in time.",
                            _ => "Windows reported an error.",
                        })
                        .await;
                    }
                }
            }
        }
    }
}

async fn set_autostart(autostart: Arc<dyn Autostart>, on: bool, outcomes: &Outcomes) {
    let setting = autostart.clone();
    let set = spawn_blocking(move || setting.set(on)).await;
    if !matches!(set, Ok(Ok(()))) {
        tracing::warn!("start at login was not changed");
        let body = match set {
            Ok(Err(AutostartError::Foreign)) => {
                "Another program is registered with the name of Crontray."
            }
            _ => "Windows reported an error.",
        };
        tell(outcomes, "Start at login could not be changed", body).await;
    }
    show_autostart(autostart, &outcomes.state).await;
}

/// Offers it as it is, or not at all when that cannot be known.
async fn show_autostart(autostart: Arc<dyn Autostart>, state: &StateWriter) {
    let is_on = spawn_blocking(move || autostart.is_on()).await;
    state.set_start_at_login(is_on.ok().and_then(Result::ok));
}

async fn tell(outcomes: &Outcomes, title: &str, body: &str) {
    let notification = Notification {
        title: title.into(),
        body: body.into(),
        target: Target::Tasks,
    };
    // Nobody is left to tell when it is closed.
    let _ = outcomes.notices.send(Notice::Answer(notification)).await;
}

#[cfg(test)]
mod tests {
    use std::{
        sync::{
            Mutex,
            atomic::{AtomicU32, Ordering},
        },
        time::Duration,
    };

    use tokio::{sync::watch, time::sleep};

    use super::*;
    use crate::app::state::AppState;

    struct FakeSwitch {
        elevated: bool,
        result: Result<(), SwitchError>,
        asked: AtomicU32,
    }

    impl FakeSwitch {
        fn new(elevated: bool, result: Result<(), SwitchError>) -> Self {
            Self {
                elevated,
                result,
                asked: AtomicU32::new(0),
            }
        }
    }

    impl TaskHistorySwitch for FakeSwitch {
        fn is_elevated(&self) -> bool {
            self.elevated
        }

        fn turn_on(&self) -> Result<(), SwitchError> {
            self.asked.fetch_add(1, Ordering::SeqCst);
            self.result
        }
    }

    /// `None` when the entry is another program's.
    struct FakeAutostart(Mutex<Option<bool>>);

    impl Autostart for FakeAutostart {
        fn is_on(&self) -> Result<bool, AutostartError> {
            self.0.lock().unwrap().ok_or(AutostartError::Foreign)
        }

        fn set(&self, on: bool) -> Result<(), AutostartError> {
            let mut state = self.0.lock().unwrap();
            *state.as_mut().ok_or(AutostartError::Foreign)? = on;
            Ok(())
        }
    }

    struct Fixture {
        requests: mpsc::Sender<OptionRequest>,
        commands: mpsc::Receiver<AppCommand>,
        notices: mpsc::Receiver<Notice>,
        state: watch::Receiver<AppState>,
    }

    impl Fixture {
        fn new(options: Options) -> Self {
            let (requests, received) = mpsc::channel(1);
            let (command_sender, commands) = mpsc::channel(1);
            let (notice_sender, notices) = mpsc::channel(1);
            let (sender, state) = watch::channel(AppState::default());
            let outcomes = Outcomes {
                state: StateWriter::new(sender),
                commands: command_sender,
                notices: notice_sender,
            };
            tokio::spawn(serve(options, received, outcomes));
            Self {
                requests,
                commands,
                notices,
                state,
            }
        }

        async fn request(&self, request: OptionRequest) {
            self.requests.send(request).await.unwrap();
            sleep(Duration::from_millis(1)).await;
        }
    }

    fn switch(result: Result<(), SwitchError>) -> Options {
        Options {
            history: Some(Arc::new(FakeSwitch::new(false, result))),
            autostart: None,
        }
    }

    #[tokio::test(start_paused = true)]
    async fn what_was_turned_on_is_looked_at_at_once() {
        let mut fixture = Fixture::new(switch(Ok(())));

        fixture.request(OptionRequest::TurnOnTaskHistory).await;

        assert_eq!(fixture.commands.try_recv(), Ok(AppCommand::Refresh));
        assert!(fixture.notices.try_recv().is_err());
    }

    #[tokio::test(start_paused = true)]
    async fn ct_win_21_history_not_turned_on() {
        for (error, told) in [
            (SwitchError::Declined, false),
            (SwitchError::Failed(5), true),
            (SwitchError::Timeout, true),
        ] {
            let mut fixture = Fixture::new(switch(Err(error)));

            fixture.request(OptionRequest::TurnOnTaskHistory).await;

            let notice = fixture.notices.try_recv().ok();
            assert_eq!(notice.is_some(), told, "{error:?}");
            if let Some(Notice::Answer(notification)) = notice {
                assert_eq!(notification.title, "Task history could not be turned on");
            }
            assert!(fixture.commands.try_recv().is_err(), "nothing changed");
            // It can be tried again.
            fixture.request(OptionRequest::TurnOnTaskHistory).await;
            assert_eq!(fixture.notices.try_recv().is_ok(), told);
        }
    }

    #[test]
    fn ct_win_22_started_as_administrator() {
        for (off, elevated, turned_on) in [(true, true, 1), (true, false, 0), (false, true, 0)] {
            let switch = FakeSwitch::new(elevated, Ok(()));

            turn_on_if_elevated(&switch, || off);

            assert_eq!(switch.asked.load(Ordering::SeqCst), turned_on);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn start_at_login_is_shown_as_it_is() {
        let autostart = Arc::new(FakeAutostart(Mutex::new(Some(false))));
        let mut fixture = Fixture::new(Options {
            history: None,
            autostart: Some(autostart.clone()),
        });
        sleep(Duration::from_millis(1)).await;
        assert_eq!(fixture.state.borrow().start_at_login, Some(false));

        fixture.request(OptionRequest::SetStartAtLogin(true)).await;
        assert_eq!(fixture.state.borrow().start_at_login, Some(true));
        assert!(fixture.notices.try_recv().is_err());

        // Another program takes the entry.
        *autostart.0.lock().unwrap() = None;
        fixture.request(OptionRequest::SetStartAtLogin(false)).await;
        assert_eq!(fixture.state.borrow().start_at_login, None);
        assert!(fixture.notices.try_recv().is_ok());
    }
}
