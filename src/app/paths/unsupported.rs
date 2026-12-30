//! Placeholder for operating systems without a private-storage implementation.

use std::{convert::Infallible, ffi::OsString, fs::File, io, path::PathBuf, sync::Arc};

use super::{AppFile, EnvSource, FileAccess, OpenError, OpenedFile, ProcessEnv, StartupError};
use crate::{app::state::AppWarning, core::logging::LogFiles};

impl EnvSource for ProcessEnv {
    fn var(&self, name: &str) -> Option<OsString> {
        std::env::var_os(name)
    }

    fn account_home(&self) -> Option<PathBuf> {
        None
    }

    fn effective_user_id(&self) -> u32 {
        0
    }
}

/// Never constructed on this operating system.
#[derive(Debug)]
pub struct AppPaths(Infallible);

impl AppPaths {
    pub fn resolve(_env: &dyn EnvSource) -> Result<Self, StartupError> {
        Err(StartupError::Unsupported)
    }

    pub fn crontray_dir(&self) -> PathBuf {
        match self.0 {}
    }

    pub fn ensure_private(&self) -> Result<(PrivateDirs, Vec<AppWarning>), StartupError> {
        match self.0 {}
    }
}

/// Never constructed on this operating system.
#[derive(Debug)]
pub struct PrivateDirs(Infallible);

impl PrivateDirs {
    pub fn open(&self, _file: AppFile, _access: FileAccess) -> Result<OpenedFile, OpenError> {
        match self.0 {}
    }

    pub(in crate::app) fn path_of(&self, _file: AppFile) -> PathBuf {
        match self.0 {}
    }

    pub(in crate::app) fn lock_refusal(&self, _error: OpenError) -> io::Error {
        match self.0 {}
    }

    pub(in crate::app) fn log_files(
        self: Arc<Self>,
        _limit: u64,
    ) -> Result<(DiagnosticLogFiles, Option<AppWarning>), OpenError> {
        match self.0 {}
    }

    pub(in crate::app) fn settings_file(&self) -> Result<SettingsFile, OpenError> {
        match self.0 {}
    }
}

/// Never constructed on this operating system.
pub struct DiagnosticLogFiles(Infallible);

impl LogFiles for DiagnosticLogFiles {
    fn open_current(&self) -> io::Result<File> {
        match self.0 {}
    }

    fn rotate(&self) -> io::Result<()> {
        match self.0 {}
    }
}

/// Never constructed on this operating system.
pub struct SettingsFile {
    pub file: Option<File>,
    pub warning: Option<AppWarning>,
    never: Infallible,
}

impl SettingsFile {
    pub fn replace(&self, _content: &[u8]) -> io::Result<()> {
        match self.never {}
    }
}
