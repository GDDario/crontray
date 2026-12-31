//! Activation through a named pipe. The lock needs no watch: its file is held
//! without letting anyone delete or rename it.
#![allow(unsafe_code)]

use std::{
    fs::{File, OpenOptions},
    io::{self, Write},
    mem::{self, ManuallyDrop},
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use tokio::{
    io::AsyncReadExt,
    net::windows::named_pipe::{NamedPipeServer, ServerOptions},
    sync::mpsc,
};
use windows::Win32::{
    Foundation::{ERROR_PIPE_BUSY, HANDLE},
    Storage::FileSystem::SECURITY_IDENTIFICATION,
    System::Pipes::GetNamedPipeServerProcessId,
    UI::WindowsAndMessaging::AllowSetForegroundWindow,
};

use super::LockEvent;
use crate::app::{
    events::AppCommand,
    lifecycle::{StopSignal, within},
    paths::PrivateDirs,
};

/// For the whole exchange of a second launch, which must end within 2 s.
const ACTIVATE_TIMEOUT: Duration = Duration::from_secs(1);
/// Between two attempts while the running instance serves another launch.
const BUSY_WAIT: Duration = Duration::from_millis(20);
/// For a connected launch to say what it wants.
const READ_TIMEOUT: Duration = Duration::from_secs(1);
/// What a second launch sends. Its content has no meaning.
const REQUEST: &[u8] = b"a";

/// Nothing to watch.
pub(in crate::app) struct LockWatch;

impl LockWatch {
    pub(in crate::app) fn new(_dirs: &PrivateDirs, _notified: bool) -> Self {
        Self
    }

    /// Keeps the lock and its directory until the process ends.
    pub(super) fn start(
        self,
        _held: ManuallyDrop<File>,
        dirs: Arc<PrivateDirs>,
        events: mpsc::UnboundedSender<LockEvent>,
    ) -> io::Result<()> {
        mem::forget(dirs);
        // A closed channel would mean that the watch has failed.
        mem::forget(events);

        Ok(())
    }
}

/// One name for each lock, so that whoever holds the lock is who answers.
fn pipe_name(dirs: &PrivateDirs) -> String {
    let lock = dirs.unique_name();

    format!(r"\\.\pipe\io.github.gddario.Crontray.{lock}")
}

/// Answers later launches until told to stop. Without a pipe, Crontray runs on
/// and only cannot be brought forward.
pub(in crate::app) async fn serve_activation(
    dirs: Arc<PrivateDirs>,
    commands: mpsc::Sender<AppCommand>,
    mut stop: StopSignal,
) {
    let served = async {
        let mut pipe = listen(&pipe_name(&dirs))?;
        tracing::info!(source = "activation pipe", "activation name taken");
        serve(&mut pipe, &commands).await
    };
    let result: io::Result<()> = tokio::select! {
        () = stop.stopped() => return,
        result = served => result,
    };
    if result.is_err() {
        tracing::warn!(source = "activation pipe", "activation pipe cannot be used");
    }
}

/// Fails if the name is taken. Others than the user cannot write to it, which
/// is the default for a pipe.
fn listen(name: &str) -> io::Result<NamedPipeServer> {
    ServerOptions::new()
        .access_outbound(false)
        .first_pipe_instance(true)
        .reject_remote_clients(true)
        .max_instances(1)
        .create(name)
}

/// Returns only when the pipe fails.
async fn serve(pipe: &mut NamedPipeServer, commands: &mpsc::Sender<AppCommand>) -> io::Result<()> {
    loop {
        // Fails for a client that has already left again.
        if pipe.connect().await.is_ok() {
            let mut request = [0; REQUEST.len()];
            let read = tokio::time::timeout(READ_TIMEOUT, pipe.read_exact(&mut request)).await;
            if matches!(read, Ok(Ok(_))) {
                // A full queue already holds a request that does the same.
                let _ = commands.try_send(AppCommand::Activate);
            }
        }
        pipe.disconnect()?;
    }
}

/// Asks the running instance to come forward, giving up silently.
pub(in crate::app) fn request_activation(dirs: &PrivateDirs) {
    let name = pipe_name(dirs);
    let deadline = Instant::now() + ACTIVATE_TIMEOUT;
    // A thread of its own bounds even a step that blocks instead of waiting.
    within(deadline, move || request(&name, deadline));
}

fn request(name: &str, deadline: Instant) -> io::Result<()> {
    let busy = Some(ERROR_PIPE_BUSY.0 as i32);
    let mut pipe = loop {
        let opened = OpenOptions::new()
            .write(true)
            // Whoever has the pipe learns who the user is, and cannot act as
            // the user.
            .security_qos_flags(SECURITY_IDENTIFICATION.0)
            .open(name);
        match opened {
            Err(error) if error.raw_os_error() == busy && Instant::now() < deadline => {
                thread::sleep(BUSY_WAIT);
            }
            opened => break opened?,
        }
    };
    let_come_forward(&pipe);

    pipe.write_all(REQUEST)
}

/// Windows lets only the program that the user works with open a window in front
/// of the others. That is this launch, which passes it on.
fn let_come_forward(pipe: &File) {
    let mut process = 0;
    // SAFETY: the handle is open for as long as `pipe`, and `process` receives
    // the result. Without it the window opens behind, which is no error.
    unsafe {
        if GetNamedPipeServerProcessId(HANDLE(pipe.as_raw_handle()), &mut process).is_ok() {
            let _ = AllowSetForegroundWindow(process);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn every_request_is_passed_on_and_the_name_is_taken_once() {
        let name = format!(r"\\.\pipe\crontray-test-{}", std::process::id());
        let mut pipe = listen(&name).unwrap();
        let (commands, mut received) = mpsc::channel(8);
        tokio::spawn(async move { serve(&mut pipe, &commands).await });

        for _ in 0..3 {
            let name = name.clone();
            let deadline = Instant::now() + Duration::from_secs(5);
            let sent = tokio::task::spawn_blocking(move || request(&name, deadline)).await;
            sent.unwrap().unwrap();
            assert_eq!(received.recv().await, Some(AppCommand::Activate));
        }

        assert!(listen(&name).is_err());
    }

    #[test]
    fn without_a_running_instance_the_request_ends_at_once() {
        let start = Instant::now();

        let sent = request(r"\\.\pipe\crontray-test-nobody", start + ACTIVATE_TIMEOUT);

        assert!(sent.is_err());
        assert!(start.elapsed() < ACTIVATE_TIMEOUT);
    }
}
