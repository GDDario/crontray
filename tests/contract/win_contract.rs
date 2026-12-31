//! Contract scenarios of the lifecycle on Windows: a second launch and exit.
//!
//! The running Crontray is this test binary started again (see [`helper`]),
//! without the tray and the scheduler, and with a temporary home.
#![cfg(target_os = "windows")]

use std::{
    env, fs,
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::{Child, Command, ExitStatus, Stdio},
    thread,
    time::{Duration, Instant},
};

use crontray::app::{self, events::AppCommand, paths::ProcessEnv};
use tempfile::TempDir;

const BINARY: &str = env!("CARGO_BIN_EXE_crontray");
const HELPER: &str = "CRONTRAY_TEST_HELPER";
const READY: &str = "helper is ready";
/// Only bounds how long a test waits before failing.
const PATIENCE: Duration = Duration::from_secs(20);
const EXIT_LIMIT: Duration = Duration::from_secs(3);
const SECOND_LAUNCH_LIMIT: Duration = Duration::from_secs(2);

/// Not a test of its own: Crontray, which exits when standard input ends.
#[test]
#[ignore = "started by the other tests"]
fn helper() {
    // Also selected by `cargo test -- --ignored`, with nothing to do.
    if env::var_os(HELPER).is_none() {
        return;
    }

    let status = app::launch(&ProcessEnv, None, |app| {
        let commands = app.commands.clone();
        thread::spawn(move || {
            println!("\n{READY}");
            let _ = std::io::stdin().read_to_end(&mut Vec::new());
            commands.blocking_send(AppCommand::Exit).unwrap();
        });
    });
    std::process::exit(status.into());
}

/// A running Crontray, which does not outlive its test.
struct Running(Child);

impl Running {
    fn start(home: &Path) -> Self {
        let mut child = Command::new(env::current_exe().unwrap())
            .args(["--ignored", "--exact", "--nocapture", "helper"])
            .env(HELPER, "1")
            .env("USERPROFILE", home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        let running = Self(child);
        let ready = output.lines().any(|line| line.unwrap() == READY);
        assert!(ready, "the helper did not start");

        running
    }

    fn is_running(&mut self) -> bool {
        self.0.try_wait().unwrap().is_none()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// How `child` ended, and how long that took.
fn wait(child: &mut Child) -> (ExitStatus, Duration) {
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            return (status, start.elapsed());
        }
        assert!(start.elapsed() < PATIENCE, "the process did not end");
        thread::sleep(Duration::from_millis(5));
    }
}

fn log(home: &TempDir) -> String {
    fs::read_to_string(home.path().join(".crontray/logs/crontray.log")).unwrap_or_default()
}

fn wait_for_log(home: &TempDir, text: &str) {
    let start = Instant::now();
    while !log(home).contains(text) {
        assert!(start.elapsed() < PATIENCE, "no {text:?} in {}", log(home));
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn ct_win_17_second_launch_activates() {
    let home = tempfile::tempdir().unwrap();
    let mut first = Running::start(home.path());
    wait_for_log(&home, "activation name taken");

    let mut second = Command::new(BINARY)
        .env("USERPROFILE", home.path())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let (status, took) = wait(&mut second);

    assert_eq!(status.code(), Some(0));
    assert!(took <= SECOND_LAUNCH_LIMIT, "{took:?}");
    let mut said = String::new();
    let mut output = second.stdout.take().unwrap();
    output.read_to_string(&mut said).unwrap();
    assert_eq!(said, "Crontray is already running.\n");
    wait_for_log(&home, "activation requested");
    assert!(first.is_running());
}

#[test]
fn ct_win_18_exit_within_budget() {
    let home = tempfile::tempdir().unwrap();
    let mut running = Running::start(home.path());

    let mut input = running.0.stdin.take().unwrap();
    input.flush().unwrap();
    drop(input);
    let (status, took) = wait(&mut running.0);

    assert_eq!(status.code(), Some(0));
    assert!(took <= EXIT_LIMIT, "{took:?}");
    assert!(log(&home).contains("Crontray started"));
}
