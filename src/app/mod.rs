//! Composition root and startup of the application.

use std::{
    error::Error,
    fs::File,
    io::{self, IsTerminal, Write},
    process::ExitCode,
    sync::Arc,
    time::{Duration, Instant},
};

use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::{
    core::{
        clock::SystemClock,
        ids::UuidV7Generator,
        logging::{self, FlushGuard, LogLevel},
    },
    monitor::engine::{self, EngineDeps},
    scheduler::traits::SchedulerProvider,
    tray::{self, TrayHost},
    ui::WindowHost,
};

use self::{
    diagnostics::Stderr,
    instance::{InstanceError, InstanceLock, LockWatch},
    lifecycle::{
        AppHandle, FAILURE, FLUSH_BUDGET, Publish, Routes, Stopped, WaitingHistory, within,
    },
    paths::{AppFile, AppPaths, EnvSource, PrivateDirs, ProcessEnv, StartupError},
    settings::SettingsStore,
    state::{AppState, AppWarning},
};

mod alert;
pub mod diagnostics;
pub mod events;
pub mod instance;
pub mod lifecycle;
pub mod paths;
pub mod settings;
pub mod state;

/// The adapters of the operating system.
#[cfg(target_os = "windows")]
mod platform {
    use jiff::tz::TimeZone;

    use super::*;
    use crate::{
        scheduler::windows::{ComTaskScheduler, OperationalChannel, TaskSchedulerProvider},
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

    pub(super) fn surfaces(_app: &AppHandle) -> Surfaces {
        Surfaces::default()
    }
}

/// Requests to the monitor that wait while it is busy.
const MONITOR_QUEUE: usize = 8;
/// For what a second launch says, after it has asked the running instance to
/// come forward. It must end within 2 s even when nothing reads what it says.
const HAND_OVER_REPORT_BUDGET: Duration = Duration::from_millis(500);

/// Runs Crontray until it is asked to exit.
pub fn run() -> ExitCode {
    // There is no history log yet, so nothing can be left unsaved.
    ExitCode::from(launch_with(&ProcessEnv, None, |app, publish| Routes {
        monitor: monitor(platform::providers(), &app, publish),
        window: show(platform::surfaces(&app), &app),
    }))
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
    publish: Publish,
) -> Option<mpsc::Sender<engine::MonitorRequest>> {
    if providers.is_empty() {
        return None;
    }

    let (requests, received) = mpsc::channel(MONITOR_QUEUE);
    let deps = EngineDeps {
        providers,
        clock: Arc::new(SystemClock),
        ids: Arc::new(UuidV7Generator),
        publish,
    };
    app.background.spawn(|mut stop| async move {
        let cancel = CancellationToken::new();
        tokio::select! {
            () = engine::run(deps, received, cancel.clone()) => {}
            () = stop.stopped() => cancel.cancel(),
        }
    });

    Some(requests)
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
    launch_with(env, history, |app, _| {
        started(app);
        Routes::default()
    })
}

fn launch_with(
    env: &dyn EnvSource,
    history: Option<Arc<dyn WaitingHistory>>,
    started: impl FnOnce(AppHandle, Publish) -> Routes,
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
    started: impl FnOnce(AppHandle, Publish) -> Routes,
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
    lifecycle::run(state, history, lock_events, |app, publish| {
        let commands = app.commands.clone();
        app.background
            .spawn(|stop| instance::serve_activation(dirs, commands, stop));
        started(app, publish)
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
