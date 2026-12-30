//! Contract scenarios of the lifecycle: single instance, shutdown and startup
//! failure.
//!
//! Every process started here gets an empty environment with a temporary home
//! and its own session bus address, so nothing reaches the developer's home or
//! session bus. Where a test needs injected parts, it runs this test binary
//! again as that process (see [`helper`]).
#![cfg(target_os = "linux")]

use std::{
    env,
    ffi::OsString,
    fs,
    io::{self, BufRead, BufReader, PipeReader, PipeWriter, Write},
    os::unix::{
        fs::{MetadataExt, PermissionsExt, symlink},
        net::UnixListener,
        process::ExitStatusExt,
    },
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use crontray::app::{
    self,
    events::AppCommand,
    lifecycle::{AppHandle, Unsaved, WaitingHistory},
    paths::{EnvSource, ProcessEnv},
};
use nix::{
    fcntl::{FcntlArg, OFlag, fcntl},
    sys::signal::{Signal, kill},
    unistd::Pid,
};
use tempfile::TempDir;

const BINARY: &str = env!("CARGO_BIN_EXE_crontray");
const ROLE: &str = "CRONTRAY_TEST_ROLE";
const SANDBOX: &str = "CRONTRAY_TEST_SANDBOX";
/// Only bounds how long a test waits before failing.
const PATIENCE: Duration = Duration::from_secs(20);
const SHUTDOWN_LIMIT: Duration = Duration::from_secs(3);
const SECOND_LAUNCH_LIMIT: Duration = Duration::from_secs(2);
/// Threads and events per thread of a log backlog: more than the writer can
/// keep up with, within the log's queue and one file, and quick to write out.
const EMITTERS: usize = 8;
const EVENTS: usize = 1500;

/// A temporary home, runtime directory and place for test files.
struct Sandbox {
    dir: TempDir,
    outputs: AtomicUsize,
}

impl Sandbox {
    fn new() -> Self {
        let sandbox = Self {
            dir: tempfile::tempdir().unwrap(),
            outputs: AtomicUsize::new(0),
        };
        fs::create_dir(sandbox.home()).unwrap();
        fs::create_dir(sandbox.path("run")).unwrap();
        fs::set_permissions(sandbox.path("run"), fs::Permissions::from_mode(0o700)).unwrap();
        sandbox
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn home(&self) -> PathBuf {
        self.path("home")
    }

    fn crontray(&self, name: &str) -> PathBuf {
        self.home().join(".crontray").join(name)
    }

    fn log(&self) -> String {
        fs::read_to_string(self.crontray("logs/crontray.log")).unwrap_or_default()
    }

    /// An address at which no bus listens.
    fn no_bus(&self) -> String {
        format!("unix:path={}", self.path("no-bus").display())
    }

    fn command(&self, program: impl AsRef<std::ffi::OsStr>, bus: &str) -> Command {
        let mut command = Command::new(program);
        command
            .env_clear()
            .env("HOME", self.home())
            .env("XDG_RUNTIME_DIR", self.path("run"))
            .env("DBUS_SESSION_BUS_ADDRESS", bus)
            .current_dir(self.dir.path());
        command
    }

    fn spawn(&self, command: Command) -> Running {
        self.spawn_stuck(command, &[])
    }

    /// Starts `command` with each of the `stuck` streams on a pipe that is full
    /// and that nobody reads.
    fn spawn_stuck(&self, command: Command, stuck: &[Stream]) -> Running {
        self.start(command, Stdio::null(), stuck)
    }

    fn spawn_with_input(&self, command: Command, input: Stdio) -> Running {
        self.start(command, input, &[])
    }

    fn start(&self, mut command: Command, input: Stdio, stuck: &[Stream]) -> Running {
        let number = self.outputs.fetch_add(1, Ordering::Relaxed);
        let stdout = self.path(&format!("stdout-{number}"));
        let stderr = self.path(&format!("stderr-{number}"));
        command
            .stdin(input)
            .stdout(fs::File::create(&stdout).unwrap())
            .stderr(fs::File::create(&stderr).unwrap());
        let unread = stuck
            .iter()
            .map(|stream| {
                let (reader, writer) = full_pipe();
                match stream {
                    Stream::Stdout => command.stdout(writer),
                    Stream::Stderr => command.stderr(writer),
                };
                reader
            })
            .collect();
        let child = command.spawn().unwrap();

        Running {
            child,
            stdout,
            stderr,
            _unread: unread,
        }
    }

    /// The real executable.
    fn launch(&self, bus: &str) -> Running {
        self.spawn(self.command(BINARY, bus))
    }

    /// The real executable, once it handles signals.
    fn launch_ready(&self, bus: &str) -> Running {
        let mut running = self.launch(bus);
        self.wait_for_log(&mut running, "Crontray started");
        running
    }

    /// The real executable, once termination signals no longer end it by
    /// themselves. For when the log cannot tell that it has started.
    fn launch_handling_signals(&self, command: Command, stuck: &[Stream]) -> Running {
        let mut running = self.spawn_stuck(command, stuck);
        wait_for("termination signals to be handled", || {
            running.assert_alive();
            running.catches(Signal::SIGTERM)
        });
        running
    }

    /// This test binary acting as Crontray with the injected parts of `role`.
    fn helper(&self, role: &str) -> Running {
        self.spawn(self.helper_command(role))
    }

    fn helper_command(&self, role: &str) -> Command {
        let mut command = self.command(env::current_exe().unwrap(), &self.no_bus());
        command
            .args(["--ignored", "--exact", "helper", "--nocapture"])
            .env(ROLE, role)
            .env(SANDBOX, self.dir.path());
        command
    }

    fn helper_ready(&self, role: &str) -> Running {
        let mut running = self.helper(role);
        wait_for("the helper to be ready", || {
            running.assert_alive();
            self.path("ready").exists()
        });
        running
    }

    fn wait_for_log(&self, running: &mut Running, text: &str) {
        wait_for(text, || {
            running.assert_alive();
            self.log().contains(text)
        });
    }
}

#[derive(Clone, Copy, Debug)]
enum Stream {
    Stdout,
    Stderr,
}

/// A pipe that takes no more bytes, as one whose reader has stopped.
fn full_pipe() -> (PipeReader, PipeWriter) {
    let (reader, mut writer) = io::pipe().unwrap();
    fcntl(&writer, FcntlArg::F_SETFL(OFlag::O_NONBLOCK)).unwrap();
    for size in [4096, 1] {
        while writer.write(&vec![b'x'; size]).is_ok() {}
    }
    // The child gets the same open file, which has to block again.
    fcntl(&writer, FcntlArg::F_SETFL(OFlag::empty())).unwrap();

    (reader, writer)
}

/// A started process, killed when the test ends however it ends.
struct Running {
    child: Child,
    stdout: PathBuf,
    stderr: PathBuf,
    /// Keeps the full pipes open.
    _unread: Vec<PipeReader>,
}

impl Running {
    fn stdout(&self) -> String {
        // A terminal may be given bytes that are not text.
        String::from_utf8_lossy(&fs::read(&self.stdout).unwrap()).into_owned()
    }

    fn stderr(&self) -> String {
        fs::read_to_string(&self.stderr).unwrap()
    }

    fn assert_alive(&mut self) {
        if let Some(status) = self.child.try_wait().unwrap() {
            panic!("the process ended with {status}: {}", self.stderr());
        }
    }

    /// Whether the process has a handler for `signal`.
    fn catches(&self, signal: Signal) -> bool {
        let status = fs::read_to_string(format!("/proc/{}/status", self.child.id()));
        let mask = status.ok().and_then(|status| {
            let line = status.lines().find_map(|line| line.strip_prefix("SigCgt:"));
            line.and_then(|mask| u64::from_str_radix(mask.trim(), 16).ok())
        });

        mask.is_some_and(|mask| mask & (1 << (signal as i32 - 1)) != 0)
    }

    /// Whether the process has an inotify instance.
    fn watches(&self) -> bool {
        let open = fs::read_dir(format!("/proc/{}/fd", self.child.id()));
        open.into_iter().flatten().flatten().any(|entry| {
            fs::read_link(entry.path()).is_ok_and(|to| to == Path::new("anon_inode:inotify"))
        })
    }

    fn signal(&self, signal: Signal) {
        kill(Pid::from_raw(self.child.id().try_into().unwrap()), signal).unwrap();
    }

    fn wait(&mut self) -> ExitStatus {
        let mut status = None;
        wait_for("the process to end", || {
            status = self.child.try_wait().unwrap();
            status.is_some()
        });
        status.unwrap()
    }

    /// The exit status and how long it took since `start`.
    fn end(&mut self, start: Instant) -> (ExitStatus, Duration) {
        let status = self.wait();
        (status, start.elapsed())
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A private session bus.
struct Bus {
    address: String,
    daemon: Child,
}

impl Bus {
    fn start(sandbox: &Sandbox) -> Self {
        Self::start_named(sandbox, "bus")
    }

    fn start_named(sandbox: &Sandbox, name: &str) -> Self {
        let listen = format!("unix:path={}", sandbox.path(name).display());
        let mut daemon = sandbox
            .command("dbus-daemon", "")
            .env("PATH", env::var_os("PATH").unwrap_or_default())
            .args(["--session", "--nofork", "--print-address"])
            .arg(format!("--address={listen}"))
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut address = String::new();
        BufReader::new(daemon.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        assert!(address.starts_with("unix:"), "no bus: {address:?}");

        Self {
            address: address.trim().to_owned(),
            daemon,
        }
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(5));
    }
}

/// A home without any usable data location.
struct NoHome;

impl EnvSource for NoHome {
    fn var(&self, _name: &str) -> Option<OsString> {
        None
    }

    fn account_home(&self) -> Option<PathBuf> {
        None
    }

    fn effective_user_id(&self) -> u32 {
        ProcessEnv.effective_user_id()
    }
}

/// The real environment of a user who owns none of the files.
struct OtherUser;

impl EnvSource for OtherUser {
    fn var(&self, name: &str) -> Option<OsString> {
        ProcessEnv.var(name)
    }

    fn account_home(&self) -> Option<PathBuf> {
        ProcessEnv.account_home()
    }

    fn effective_user_id(&self) -> u32 {
        ProcessEnv.effective_user_id() + 1
    }
}

/// A system that gives no file notifications, as when the user has no inotify
/// instance left.
struct NoNotifications;

impl EnvSource for NoNotifications {
    fn var(&self, name: &str) -> Option<OsString> {
        ProcessEnv.var(name)
    }

    fn account_home(&self) -> Option<PathBuf> {
        ProcessEnv.account_home()
    }

    fn effective_user_id(&self) -> u32 {
        ProcessEnv.effective_user_id()
    }

    fn has_file_notifications(&self) -> bool {
        false
    }
}

/// Stands in for the history log, with one finished execution waiting.
struct Store {
    behaviour: Behaviour,
    file: PathBuf,
}

#[derive(Clone, Copy)]
enum Behaviour {
    Writable,
    DiskFull,
    Stuck,
    /// Saves, leaving many log events queued.
    Chatty,
}

impl WaitingHistory for Store {
    fn close(&self, _deadline: Instant) -> Result<(), Unsaved> {
        match self.behaviour {
            Behaviour::Writable => fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.file)
                .and_then(|mut file| file.write_all(b"backup finished\n"))
                .map_err(|_| Unsaved),
            Behaviour::DiskFull => Err(Unsaved),
            Behaviour::Stuck => block(),
            Behaviour::Chatty => {
                log_backlog();
                Ok(())
            }
        }
    }
}

/// Logs from several threads at once, faster than one thread can write. The
/// target makes these events count as Crontray's own.
fn log_backlog() {
    thread::scope(|scope| {
        for emitter in 0..EMITTERS {
            scope.spawn(move || {
                for number in 0..EVENTS {
                    tracing::info!(
                        target: "crontray::test",
                        task_id = number,
                        source = emitter,
                        "backlog"
                    );
                }
            });
        }
    });
}

fn block() -> ! {
    loop {
        thread::park();
    }
}

/// What the process run by [`Sandbox::helper`] does once it has started.
fn started(role: &str, dir: &Path, app: AppHandle) {
    let has = |part: &str| role.split(',').any(|found| found == part);
    let dir = dir.to_owned();
    let running = Arc::new(AtomicUsize::new(0));
    let mut expected = 0;

    if has("work") {
        expected += 1;
        let (running, dir) = (running.clone(), dir.clone());
        app.background.spawn(move |mut stop| async move {
            running.fetch_add(1, Ordering::SeqCst);
            stop.stopped().await;
            fs::write(dir.join("work-stopped"), "").unwrap();
        });
    }
    if has("stuck-task") {
        expected += 1;
        let running = running.clone();
        app.background.spawn(move |_stop| async move {
            running.fetch_add(1, Ordering::SeqCst);
            std::future::pending::<()>().await;
        });
    }
    if has("stuck-write") {
        expected += 1;
        let running = running.clone();
        app.background.spawn(move |_stop| async move {
            let write = tokio::task::spawn_blocking(move || {
                running.fetch_add(1, Ordering::SeqCst);
                block()
            });
            let () = write.await.unwrap();
        });
    }
    if has("blocked-worker") {
        expected += 1;
        let running = running.clone();
        app.background.spawn(move |_stop| async move {
            running.fetch_add(1, Ordering::SeqCst);
            block()
        });
    }
    if has("blocked-workers") {
        expected += 2;
        for _ in 0..2 {
            let running = running.clone();
            app.background.spawn(move |_stop| async move {
                running.fetch_add(1, Ordering::SeqCst);
                block()
            });
        }
    }
    if has("panic-task") {
        expected += 1;
        let running = running.clone();
        app.background.spawn(move |_stop| async move {
            running.fetch_add(1, Ordering::SeqCst);
            panic!("secret-payload");
        });
    }
    if has("panic-started") {
        let (running, has_run) = std::sync::mpsc::channel();
        app.background.spawn(move |_stop| async move {
            let write = tokio::task::spawn_blocking(move || {
                running.send(()).unwrap();
                block()
            });
            let () = write.await.unwrap();
        });
        has_run.recv().unwrap();
        panic!("a failure on the main thread");
    }
    if has("follow-state") {
        let mut state = app.state.clone();
        let file = dir.join("state");
        app.background.spawn(move |_stop| async move {
            while state.changed().await.is_ok() {
                fs::write(&file, format!("{:?}", state.snapshot().warnings)).unwrap();
            }
        });
    }
    if has("state") {
        let warnings = format!("{:?}", app.state.snapshot().warnings);
        fs::write(dir.join("state"), warnings).unwrap();
    }

    // Says it is ready once the work runs, then chooses Exit when told to.
    thread::spawn(move || {
        wait_for("the work to run", || {
            running.load(Ordering::SeqCst) == expected
        });
        fs::write(dir.join("ready"), "").unwrap();
        wait_for("Exit", || dir.join("exit").exists());
        app.commands.blocking_send(AppCommand::Exit).unwrap();
    });
}

#[test]
#[ignore = "a process started by other tests"]
fn helper() {
    // Also selected by `cargo test -- --ignored`, with nothing to do.
    let Ok(role) = env::var(ROLE) else {
        return;
    };
    let dir = PathBuf::from(env::var_os(SANDBOX).unwrap());
    let has = |part: &str| role.split(',').any(|found| found == part);
    let behaviour = [
        ("saves", Behaviour::Writable),
        ("disk-full", Behaviour::DiskFull),
        ("stuck-store", Behaviour::Stuck),
        ("chatty-store", Behaviour::Chatty),
    ]
    .into_iter()
    .find_map(|(name, behaviour)| has(name).then_some(behaviour));
    let history = behaviour.map(|behaviour| {
        let file = dir.join("history");
        Arc::new(Store { behaviour, file }) as Arc<dyn WaitingHistory>
    });
    let env: &dyn EnvSource = if has("no-home") {
        &NoHome
    } else if has("other-user") {
        &OtherUser
    } else if has("no-notifications") {
        &NoNotifications
    } else {
        &ProcessEnv
    };

    let status = app::launch(env, history, |app| started(&role, &dir, app));

    std::process::exit(status.into());
}

/// Chooses Exit in a ready helper and measures until it has ended.
fn choose_exit(sandbox: &Sandbox, running: &mut Running) -> (ExitStatus, Duration) {
    let start = Instant::now();
    fs::write(sandbox.path("exit"), "").unwrap();
    running.end(start)
}

fn assert_prompt_exit(name: &str, status: ExitStatus, took: Duration, code: i32) {
    println!("{name}: ended after {took:?}");
    assert_eq!(status.code(), Some(code), "{name}: {status}");
    assert!(took < SHUTDOWN_LIMIT, "{name}: {took:?}");
}

#[test]
#[cfg_attr(not(dbus_daemon), ignore = "dbus-daemon is not installed")]
fn ct_fnd_02_second_launch_hands_off() {
    let sandbox = Sandbox::new();
    let bus = Bus::start(&sandbox);
    let mut first = sandbox.launch_ready(&bus.address);
    sandbox.wait_for_log(&mut first, "activation name taken");

    let start = Instant::now();
    let mut second = sandbox.launch(&bus.address);
    let (status, took) = second.end(start);

    println!("second launch with a bus: {took:?}");
    assert_eq!(status.code(), Some(0), "{}", second.stderr());
    assert!(took < SECOND_LAUNCH_LIMIT, "{took:?}");
    assert_eq!(second.stdout(), "Crontray is already running.\n");
    sandbox.wait_for_log(&mut first, "activation requested");
    first.assert_alive();
}

#[test]
fn ct_fnd_03_simultaneous_launches_single_survivor() {
    for round in 0..20 {
        let sandbox = Sandbox::new();
        let start = Instant::now();
        let mut pair = [
            sandbox.launch(&sandbox.no_bus()),
            sandbox.launch(&sandbox.no_bus()),
        ];

        let mut ended = None;
        wait_for("one of the two to end", || {
            ended = pair.iter_mut().enumerate().find_map(|(index, running)| {
                let status = running.child.try_wait().unwrap();
                status.map(|status| (index, status))
            });
            ended.is_some()
        });
        let (loser, status) = ended.unwrap();
        let took = start.elapsed();
        let survivor = &mut pair[1 - loser];
        sandbox.wait_for_log(survivor, "Crontray started");

        assert_eq!(status.code(), Some(0), "round {round}");
        assert!(took < SECOND_LAUNCH_LIMIT, "round {round}: {took:?}");
        survivor.assert_alive();
        assert_eq!(pair[loser].stdout(), "Crontray is already running.\n");
        if round == 0 {
            // The scenario's own wait: nothing announces that it stays.
            thread::sleep(SECOND_LAUNCH_LIMIT.saturating_sub(start.elapsed()));
            pair[1 - loser].assert_alive();
            assert!(pair[loser].child.try_wait().unwrap().is_some());
        }
    }
}

#[test]
fn ct_fnd_10_exit_within_three_seconds() {
    let sandbox = Sandbox::new();
    let mut app = sandbox.helper_ready("work");

    let (status, took) = choose_exit(&sandbox, &mut app);

    assert_prompt_exit("Exit with background work", status, took, 0);
    assert!(sandbox.path("work-stopped").exists());
}

#[test]
fn ct_fnd_18_no_data_location_fails_cleanly() {
    let sandbox = Sandbox::new();

    let mut app = sandbox.helper("no-home");
    let status = app.wait();

    assert_eq!(status.code(), Some(1), "{}", app.stderr());
    let stderr = app.stderr();
    assert!(
        stderr.contains("Crontray cannot start: no data location is available"),
        "{stderr}"
    );
    assert!(stderr.contains("NoUsableDataLocation"), "{stderr}");
    assert_eq!(fs::read_dir(sandbox.home()).unwrap().count(), 0);
}

#[test]
fn ct_fnd_19_other_session_reports_and_closes() {
    let sandbox = Sandbox::new();
    let one = format!("unix:path={}", sandbox.path("session-one").display());
    let other = format!("unix:path={}", sandbox.path("session-two").display());
    let mut first = sandbox.launch_ready(&one);

    let start = Instant::now();
    let mut second = sandbox.launch(&other);
    let (status, took) = second.end(start);

    assert_eq!(status.code(), Some(0), "{}", second.stderr());
    assert!(took < SECOND_LAUNCH_LIMIT, "{took:?}");
    assert_eq!(second.stdout(), "Crontray is already running.\n");
    first.assert_alive();
}

#[test]
fn ct_fnd_20_crash_does_not_block_launch() {
    let sandbox = Sandbox::new();
    let mut crashed = sandbox.launch_ready(&sandbox.no_bus());
    crashed.signal(Signal::SIGKILL);
    assert_eq!(crashed.wait().signal(), Some(Signal::SIGKILL as i32));
    fs::remove_file(sandbox.crontray("logs/crontray.log")).unwrap();

    let mut relaunched = sandbox.launch_ready(&sandbox.no_bus());
    let mut third = sandbox.launch(&sandbox.no_bus());

    assert_eq!(third.wait().code(), Some(0));
    assert_eq!(third.stdout(), "Crontray is already running.\n");
    relaunched.assert_alive();
}

#[test]
fn ct_fnd_26_waiting_history_saved_at_exit() {
    for signal in [None, Some(Signal::SIGTERM)] {
        let sandbox = Sandbox::new();
        let mut app = sandbox.helper_ready("saves");

        let (status, took) = match signal {
            None => choose_exit(&sandbox, &mut app),
            Some(signal) => {
                let start = Instant::now();
                app.signal(signal);
                app.end(start)
            }
        };

        assert_prompt_exit("saved at exit", status, took, 0);
        let history = fs::read_to_string(sandbox.path("history")).unwrap();
        assert_eq!(history, "backup finished\n", "{signal:?}");
        assert!(!sandbox.log().contains("history was not saved"));
    }
}

#[test]
fn ct_fnd_27_unsaved_history_reported() {
    let sandbox = Sandbox::new();
    let mut app = sandbox.helper_ready("disk-full");

    let (status, took) = choose_exit(&sandbox, &mut app);

    assert_prompt_exit("disk full", status, took, 1);
    let stderr = app.stderr();
    assert!(stderr.contains("history was not saved"), "{stderr}");
    assert!(sandbox.log().contains("history was not saved"));
}

#[test]
fn ct_fnd_28_file_in_place_of_directory() {
    let sandbox = Sandbox::new();
    let file = sandbox.home().join(".crontray");
    fs::write(&file, "keep").unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();

    let mut app = sandbox.launch(&sandbox.no_bus());
    let status = app.wait();

    assert_eq!(status.code(), Some(1));
    let stderr = app.stderr();
    assert!(stderr.contains(file.to_str().unwrap()), "{stderr}");
    assert!(stderr.contains("NotADirectory"), "{stderr}");
    assert_eq!(fs::read_to_string(&file).unwrap(), "keep");
    assert_eq!(fs::metadata(&file).unwrap().mode() & 0o7777, 0o644);
}

#[test]
fn every_termination_signal_ends_the_process_with_success() {
    for signal in [Signal::SIGTERM, Signal::SIGINT, Signal::SIGHUP] {
        let sandbox = Sandbox::new();
        let mut app = sandbox.launch_ready(&sandbox.no_bus());

        let start = Instant::now();
        app.signal(signal);
        let (status, took) = app.end(start);

        assert_prompt_exit(signal.as_str(), status, took, 0);
    }
}

#[test]
fn a_signal_during_startup_ends_the_process_in_time() {
    for delay in [0, 1, 2, 4, 8, 16, 32] {
        let sandbox = Sandbox::new();
        let mut app = sandbox.launch(&sandbox.no_bus());
        thread::sleep(Duration::from_millis(delay));

        let start = Instant::now();
        app.signal(Signal::SIGTERM);
        let (status, took) = app.end(start);

        // Before the handler is installed, the signal itself ends it.
        assert!(
            status.code() == Some(0) || status.signal() == Some(Signal::SIGTERM as i32),
            "{delay} ms: {status}"
        );
        assert!(took < SHUTDOWN_LIMIT, "{delay} ms: {took:?}");
    }
}

#[test]
fn work_that_never_ends_does_not_hold_up_exit() {
    for (role, code) in [
        ("stuck-task", 0),
        ("stuck-write", 0),
        ("stuck-store", 1),
        ("blocked-worker", 0),
        ("stuck-task,stuck-write,stuck-store", 1),
    ] {
        let sandbox = Sandbox::new();
        let mut app = sandbox.helper_ready(role);

        let (status, took) = choose_exit(&sandbox, &mut app);

        assert_prompt_exit(role, status, took, code);
        if code != 0 {
            assert!(app.stderr().contains("history was not saved"), "{role}");
            assert!(sandbox.log().contains("history was not saved"), "{role}");
        }
    }
}

#[test]
fn events_still_queued_at_exit_are_written_to_the_log() {
    let sandbox = Sandbox::new();
    let mut app = sandbox.helper_ready("chatty-store");

    let (status, took) = choose_exit(&sandbox, &mut app);

    assert_prompt_exit("exit with a log backlog", status, took, 0);
    let log = sandbox.log();
    for emitter in 0..EMITTERS {
        let source = format!(" source={emitter}");
        let written: Vec<usize> = log
            .lines()
            .filter_map(|line| line.strip_suffix(&source)?.split_once("backlog task_id="))
            .map(|(_, number)| number.parse().unwrap())
            .collect();
        assert!(
            written.iter().copied().eq(0..EVENTS),
            "emitter {emitter}: {} of {EVENTS} events, or out of order",
            written.len()
        );
    }
}

#[test]
fn a_bus_that_never_answers_delays_neither_launch() {
    let sandbox = Sandbox::new();
    // Connections are accepted by the kernel and then never served.
    let _silent = UnixListener::bind(sandbox.path("silent")).unwrap();
    let bus = format!("unix:path={}", sandbox.path("silent").display());
    let launched = Instant::now();
    let mut first = sandbox.launch_ready(&bus);
    println!("startup with a silent bus: {:?}", launched.elapsed());
    assert!(launched.elapsed() < SECOND_LAUNCH_LIMIT);

    let start = Instant::now();
    let mut second = sandbox.launch(&bus);
    let (status, took) = second.end(start);

    println!("second launch with a silent bus: {took:?}");
    assert_eq!(status.code(), Some(0), "{}", second.stderr());
    assert!(took < SECOND_LAUNCH_LIMIT, "{took:?}");
    assert_eq!(second.stderr(), "");
    let start = Instant::now();
    first.signal(Signal::SIGTERM);
    let (status, took) = first.end(start);
    assert_prompt_exit("exit while connecting", status, took, 0);
}

#[test]
fn a_second_launch_touches_neither_settings_nor_logs() {
    let sandbox = Sandbox::new();
    let mut first = sandbox.launch_ready(&sandbox.no_bus());
    sandbox.wait_for_log(&mut first, "session bus cannot be used");
    // A load would tighten these permissions and report them.
    let settings = sandbox.crontray("settings.toml");
    fs::write(&settings, "log_level = \"trace\"\n").unwrap();
    fs::set_permissions(&settings, fs::Permissions::from_mode(0o644)).unwrap();
    let log = sandbox.log();

    let mut second = sandbox.launch(&sandbox.no_bus());

    assert_eq!(second.wait().code(), Some(0));
    assert_eq!(second.stderr(), "");
    assert_eq!(fs::metadata(&settings).unwrap().mode() & 0o7777, 0o644);
    assert_eq!(sandbox.log(), log);
    first.assert_alive();
}

#[test]
fn startup_publishes_its_warnings_as_application_state() {
    let sandbox = Sandbox::new();
    fs::create_dir_all(sandbox.crontray("logs")).unwrap();
    fs::set_permissions(sandbox.crontray(""), fs::Permissions::from_mode(0o755)).unwrap();
    symlink("elsewhere", sandbox.crontray("logs/crontray.log")).unwrap();

    let mut app = sandbox.helper_ready("state");

    let state = fs::read_to_string(sandbox.path("state")).unwrap();
    for expected in [
        "AppWarning { kind: PermissionsTooBroad, subject: CrontrayDirectory }",
        "AppWarning { kind: UnsafeFile, subject: File(DiagnosticLog) }",
    ] {
        assert!(state.contains(expected), "{state}");
    }
    let (status, _) = choose_exit(&sandbox, &mut app);
    assert_eq!(status.code(), Some(0));
}

#[test]
#[cfg_attr(not(dbus_daemon), ignore = "dbus-daemon is not installed")]
fn ct_fnd_19_other_bus_reports_and_closes() {
    let sandbox = Sandbox::new();
    let one = Bus::start_named(&sandbox, "bus-one");
    let other = Bus::start_named(&sandbox, "bus-two");
    let mut first = sandbox.launch_ready(&one.address);
    sandbox.wait_for_log(&mut first, "activation name taken");

    let start = Instant::now();
    let mut second = sandbox.launch(&other.address);
    let (status, took) = second.end(start);

    assert_eq!(status.code(), Some(0), "{}", second.stderr());
    assert!(took < SECOND_LAUNCH_LIMIT, "{took:?}");
    assert_eq!(second.stdout(), "Crontray is already running.\n");
    first.assert_alive();
    assert!(!sandbox.log().contains("activation requested"));
}

/// Makes the diagnostic log unusable, so that events go to standard error.
fn link_the_log(sandbox: &Sandbox) {
    fs::create_dir_all(sandbox.crontray("logs")).unwrap();
    symlink("elsewhere", sandbox.crontray("logs/crontray.log")).unwrap();
}

#[test]
fn ct_fnd_10_exit_with_a_stuck_standard_error() {
    let sandbox = Sandbox::new();
    link_the_log(&sandbox);
    let command = sandbox.command(BINARY, &sandbox.no_bus());
    let mut app = sandbox.launch_handling_signals(command, &[Stream::Stderr]);

    let start = Instant::now();
    app.signal(Signal::SIGTERM);
    let (status, took) = app.end(start);

    assert_prompt_exit("exit with a stuck stderr", status, took, 0);
}

#[test]
fn ct_fnd_27_unsaved_history_with_a_stuck_standard_error() {
    let sandbox = Sandbox::new();
    link_the_log(&sandbox);
    let command = sandbox.helper_command("disk-full");
    let mut app = sandbox.spawn_stuck(command, &[Stream::Stderr]);
    wait_for("the helper to be ready", || {
        app.assert_alive();
        sandbox.path("ready").exists()
    });

    let (status, took) = choose_exit(&sandbox, &mut app);

    assert_prompt_exit("unsaved with a stuck stderr", status, took, 1);
}

#[test]
fn ct_fnd_28_failure_reported_to_a_stuck_standard_error() {
    let sandbox = Sandbox::new();
    fs::write(sandbox.home().join(".crontray"), "keep").unwrap();

    let start = Instant::now();
    let command = sandbox.command(BINARY, &sandbox.no_bus());
    let mut app = sandbox.spawn_stuck(command, &[Stream::Stderr]);
    let (status, took) = app.end(start);

    assert_prompt_exit("failure with a stuck stderr", status, took, 1);
}

#[test]
fn ct_fnd_10_blocked_workers_do_not_stop_exit() {
    for signal in [None, Some(Signal::SIGTERM)] {
        let sandbox = Sandbox::new();
        let mut app = sandbox.helper_ready("blocked-workers");

        let (status, took) = match signal {
            None => choose_exit(&sandbox, &mut app),
            Some(signal) => {
                let start = Instant::now();
                app.signal(signal);
                app.end(start)
            }
        };

        assert_prompt_exit(&format!("blocked workers, {signal:?}"), status, took, 0);
    }
}

#[test]
fn ct_fnd_10_a_panic_on_the_main_thread_ends_the_process() {
    let sandbox = Sandbox::new();

    let start = Instant::now();
    let mut app = sandbox.helper("panic-started");
    let (status, took) = app.end(start);

    println!("panic on the main thread: ended after {took:?}");
    assert!(status.code().is_some_and(|code| code != 0), "{status}");
    assert!(took < SHUTDOWN_LIMIT, "{took:?}");
}

#[test]
fn a_panicking_background_task_is_logged_and_the_application_stays() {
    let sandbox = Sandbox::new();
    let mut app = sandbox.helper_ready("panic-task");

    sandbox.wait_for_log(&mut app, "a background task panicked");

    let (status, took) = choose_exit(&sandbox, &mut app);
    assert_prompt_exit("exit after a panicked task", status, took, 0);
    let log = sandbox.log();
    assert!(log.contains(" ERROR "), "{log}");
    assert!(!log.contains("secret-payload"), "{log}");
}

#[test]
#[cfg_attr(not(dbus_daemon), ignore = "dbus-daemon is not installed")]
fn ct_fnd_02_second_launch_with_a_stuck_standard_output() {
    let sandbox = Sandbox::new();
    let bus = Bus::start(&sandbox);
    let mut first = sandbox.launch_ready(&bus.address);
    sandbox.wait_for_log(&mut first, "activation name taken");

    let start = Instant::now();
    let command = sandbox.command(BINARY, &bus.address);
    let mut second = sandbox.spawn_stuck(command, &[Stream::Stdout]);
    sandbox.wait_for_log(&mut first, "activation requested");
    let (status, took) = second.end(start);

    println!("second launch with a stuck stdout: {took:?}");
    assert_eq!(status.code(), Some(0), "{}", second.stderr());
    assert!(took < SECOND_LAUNCH_LIMIT, "{took:?}");
    first.assert_alive();
}

#[test]
fn ct_fnd_02_second_launch_with_everything_stuck() {
    let sandbox = Sandbox::new();
    let _silent = UnixListener::bind(sandbox.path("silent")).unwrap();
    let bus = format!("unix:path={}", sandbox.path("silent").display());
    let mut first = sandbox.launch_ready(&bus);
    fs::set_permissions(sandbox.crontray(""), fs::Permissions::from_mode(0o755)).unwrap();

    let start = Instant::now();
    let command = sandbox.command(BINARY, &bus);
    let mut second = sandbox.spawn_stuck(command, &[Stream::Stdout, Stream::Stderr]);
    let (status, took) = second.end(start);

    println!("second launch with everything stuck: {took:?}");
    assert_eq!(status.code(), Some(0));
    assert!(took < SECOND_LAUNCH_LIMIT, "{took:?}");
    first.assert_alive();
}

#[test]
fn ct_fnd_22_second_launch_reports_what_it_tightened() {
    let sandbox = Sandbox::new();
    let mut first = sandbox.launch_ready(&sandbox.no_bus());
    sandbox.wait_for_log(&mut first, "session bus cannot be used");
    let settings = sandbox.crontray("settings.toml");
    fs::write(&settings, "log_level = \"trace\"\n").unwrap();
    fs::set_permissions(&settings, fs::Permissions::from_mode(0o644)).unwrap();
    for (path, mode) in [("", 0o755), ("crontray.lock", 0o644)] {
        fs::set_permissions(sandbox.crontray(path), fs::Permissions::from_mode(mode)).unwrap();
    }
    let log = sandbox.log();

    let mut second = sandbox.launch(&sandbox.no_bus());

    assert_eq!(second.wait().code(), Some(0));
    let stderr = second.stderr();
    for source in ["Crontray directory", "lock file"] {
        let expected = format!("error.kind=\"PermissionsTooBroad\" source=\"{source}\"");
        assert!(stderr.contains(&expected), "{stderr}");
    }
    assert_eq!(second.stdout(), "Crontray is already running.\n");
    assert_eq!(fs::metadata(&settings).unwrap().mode() & 0o7777, 0o644);
    assert_eq!(sandbox.log(), log);
    first.assert_alive();
}

/// Ends a process that handles signals, so that its log is complete.
fn terminate(app: &mut Running) {
    app.signal(Signal::SIGTERM);
    assert_eq!(app.wait().code(), Some(0), "{}", app.stderr());
}

fn write_private(path: &Path, content: &str, mode: u32) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

/// Written only when the effective level is debug or lower.
const DEBUG_EVENT: &str = "debug logging is enabled";

#[test]
fn ct_fnd_08_log_level_precedence_at_startup() {
    // The settings file, the override, whether debug and information events
    // are written, and whether the override is reported.
    for (file, variable, debug, info, warning) in [
        ("info", "", false, true, false),
        ("info", "debug", true, true, false),
        ("warn", "verbose", false, false, true),
    ] {
        let sandbox = Sandbox::new();
        let settings = format!("log_level = \"{file}\"\n");
        write_private(&sandbox.crontray("settings.toml"), &settings, 0o600);
        let mut command = sandbox.command(BINARY, &sandbox.no_bus());
        command.env("CRONTRAY_LOG", variable);

        let mut app = sandbox.launch_handling_signals(command, &[]);
        terminate(&mut app);

        let log = sandbox.log();
        let row = format!("{file} {variable:?}: {log}");
        assert_eq!(log.contains(DEBUG_EVENT), debug, "{row}");
        assert_eq!(log.contains("Crontray started"), info, "{row}");
        assert_eq!(log.contains("InvalidLogLevelOverride"), warning, "{row}");
    }
}

#[test]
fn ct_fnd_24_linked_settings_set_the_level_at_startup() {
    let sandbox = Sandbox::new();
    let target = sandbox.home().join("dotfiles/crontray.toml");
    write_private(&target, "log_level = \"debug\"\n", 0o644);
    fs::create_dir(sandbox.home().join(".crontray")).unwrap();
    symlink(&target, sandbox.crontray("settings.toml")).unwrap();

    let command = sandbox.command(BINARY, &sandbox.no_bus());
    let mut app = sandbox.launch_handling_signals(command, &[]);
    terminate(&mut app);

    assert!(sandbox.log().contains(DEBUG_EVENT), "{}", sandbox.log());
    let link = fs::read_link(sandbox.crontray("settings.toml")).unwrap();
    assert_eq!(link, target);
}

/// The warnings in the application state after a full startup of `role`, which
/// is then told to exit.
fn warnings_at_startup(sandbox: &Sandbox, role: &str) -> (String, Running) {
    let mut app = sandbox.helper_ready(role);
    let state = fs::read_to_string(sandbox.path("state")).unwrap();
    let (status, _) = choose_exit(sandbox, &mut app);
    assert_eq!(status.code(), Some(0), "{}", app.stderr());

    (state, app)
}

#[test]
fn ct_fnd_12_invalid_settings_reported_at_startup() {
    let sandbox = Sandbox::new();
    let settings = sandbox.crontray("settings.toml");
    write_private(&settings, "log_level = [unclosed", 0o600);

    let (state, _app) = warnings_at_startup(&sandbox, "state");

    let expected = "AppWarning { kind: SettingsInvalid, subject: File(Settings) }";
    assert!(state.contains(expected), "{state}");
    assert_eq!(
        fs::read_to_string(&settings).unwrap(),
        "log_level = [unclosed"
    );
}

#[test]
fn ct_fnd_22_broad_files_tightened_at_startup() {
    for (path, subject) in [
        ("logs/crontray.log", "DiagnosticLog"),
        ("crontray.lock", "InstanceLock"),
    ] {
        let sandbox = Sandbox::new();
        write_private(&sandbox.crontray(path), "", 0o644);

        let (state, _app) = warnings_at_startup(&sandbox, "state");

        let expected =
            format!("AppWarning {{ kind: PermissionsTooBroad, subject: File({subject}) }}");
        assert!(state.contains(&expected), "{state}");
        let mode = fs::metadata(sandbox.crontray(path)).unwrap().mode();
        assert_eq!(mode & 0o7777, 0o600, "{path}");
        let log = sandbox.log();
        assert!(log.contains("PermissionsTooBroad"), "{log}");
    }
}

#[test]
fn ct_fnd_23_linked_log_left_alone_at_startup() {
    let sandbox = Sandbox::new();
    let target = sandbox.home().join("notes");
    write_private(&target, "mine", 0o644);
    fs::create_dir_all(sandbox.crontray("logs")).unwrap();
    symlink(&target, sandbox.crontray("logs/crontray.log")).unwrap();

    let (state, _app) = warnings_at_startup(&sandbox, "state");

    let expected = "AppWarning { kind: UnsafeFile, subject: File(DiagnosticLog) }";
    assert!(state.contains(expected), "{state}");
    assert_eq!(fs::read_to_string(&target).unwrap(), "mine");
    assert_eq!(fs::metadata(&target).unwrap().mode() & 0o7777, 0o644);
}

/// A file descriptor limit is the one way to make the real executable fail after
/// its logging has started. Which limit does that depends on what the test
/// process passes on, so the limits are tried from below.
#[test]
fn ct_fnd_18_runtime_failure_is_logged_and_explained() {
    for limit in 4..128 {
        let sandbox = Sandbox::new();
        let mut command = sandbox.command("/bin/sh", &sandbox.no_bus());
        command.args(["-c", "ulimit -n \"$1\" && exec \"$2\"", "sh"]);
        command.arg(limit.to_string()).arg(BINARY);
        let mut app = sandbox.spawn(command);

        wait_for("the process to end or start", || {
            app.child.try_wait().unwrap().is_some() || sandbox.log().contains("Crontray started")
        });
        assert!(
            !sandbox.log().contains("Crontray started"),
            "no limit up to {limit} made the runtime fail after logging started"
        );
        let log = sandbox.log();
        if !log.contains("error.kind=\"RuntimeInit\"") {
            continue;
        }

        assert_eq!(app.wait().code(), Some(1));
        let stderr = app.stderr();
        assert!(
            stderr.contains("the application runtime cannot be started: Too many open files"),
            "{stderr}"
        );
        assert!(stderr.contains("(os error 24)"), "{stderr}");
        assert!(!log.contains("os error"), "{log}");
        return;
    }
    panic!("no limit made the runtime fail");
}

/// `script` of util-linux gives the executable a terminal.
#[test]
fn ct_fnd_08_events_are_also_written_to_a_terminal() {
    let sandbox = Sandbox::new();
    let mut command = sandbox.command("/usr/bin/script", &sandbox.no_bus());
    command
        .env("SHELL", "/bin/sh")
        .args(["-qfec", &format!("exec '{BINARY}'"), "/dev/null"]);
    // Its input stays open, or it would end the session at once.
    let mut script = sandbox.spawn_with_input(command, Stdio::piped());

    wait_for("the event on the terminal", || {
        script.stdout().contains("Crontray started")
    });

    // Closing the terminal hangs the application up.
    script.child.kill().unwrap();
    script.wait();
    wait_for("Crontray to end", || {
        let lock = fs::File::open(sandbox.crontray("crontray.lock")).unwrap();
        lock.try_lock().is_ok()
    });
}

/// What must stay as it was: the entry itself, and what a link leads to.
fn snapshot(path: &Path) -> (u32, u32, Option<PathBuf>, Option<Vec<u8>>, Vec<OsString>) {
    let found = fs::symlink_metadata(path).unwrap();
    let mut entries: Vec<OsString> = fs::read_dir(path)
        .into_iter()
        .flatten()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    entries.sort();

    (
        found.mode(),
        found.uid(),
        fs::read_link(path).ok(),
        fs::read(path).ok(),
        entries,
    )
}

/// Runs Crontray as `role`, or the real executable, and asserts that it stops
/// at startup, saying that `object` cannot be used for `reason`.
fn assert_no_start(sandbox: &Sandbox, role: Option<&str>, object: &Path, reason: &str) {
    let before = snapshot(object);

    let mut app = match role {
        Some(role) => sandbox.helper(role),
        None => sandbox.launch(&sandbox.no_bus()),
    };
    let status = app.wait();

    let stderr = app.stderr();
    assert_eq!(status.code(), Some(1), "{stderr}");
    let sentence = stderr
        .lines()
        .find(|line| line.starts_with("Crontray cannot start: "))
        .unwrap_or_else(|| panic!("no reason given: {stderr}"));
    let named = format!("{} cannot be used", object.display());
    assert!(sentence.contains(&named), "{sentence}");
    assert!(sentence.contains(reason), "{sentence}");
    let event = stderr
        .lines()
        .find(|line| line.contains("startup failed"))
        .unwrap_or_else(|| panic!("no event: {stderr}"));
    assert!(event.contains("error.kind=\"InstanceCheck\""), "{event}");
    assert!(!event.contains(sandbox.home().to_str().unwrap()), "{event}");
    assert_eq!(snapshot(object), before);
}

#[test]
fn ct_fnd_32_no_start_without_lock() {
    // The Crontray directory owned by another user.
    let sandbox = Sandbox::new();
    let root = sandbox.home().join(".crontray");
    fs::create_dir(&root).unwrap();
    fs::set_permissions(&root, fs::Permissions::from_mode(0o755)).unwrap();
    assert_no_start(
        &sandbox,
        Some("other-user"),
        &root,
        "belongs to another user",
    );

    // The Crontray directory a link to another directory.
    let sandbox = Sandbox::new();
    let target = sandbox.home().join("elsewhere");
    fs::create_dir(&target).unwrap();
    fs::set_permissions(&target, fs::Permissions::from_mode(0o755)).unwrap();
    let root = sandbox.home().join(".crontray");
    symlink(&target, &root).unwrap();
    let before = snapshot(&target);
    assert_no_start(&sandbox, None, &root, "it is a link");
    assert_eq!(snapshot(&target), before);

    // The lock file a link to another file.
    let sandbox = Sandbox::new();
    let target = sandbox.home().join("notes");
    write_private(&target, "mine", 0o644);
    fs::create_dir(sandbox.home().join(".crontray")).unwrap();
    symlink(&target, sandbox.crontray("crontray.lock")).unwrap();
    let before = snapshot(&target);
    assert_no_start(
        &sandbox,
        None,
        &sandbox.crontray("crontray.lock"),
        "it is a link",
    );
    assert_eq!(snapshot(&target), before);
    assert!(!sandbox.crontray("logs/crontray.log").exists());

    // The lock file a file that cannot be opened.
    let sandbox = Sandbox::new();
    let lock = sandbox.crontray("crontray.lock");
    write_private(&lock, "", 0o000);
    assert_no_start(&sandbox, None, &lock, "Permission denied");
}

#[test]
fn ct_fnd_32_no_start_without_a_directory() {
    let sandbox = Sandbox::new();
    fs::set_permissions(sandbox.home(), fs::Permissions::from_mode(0o500)).unwrap();

    let mut app = sandbox.launch(&sandbox.no_bus());
    let status = app.wait();
    fs::set_permissions(sandbox.home(), fs::Permissions::from_mode(0o700)).unwrap();

    let stderr = app.stderr();
    assert_eq!(status.code(), Some(1), "{stderr}");
    let root = sandbox.home().join(".crontray");
    let named = format!("{} cannot be used", root.display());
    assert!(stderr.contains(&named), "{stderr}");
    assert!(stderr.contains("Permission denied"), "{stderr}");
    assert!(!root.exists());
}

/// How long Crontray has to take a lost lock again.
const RELOCK_LIMIT: Duration = Duration::from_secs(2);
/// How long it has to close when it cannot.
const CLOSING_LIMIT: Duration = Duration::from_secs(5);

/// Whether `running` holds a lock on the file at `path`. Read from the kernel,
/// because trying the lock here could take it away from Crontray.
fn holds_lock(running: &Running, path: &Path) -> bool {
    let Ok(file) = fs::symlink_metadata(path) else {
        return false;
    };
    let pid = running.child.id().to_string();
    let inode = file.ino().to_string();

    fs::read_to_string("/proc/locks")
        .unwrap()
        .lines()
        .any(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            fields.get(4) == Some(&pid.as_str())
                && fields.get(5).and_then(|file| file.rsplit(':').next()) == Some(inode.as_str())
        })
}

fn wait_to_hold_the_lock(sandbox: &Sandbox, running: &mut Running) {
    let start = Instant::now();
    wait_for("the lock to be taken again", || {
        running.assert_alive();
        holds_lock(running, &sandbox.crontray("crontray.lock"))
    });
    assert!(start.elapsed() < RELOCK_LIMIT, "{:?}", start.elapsed());
}

/// Starts Crontray with `start` in a new sandbox, again until it watches its
/// lock. A user has few inotify instances, shared with the desktop and the
/// other tests, and without one Crontray looks at its lock every second
/// instead, which CT-FND-37 covers.
fn watched(start: impl Fn(&Sandbox) -> Running) -> (Sandbox, Running) {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let sandbox = Sandbox::new();
        let running = start(&sandbox);
        if running.watches() {
            return (sandbox, running);
        }
        assert!(Instant::now() < deadline, "no inotify instance was free");
        thread::sleep(Duration::from_millis(20));
    }
}

fn watched_binary() -> (Sandbox, Running) {
    watched(|sandbox| sandbox.launch_ready(&sandbox.no_bus()))
}

fn watched_helper(role: &str) -> (Sandbox, Running) {
    watched(|sandbox| sandbox.helper_ready(role))
}

fn delete_lock(sandbox: &Sandbox) {
    fs::remove_file(sandbox.crontray("crontray.lock")).unwrap();
}

fn replace_lock(sandbox: &Sandbox) {
    let other = sandbox.home().join("other");
    write_private(&other, "", 0o600);
    fs::rename(other, sandbox.crontray("crontray.lock")).unwrap();
}

/// The log lines that report a lock that was lost and taken again.
fn lost_lock_reports(sandbox: &Sandbox) -> usize {
    sandbox
        .log()
        .lines()
        .filter(|line| {
            line.contains("error.kind=\"LockFileLost\"") && line.contains("source=\"lock file\"")
        })
        .count()
}

#[test]
fn ct_fnd_34_lost_lock_file_taken_again() {
    for change in [delete_lock, replace_lock] {
        let (sandbox, mut app) = watched_helper("follow-state");
        assert!(holds_lock(&app, &sandbox.crontray("crontray.lock")));

        change(&sandbox);

        wait_to_hold_the_lock(&sandbox, &mut app);
        let expected = "AppWarning { kind: LockFileLost, subject: File(InstanceLock) }";
        wait_for("the warning", || {
            fs::read_to_string(sandbox.path("state")).is_ok_and(|state| state.contains(expected))
                && lost_lock_reports(&sandbox) == 1
        });
        let mut second = sandbox.launch(&sandbox.no_bus());
        assert_eq!(second.wait().code(), Some(0), "{}", second.stderr());
        assert_eq!(second.stdout(), "Crontray is already running.\n");
        let (status, took) = choose_exit(&sandbox, &mut app);
        assert_prompt_exit("exit after a lost lock", status, took, 0);
    }
}

#[test]
fn ct_fnd_34_a_lock_file_lost_twice_is_taken_twice() {
    let (sandbox, mut app) = watched_binary();

    for reports in 1..=2 {
        delete_lock(&sandbox);

        wait_to_hold_the_lock(&sandbox, &mut app);
        wait_for("the warning", || lost_lock_reports(&sandbox) == reports);
    }

    terminate(&mut app);
}

#[test]
fn ct_fnd_34_other_files_of_the_directory_raise_no_warning() {
    let (sandbox, mut app) = watched_binary();
    let other = sandbox.crontray("settings.toml.crontray-tmp");
    fs::write(&other, "").unwrap();
    fs::rename(&other, sandbox.crontray("settings.toml")).unwrap();
    fs::remove_file(sandbox.crontray("settings.toml")).unwrap();
    fs::create_dir(sandbox.crontray("more")).unwrap();
    fs::remove_dir(sandbox.crontray("more")).unwrap();

    // Changes are handled in order, so this one comes after all of those.
    delete_lock(&sandbox);
    wait_to_hold_the_lock(&sandbox, &mut app);
    wait_for("the warning", || lost_lock_reports(&sandbox) > 0);

    terminate(&mut app);
    assert_eq!(lost_lock_reports(&sandbox), 1, "{}", sandbox.log());
}

#[test]
fn ct_fnd_34_blocked_workers_do_not_stop_the_watch() {
    let (sandbox, mut app) = watched_helper("blocked-workers");

    delete_lock(&sandbox);

    wait_to_hold_the_lock(&sandbox, &mut app);
    let (status, took) = choose_exit(&sandbox, &mut app);
    assert_prompt_exit("exit with blocked workers", status, took, 0);
}

fn delete_directory(sandbox: &Sandbox) {
    // A lock file taken again in the middle of this leaves the directory not
    // empty; it is then removed once more.
    wait_for("the directory to be removed", || {
        let _ = fs::remove_dir_all(sandbox.crontray(""));
        !sandbox.crontray("").exists()
    });
}

fn move_directory(sandbox: &Sandbox) {
    fs::rename(sandbox.crontray(""), sandbox.home().join("moved")).unwrap();
}

/// Puts a lock file that is already locked, as by another Crontray, in place of
/// the lock file. The lock lasts as long as the returned file.
fn lock_by_another(sandbox: &Sandbox) -> fs::File {
    let other = sandbox.home().join("other");
    write_private(&other, "", 0o600);
    let file = fs::File::open(&other).unwrap();
    file.try_lock().unwrap();
    fs::rename(other, sandbox.crontray("crontray.lock")).unwrap();
    file
}

/// Waits for the process to close on its own and returns what it said.
fn wait_to_close(running: &mut Running, start: Instant) -> String {
    let (status, took) = running.end(start);

    let stderr = running.stderr();
    assert_eq!(status.code(), Some(1), "{stderr}");
    assert!(took < CLOSING_LIMIT, "{took:?}");
    stderr
}

/// [`wait_to_close`] for a helper whose waiting history must have been saved.
fn assert_closes(sandbox: &Sandbox, running: &mut Running, start: Instant) -> String {
    let stderr = wait_to_close(running, start);

    assert_eq!(
        fs::read_to_string(sandbox.path("history")).unwrap(),
        "backup finished\n"
    );
    assert!(!stderr.contains("history was not saved"), "{stderr}");
    stderr
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum History {
    Saved,
    /// Not written, as the history log belongs to another Crontray.
    LeftAlone,
}

#[test]
fn ct_fnd_35_closes_without_lock() {
    type Event = fn(&Sandbox) -> Option<fs::File>;
    let events: [(Event, &str, &str, History); 3] = [
        (
            |sandbox| {
                delete_directory(sandbox);
                None
            },
            "",
            "was deleted or moved",
            History::Saved,
        ),
        (
            |sandbox| {
                move_directory(sandbox);
                None
            },
            "",
            "was deleted or moved",
            History::Saved,
        ),
        (
            |sandbox| Some(lock_by_another(sandbox)),
            "crontray.lock",
            "another Crontray has locked it",
            History::LeftAlone,
        ),
    ];

    for (event, object, reason, history) in events {
        let (sandbox, mut app) = watched_helper("saves");
        let object = if object.is_empty() {
            sandbox.home().join(".crontray")
        } else {
            sandbox.crontray(object)
        };

        let start = Instant::now();
        let _other = event(&sandbox);
        let stderr = match history {
            History::Saved => assert_closes(&sandbox, &mut app, start),
            History::LeftAlone => {
                let stderr = wait_to_close(&mut app, start);
                assert!(!sandbox.path("history").exists(), "{stderr}");
                assert!(stderr.contains("history was not saved"), "{stderr}");
                assert!(sandbox.log().contains("history was not saved"));
                stderr
            }
        };

        let sentence = stderr
            .lines()
            .find(|line| line.starts_with("Crontray is closing: "))
            .unwrap_or_else(|| panic!("no reason given: {stderr}"));
        assert!(sentence.contains(object.to_str().unwrap()), "{sentence}");
        assert!(sentence.contains(reason), "{sentence}");
    }
}

#[test]
fn ct_fnd_35_without_waiting_history_says_nothing_about_it() {
    let (sandbox, mut app) = watched_binary();

    let start = Instant::now();
    let _other = lock_by_another(&sandbox);
    let stderr = wait_to_close(&mut app, start);

    assert!(
        stderr.contains("another Crontray has locked it"),
        "{stderr}"
    );
    assert!(!stderr.contains("history"), "{stderr}");
    assert!(!sandbox.log().contains("history"), "{}", sandbox.log());
}

#[test]
fn ct_fnd_35_closes_when_the_new_lock_file_cannot_be_used() {
    let (sandbox, mut app) = watched_helper("saves");
    let target = sandbox.home().join("notes");
    write_private(&target, "mine", 0o644);
    let link = sandbox.home().join("link");
    symlink(&target, &link).unwrap();

    let start = Instant::now();
    fs::rename(link, sandbox.crontray("crontray.lock")).unwrap();
    let stderr = assert_closes(&sandbox, &mut app, start);

    assert!(stderr.contains("it is a link"), "{stderr}");
    assert_eq!(fs::read_to_string(&target).unwrap(), "mine");
    assert_eq!(fs::metadata(&target).unwrap().mode() & 0o7777, 0o644);
    let log = sandbox.log();
    assert!(log.contains("error.kind=\"LockNotRetaken\""), "{log}");
    assert!(!log.contains(sandbox.home().to_str().unwrap()), "{log}");
}

#[test]
fn ct_fnd_35_closes_with_a_stuck_standard_error() {
    let (sandbox, mut app) = watched(|sandbox| {
        link_the_log(sandbox);
        let command = sandbox.helper_command("disk-full,blocked-workers");
        let mut app = sandbox.spawn_stuck(command, &[Stream::Stderr]);
        wait_for("the helper to be ready", || {
            app.assert_alive();
            sandbox.path("ready").exists()
        });
        app
    });

    let start = Instant::now();
    move_directory(&sandbox);
    let (status, took) = app.end(start);

    assert_prompt_exit("closing with a stuck stderr", status, took, 1);
}

#[test]
fn ct_fnd_37_lock_kept_without_notifications() {
    // Its lock file is deleted.
    let sandbox = Sandbox::new();
    let mut app = sandbox.helper_ready("no-notifications");
    assert!(!app.watches());

    delete_lock(&sandbox);

    wait_to_hold_the_lock(&sandbox, &mut app);
    wait_for("the warning", || lost_lock_reports(&sandbox) == 1);
    let (status, took) = choose_exit(&sandbox, &mut app);
    assert_prompt_exit("exit while polling", status, took, 0);

    // The Crontray directory is moved elsewhere.
    let sandbox = Sandbox::new();
    let mut app = sandbox.helper_ready("no-notifications,saves");
    assert!(!app.watches());

    let start = Instant::now();
    move_directory(&sandbox);
    let stderr = assert_closes(&sandbox, &mut app, start);

    assert!(stderr.contains("was deleted or moved"), "{stderr}");
}
