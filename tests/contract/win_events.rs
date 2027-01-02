//! The history of a real Task Scheduler, from the switch to the results.
//!
//! It turns on task history, and registers and runs tasks, so it does nothing
//! unless [`ALLOWED`] is set. It needs an administrator, as the CI runner is.
#![cfg(target_os = "windows")]

use std::{
    env,
    path::Path,
    process::{Child, Command},
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};

use crontray::{
    admin::{TaskHistorySwitch, windows::WindowsTaskHistory},
    core::{clock::SystemClock, ids::UuidV7Generator},
    monitor::{
        engine::{self, EngineDeps},
        events::Candidate,
        state::MonitorSnapshot,
    },
    scheduler::{
        capabilities::{Capability, Support},
        models::{
            Availability, ExecutionResult, FailureReason, Origin, SchedulerKind, SkipReason,
            TaskExecution, TaskStatus,
        },
        windows::{
            ChannelStatus, ComTaskScheduler, EventChannel, OperationalChannel,
            TaskSchedulerProvider, task_id,
        },
    },
};
use jiff::tz::TimeZone;
use tokio_util::sync::CancellationToken;

const ALLOWED: &str = "CRONTRAY_TEST_CHANGES_SYSTEM";
const BINARY: &str = env!("CARGO_BIN_EXE_crontray");
const FOLDER: &str = r"\CrontrayTest\";
/// Only bounds how long the test waits before failing.
const PATIENCE: Duration = Duration::from_secs(60);

fn powershell(script: &str) {
    let status = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command"])
        .arg(format!("$ErrorActionPreference = 'Stop'; {script}"))
        .status()
        .unwrap();
    assert!(status.success(), "{script}");
}

fn set_history(on: bool) {
    let status = Command::new("wevtutil")
        .args(["set-log", "Microsoft-Windows-TaskScheduler/Operational"])
        .args([&format!("/enabled:{on}"), "/quiet:true"])
        .status()
        .unwrap();
    assert!(status.success());
}

fn wait_until(what: &str, mut is_so: impl FnMut() -> bool) {
    let start = Instant::now();
    while !is_so() {
        assert!(start.elapsed() < PATIENCE, "{what}");
        thread::sleep(Duration::from_millis(100));
    }
}

/// Tasks of the system account, which needs no one to be signed in.
struct Tasks;

impl Tasks {
    fn register() -> Self {
        for (name, program, arguments) in [
            ("ok", "cmd.exe", "/c exit 0"),
            ("fails", "cmd.exe", "/c exit 3"),
            ("missing", r"C:\no\such\program.exe", "x"),
            ("long", "ping.exe", "-n 120 127.0.0.1"),
        ] {
            powershell(&format!(
                "$action = New-ScheduledTaskAction -Execute '{program}' -Argument '{arguments}'; \
                 $settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries; \
                 Register-ScheduledTask -TaskPath '{FOLDER}' -TaskName '{name}' -Action $action \
                 -Settings $settings -User SYSTEM -Force | Out-Null"
            ));
        }
        Self
    }

    fn run(&self, name: &str) {
        powershell(&format!(
            "Start-ScheduledTask -TaskPath '{FOLDER}' -TaskName '{name}'"
        ));
    }

    fn stop(&self, name: &str) {
        powershell(&format!(
            "Stop-ScheduledTask -TaskPath '{FOLDER}' -TaskName '{name}'"
        ));
    }
}

impl Drop for Tasks {
    fn drop(&mut self) {
        let _ = Command::new("powershell")
            .args(["-NoProfile", "-Command"])
            .arg(format!(
                "Get-ScheduledTask -TaskPath '{FOLDER}' | Unregister-ScheduledTask -Confirm:$false"
            ))
            .status();
    }
}

/// The monitor as the application runs it, without the tray.
struct Monitor {
    shown: Arc<Mutex<MonitorSnapshot>>,
    candidates: mpsc::Receiver<Candidate>,
    cancel: CancellationToken,
}

impl Monitor {
    fn start() -> Self {
        let shown = Arc::new(Mutex::new(MonitorSnapshot::default()));
        let (sender, candidates) = mpsc::channel();
        let cancel = CancellationToken::new();
        let (published, stop) = (shown.clone(), cancel.clone());
        let deps = EngineDeps {
            providers: vec![Arc::new(TaskSchedulerProvider::new(
                Arc::new(ComTaskScheduler::default()),
                Arc::new(OperationalChannel),
                TimeZone::system,
            ))],
            clock: Arc::new(SystemClock),
            ids: Arc::new(UuidV7Generator),
            publish: Box::new(move |monitor| *published.lock().unwrap() = monitor),
            notify: Box::new(move |candidate| {
                let _ = sender.send(candidate);
            }),
        };
        thread::spawn(move || {
            let runtime = tokio::runtime::Runtime::new().unwrap();
            let (_requests, received) = tokio::sync::mpsc::channel(1);
            runtime.block_on(engine::run(deps, received, stop));
        });
        let monitor = Self {
            shown,
            candidates,
            cancel,
        };
        wait_until("runs are not observed from events", || {
            let shown = monitor.shown.lock().unwrap();
            let provider = shown.providers.get(&SchedulerKind::WindowsTaskScheduler);
            let capabilities = provider.and_then(|provider| provider.capabilities.as_ref());
            !shown.tasks.is_empty()
                && capabilities.is_some_and(|capabilities| {
                    *capabilities.support(Capability::Completed) == Support::Event
                })
        });

        monitor
    }

    fn runs(&self, name: &str) -> Vec<TaskExecution> {
        let id = task_id(&format!("{FOLDER}{name}")).unwrap();
        let shown = self.shown.lock().unwrap();
        let view = shown.tasks.iter().find(|view| view.entry.task.id == id);
        view.map(|view| view.entry.executions.clone())
            .unwrap_or_default()
    }

    /// The only run of `name`, once `is_so`.
    fn run(&self, name: &str, is_so: impl Fn(&TaskExecution) -> bool) -> TaskExecution {
        wait_until(name, || self.runs(name).iter().any(&is_so));
        let runs = self.runs(name);
        assert_eq!(runs.len(), 1, "{runs:?}");
        runs[0].clone()
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

struct Program(Child);

impl Program {
    fn start(home: &Path) -> Self {
        let child = Command::new(BINARY).env("USERPROFILE", home).spawn();
        Self(child.unwrap())
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn code(run: &TaskExecution) -> Option<u32> {
    run.scheduler_result.known().map(|result| result.code)
}

#[test]
#[ignore = "turns on task history and runs tasks, if CRONTRAY_TEST_CHANGES_SYSTEM is set"]
fn task_history_of_a_real_system() {
    if env::var_os(ALLOWED).is_none() {
        return;
    }
    let is_on = || OperationalChannel.status() == ChannelStatus::Enabled;
    assert!(WindowsTaskHistory.is_elevated());

    // The tool that the tray menu starts.
    set_history(false);
    assert!(!is_on());
    WindowsTaskHistory.turn_on().unwrap();
    assert!(is_on());

    // Started as administrator, the program does it by itself.
    set_history(false);
    let home = tempfile::tempdir().unwrap();
    let program = Program::start(home.path());
    wait_until("the program did not turn it on", is_on);
    drop(program);

    let tasks = Tasks::register();
    let monitor = Monitor::start();
    let ended = |run: &TaskExecution| !run.is_in_progress();

    tasks.run("ok");
    let ok = monitor.run("ok", ended);
    assert!(
        matches!(ok.result(), ExecutionResult::ConfirmedSuccess(_)),
        "{ok:?}"
    );
    assert!(matches!(ok.started_at, Availability::Known(_)), "{ok:?}");
    assert!(matches!(ok.finished_at, Availability::Known(_)), "{ok:?}");
    assert!(!ok.is_inconsistent(), "{ok:?}");

    tasks.run("fails");
    let fails = monitor.run("fails", ended);
    let failed = ExecutionResult::Failed(FailureReason::SchedulerReported);
    assert_eq!(fails.result(), failed, "{fails:?}");
    assert_eq!(code(&fails), Some(3));

    // Only the event of the failure is of interest, not that of the tool.
    let _ = Command::new("schtasks")
        .args(["/run", "/tn", &format!("{FOLDER}missing")])
        .status();
    let missing = monitor.run("missing", ended);
    let not_started = ExecutionResult::Failed(FailureReason::LaunchFailed);
    assert_eq!(missing.result(), not_started, "{missing:?}");

    tasks.run("long");
    monitor.run("long", TaskExecution::is_in_progress);
    tasks.run("long");
    let skipped = ExecutionResult::Skipped(SkipReason::AlreadyRunning);
    wait_until("the second launch is not skipped", || {
        monitor
            .runs("long")
            .iter()
            .any(|run| run.result() == skipped)
    });
    tasks.stop("long");
    wait_until("the long run is not stopped", || {
        let runs = monitor.runs("long");
        runs.iter()
            .any(|run| run.result() == ExecutionResult::Stopped)
    });
    assert_eq!(monitor.runs("long").len(), 2);

    // Both failures, and nothing else of these tasks.
    let told: Vec<_> = monitor
        .candidates
        .try_iter()
        .filter_map(|candidate| match candidate {
            Candidate::Run(run) => Some(run.task_name),
            Candidate::Scheduler(_) => None,
        })
        .filter(|name| ["ok", "fails", "missing", "long"].contains(&name.as_str()))
        .collect();
    assert_eq!(told, ["fails", "missing"]);
    drop(monitor);

    // Another start reads the same from the past, and tells of nothing.
    let again = Monitor::start();
    for (name, result) in [
        ("ok", ok.result()),
        ("fails", failed),
        ("missing", not_started),
    ] {
        let run = again.run(name, ended);
        assert_eq!(run.result(), result, "{run:?}");
        assert_eq!(run.origin, Origin::Backfilled);
        assert!(code(&run).is_some());
    }
    assert!(again.runs("long").iter().all(ended));
    assert_eq!(again.runs("long").len(), 2, "{:?}", again.runs("long"));
    let id = task_id(&format!("{FOLDER}fails")).unwrap();
    let shown = again.shown.lock().unwrap();
    let view = shown.tasks.iter().find(|view| view.entry.task.id == id);
    assert_eq!(view.unwrap().status, TaskStatus::LastFailed);
    drop(shown);
    let told = again
        .candidates
        .try_iter()
        .filter(|candidate| matches!(candidate, Candidate::Run(run) if run.task == fails.task));
    assert_eq!(told.count(), 0);
}
