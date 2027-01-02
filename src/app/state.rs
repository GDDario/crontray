//! Application state shown to the user.

use super::paths::AppFile;
use crate::monitor::state::MonitorSnapshot;

/// Snapshot of everything the tray and the window can show.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct AppState {
    /// Problems the user must be told about; logging them is not enough.
    pub warnings: Vec<AppWarning>,
    /// The scheduled tasks and how they are doing.
    pub monitor: MonitorSnapshot,
    /// Whether Crontray starts when the user signs in. `None` where that cannot
    /// be chosen.
    pub start_at_login: Option<bool>,
    /// The last notification could not be shown.
    pub notifications_fail: bool,
}

/// One problem with Crontray's own files or configuration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AppWarning {
    /// What is wrong.
    pub kind: AppWarningKind,
    /// What it is wrong with.
    pub subject: WarningSubject,
}

/// The problems that can be reported.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AppWarningKind {
    /// Others had access; Crontray removed it.
    PermissionsTooBroad,
    /// Access could not be restricted to the user, so the object is not used.
    PermissionsNotRepairable,
    /// A link, a foreign file, or a special file was found and left alone.
    UnsafeFile,
    /// The settings file could not be read.
    SettingsUnreadable,
    /// The settings file could not be understood.
    SettingsInvalid,
    /// The diagnostic log cannot be written in its directory.
    LogDirUnwritable,
    /// The log level override was not a level and was ignored.
    InvalidLogLevelOverride,
    /// The lock file was deleted or replaced, and the lock was taken again.
    LockFileLost,
}

impl AppWarningKind {
    /// The name of the problem in the diagnostic log.
    pub fn name(self) -> &'static str {
        match self {
            Self::PermissionsTooBroad => "PermissionsTooBroad",
            Self::PermissionsNotRepairable => "PermissionsNotRepairable",
            Self::UnsafeFile => "UnsafeFile",
            Self::SettingsUnreadable => "SettingsUnreadable",
            Self::SettingsInvalid => "SettingsInvalid",
            Self::LogDirUnwritable => "LogDirUnwritable",
            Self::InvalidLogLevelOverride => "InvalidLogLevelOverride",
            Self::LockFileLost => "LockFileLost",
        }
    }
}

/// What a warning is about. A typed value rather than a path, so that the
/// view decides how to name it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WarningSubject {
    /// The Crontray directory.
    CrontrayDirectory,
    /// The log directory inside it.
    LogDirectory,
    /// One of Crontray's files.
    File(AppFile),
    /// The environment override of the log level.
    LogLevelOverride,
}

impl WarningSubject {
    /// The name of the subject in the diagnostic log; never a path.
    pub fn name(self) -> &'static str {
        match self {
            Self::CrontrayDirectory => "Crontray directory",
            Self::LogDirectory => "log directory",
            Self::File(AppFile::Settings) => "settings file",
            Self::File(AppFile::DiagnosticLog) => "diagnostic log",
            Self::File(AppFile::InstanceLock) => "lock file",
            Self::LogLevelOverride => "log level override",
        }
    }
}
