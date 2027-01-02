//! Composition root and startup of the application.

use std::{
    error::Error,
    fs::File,
    io::{self, IsTerminal, Write},
    process::ExitCode,
    sync::Arc,
    time::{Duration, Instant},
};

use jiff::tz::TimeZone;
use tokio::sync::mpsc::{self, error::TrySendError};
use tokio_util::sync::CancellationToken;

use crate::{
    core::{
        clock::SystemClock,
        ids::UuidV7Generator,
        logging::{self, FlushGuard, LogLevel},
    },
    monitor::engine::{self, EngineDeps},
    notifications::Notifier,
    scheduler::traits::SchedulerProvider,
    tray::{self, TrayHost},
    ui::WindowHost,
};

use self::{
    diagnostics::Stderr,
    instance::{InstanceError, InstanceLock, LockWatch},
    lifecycle::{
        AppHandle, FAILURE, FLUSH_BUDGET, Routes, StateWriter, Stopped, WaitingHistory, within,
    },
    notify::{Notice, NotifyDeps},
    options::{OptionRequest, Options, Outcomes},
    paths::{AppFile, AppPaths, EnvSource, PrivateDirs, ProcessEnv, StartupError},
    settings::{Settings, SettingsStore},
    state::{AppState, AppWarning},
};

mod alert;
pub mod autostart;
pub mod diagnostics;
pub mod events;
pub mod instance;
pub mod lifecycle;
mod notify;
mod options;
pub mod paths;
pub mod settings;
pub mod state;

/// The adapters of the operating system.
#[cfg(target_os = "windows")]
mod platform {
    use super::*;
    use crate::{
        admin::windows::WindowsTaskHistory,
        notifications::windows::ToastNotifier,
        scheduler::windows::{
            ChannelStatus, ComTaskScheduler, EventChannel, OperationalChannel,
            TaskSchedulerProvider,
        },
        tray::windows::NotificationArea,
        ui::gtk::GtkHost,
    };

    pub(super) fn providers() -> Vec<Arc<dyn SchedulerProvider>> {
        vec![Arc::new(TaskSchedulerProvider::new(
            Arc::new(ComTaskScheduler::default()),
            Arc::new(OperationalChannel),
            TimeZone::system,
        ))]
    }

    pub(super) fn is_task_history_off() -> bool {
        OperationalChannel.status() == ChannelStatus::Disabled
    }

    pub(super) fn options() -> Options {
        Options {
            history: Some(Arc::new(WindowsTaskHistory)),
            autostart: Some(Arc::new(autostart::windows::RunEntry::default())),
        }
    }

    pub(super) fn notifier(app: &AppHandle) -> Option<Arc<dyn Notifier>> {
        let commands = app.commands.clone();

        Some(Arc::new(ToastNotifier::new(move |target| {
            // The user can open the window in other ways if the queue is full.
            let _ = commands.try_send(target.into());
        })))
    }

    pub(super) fn surfaces(app: &AppHandle) -> Surfaces {
        let tray = NotificationArea::start(app.commands.clone())
            .inspect_err(|_| tracing::error!("the tray icon cannot be shown"))
            .ok();

        Surfaces {
            tray: tray.map(|tray| Arc::new(tray) as _),
            window: Some(Arc::new(GtkHost::new(
                app.state.clone(),
                app.commands.clone(),
            ))),
        }
    }
}

/// Nothing yet: Linux gets its adapters with Features 3 to 6.
#[cfg(not(target_os = "windows"))]
mod platform {
    use super::*;

    pub(super) fn providers() -> Vec<Arc<dyn SchedulerProvider>> {
        Vec::new()
    }

    pub(super) fn is_task_history_off() -> bool {
        false
    }

    pub(super) fn options() -> Options {
        Options::default()
    }

    pub(super) fn notifier(_app: &AppHandle) -> Option<Arc<dyn Notifier>> {
        None
    }

    pub(super) fn surfaces(_app: &AppHandle) -> Surfaces {
        Surfaces::default()
    }
}

/// Requests to the monitor that wait while it is busy.
const MONITOR_QUEUE: usize = 8;
/// Choices of the user that wait to be carried out.
const OPTION_QUEUE: usize = 8;
/// For what a second launch says, after it has asked the running instance to
/// come forward. It must end within 2 s even when nothing reads what it says.
const HAND_OVER_REPORT_BUDGET: Duration = Duration::from_millis(500);

/// Runs Crontray until it is asked to exit.
pub fn run() -> ExitCode {
    // There is no history log yet, so nothing can be left unsaved.
    ExitCode::from(launch_with(&ProcessEnv, None, connect))
}

/// Starts every part of the application.
fn connect(app: AppHandle, state: StateWriter, settings: &Settings) -> Routes {
    let notices = notify_user(platform::notifier(&app), settings, &app, state.clone());

    Routes {
        monitor: monitor(platform::providers(), &app, state.clone(), notices.clone()),
        window: show(platform::surfaces(&app), &app),
        options: Some(switch_options(platform::options(), &app, state, notices)),
    }
}

/// The parts that the user sees, each if there is one.
#[derive(Default)]
struct Surfaces {
    tray: Option<Arc<dyn TrayHost>>,
    window: Option<Arc<dyn WindowHost>>,
}

/// Monitors the schedulers of `providers`, if there are any, and returns where
/// to send requests to the monitor.
fn monitor(
    providers: Vec<Arc<dyn SchedulerProvider>>,
    app: &AppHandle,
    state: StateWriter,
    notices: mpsc::Sender<Notice>,
) -> Option<mpsc::Sender<engine::MonitorRequest>> {
    if providers.is_empty() {
        return None;
    }

    let (requests, received) = mpsc::channel(MONITOR_QUEUE);
    let deps = EngineDeps {
        providers,
        clock: Arc::new(SystemClock),
        ids: Arc::new(UuidV7Generator),
        publish: Box::new(move |monitor| state.set_monitor(monitor)),
        notify: Box::new(move |candidate| {
            if let Err(TrySendError::Full(_)) = notices.try_send(Notice::Problem(candidate)) {
                tracing::warn!("too many problems at once to tell of each");
            }
        }),
    };
    app.background.spawn(|mut stop| async move {
        let cancel = CancellationToken::new();
        let monitoring = async {
            let _ = tokio::task::spawn_blocking(prepare).await;
            engine::run(deps, received, cancel.clone()).await;
        };
        tokio::select! {
            () = monitoring => {}
            () = stop.stopped() => cancel.cancel(),
        }
    });

    Some(requests)
}

/// What is done before the schedulers are first looked at. May block for a
/// limited time.
fn prepare() {
    if let Some(switch) = platform::options().history {
        options::turn_on_if_elevated(&*switch, platform::is_task_history_off);
    }
}

/// Shows what is sent to the returned queue, if the system has notifications.
fn notify_user(
    notifier: Option<Arc<dyn Notifier>>,
    settings: &Settings,
    app: &AppHandle,
    state: StateWriter,
) -> mpsc::Sender<Notice> {
    let (notices, received) = mpsc::channel(notify::QUEUE);
    if let Some(notifier) = notifier {
        let deps = NotifyDeps {
            notifier,
            clock: Arc::new(SystemClock),
            zone: Box::new(TimeZone::system),
            preferences: settings.notifications.into(),
        };
        app.background.spawn(|mut stop| async move {
            tokio::select! {
                () = notify::serve(deps, received, state) => {}
                () = stop.stopped() => {}
            }
        });
    }

    notices
}

/// Returns where to send what the user turns on and off.
fn switch_options(
    options: Options,
    app: &AppHandle,
    state: StateWriter,
    notices: mpsc::Sender<Notice>,
) -> mpsc::Sender<OptionRequest> {
    let (requests, received) = mpsc::channel(OPTION_QUEUE);
    let outcomes = Outcomes {
        state,
        commands: app.commands.clone(),
        notices,
    };
    app.background.spawn(|mut stop| async move {
        tokio::select! {
            () = options::serve(options, received, outcomes) => {}
            () = stop.stopped() => {}
        }
    });

    requests
}

/// Keeps the tray up to date, and returns the window.
fn show(surfaces: Surfaces, app: &AppHandle) -> Option<Arc<dyn WindowHost>> {
    if let Some(host) = surfaces.tray {
        let state = app.state.clone();
        app.background.spawn(|mut stop| async move {
            tokio::select! {
                () = tray::follow(state, host.clone()) => {}
                () = stop.stopped() => {}
            }
            // It would otherwise stay until the mouse moves over it.
            let _ = tokio::task::spawn_blocking(move || host.close()).await;
        });
    }

    surfaces.window
}

/// [`run`] with its surroundings chosen by the caller. `started` is given the
/// running application.
///
/// Returns the exit status. The instance lock and the log subscriber stay until
/// the process ends, so a process calls this once.
pub fn launch(
    env: &dyn EnvSource,
    history: Option<Arc<dyn WaitingHistory>>,
    started: impl FnOnce(AppHandle),
) -> u8 {
    launch_with(env, history, |app, _, _| {
        started(app);
        Routes::default()
    })
}

fn launch_with(
    env: &dyn EnvSource,
    history: Option<Arc<dyn WaitingHistory>>,
    started: impl FnOnce(AppHandle, StateWriter, &Settings) -> Routes,
) -> u8 {
    // Held here so that a startup failure is logged before the flush.
    let mut log_guard = None;
    match start(env, history, started, &mut log_guard) {
        Ok(stopped) => {
            within(stopped.flush_by, move || drop(log_guard));
            stopped.status
        }
        Err(error) => {
            report_failure(&error, log_guard);
            FAILURE
        }
    }
}

fn start(
    env: &dyn EnvSource,
    history: Option<Arc<dyn WaitingHistory>>,
    started: impl FnOnce(AppHandle, StateWriter, &Settings) -> Routes,
    log_guard: &mut Option<FlushGuard>,
) -> Result<Stopped, StartupError> {
    let paths = AppPaths::resolve(env)?;
    let (dirs, mut warnings) = paths.ensure_private()?;
    let dirs = Arc::new(dirs);

    // Before the lock is taken, so that no change to its file is missed.
    let watch = LockWatch::new(&dirs, env.has_file_notifications());
    // Before the settings and the log, which a second launch must not touch.
    let lock = match InstanceLock::acquire(&dirs) {
        Ok(lock) => lock,
        Err(InstanceError::AlreadyRunning(warning)) => {
            warnings.extend(warning);
            return Ok(hand_over(&dirs, warnings));
        }
        Err(InstanceError::Unusable(source) | InstanceError::CannotCheck(source)) => {
            let path = dirs.path_of(AppFile::InstanceLock);
            return Err(StartupError::InstanceCheck { path, source });
        }
    };
    warnings.extend(lock.warning());
    let lock_events = instance::guard(lock, watch, dirs.clone()).map_err(|error| {
        let path = dirs.path_of(AppFile::InstanceLock);
        let source = io::Error::other(format!("it cannot be watched: {error}"));
        StartupError::InstanceCheck { path, source }
    })?;

    let (settings, settings_warnings) = SettingsStore::new(dirs.clone()).load();
    warnings.extend(settings_warnings);

    let stderr = if io::stderr().is_terminal() {
        Stderr::Terminal
    } else {
        Stderr::Redirected
    };
    let diagnostics = diagnostics::prepare(dirs.clone(), settings.log_level, env, stderr);
    *log_guard = Some(diagnostics.guard);
    // Fails only if a caller of the library installed one, which then stays.
    let _ = tracing::subscriber::set_global_default(diagnostics.subscriber);
    tracing::debug!("debug logging is enabled");
    warnings.extend(diagnostics.warnings);
    warnings.iter().for_each(log_warning);

    let state = AppState {
        warnings,
        ..AppState::default()
    };
    lifecycle::run(state, history, lock_events, |app, state| {
        let commands = app.commands.clone();
        app.background
            .spawn(|stop| instance::serve_activation(dirs, commands, stop));
        started(app, state, &settings)
    })
}

/// What a second launch does instead of starting. `warnings` are those found on
/// the way here, which only standard error can carry.
fn hand_over(dirs: &PrivateDirs, warnings: Vec<AppWarning>) -> Stopped {
    // First, so that nothing about the output of this process can delay it.
    instance::request_activation(dirs);

    let report_by = Instant::now() + HAND_OVER_REPORT_BUDGET;
    let guard = on_stderr(|| warnings.iter().for_each(log_warning));
    within(report_by, || {
        // Not `println!`, which panics when standard output is closed.
        let _ = writeln!(io::stdout(), "Crontray is already running.");
    });
    within(report_by, move || drop(guard));

    Stopped {
        status: 0,
        flush_by: Instant::now(),
    }
}

fn log_warning(warning: &AppWarning) {
    tracing::warn!(
        error.kind = warning.kind.name(),
        source = warning.subject.name(),
        "startup warning"
    );
}

/// Logs `event` to standard error alone, for when the diagnostic log is not
/// open or must not be touched. Does not block; dropping the guard writes what
/// is left, and may block.
fn on_stderr(event: impl FnOnce()) -> FlushGuard {
    let (subscriber, guard) = logging::subscriber(LogLevel::Warn, None::<File>, Some(io::stderr()));
    tracing::subscriber::with_default(subscriber, event);

    guard
}

/// Logs a failure that stops startup and tells the user about it, giving up on
/// whatever does not take it.
fn report_failure(error: &StartupError, log_guard: Option<FlushGuard>) {
    let flush_by = Instant::now() + FLUSH_BUDGET;
    let log = || tracing::error!(error.kind = error.kind(), "startup failed");
    let guard = if tracing::dispatcher::has_been_set() {
        log();
        log_guard
    } else {
        Some(on_stderr(log))
    };
    within(flush_by, move || drop(guard));

    // With a time of its own: a stuck standard error has used up the other.
    let sentence = failure_sentence(error);
    let shown = sentence.clone();
    within(Instant::now() + FLUSH_BUDGET, move || {
        let _ = writeln!(io::stderr(), "{sentence}");
    });
    alert::show_without_stderr(&shown);
}

/// What the user is told. The cause is the text of a system error, which names
/// no path; it is left out of the diagnostic log.
fn failure_sentence(error: &StartupError) -> String {
    match error.source() {
        Some(cause) => format!("Crontray cannot start: {error}: {cause}."),
        None => format!("Crontray cannot start: {error}."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_is_explained_with_the_system_error_behind_it() {
        let cause = || io::Error::from_raw_os_error(24);

        for error in [
            StartupError::RuntimeInit(cause()),
            StartupError::InstanceCheck {
                path: "/home/ana/.crontray".into(),
                source: cause(),
            },
        ] {
            let sentence = failure_sentence(&error);

            let expected = format!("{error}: {}.", cause());
            assert!(sentence.ends_with(&expected), "{sentence}");
        }
    }
}
