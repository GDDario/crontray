//! The running application: its runtime, its background work, and shutdown.
//!
//! Signals and requests are received by a runtime of the main thread, which runs
//! no background work, so that blocked background work cannot keep them from
//! being heard. From the request, shutdown has 3 s: every step has an absolute
//! deadline and is waited for with a channel of the standard library, so that it
//! needs no runtime worker to be free; a step that misses its deadline is
//! abandoned, and ending the process stops it. This does not cover code that
//! blocks the main thread itself.

use std::{
    future::Future,
    io::{self, Write},
    ops::Deref,
    sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc as sync_mpsc},
    thread,
    time::{Duration, Instant},
};

use tokio::{
    runtime,
    sync::{mpsc, watch},
    task::JoinSet,
};

use super::{
    events::AppCommand,
    instance::{LockEvent, LockLoss},
    options::OptionRequest,
    paths::StartupError,
    state::{AppState, AppWarning},
};
use crate::{
    monitor::{engine::MonitorRequest, state::MonitorSnapshot},
    ui::{View, WindowHost},
};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux::TerminationSignals;

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
use windows::TerminationSignals;

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
mod unsupported;
#[cfg(not(any(target_os = "linux", target_os = "windows")))]
use unsupported::TerminationSignals;

/// For background work to end by itself, before it is aborted.
const STOP_BUDGET: Duration = Duration::from_millis(500);
/// For the one attempt to save the waiting history.
const SAVE_BUDGET: Duration = Duration::from_millis(1000);
/// For saying why it closed and that it was not saved, as standard error may
/// block.
const REPORT_BUDGET: Duration = Duration::from_millis(100);
/// For writing the queued log lines.
pub(super) const FLUSH_BUDGET: Duration = Duration::from_millis(1000);
/// From the request to the end of the flush. The rest of the 3 s is margin for
/// a busy machine and for the process to be torn down.
const SHUTDOWN_BUDGET: Duration = STOP_BUDGET
    .saturating_add(SAVE_BUDGET)
    .saturating_add(REPORT_BUDGET)
    .saturating_add(FLUSH_BUDGET);
const _: () = assert!(SHUTDOWN_BUDGET.as_millis() <= 2600);

/// The exit status of a failed startup, a lost lock or unsaved history.
pub(super) const FAILURE: u8 = 1;
const WORKER_THREADS: usize = 2;
/// Requests waiting to be handled.
const COMMAND_QUEUE: usize = 8;

/// History that was observed but could not be saved.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Unsaved;

/// The history that still has to be saved at exit.
pub trait WaitingHistory: Send + Sync {
    /// Makes one last attempt to save, giving up at `deadline`. It may block;
    /// it is abandoned if it does not return in time.
    fn close(&self, deadline: Instant) -> Result<(), Unsaved>;
}

/// Tells background work that the application is shutting down.
pub struct StopSignal(watch::Receiver<bool>);

impl StopSignal {
    /// Returns once shutdown has started.
    pub async fn stopped(&mut self) {
        // An error means that the application is gone, which is also a stop.
        let _ = self.0.wait_for(|stopped| *stopped).await;
    }
}

/// Owns the background tasks, so that shutdown can stop all of them.
#[derive(Clone)]
pub struct Background {
    runtime: runtime::Handle,
    stop: watch::Sender<bool>,
    tasks: Arc<Mutex<Tasks>>,
    /// Held so that the end of the last task can be waited for.
    ended: Arc<Mutex<sync_mpsc::Receiver<()>>>,
}

struct Tasks {
    set: JoinSet<()>,
    /// Cloned into every task; `None` once no more work is taken.
    alive: Option<sync_mpsc::Sender<()>>,
}

impl Background {
    fn new(runtime: runtime::Handle) -> Self {
        let (alive, ended) = sync_mpsc::channel();

        Self {
            runtime,
            stop: watch::Sender::new(false),
            tasks: Arc::new(Mutex::new(Tasks {
                set: JoinSet::new(),
                alive: Some(alive),
            })),
            ended: Arc::new(Mutex::new(ended)),
        }
    }

    /// Runs the task that `work` builds. It should end when its signal says so,
    /// and is aborted if it does not. Ignored once shutdown has started.
    pub fn spawn<F>(&self, work: impl FnOnce(StopSignal) -> F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let task = work(StopSignal(self.stop.subscribe()));
        let mut tasks = lock(&self.tasks);
        let Some(alive) = tasks.alive.clone() else {
            return;
        };

        // Forgets the tasks that have already ended.
        while tasks.set.try_join_next().is_some() {}
        tasks.set.spawn_on(
            async move {
                let _alive = alive;
                let _report = PanicReport;
                task.await;
            },
            &self.runtime,
        );
    }

    /// Stops taking work, tells the tasks to stop, and aborts those still
    /// running at `deadline`.
    fn stop(&self, deadline: Instant) {
        lock(&self.tasks).alive = None;
        self.stop.send_replace(true);
        // Nothing is ever sent: this returns when every task has dropped its
        // sender, or at the deadline.
        let _ = lock(&self.ended).recv_timeout(until(deadline));
        lock(&self.tasks).set.abort_all();
    }
}

/// Says that the task holding it panicked. The panic's message is left out,
/// because it may quote data that must not be logged.
struct PanicReport;

impl Drop for PanicReport {
    fn drop(&mut self) {
        if thread::panicking() {
            tracing::error!("a background task panicked");
        }
    }
}

/// A runtime that is left without waiting for its blocking work, however it goes
/// out of use, also while a panic unwinds: dropping a runtime waits for that
/// work, possibly for ever.
struct Abandoned(Option<runtime::Runtime>);

impl Abandoned {
    fn build(builder: &mut runtime::Builder) -> Result<Self, StartupError> {
        let runtime = builder
            .enable_all()
            .build()
            .map_err(StartupError::RuntimeInit)?;

        Ok(Self(Some(runtime)))
    }
}

impl Deref for Abandoned {
    type Target = runtime::Runtime;

    fn deref(&self) -> &runtime::Runtime {
        self.0.as_ref().expect("the runtime is taken only on drop")
    }
}

impl Drop for Abandoned {
    fn drop(&mut self) {
        if let Some(runtime) = self.0.take() {
            runtime.shutdown_background();
        }
    }
}

/// Receives state updates without exposing a borrow of the shared state.
#[derive(Clone)]
pub struct StateReceiver(watch::Receiver<AppState>);

impl StateReceiver {
    pub(crate) fn new(receiver: watch::Receiver<AppState>) -> Self {
        Self(receiver)
    }

    /// Returns an owned snapshot that can be held without delaying updates.
    pub fn snapshot(&self) -> AppState {
        self.0.borrow().clone()
    }

    /// Waits for a state update, or for the sender to close.
    pub async fn changed(&mut self) -> Result<(), watch::error::RecvError> {
        self.0.changed().await
    }
}

/// What the parts of the running application are given.
pub struct AppHandle {
    /// Where requests to the application are sent.
    pub commands: mpsc::Sender<AppCommand>,
    /// The state to show, with its changes.
    pub state: StateReceiver,
    /// Where background work is started.
    pub background: Background,
}

/// Changes what the tray and the window show. Does not block.
#[derive(Clone)]
pub(super) struct StateWriter(watch::Sender<AppState>);

impl StateWriter {
    pub(super) fn new(sender: watch::Sender<AppState>) -> Self {
        Self(sender)
    }

    pub(super) fn set_monitor(&self, monitor: MonitorSnapshot) {
        self.0.send_modify(|state| state.monitor = monitor);
    }

    pub(super) fn set_start_at_login(&self, on: Option<bool>) {
        self.set(|state| &mut state.start_at_login, on);
    }

    /// Returns whether that is new.
    pub(super) fn set_notifications_fail(&self, fail: bool) -> bool {
        self.set(|state| &mut state.notifications_fail, fail)
    }

    fn set<T: PartialEq>(&self, field: impl Fn(&mut AppState) -> &mut T, value: T) -> bool {
        self.0.send_if_modified(|state| {
            let field = field(state);
            let changed = *field != value;
            *field = value;
            changed
        })
    }
}

/// Where requests go that the main loop does not handle itself. Those for a
/// part that does not exist are ignored.
#[derive(Default)]
pub(super) struct Routes {
    pub monitor: Option<mpsc::Sender<MonitorRequest>>,
    pub window: Option<Arc<dyn WindowHost>>,
    pub options: Option<mpsc::Sender<OptionRequest>>,
}

impl Routes {
    /// Handles `command`, and returns whether it was the one to exit.
    fn route(&self, command: AppCommand) -> bool {
        match command {
            AppCommand::Exit => return true,
            AppCommand::Activate => {
                tracing::info!("activation requested");
                self.open(View::Last);
            }
            AppCommand::OpenPage(page) => self.open(View::Page(page)),
            AppCommand::OpenTask(task) => self.open(View::Task(task)),
            AppCommand::Refresh => request(&self.monitor, MonitorRequest::Refresh),
            AppCommand::Acknowledge(execution) => {
                request(&self.monitor, MonitorRequest::Acknowledge(execution));
            }
            AppCommand::TurnOnTaskHistory => {
                request(&self.options, OptionRequest::TurnOnTaskHistory);
            }
            AppCommand::SetStartAtLogin(on) => {
                request(&self.options, OptionRequest::SetStartAtLogin(on));
            }
        }

        false
    }

    fn open(&self, view: View) {
        if let Some(window) = &self.window {
            window.open(view);
        }
    }
}

fn request<T>(part: &Option<mpsc::Sender<T>>, request: T) {
    if let Some(part) = part {
        // The user can ask again if the queue is full.
        let _ = part.try_send(request);
    }
}

/// How the application ended.
pub(super) struct Stopped {
    pub status: u8,
    /// When the diagnostic log must have been written.
    pub flush_by: Instant,
}

/// Runs until asked to exit or the instance lock is lost, then shuts down.
/// `started` is called once termination signals are handled, and connects the
/// other parts.
pub(super) fn run(
    state: AppState,
    history: Option<Arc<dyn WaitingHistory>>,
    mut lock_events: mpsc::UnboundedReceiver<LockEvent>,
    started: impl FnOnce(AppHandle, StateWriter) -> Routes,
) -> Result<Stopped, StartupError> {
    let workers =
        Abandoned::build(runtime::Builder::new_multi_thread().worker_threads(WORKER_THREADS))?;
    let main = Abandoned::build(&mut runtime::Builder::new_current_thread())?;
    let background = Background::new(workers.handle().clone());
    let (commands, mut requests) = mpsc::channel(COMMAND_QUEUE);
    let (state_sender, state) = watch::channel(state);
    let handle = AppHandle {
        commands: commands.clone(),
        state: StateReceiver::new(state),
        background: background.clone(),
    };
    let writer = StateWriter::new(state_sender.clone());

    let requested = main.block_on(async {
        let mut signals = TerminationSignals::install()?;
        tracing::info!("Crontray started");
        let routes = started(handle, writer);
        let lost = wait_for_exit(
            &mut signals,
            &mut requests,
            &mut lock_events,
            &state_sender,
            &routes,
        )
        .await;
        Ok::<_, io::Error>((Instant::now(), lost))
    });
    let stopped = requested
        .map(|(requested, lost)| shut_down(requested, lost, &background, history, &mut lock_events))
        .map_err(StartupError::RuntimeInit);

    // Both outlive the loop, so that neither channel closes early.
    drop((commands, state_sender));

    stopped
}

/// Returns when the application must end, with the reason if it is the lock.
async fn wait_for_exit(
    signals: &mut TerminationSignals,
    requests: &mut mpsc::Receiver<AppCommand>,
    lock_events: &mut mpsc::UnboundedReceiver<LockEvent>,
    state: &watch::Sender<AppState>,
    routes: &Routes,
) -> Option<LockLoss> {
    loop {
        tokio::select! {
            biased;
            lost = lock_loss(lock_events, state) => {
                tracing::error!(error.kind = lost.kind(), "the instance lock was lost");
                return Some(lost);
            }
            () = signals.received() => return None,
            request = requests.recv() => {
                if request.is_none_or(|command| routes.route(command)) {
                    return None;
                }
            }
        }
    }
}

/// Records what the watch on the lock warns of, and returns when the lock can
/// no longer be held.
async fn lock_loss(
    events: &mut mpsc::UnboundedReceiver<LockEvent>,
    state: &watch::Sender<AppState>,
) -> LockLoss {
    loop {
        match events.recv().await {
            Some(LockEvent::Warning(warning)) => add_warning(state, warning),
            Some(LockEvent::Lost(lost)) => return lost,
            // The thread ended without saying why, as after a panic.
            None => return LockLoss::WatchStopped,
        }
    }
}

fn add_warning(state: &watch::Sender<AppState>, warning: AppWarning) {
    tracing::warn!(
        error.kind = warning.kind.name(),
        source = warning.subject.name(),
        "instance lock warning"
    );
    // The same problem again tells the user nothing new.
    state.send_if_modified(|state| {
        let new = !state.warnings.contains(&warning);
        if new {
            state.warnings.push(warning);
        }
        new
    });
}

/// Stops the background work, then saves, within the budgets counted from
/// `requested`. Nothing is saved when another Crontray holds the lock: there
/// must not be two writers of the history log.
fn shut_down(
    requested: Instant,
    mut lost: Option<LockLoss>,
    background: &Background,
    history: Option<Arc<dyn WaitingHistory>>,
    lock_events: &mut mpsc::UnboundedReceiver<LockEvent>,
) -> Stopped {
    background.stop(requested + STOP_BUDGET);
    collect_lock_events(lock_events, &mut lost);

    let save_by = requested + STOP_BUDGET + SAVE_BUDGET;
    let saved = history.is_none_or(|history| {
        if matches!(lost, Some(LockLoss::Taken(_))) {
            return false;
        }
        let result = within(save_by, move || history.close(save_by));
        matches!(result, Some(Ok(())))
    });
    collect_lock_events(lock_events, &mut lost);
    let failed = lost.is_some() || !saved;
    if failed {
        within(save_by + REPORT_BUDGET, move || {
            report(lost, saved);
        });
    }

    Stopped {
        status: if failed { FAILURE } else { 0 },
        flush_by: requested + SHUTDOWN_BUDGET,
    }
}

/// Observe all lock changes already reported, including a stopped watcher.
fn collect_lock_events(
    events: &mut mpsc::UnboundedReceiver<LockEvent>,
    lost: &mut Option<LockLoss>,
) {
    loop {
        match events.try_recv() {
            Ok(LockEvent::Warning(_)) => {}
            Ok(LockEvent::Lost(reason)) => {
                tracing::error!(error.kind = reason.kind(), "the instance lock was lost");
                if matches!(reason, LockLoss::Taken(_)) || lost.is_none() {
                    *lost = Some(reason);
                }
            }
            Err(mpsc::error::TryRecvError::Disconnected) => {
                if lost.is_none() {
                    *lost = Some(LockLoss::WatchStopped);
                }
                break;
            }
            Err(mpsc::error::TryRecvError::Empty) => break,
        }
    }
}

/// Says why the application did not end well.
fn report(lost: Option<LockLoss>, saved: bool) {
    // Logged first: a stuck standard error must not keep it from the log.
    if !saved {
        tracing::error!("history was not saved");
    }
    // Nothing is left to tell if standard error is gone.
    if let Some(lost) = lost {
        let _ = writeln!(io::stderr(), "Crontray is closing: {lost}.");
    }
    if !saved {
        let _ = writeln!(io::stderr(), "Crontray: history was not saved.");
    }
}

/// Runs `work` on a thread of its own and waits for it until `deadline`.
/// `None` when it did not finish: it then goes on until the process ends.
pub(super) fn within<T: Send + 'static>(
    deadline: Instant,
    work: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (sender, receiver) = sync_mpsc::sync_channel(1);
    thread::Builder::new()
        .spawn(move || {
            // The receiver is gone if the deadline passed.
            let _ = sender.send(work());
        })
        .ok()?;

    receiver.recv_timeout(until(deadline)).ok()
}

fn until(deadline: Instant) -> Duration {
    deadline.saturating_duration_since(Instant::now())
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Blocks for ever when dropped, as a flush to a stuck disk would.
    struct StuckGuard;

    impl Drop for StuckGuard {
        fn drop(&mut self) {
            loop {
                thread::park();
            }
        }
    }

    #[test]
    fn a_flush_that_never_returns_is_abandoned_at_its_deadline() {
        let start = Instant::now();
        let guard = StuckGuard;

        let flushed = within(start + Duration::from_millis(100), move || drop(guard));

        assert_eq!(flushed, None);
        assert!(start.elapsed() >= Duration::from_millis(100));
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn a_watch_that_ends_unexpectedly_is_a_lost_lock() {
        let runtime = runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let (sender, mut events) = mpsc::unbounded_channel();
        // As when the thread that watches the lock panics.
        drop(sender);
        let state = watch::Sender::new(AppState::default());

        let lost = runtime.block_on(async {
            let patience = Duration::from_secs(5);
            tokio::time::timeout(patience, lock_loss(&mut events, &state)).await
        });

        assert!(lost.is_ok(), "the closed channel was ignored");
    }

    #[test]
    fn ct_fnd_35_lock_taken_during_stop_prevents_history_save() {
        use std::sync::atomic::{AtomicBool, Ordering};
        struct History(Arc<AtomicBool>);
        impl WaitingHistory for History {
            fn close(&self, _: Instant) -> Result<(), Unsaved> {
                self.0.store(true, Ordering::SeqCst);
                Ok(())
            }
        }
        let (sender, events) = mpsc::unbounded_channel();
        let saved = Arc::new(AtomicBool::new(false));
        let stopped = run(
            AppState::default(),
            Some(Arc::new(History(saved.clone()))),
            events,
            move |app, _| {
                app.background.spawn(move |mut stop| async move {
                    stop.stopped().await;
                    sender
                        .send(LockEvent::Lost(LockLoss::Taken("lock".into())))
                        .unwrap();
                });
                app.commands.try_send(AppCommand::Exit).unwrap();
                Routes::default()
            },
        )
        .unwrap();
        assert_eq!(stopped.status, FAILURE);
        assert!(!saved.load(Ordering::SeqCst));
    }

    #[test]
    fn ct_fnd_34_retained_snapshot_does_not_block_warning_publication() {
        use crate::app::state::{AppWarningKind, WarningSubject};
        let (sender, receiver) = watch::channel(AppState::default());
        let state = StateReceiver::new(receiver);
        let snapshot = state.snapshot();
        let warning = AppWarning {
            kind: AppWarningKind::LockFileLost,
            subject: WarningSubject::File(crate::app::paths::AppFile::InstanceLock),
        };
        let (done, published) = sync_mpsc::channel();
        thread::spawn(move || {
            add_warning(&sender, warning);
            done.send(()).unwrap();
        });
        published
            .recv_timeout(Duration::from_secs(1))
            .expect("warning publication blocked");
        assert!(snapshot.warnings.is_empty());
        assert_eq!(state.snapshot().warnings, vec![warning]);
    }

    #[test]
    fn ct_ntf_10_activation_opens_task() {
        use crate::{notifications::Target, scheduler::models::tests::task};

        struct Window(Mutex<Vec<View>>);
        impl WindowHost for Window {
            fn open(&self, view: View) {
                lock(&self.0).push(view);
            }
        }
        let window = Arc::new(Window(Mutex::default()));
        let routes = Routes {
            window: Some(window.clone()),
            ..Routes::default()
        };
        let backup = task("backup").id;

        let exits = routes.route(Target::Task(backup.clone()).into());

        assert!(!exits);
        assert_eq!(*lock(&window.0), [View::Task(backup)]);
    }

    #[test]
    fn work_is_not_taken_once_stopped() {
        let runtime = runtime::Builder::new_multi_thread().build().unwrap();
        let background = Background::new(runtime.handle().clone());
        background.stop(Instant::now());
        let (ran, has_run) = sync_mpsc::channel();

        background.spawn(move |_stop| async move { ran.send(()).unwrap() });

        // The sender was dropped with the task, which never ran.
        assert_eq!(
            has_run.recv_timeout(Duration::from_secs(5)),
            Err(sync_mpsc::RecvTimeoutError::Disconnected)
        );
    }
}
