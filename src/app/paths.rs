//! Where Crontray keeps its files, and the checks made before one is used.
//!
//! [`AppPaths::resolve`] finds the Crontray directory, and
//! [`AppPaths::ensure_private`] turns it into [`PrivateDirs`], the only way to
//! open a Crontray file.

use std::{ffi::OsString, fs::File, io, path::PathBuf};

use thiserror::Error;

use super::state::AppWarning;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub(super) use linux::SettingsFile;
#[cfg(target_os = "linux")]
pub use linux::{AppPaths, PrivateDirs};

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub(super) use windows::SettingsFile;
#[cfg(target_os = "windows")]
pub use windows::{AppPaths, PrivateDirs};

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
mod unsupported;
#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub(super) use unsupported::SettingsFile;
#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub use unsupported::{AppPaths, PrivateDirs};

/// The process surroundings: where files go, who owns them, and what the
/// system offers.
pub trait EnvSource {
    /// The environment variable `name`, if set.
    fn var(&self, name: &str) -> Option<OsString>;

    /// The home directory recorded in the user account database.
    fn account_home(&self) -> Option<PathBuf>;

    /// The user that must own everything Crontray uses. Windows does not
    /// number its users, and asks the process itself instead.
    fn effective_user_id(&self) -> u32;

    /// Whether the system may be asked to report changes of files.
    fn has_file_notifications(&self) -> bool {
        true
    }
}

/// The real process environment.
pub struct ProcessEnv;

/// A file Crontray reads or writes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AppFile {
    /// `settings.toml`
    Settings,
    /// `logs/crontray.log`
    DiagnosticLog,
    /// `crontray.lock`
    InstanceLock,
}

/// What the caller intends to do with a file. No mode truncates.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FileAccess {
    /// Write at the end, creating the file if missing.
    Append,
    /// Read and write, creating the file if missing.
    Create,
}

/// A file that passed the checks.
#[derive(Debug)]
pub struct OpenedFile {
    pub file: File,
    /// Set when the permissions had to be tightened; the caller records it.
    pub warning: Option<AppWarning>,
}

/// Why a file cannot be used.
#[derive(Debug, Error)]
pub enum OpenError {
    /// There is no file by that name; this is not a problem to report.
    #[error("the file does not exist")]
    Missing,

    /// The log directory was already reported when it was prepared.
    #[error("the directory of the file cannot be used")]
    DirectoryUnusable,

    /// The file was left untouched. The caller records the warning.
    #[error("the file is not safely Crontray's own")]
    Unsafe(AppWarning),

    /// An ordinary failure on a file that is not known to be unsafe.
    #[error("the file cannot be opened")]
    Io(#[from] io::Error),
}

/// A failure that stops the application from starting.
#[derive(Debug, Error)]
pub enum StartupError {
    /// There is no home directory to keep the Crontray directory in.
    #[error("no data location is available: there is no usable home directory")]
    NoUsableDataLocation,

    /// Something else is in the place of the Crontray directory.
    #[error("{} exists and is not a directory", path.display())]
    NotADirectory { path: PathBuf },

    /// This operating system is not supported yet.
    #[error("this operating system is not supported")]
    Unsupported,

    /// The asynchronous runtime or its signal handling cannot be set up.
    #[error("the application runtime cannot be started")]
    RuntimeInit(#[source] io::Error),

    /// The lock cannot be held, so a single instance cannot be guaranteed.
    #[error(
        "{} cannot be used, so Crontray cannot make sure that only one copy runs",
        path.display()
    )]
    InstanceCheck {
        /// The Crontray directory or the lock file.
        path: PathBuf,
        #[source]
        source: io::Error,
    },
}

impl StartupError {
    /// The name of the failure in the diagnostic log.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::NoUsableDataLocation => "NoUsableDataLocation",
            Self::NotADirectory { .. } => "NotADirectory",
            Self::Unsupported => "Unsupported",
            Self::RuntimeInit(_) => "RuntimeInit",
            Self::InstanceCheck { .. } => "InstanceCheck",
        }
    }
}
