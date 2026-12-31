//! One Crontray per user: the instance lock, and the name through which a later
//! launch brings the running one forward.

use std::{
    fs::{File, TryLockError},
    io,
    mem::ManuallyDrop,
    path::PathBuf,
    sync::Arc,
};

use thiserror::Error;
use tokio::sync::mpsc;

use super::{
    paths::{AppFile, FileAccess, PrivateDirs},
    state::AppWarning,
};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub(super) use linux::{LockWatch, request_activation, serve_activation};

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub(super) use windows::{LockWatch, request_activation, serve_activation};

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
mod unsupported;
#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub(super) use unsupported::{LockWatch, request_activation, serve_activation};

/// The exclusive lock that makes this process the user's Crontray.
///
/// The operating system releases it when the process ends, also after a crash,
/// so it is never taken over and its file is never removed or renamed.
#[derive(Debug)]
pub struct InstanceLock {
    file: File,
    warning: Option<AppWarning>,
}

/// Why the lock is not held.
#[derive(Debug, Error)]
pub enum InstanceError {
    /// The warning is about the lock file, which was checked before the lock
    /// was found taken.
    #[error("Crontray is already running")]
    AlreadyRunning(Option<AppWarning>),

    /// The lock file cannot be used; the source says why.
    #[error("the lock file cannot be used")]
    Unusable(#[source] io::Error),

    /// The file is usable but the system cannot lock it.
    #[error("the lock file cannot be locked")]
    CannotCheck(#[source] io::Error),
}

impl InstanceLock {
    /// Takes the lock without waiting.
    pub fn acquire(dirs: &PrivateDirs) -> Result<Self, InstanceError> {
        let opened = dirs
            .open(AppFile::InstanceLock, FileAccess::Create)
            .map_err(|error| InstanceError::Unusable(dirs.lock_refusal(error)))?;
        check(opened.file.try_lock(), opened.warning)?;

        Ok(Self {
            file: opened.file,
            warning: opened.warning,
        })
    }

    /// What the user must be told about the lock file.
    pub fn warning(&self) -> Option<AppWarning> {
        self.warning
    }

    /// The locked file, which is not released by being dropped: the lock must
    /// stay until the process ends, as work abandoned at shutdown may still be
    /// writing.
    fn into_held(self) -> ManuallyDrop<File> {
        ManuallyDrop::new(self.file)
    }
}

/// What the watch on the lock tells the running application.
pub enum LockEvent {
    /// The user must be told.
    Warning(AppWarning),
    /// The lock cannot be held any more, so the application must close.
    Lost(LockLoss),
}

/// Why the lock cannot be held any more.
#[derive(Debug, Error)]
pub enum LockLoss {
    #[error("{} was deleted or moved", .0.display())]
    Directory(PathBuf),

    /// Another process holds the lock, so the history log is now its own.
    #[error("{} cannot be locked again: another Crontray has locked it", .0.display())]
    Taken(PathBuf),

    #[error("{} cannot be locked again: {reason}", path.display())]
    NotRetaken { path: PathBuf, reason: io::Error },

    #[error("the watch on the lock file stopped")]
    WatchStopped,
}

impl LockLoss {
    /// The name of the failure in the diagnostic log.
    pub(super) fn kind(&self) -> &'static str {
        match self {
            Self::Directory(_) => "DirectoryLost",
            Self::Taken(_) => "LockTaken",
            Self::NotRetaken { .. } => "LockNotRetaken",
            Self::WatchStopped => "WatchStopped",
        }
    }
}

/// Keeps `lock` until the process ends and, with `watch`, takes it again when
/// its file is lost. Fails when nothing can watch it: an unwatched lock would
/// not keep a second Crontray out.
pub(super) fn guard(
    lock: InstanceLock,
    watch: LockWatch,
    dirs: Arc<PrivateDirs>,
) -> io::Result<mpsc::UnboundedReceiver<LockEvent>> {
    let (events, receiver) = mpsc::unbounded_channel();
    watch.start(lock.into_held(), dirs, events)?;

    Ok(receiver)
}

fn check(
    locked: Result<(), TryLockError>,
    warning: Option<AppWarning>,
) -> Result<(), InstanceError> {
    locked.map_err(|error| match error {
        TryLockError::WouldBlock => InstanceError::AlreadyRunning(warning),
        TryLockError::Error(error) => InstanceError::CannotCheck(error),
    })
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use std::{
        ffi::OsString,
        fs,
        os::unix::fs::{PermissionsExt, symlink},
        path::PathBuf,
        thread,
        time::{Duration, Instant},
    };

    use tempfile::TempDir;

    use super::*;
    use crate::app::{
        paths::{AppPaths, EnvSource, ProcessEnv},
        state::AppWarningKind,
    };

    struct FakeEnv(PathBuf);

    impl EnvSource for FakeEnv {
        fn var(&self, name: &str) -> Option<OsString> {
            (name == "HOME").then(|| self.0.clone().into())
        }

        fn account_home(&self) -> Option<PathBuf> {
            None
        }

        fn effective_user_id(&self) -> u32 {
            ProcessEnv.effective_user_id()
        }
    }

    fn prepare(home: &TempDir) -> PrivateDirs {
        let paths = AppPaths::resolve(&FakeEnv(home.path().into())).unwrap();
        paths.ensure_private().unwrap().0
    }

    #[test]
    fn only_one_holder_and_the_file_stays_empty() {
        let home = tempfile::tempdir().unwrap();
        let dirs = prepare(&home);
        let held = InstanceLock::acquire(&dirs).unwrap();

        let second = InstanceLock::acquire(&dirs);

        assert!(matches!(second, Err(InstanceError::AlreadyRunning(None))));
        assert_eq!(held.warning(), None);
        drop(held);
        // A test that starts a process may share the lock until it has started.
        let deadline = Instant::now() + Duration::from_secs(5);
        while InstanceLock::acquire(&dirs).is_err() {
            assert!(Instant::now() < deadline, "the lock was not released");
            thread::sleep(Duration::from_millis(5));
        }
        let lock = home.path().join(".crontray/crontray.lock");
        assert_eq!(fs::read(lock).unwrap(), b"");
    }

    #[test]
    fn a_held_lock_is_not_released_by_being_dropped() {
        let home = tempfile::tempdir().unwrap();
        let dirs = prepare(&home);

        {
            let _held = InstanceLock::acquire(&dirs).unwrap().into_held();
        }

        assert!(matches!(
            InstanceLock::acquire(&dirs),
            Err(InstanceError::AlreadyRunning(None))
        ));
    }

    #[test]
    fn ct_fnd_32_lock_file_that_cannot_be_used() {
        type Arrange = fn(&std::path::Path);
        let cases: [(Arrange, &str); 2] = [
            (|lock| symlink("elsewhere", lock).unwrap(), "it is a link"),
            (
                |lock| {
                    fs::write(lock, "").unwrap();
                    fs::set_permissions(lock, fs::Permissions::from_mode(0o000)).unwrap();
                },
                "Permission denied",
            ),
        ];

        for (arrange, expected) in cases {
            let home = tempfile::tempdir().unwrap();
            let dirs = prepare(&home);
            arrange(&home.path().join(".crontray/crontray.lock"));

            match InstanceLock::acquire(&dirs) {
                Err(InstanceError::Unusable(reason)) => {
                    assert!(reason.to_string().contains(expected), "{reason}");
                }
                other => panic!("expected an unusable lock, got {other:?}"),
            }
        }
    }

    #[test]
    fn a_lock_file_deleted_before_the_watch_starts_is_taken_again() {
        let home = tempfile::tempdir().unwrap();
        let dirs = Arc::new(prepare(&home));
        let lock = InstanceLock::acquire(&dirs).unwrap();
        fs::remove_file(home.path().join(".crontray/crontray.lock")).unwrap();
        // Too late to report the deletion, so that only a look can find it.
        let watch = LockWatch::new(&dirs, true);

        let mut events = guard(lock, watch, dirs.clone()).unwrap();

        let deadline = Instant::now() + Duration::from_secs(5);
        let event = loop {
            match events.try_recv() {
                Ok(event) => break event,
                Err(_) => assert!(Instant::now() < deadline, "the lock was not taken"),
            }
            thread::sleep(Duration::from_millis(5));
        };
        assert!(matches!(
            event,
            LockEvent::Warning(AppWarning {
                kind: AppWarningKind::LockFileLost,
                ..
            })
        ));
        assert!(matches!(
            InstanceLock::acquire(&dirs),
            Err(InstanceError::AlreadyRunning(None))
        ));
    }

    #[test]
    fn a_system_that_cannot_lock_is_not_taken_for_a_second_instance() {
        let failed = TryLockError::Error(io::ErrorKind::Unsupported.into());

        assert!(matches!(
            check(Err(failed), None),
            Err(InstanceError::CannotCheck(_))
        ));
    }
}
