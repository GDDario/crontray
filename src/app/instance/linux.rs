//! The watch on the lock file, and activation over the D-Bus session bus.
//!
//! The name, path and interface are those `GtkApplication` uses, so that the
//! window toolkit can take this over unchanged.

use std::{
    collections::HashMap,
    ffi::OsStr,
    fs::File,
    io,
    mem::{self, ManuallyDrop},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use nix::{
    errno::Errno,
    sys::inotify::{AddWatchFlags, InitFlags, Inotify, InotifyEvent},
};
use tokio::sync::mpsc;
use zbus::{
    Connection, Proxy, connection,
    fdo::RequestNameFlags,
    proxy::MethodFlags,
    zvariant::{OwnedValue, Value},
};

use super::{InstanceError, InstanceLock, LockEvent, LockLoss};
use crate::app::{
    events::AppCommand,
    lifecycle::{StopSignal, within},
    paths::{AppFile, PrivateDirs},
    state::{AppWarning, AppWarningKind, WarningSubject},
};

const NAME: &str = "io.github.gddario.Crontray";
const OBJECT_PATH: &str = "/io/github/gddario/Crontray";
const INTERFACE: &str = "org.freedesktop.Application";
/// For taking the name. Startup does not wait for it.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// For the whole exchange of a second launch, which must end within 2 s.
const ACTIVATE_TIMEOUT: Duration = Duration::from_secs(1);
/// How often the lock is looked at without file notifications, as when the
/// user's inotify instances are used up. Polling because the system then offers
/// nothing that reports a change, and two instances must not run. A lost lock
/// has to be taken again within 2 s, and a look costs a few `stat` calls.
const POLL_INTERVAL: Duration = Duration::from_secs(1);

/// What a change in the Crontray directory asks for.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
enum Change {
    Nothing,
    /// The lock file may be another one, or none.
    LockFile,
    /// The directory itself is gone from where it was.
    Directory,
}

fn change(mask: AddWatchFlags, name: Option<&OsStr>) -> Change {
    let gone = AddWatchFlags::IN_DELETE_SELF
        | AddWatchFlags::IN_MOVE_SELF
        | AddWatchFlags::IN_UNMOUNT
        | AddWatchFlags::IN_IGNORED;
    if mask.intersects(gone) {
        Change::Directory
    // After an overflow, any change may have gone unreported.
    } else if mask.contains(AddWatchFlags::IN_Q_OVERFLOW)
        || name.is_some_and(|name| name == "crontray.lock")
    {
        Change::LockFile
    } else {
        Change::Nothing
    }
}

/// What tells when to look at the lock: an inotify watch on the Crontray
/// directory, which costs nothing until something there changes, or without one
/// the passing of [`POLL_INTERVAL`].
pub(in crate::app) struct LockWatch(Option<Inotify>);

impl LockWatch {
    /// `notified` is whether the system may be asked for notifications.
    pub(in crate::app) fn new(dirs: &PrivateDirs, notified: bool) -> Self {
        Self(notified.then(|| subscribe(dirs)).and_then(Result::ok))
    }

    /// Waits until there may be something to look at.
    fn next(&mut self) -> Change {
        let Some(inotify) = &self.0 else {
            thread::sleep(POLL_INTERVAL);
            return Change::LockFile;
        };
        match inotify.read_events() {
            Ok(read) => read.iter().map(classify).max().unwrap_or(Change::Nothing),
            Err(Errno::EINTR) => Change::Nothing,
            // Looks at once, for what the failed read did not report.
            Err(_) => {
                self.0 = None;
                Change::LockFile
            }
        }
    }

    /// Watches on a thread of its own, which blocked background work cannot
    /// stop, and which ends with the process.
    pub(super) fn start(
        self,
        held: ManuallyDrop<File>,
        dirs: Arc<PrivateDirs>,
        events: mpsc::UnboundedSender<LockEvent>,
    ) -> io::Result<()> {
        thread::Builder::new().spawn(move || self.run(held, &dirs, &events))?;

        Ok(())
    }

    fn run(
        mut self,
        mut held: ManuallyDrop<File>,
        dirs: &PrivateDirs,
        events: &mpsc::UnboundedSender<LockEvent>,
    ) {
        // Nothing is told once the application no longer listens.
        let tell = |event| drop(events.send(event));
        // Looked at once at the start, for what happened before the watch.
        let mut found = Change::LockFile;

        loop {
            if found == Change::Directory || (found == Change::LockFile && !dirs.is_at_its_path()) {
                let lost = LockLoss::Directory(dirs.path().into());
                return tell(LockEvent::Lost(lost));
            }
            if found == Change::LockFile && !dirs.is_lock_file(&held) {
                match InstanceLock::acquire(dirs) {
                    Ok(taken) => {
                        tell(LockEvent::Warning(LOCK_FILE_LOST));
                        if let Some(warning) = taken.warning() {
                            tell(LockEvent::Warning(warning));
                        }
                        // The old one is released only now that the new one is
                        // held.
                        let old = mem::replace(&mut held, taken.into_held());
                        drop(ManuallyDrop::into_inner(old));
                    }
                    // The held file was put back meanwhile: the lock found
                    // taken is this one.
                    Err(_) if dirs.is_lock_file(&held) => {}
                    Err(error) => return tell(LockEvent::Lost(not_retaken(dirs, error))),
                }
            }

            found = self.next();
        }
    }
}

fn subscribe(dirs: &PrivateDirs) -> io::Result<Inotify> {
    let inotify = Inotify::init(InitFlags::IN_CLOEXEC)?;
    // Only the entries that come and go: writing the files is no change.
    inotify.add_watch(
        dirs.path(),
        AddWatchFlags::IN_CREATE
            | AddWatchFlags::IN_DELETE
            | AddWatchFlags::IN_MOVED_FROM
            | AddWatchFlags::IN_MOVED_TO
            | AddWatchFlags::IN_DELETE_SELF
            | AddWatchFlags::IN_MOVE_SELF
            | AddWatchFlags::IN_ONLYDIR
            | AddWatchFlags::IN_DONT_FOLLOW,
    )?;

    Ok(inotify)
}

fn classify(event: &InotifyEvent) -> Change {
    change(event.mask, event.name.as_deref())
}

const LOCK_FILE_LOST: AppWarning = AppWarning {
    kind: AppWarningKind::LockFileLost,
    subject: WarningSubject::File(AppFile::InstanceLock),
};

fn not_retaken(dirs: &PrivateDirs, error: InstanceError) -> LockLoss {
    // The directory may have gone while the file was being opened.
    if !dirs.is_at_its_path() {
        return LockLoss::Directory(dirs.path().into());
    }
    let path = dirs.path_of(AppFile::InstanceLock);
    match error {
        InstanceError::AlreadyRunning(_) => LockLoss::Taken(path),
        InstanceError::Unusable(reason) | InstanceError::CannotCheck(reason) => {
            LockLoss::NotRetaken { path, reason }
        }
    }
}

/// The object a later launch calls.
struct Activation {
    commands: mpsc::Sender<AppCommand>,
}

#[zbus::interface(name = "org.freedesktop.Application")]
impl Activation {
    fn activate(&self, _platform_data: HashMap<String, OwnedValue>) {
        // A full queue already holds a request that does the same.
        let _ = self.commands.try_send(AppCommand::Activate);
    }
}

/// Takes the name and answers on it until told to stop. Without a bus, or with
/// the name taken, Crontray runs on and only cannot be brought forward.
pub(in crate::app) async fn serve_activation(
    _dirs: Arc<PrivateDirs>,
    commands: mpsc::Sender<AppCommand>,
    mut stop: StopSignal,
) {
    let taken = tokio::select! {
        () = stop.stopped() => return,
        taken = tokio::time::timeout(CONNECT_TIMEOUT, take_name(commands)) => taken,
    };

    match taken {
        Ok(Ok(_connection)) => {
            tracing::info!(source = "session bus", "activation name taken");
            stop.stopped().await;
        }
        Ok(Err(zbus::Error::NameTaken)) => {
            tracing::warn!(source = "session bus", "activation name is already taken");
        }
        Ok(Err(_)) | Err(_) => {
            tracing::warn!(source = "session bus", "session bus cannot be used");
        }
    }
}

async fn take_name(commands: mpsc::Sender<AppCommand>) -> zbus::Result<Connection> {
    // The object comes first, so that no call to the name can miss it.
    let connection = connection::Builder::session()?
        .serve_at(OBJECT_PATH, Activation { commands })?
        .build()
        .await?;
    connection
        .request_name_with_flags(NAME, RequestNameFlags::DoNotQueue.into())
        .await?;

    Ok(connection)
}

/// Asks the running instance to come forward, giving up silently: it may be in
/// another session, or there may be no bus at all.
pub(in crate::app) fn request_activation(_dirs: &PrivateDirs) {
    // A thread of its own bounds even a step that blocks instead of waiting.
    within(Instant::now() + ACTIVATE_TIMEOUT, || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        if let Ok(runtime) = runtime {
            let _ = runtime.block_on(activate());
        }
    });
}

async fn activate() -> zbus::Result<()> {
    let connection = Connection::session().await?;
    let running = Proxy::new(&connection, NAME, OBJECT_PATH, INTERFACE).await?;
    let platform_data: HashMap<&str, Value<'_>> = HashMap::new();
    running
        .call_with_flags::<_, _, ()>(
            "Activate",
            MethodFlags::NoAutoStart.into(),
            &(platform_data,),
        )
        .await?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_watch_that_cannot_be_read_gives_way_to_polling() {
        // A read that fails: nothing has happened, and it does not wait.
        let inotify = Inotify::init(InitFlags::IN_NONBLOCK).unwrap();
        let mut watch = LockWatch(Some(inotify));

        let found = watch.next();

        assert_eq!(found, Change::LockFile);
        assert!(watch.0.is_none());
        assert_eq!(watch.next(), Change::LockFile);
    }

    #[test]
    fn only_changes_that_can_lose_the_lock_are_looked_at() {
        let lock = Some(OsStr::new("crontray.lock"));
        let other = Some(OsStr::new("settings.toml"));

        for (mask, name, expected) in [
            (AddWatchFlags::IN_DELETE, lock, Change::LockFile),
            (AddWatchFlags::IN_MOVED_TO, lock, Change::LockFile),
            (AddWatchFlags::IN_DELETE, other, Change::Nothing),
            (AddWatchFlags::IN_Q_OVERFLOW, None, Change::LockFile),
            (AddWatchFlags::IN_MOVE_SELF, None, Change::Directory),
            (AddWatchFlags::IN_IGNORED, None, Change::Directory),
        ] {
            assert_eq!(change(mask, name), expected, "{mask:?} {name:?}");
        }
    }
}
