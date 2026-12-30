//! Linux implementation. Directories and files are reached relative to open
//! directory handles and checked on their own handle, so that replacing a path
//! between a check and its use changes nothing.

use std::{
    ffi::{OsStr, OsString},
    fs::File,
    io::{self, Write},
    os::fd::OwnedFd,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use nix::{
    errno::Errno,
    fcntl::{AtFlags, OFlag, open, openat, readlinkat, renameat},
    sys::stat::{
        FchmodatFlags, FileStat, Mode, SFlag, fchmod, fchmodat, fstat, fstatat, lstat, mkdirat,
    },
    unistd::{UnlinkatFlags, User, geteuid, unlinkat},
};

use super::{AppFile, EnvSource, FileAccess, OpenError, OpenedFile, ProcessEnv, StartupError};
use crate::{
    app::state::{AppWarning, AppWarningKind, WarningSubject},
    core::logging::LogFiles,
};

const CRONTRAY_DIR: &str = ".crontray";
const LOG_DIR: &str = "logs";
/// The diagnostic log and its rotated files, from newest to oldest.
const LOG_NAMES: [&str; 3] = ["crontray.log", "crontray.log.1", "crontray.log.2"];
const TEMP_SUFFIX: &str = ".crontray-tmp";
static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);
/// The number of links the kernel itself follows before giving up.
const MAX_LINKS: usize = 40;
/// How often a file is opened before one that keeps vanishing is given up.
const OPEN_ATTEMPTS: usize = 8;

impl EnvSource for ProcessEnv {
    fn var(&self, name: &str) -> Option<OsString> {
        std::env::var_os(name)
    }

    fn account_home(&self) -> Option<PathBuf> {
        User::from_uid(geteuid())
            .ok()
            .flatten()
            .map(|user| user.dir)
    }

    fn effective_user_id(&self) -> u32 {
        geteuid().as_raw()
    }
}

fn file_name(file: AppFile) -> &'static str {
    match file {
        AppFile::Settings => "settings.toml",
        AppFile::DiagnosticLog => LOG_NAMES[0],
        AppFile::InstanceLock => "crontray.lock",
    }
}

/// The locations of Crontray's files. Resolving them touches nothing.
#[derive(Debug)]
pub struct AppPaths {
    home: PathBuf,
    uid: u32,
}

impl AppPaths {
    /// Uses `$HOME`, or the account database when it is unset or empty. A home
    /// that is relative or not an existing directory is refused rather than
    /// replaced, and is never created.
    pub fn resolve(env: &dyn EnvSource) -> Result<Self, StartupError> {
        let home = env
            .var("HOME")
            .filter(|home| !home.is_empty())
            .map(PathBuf::from)
            .or_else(|| env.account_home())
            .filter(|home| home.is_absolute() && home.is_dir())
            .ok_or(StartupError::NoUsableDataLocation)?;

        Ok(Self {
            home,
            uid: env.effective_user_id(),
        })
    }

    /// The Crontray directory.
    pub fn crontray_dir(&self) -> PathBuf {
        self.home.join(CRONTRAY_DIR)
    }

    /// Creates the missing directories and removes other users' access from
    /// those the user owns.
    ///
    /// Fails when the Crontray directory cannot be used, as the instance lock
    /// cannot then be held, or the home directory vanished. An unusable log
    /// directory is left untouched, reported in the warnings, and refused by
    /// [`PrivateDirs::open`].
    pub fn ensure_private(&self) -> Result<(PrivateDirs, Vec<AppWarning>), StartupError> {
        let home = open(
            &self.home,
            OFlag::O_PATH | OFlag::O_DIRECTORY | OFlag::O_CLOEXEC,
            Mode::empty(),
        )
        .map_err(|_| StartupError::NoUsableDataLocation)?;

        let path = self.crontray_dir();
        let root = match private_dir(&home, CRONTRAY_DIR, self.uid) {
            Ok(root) => root,
            Err(DirError::NotADirectory) => return Err(StartupError::NotADirectory { path }),
            Err(DirError::Refused(source) | DirError::Uncreatable(source)) => {
                return Err(StartupError::InstanceCheck { path, source });
            }
        };
        let mut warnings: Vec<AppWarning> = root
            .warning(WarningSubject::CrontrayDirectory)
            .into_iter()
            .collect();
        let mut dirs = PrivateDirs {
            uid: self.uid,
            path,
            root: root.handle,
            logs: None,
        };
        warnings.extend(dirs.add_log_dir());

        Ok((dirs, warnings))
    }
}

/// A directory that is the user's alone.
struct PrivateDir {
    handle: OwnedFd,
    tightened: bool,
    writable: bool,
}

impl PrivateDir {
    fn warning(&self, subject: WarningSubject) -> Option<AppWarning> {
        self.tightened.then_some(AppWarning {
            kind: AppWarningKind::PermissionsTooBroad,
            subject,
        })
    }
}

enum DirError {
    /// Something that is neither a directory nor a link has the name.
    NotADirectory,
    /// A link, a foreign directory, or one that cannot be made private.
    Refused(io::Error),
    /// It is missing and could not be created.
    Uncreatable(io::Error),
}

/// Opens the directory `name`, creating it if missing, and makes it private.
fn private_dir(parent: &OwnedFd, name: &str, uid: u32) -> Result<PrivateDir, DirError> {
    let refused = |error: Errno| DirError::Refused(error.into());
    let created = match mkdirat(parent, name, Mode::S_IRWXU) {
        Ok(()) => true,
        Err(Errno::EEXIST) => false,
        Err(error) if file_type(parent, name).is_none() => {
            return Err(DirError::Uncreatable(error.into()));
        }
        Err(_) => false,
    };

    let flags = OFlag::O_RDONLY | OFlag::O_DIRECTORY | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC;
    let open = || openat(parent, name, flags, Mode::empty());
    let opened = match open() {
        // The umask removed the owner's own bits from the new one, so that
        // there is no handle to change them on yet.
        Err(Errno::EACCES) if created => {
            fchmodat(parent, name, Mode::S_IRWXU, FchmodatFlags::NoFollowSymlink)
                .map_err(refused)?;
            open()
        }
        opened => opened,
    };
    let handle = opened.map_err(|error| match file_type(parent, name) {
        Some(SFlag::S_IFDIR | SFlag::S_IFLNK) | None => {
            DirError::Refused(refusal(parent, name, uid, error.into()))
        }
        Some(_) => DirError::NotADirectory,
    })?;

    let status = fstat(&handle).map_err(refused)?;
    if status.st_uid != uid {
        return Err(DirError::Refused(refusal(
            parent,
            name,
            uid,
            Errno::EPERM.into(),
        )));
    }

    let tightened = status.st_mode & 0o077 != 0;
    // The umask may have removed some of the owner's bits from a new one.
    if tightened || created {
        fchmod(&handle, Mode::S_IRWXU).map_err(refused)?;
    }

    Ok(PrivateDir {
        handle,
        tightened,
        writable: tightened || created || status.st_mode & 0o700 == 0o700,
    })
}

/// Why the entry `name` is not used, in words for the user: what it is when
/// that explains it, else `otherwise`.
fn refusal(dir: &OwnedFd, name: &str, uid: u32, otherwise: io::Error) -> io::Error {
    match fstatat(dir, name, AtFlags::AT_SYMLINK_NOFOLLOW) {
        Ok(found) if file_kind(found.st_mode) == SFlag::S_IFLNK => io::Error::other("it is a link"),
        Ok(found) if found.st_uid != uid => io::Error::other("it belongs to another user"),
        _ => otherwise,
    }
}

fn file_kind(mode: u32) -> SFlag {
    SFlag::from_bits_truncate(mode) & SFlag::S_IFMT
}

/// The type of the entry itself, without following a link.
fn file_type(dir: &OwnedFd, name: &str) -> Option<SFlag> {
    fstatat(dir, name, AtFlags::AT_SYMLINK_NOFOLLOW)
        .ok()
        .map(|status| file_kind(status.st_mode))
}

/// The prepared directories. Holding one is the only way to open a Crontray
/// file, and a log directory that is not safe to use is simply not held.
#[derive(Debug)]
pub struct PrivateDirs {
    uid: u32,
    /// Where `root` was found.
    path: PathBuf,
    root: OwnedFd,
    logs: Option<OwnedFd>,
}

impl PrivateDirs {
    /// Opens `file` after checking, on the open handle, that it is a regular
    /// file of the user that nobody else can access. New files are private.
    pub fn open(&self, file: AppFile, access: FileAccess) -> Result<OpenedFile, OpenError> {
        let dir = match file {
            AppFile::DiagnosticLog => self.logs.as_ref().ok_or(OpenError::DirectoryUnusable)?,
            AppFile::Settings | AppFile::InstanceLock => &self.root,
        };

        retry_missing(|| self.open_or_create(dir, file, access))
    }

    /// One attempt of [`PrivateDirs::open`]. `Missing` means that the file was
    /// deleted between being found there and being opened.
    fn open_or_create(
        &self,
        dir: &OwnedFd,
        file: AppFile,
        access: FileAccess,
    ) -> Result<OpenedFile, OpenError> {
        let access_flags = match access {
            FileAccess::Append => OFlag::O_WRONLY | OFlag::O_APPEND,
            FileAccess::Create => OFlag::O_RDWR,
        };

        let create = access_flags | OFlag::O_CREAT | OFlag::O_EXCL;
        match open_at(dir, file_name(file), create) {
            Ok(created) => {
                // The umask may have removed the owner's own bits. A failure
                // shows up in the check below.
                let _ = fchmod(&created, Mode::S_IRUSR | Mode::S_IWUSR);
                return self.checked(created, file);
            }
            Err(Errno::EEXIST) => {}
            Err(error) => return Err(io_error(error)),
        }

        // Read-only first: a file with broad permissions may not be writable
        // until it has been tightened.
        let name = file_name(file);
        let existing = self.open_checked(dir, name, file, OFlag::O_RDONLY)?;
        let reopened = self.open_checked(dir, name, file, access_flags)?;
        Ok(OpenedFile {
            warning: existing.warning.or(reopened.warning),
            ..reopened
        })
    }

    /// Prepares the log directory, and returns what the user must be told
    /// about it.
    fn add_log_dir(&mut self) -> Option<AppWarning> {
        let subject = WarningSubject::LogDirectory;
        let problem = match private_dir(&self.root, LOG_DIR, self.uid) {
            Ok(logs) if logs.writable => {
                let warning = logs.warning(subject);
                self.logs = Some(logs.handle);
                return warning;
            }
            Ok(_) | Err(DirError::NotADirectory | DirError::Uncreatable(_)) => {
                AppWarningKind::LogDirUnwritable
            }
            Err(DirError::Refused(_)) => AppWarningKind::PermissionsNotRepairable,
        };

        Some(AppWarning {
            kind: problem,
            subject,
        })
    }

    /// Where the Crontray directory was found.
    pub(in crate::app) fn path(&self) -> &Path {
        &self.path
    }

    /// Where a file of the Crontray directory is.
    pub(in crate::app) fn path_of(&self, file: AppFile) -> PathBuf {
        match file {
            AppFile::DiagnosticLog => self.path.join(LOG_DIR).join(file_name(file)),
            AppFile::Settings | AppFile::InstanceLock => self.path.join(file_name(file)),
        }
    }

    /// Whether the path of the Crontray directory still leads to the one held.
    pub(in crate::app) fn is_at_its_path(&self) -> bool {
        let found = lstat(&self.path);
        matches!((found, fstat(&self.root)), (Ok(found), Ok(held)) if same_file(&found, &held))
    }

    /// Whether the lock file of the directory is still the file `held`.
    pub(in crate::app) fn is_lock_file(&self, held: &File) -> bool {
        let name = file_name(AppFile::InstanceLock);
        let found = fstatat(&self.root, name, AtFlags::AT_SYMLINK_NOFOLLOW);
        matches!((found, fstat(held)), (Ok(found), Ok(held)) if same_file(&found, &held))
    }

    /// Why the lock file that could not be opened is not used, in words for
    /// the user.
    pub(in crate::app) fn lock_refusal(&self, error: OpenError) -> io::Error {
        let otherwise = match error {
            OpenError::Io(error) => error,
            error => io::Error::other(error),
        };
        refusal(
            &self.root,
            file_name(AppFile::InstanceLock),
            self.uid,
            otherwise,
        )
    }

    /// Makes every file and directory count as another user's.
    #[cfg(test)]
    pub(in crate::app) fn expect_owner(&mut self, uid: u32) {
        self.uid = uid;
    }

    /// The files of the diagnostic log, after checking all of them: if one is
    /// unsafe none is changed. Those that are used are made private, with one
    /// warning for all, and cut to `limit` bytes if something left them longer.
    pub(in crate::app) fn log_files(
        self: Arc<Self>,
        limit: u64,
    ) -> Result<(DiagnosticLogFiles, Option<AppWarning>), OpenError> {
        let dir = self.logs.as_ref().ok_or(OpenError::DirectoryUnusable)?;
        self.check_log_names(dir)?;

        let file = AppFile::DiagnosticLog;
        let mut warning = None;
        for name in LOG_NAMES {
            let found = match self.open_checked(dir, name, file, OFlag::O_RDONLY) {
                Ok(found) => found,
                Err(OpenError::Missing) => continue,
                Err(error) => return Err(error),
            };
            warning = warning.or(found.warning);
            if found.file.metadata()?.len() > limit {
                let writable = self.open_checked(dir, name, file, OFlag::O_WRONLY)?;
                writable.file.set_len(limit)?;
            }
        }

        Ok((DiagnosticLogFiles(self), warning))
    }

    /// Fails if something that is not the user's regular file has one of the
    /// names of the log, because rotation would rename or delete it. Changes
    /// nothing.
    fn check_log_names(&self, dir: &OwnedFd) -> Result<(), OpenError> {
        for name in LOG_NAMES {
            match fstatat(dir, name, AtFlags::AT_SYMLINK_NOFOLLOW) {
                Ok(found) if !is_own_regular_file(found.st_mode, found.st_uid, self.uid) => {
                    return Err(unsafe_file(AppFile::DiagnosticLog));
                }
                Ok(_) | Err(Errno::ENOENT) => {}
                Err(error) => return Err(io_error(error)),
            }
        }

        Ok(())
    }

    /// Finds the settings file, which unlike the other files may be a link to
    /// a file that the user keeps elsewhere. Such a target is used only when it
    /// is a regular file of the user, and its permissions are the user's own.
    pub(in crate::app) fn settings_file(&self) -> Result<SettingsFile, OpenError> {
        let root = &self.root;
        let name = file_name(AppFile::Settings);
        if file_type(root, name) == Some(SFlag::S_IFLNK) {
            return self.linked_settings_file(root, name);
        }

        let settings = AppFile::Settings;
        let (file, warning) = match self.open_checked(root, name, settings, OFlag::O_RDONLY) {
            Ok(opened) => (Some(opened.file), opened.warning),
            Err(OpenError::Missing) => (None, None),
            Err(error) => return Err(error),
        };

        Ok(SettingsFile {
            file,
            warning,
            dir: root.try_clone()?,
            name: name.into(),
            mode: Mode::S_IRUSR | Mode::S_IWUSR,
        })
    }

    fn linked_settings_file(&self, root: &OwnedFd, link: &str) -> Result<SettingsFile, OpenError> {
        let unusable = |error| match error {
            Errno::ENOENT | Errno::ENOTDIR | Errno::ELOOP => unsafe_file(AppFile::Settings),
            other => io_error(other),
        };
        let (dir, name) = link_destination(root, link).map_err(unusable)?;

        // Checked before opening, because opening a device can have effects,
        // and again on the handle that is used.
        let found =
            fstatat(&dir, name.as_os_str(), AtFlags::AT_SYMLINK_NOFOLLOW).map_err(unusable)?;
        if !is_own_regular_file(found.st_mode, found.st_uid, self.uid) {
            return Err(unsafe_file(AppFile::Settings));
        }

        let flags = OFlag::O_RDONLY | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC | OFlag::O_NONBLOCK;
        let handle = openat(&dir, name.as_os_str(), flags, Mode::empty()).map_err(unusable)?;
        let status = fstat(&handle).map_err(io_error)?;
        if !is_own_regular_file(status.st_mode, status.st_uid, self.uid) {
            return Err(unsafe_file(AppFile::Settings));
        }

        Ok(SettingsFile {
            file: Some(File::from(handle)),
            warning: None,
            dir,
            name,
            mode: Mode::from_bits_truncate(status.st_mode & 0o777),
        })
    }

    fn open_checked(
        &self,
        dir: &OwnedFd,
        name: &str,
        file: AppFile,
        flags: OFlag,
    ) -> Result<OpenedFile, OpenError> {
        match open_at(dir, name, flags) {
            Ok(handle) => self.checked(handle, file),
            Err(Errno::ENOENT) => Err(OpenError::Missing),
            // Tell an unsafe object apart from an ordinary failure.
            Err(error) => match fstatat(dir, name, AtFlags::AT_SYMLINK_NOFOLLOW) {
                Ok(status) if !is_own_regular_file(status.st_mode, status.st_uid, self.uid) => {
                    Err(unsafe_file(file))
                }
                _ => Err(io_error(error)),
            },
        }
    }

    /// The check of an open handle. Nothing is changed unless the handle is a
    /// regular file of the user.
    fn checked(&self, handle: OwnedFd, file: AppFile) -> Result<OpenedFile, OpenError> {
        let status = fstat(&handle).map_err(io_error)?;
        if !is_own_regular_file(status.st_mode, status.st_uid, self.uid) {
            return Err(unsafe_file(file));
        }

        let too_broad = status.st_mode & 0o7777 & !0o600 != 0;
        if too_broad {
            fchmod(&handle, Mode::S_IRUSR | Mode::S_IWUSR).map_err(|_| unsafe_file(file))?;
        }

        Ok(OpenedFile {
            file: File::from(handle),
            warning: too_broad.then_some(AppWarning {
                kind: AppWarningKind::PermissionsTooBroad,
                subject: WarningSubject::File(file),
            }),
        })
    }
}

/// Opens again while the file is found missing, [`OPEN_ATTEMPTS`] times in
/// all.
fn retry_missing<T>(mut open: impl FnMut() -> Result<T, OpenError>) -> Result<T, OpenError> {
    for _ in 1..OPEN_ATTEMPTS {
        match open() {
            Err(OpenError::Missing) => {}
            result => return result,
        }
    }

    open()
}

/// The diagnostic log and its rotated files.
pub struct DiagnosticLogFiles(Arc<PrivateDirs>);

impl LogFiles for DiagnosticLogFiles {
    fn open_current(&self) -> io::Result<File> {
        let opened = self.0.open(AppFile::DiagnosticLog, FileAccess::Append);

        opened.map(|opened| opened.file).map_err(io::Error::other)
    }

    fn rotate(&self) -> io::Result<()> {
        let dir = self.0.logs.as_ref().ok_or(Errno::ENOENT)?;
        // Checked again: a name may have been taken since the start.
        self.0.check_log_names(dir).map_err(io::Error::other)?;

        let [current, previous, oldest] = LOG_NAMES;
        // Oldest first, so that each rename replaces only what is discarded.
        for (from, to) in [(previous, oldest), (current, previous)] {
            match renameat(dir, from, dir, to) {
                Ok(()) | Err(Errno::ENOENT) => {}
                Err(error) => return Err(error.into()),
            }
        }

        Ok(())
    }
}

/// The settings file as found, and the place where a new one goes.
#[derive(Debug)]
pub struct SettingsFile {
    /// Open for reading; `None` when there is no settings file yet.
    pub file: Option<File>,
    /// Set when the permissions had to be tightened.
    pub warning: Option<AppWarning>,
    dir: OwnedFd,
    name: OsString,
    mode: Mode,
}

impl SettingsFile {
    /// Replaces the file in one step, so that it is always complete: the old
    /// content or the new one. A link that led here is not touched.
    pub fn replace(&self, content: &[u8]) -> io::Result<()> {
        // Opened first, so that nothing can fail between the rename and the
        // flush for lack of a handle.
        let dir = File::from(openat(
            &self.dir,
            ".",
            OFlag::O_RDONLY | OFlag::O_DIRECTORY | OFlag::O_CLOEXEC,
            Mode::empty(),
        )?);
        let flags =
            OFlag::O_WRONLY | OFlag::O_CREAT | OFlag::O_EXCL | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC;
        for _ in 0..OPEN_ATTEMPTS {
            let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let temp = OsString::from(format!("{TEMP_SUFFIX}-{}-{sequence}", std::process::id()));
            let mut file = match openat(
                &self.dir,
                temp.as_os_str(),
                flags,
                Mode::S_IRUSR | Mode::S_IWUSR,
            ) {
                Ok(file) => File::from(file),
                Err(Errno::EEXIST) => continue,
                Err(error) => return Err(error.into()),
            };
            let result = self.write_and_rename(&temp, &mut file, content);
            if result.is_err() {
                // Only remove the entry created by this attempt.
                let _ = unlinkat(&self.dir, temp.as_os_str(), UnlinkatFlags::NoRemoveDir);
            }
            result?;
            return dir.sync_all();
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "temporary file names exhausted",
        ))
    }

    fn write_and_rename(&self, temp: &OsStr, file: &mut File, content: &[u8]) -> io::Result<()> {
        // The umask may have removed bits.
        fchmod(&*file, self.mode)?;
        file.write_all(content)?;
        file.sync_all()?;
        renameat(&self.dir, temp, &self.dir, self.name.as_os_str())?;

        Ok(())
    }
}

/// Follows the chain of links that starts at `name`, and returns the directory
/// and the name of the first entry that is not a link.
fn link_destination(start: &OwnedFd, name: &str) -> nix::Result<(OwnedFd, OsString)> {
    let flags = OFlag::O_PATH | OFlag::O_DIRECTORY | OFlag::O_CLOEXEC;
    let mut dir = openat(start, ".", flags, Mode::empty())?;
    let mut name = OsString::from(name);

    for _ in 0..MAX_LINKS {
        let target = match readlinkat(&dir, name.as_os_str()) {
            Ok(target) => PathBuf::from(target),
            // Not a link.
            Err(Errno::EINVAL) => return Ok((dir, name)),
            Err(error) => return Err(error),
        };
        let parent = target
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        // `parent` is `None` for the root, which has no file name either.
        name = target.file_name().ok_or(Errno::ENOENT)?.to_owned();
        dir = openat(&dir, parent, flags, Mode::empty())?;
    }

    Err(Errno::ELOOP)
}

/// Never follows a link, and never waits for the other end of a FIFO.
fn open_at(dir: &OwnedFd, name: &str, flags: OFlag) -> nix::Result<OwnedFd> {
    openat(
        dir,
        name,
        flags | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC | OFlag::O_NONBLOCK,
        Mode::S_IRUSR | Mode::S_IWUSR,
    )
}

fn same_file(one: &FileStat, other: &FileStat) -> bool {
    (one.st_dev, one.st_ino) == (other.st_dev, other.st_ino)
}

fn is_own_regular_file(mode: u32, owner: u32, uid: u32) -> bool {
    file_kind(mode) == SFlag::S_IFREG && owner == uid
}

fn unsafe_file(file: AppFile) -> OpenError {
    OpenError::Unsafe(AppWarning {
        kind: AppWarningKind::UnsafeFile,
        subject: WarningSubject::File(file),
    })
}

fn io_error(error: Errno) -> OpenError {
    OpenError::Io(io::Error::from(error))
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        io::{Read, Write},
        os::unix::fs::{MetadataExt, PermissionsExt, symlink},
        path::Path,
        process::Command,
        sync::mpsc,
        thread,
        time::Duration,
    };

    use nix::{
        sys::stat::{Mode, umask},
        unistd::mkfifo,
    };
    use tempfile::TempDir;

    use super::*;
    use crate::app::{
        instance::{InstanceError, InstanceLock},
        state::{AppWarning, AppWarningKind, WarningSubject},
    };

    struct FakeEnv {
        home: Option<OsString>,
        account_home: Option<PathBuf>,
        uid: u32,
    }

    impl EnvSource for FakeEnv {
        fn var(&self, name: &str) -> Option<OsString> {
            (name == "HOME").then(|| self.home.clone()).flatten()
        }

        fn account_home(&self) -> Option<PathBuf> {
            self.account_home.clone()
        }

        fn effective_user_id(&self) -> u32 {
            self.uid
        }
    }

    fn me() -> u32 {
        ProcessEnv.effective_user_id()
    }

    fn env_for(home: &Path) -> FakeEnv {
        FakeEnv {
            home: Some(home.into()),
            account_home: None,
            uid: me(),
        }
    }

    fn paths_in(home: &TempDir) -> AppPaths {
        AppPaths::resolve(&env_for(home.path())).unwrap()
    }

    fn prepare(home: &TempDir) -> (PrivateDirs, Vec<AppWarning>) {
        paths_in(home).ensure_private().unwrap()
    }

    fn mode(path: &Path) -> u32 {
        fs::symlink_metadata(path).unwrap().mode() & 0o7777
    }

    fn set_mode(path: &Path, mode: u32) {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    fn make_dir(path: &Path, mode: u32) {
        fs::create_dir(path).unwrap();
        set_mode(path, mode);
    }

    fn make_file(path: &Path, content: &str, mode: u32) {
        fs::write(path, content).unwrap();
        set_mode(path, mode);
    }

    fn warning(kind: AppWarningKind, subject: WarningSubject) -> AppWarning {
        AppWarning { kind, subject }
    }

    const UNSAFE_LOG: AppWarning = AppWarning {
        kind: AppWarningKind::UnsafeFile,
        subject: WarningSubject::File(AppFile::DiagnosticLog),
    };

    fn assert_unsafe(result: Result<OpenedFile, OpenError>) {
        match result {
            Err(OpenError::Unsafe(found)) => assert_eq!(found, UNSAFE_LOG),
            other => panic!("expected an unsafe file, got {other:?}"),
        }
    }

    #[test]
    fn ct_fnd_21_missing_dirs_created_private() {
        let home = tempfile::tempdir().unwrap();

        let (_dirs, warnings) = prepare(&home);

        assert_eq!(mode(&home.path().join(".crontray")), 0o700);
        assert_eq!(mode(&home.path().join(".crontray/logs")), 0o700);
        assert!(!home.path().join(".config").exists());
        assert!(!home.path().join(".local").exists());
        assert_eq!(warnings, []);
    }

    const UMASK_HOME: &str = "CRONTRAY_TEST_UMASK_HOME";
    const UMASK_VALUE: &str = "CRONTRAY_TEST_UMASK_VALUE";

    /// The umask belongs to the whole process, so it is changed in a child.
    #[test]
    #[ignore = "run by modes_do_not_depend_on_the_umask"]
    fn umask_child() {
        // Also selected by `cargo test -- --ignored`, with nothing to do.
        let Some(home) = std::env::var_os(UMASK_HOME).map(PathBuf::from) else {
            return;
        };
        let value = std::env::var(UMASK_VALUE).unwrap();
        let value = u32::from_str_radix(&value, 8).unwrap();
        umask(Mode::from_bits_truncate(value));

        let (dirs, warnings) = AppPaths::resolve(&env_for(&home))
            .unwrap()
            .ensure_private()
            .unwrap();
        dirs.open(AppFile::DiagnosticLog, FileAccess::Append)
            .unwrap();

        assert_eq!(mode(&home.join(".crontray")), 0o700);
        assert_eq!(mode(&home.join(".crontray/logs")), 0o700);
        assert_eq!(mode(&home.join(".crontray/logs/crontray.log")), 0o600);
        assert_eq!(warnings, []);
    }

    #[test]
    fn modes_do_not_depend_on_the_umask() {
        // Without any bit a new directory cannot be opened; without only the
        // owner's write bit it can, but nothing can be created in it.
        for umask in ["777", "200"] {
            let home = tempfile::tempdir().unwrap();

            let output = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--ignored",
                    "--exact",
                    "app::paths::linux::tests::umask_child",
                ])
                .env(UMASK_HOME, home.path())
                .env(UMASK_VALUE, umask)
                .output()
                .unwrap();

            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(output.status.success(), "umask {umask}: {stdout}");
            assert!(stdout.contains("1 passed"), "umask {umask}: {stdout}");
        }
    }

    #[test]
    fn ct_fnd_05_broad_owned_dir_tightened() {
        let home = tempfile::tempdir().unwrap();
        let root = home.path().join(".crontray");
        make_dir(&root, 0o755);

        let (_dirs, warnings) = prepare(&home);

        assert_eq!(mode(&root), 0o700);
        assert_eq!(
            warnings,
            [warning(
                AppWarningKind::PermissionsTooBroad,
                WarningSubject::CrontrayDirectory
            )]
        );
    }

    /// The reason given for not using the Crontray directory.
    fn refused_root(paths: &AppPaths) -> String {
        match paths.ensure_private() {
            Err(StartupError::InstanceCheck { path, source }) => {
                assert_eq!(path, paths.crontray_dir());
                source.to_string()
            }
            other => panic!("expected an unusable directory, got {other:?}"),
        }
    }

    #[test]
    fn ct_fnd_32_foreign_dir_untouched() {
        let home = tempfile::tempdir().unwrap();
        let root = home.path().join(".crontray");
        make_dir(&root, 0o755);
        let owner = fs::metadata(&root).unwrap().uid();
        let env = FakeEnv {
            uid: me() + 1,
            ..env_for(home.path())
        };

        let reason = refused_root(&AppPaths::resolve(&env).unwrap());

        assert_eq!(reason, "it belongs to another user");
        assert_eq!(mode(&root), 0o755);
        assert_eq!(fs::metadata(&root).unwrap().uid(), owner);
        assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
    }

    #[test]
    fn ct_fnd_32_foreign_lock_file_untouched() {
        let home = tempfile::tempdir().unwrap();
        let (mut dirs, _) = prepare(&home);
        let lock = home.path().join(".crontray/crontray.lock");
        make_file(&lock, "theirs", 0o644);
        dirs.expect_owner(me() + 1);

        let error = InstanceLock::acquire(&dirs).unwrap_err();

        assert!(
            matches!(&error, InstanceError::Unusable(reason)
                if reason.to_string() == "it belongs to another user"),
            "{error:?}"
        );
        assert_eq!(fs::read_to_string(&lock).unwrap(), "theirs");
        assert_eq!(mode(&lock), 0o644);
    }

    #[test]
    fn ct_fnd_33_foreign_log_dir_untouched() {
        let home = tempfile::tempdir().unwrap();
        let root = home.path().join(".crontray");
        make_dir(&root, 0o700);
        let logs = root.join("logs");
        let (mut dirs, _) = prepare(&home);
        set_mode(&logs, 0o755);
        let owner = fs::metadata(&logs).unwrap().uid();
        // Only root could give the directory away, so the user changes.
        dirs.logs = None;
        dirs.expect_owner(me() + 1);

        let found = dirs.add_log_dir();

        assert_eq!(mode(&logs), 0o755);
        assert_eq!(fs::metadata(&logs).unwrap().uid(), owner);
        assert_eq!(
            found,
            Some(warning(
                AppWarningKind::PermissionsNotRepairable,
                WarningSubject::LogDirectory
            ))
        );
        assert!(matches!(
            dirs.open(AppFile::DiagnosticLog, FileAccess::Append),
            Err(OpenError::DirectoryUnusable)
        ));
    }

    #[test]
    fn ct_fnd_22_broad_file_tightened() {
        for broad in [0o644, 0o444] {
            let home = tempfile::tempdir().unwrap();
            let (dirs, _) = prepare(&home);
            let log = home.path().join(".crontray/logs/crontray.log");
            make_file(&log, "old\n", broad);

            let mut opened = dirs
                .open(AppFile::DiagnosticLog, FileAccess::Append)
                .unwrap();
            opened.file.write_all(b"new\n").unwrap();

            assert_eq!(mode(&log), 0o600);
            assert_eq!(fs::read_to_string(&log).unwrap(), "old\nnew\n");
            assert_eq!(
                opened.warning,
                Some(warning(
                    AppWarningKind::PermissionsTooBroad,
                    WarningSubject::File(AppFile::DiagnosticLog)
                ))
            );
        }
    }

    #[test]
    fn ct_fnd_23_unsafe_file_not_used() {
        // A link to another file of the user.
        let home = tempfile::tempdir().unwrap();
        let (dirs, _) = prepare(&home);
        let target = home.path().join("notes");
        make_file(&target, "mine", 0o644);
        let log = home.path().join(".crontray/logs/crontray.log");
        symlink(&target, &log).unwrap();

        for access in [FileAccess::Append, FileAccess::Create] {
            assert_unsafe(dirs.open(AppFile::DiagnosticLog, access));
        }

        assert_eq!(fs::read_to_string(&target).unwrap(), "mine");
        assert_eq!(mode(&target), 0o644);
        assert_eq!(fs::read_link(&log).unwrap(), target);

        // A file owned by another user, in directories that are ours.
        let home = tempfile::tempdir().unwrap();
        let (mut dirs, _) = prepare(&home);
        let log = home.path().join(".crontray/logs/crontray.log");
        make_file(&log, "theirs", 0o644);
        dirs.uid = me() + 1;

        for access in [FileAccess::Append, FileAccess::Create] {
            assert_unsafe(dirs.open(AppFile::DiagnosticLog, access));
        }

        assert_eq!(fs::read_to_string(&log).unwrap(), "theirs");
        assert_eq!(mode(&log), 0o644);
    }

    #[test]
    fn a_link_to_a_settings_file_of_another_user_is_not_used() {
        let home = tempfile::tempdir().unwrap();
        let (mut dirs, _) = prepare(&home);
        let target = home.path().join("theirs.toml");
        make_file(&target, "theirs", 0o644);
        symlink(&target, home.path().join(".crontray/settings.toml")).unwrap();
        dirs.uid = me() + 1;

        match dirs.settings_file() {
            Err(OpenError::Unsafe(found)) => assert_eq!(
                found,
                warning(
                    AppWarningKind::UnsafeFile,
                    WarningSubject::File(AppFile::Settings)
                )
            ),
            other => panic!("expected an unsafe file, got {other:?}"),
        }

        assert_eq!(fs::read_to_string(&target).unwrap(), "theirs");
        assert_eq!(mode(&target), 0o644);
    }

    #[test]
    fn a_replacement_that_cannot_be_renamed_leaves_no_temporary_file() {
        let home = tempfile::tempdir().unwrap();
        let (dirs, _) = prepare(&home);
        let settings = dirs.settings_file().unwrap();
        let root = home.path().join(".crontray");
        make_dir(&root.join("settings.toml"), 0o700);

        let result = settings.replace(b"new");

        assert!(result.is_err());
        assert!(root.join("settings.toml").is_dir());
        assert!(std::fs::read_dir(&root).unwrap().all(|entry| {
            !entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .contains(TEMP_SUFFIX)
        }));
    }

    #[test]
    fn a_fifo_is_refused_without_blocking() {
        let home = tempfile::tempdir().unwrap();
        let (dirs, _) = prepare(&home);
        mkfifo(
            &home.path().join(".crontray/logs/crontray.log"),
            Mode::from_bits_truncate(0o600),
        )
        .unwrap();
        let (sender, receiver) = mpsc::channel();

        thread::spawn(move || {
            for access in [FileAccess::Append, FileAccess::Create] {
                sender
                    .send(dirs.open(AppFile::DiagnosticLog, access))
                    .unwrap();
            }
        });

        for _ in 0..2 {
            assert_unsafe(receiver.recv_timeout(Duration::from_secs(5)).unwrap());
        }
    }

    #[test]
    fn a_directory_in_place_of_a_file_is_unsafe() {
        let home = tempfile::tempdir().unwrap();
        let (dirs, _) = prepare(&home);
        let log = home.path().join(".crontray/logs/crontray.log");
        make_dir(&log, 0o755);

        assert_unsafe(dirs.open(AppFile::DiagnosticLog, FileAccess::Append));

        assert_eq!(mode(&log), 0o755);
    }

    #[test]
    fn a_missing_settings_file_is_not_unsafe_and_is_not_created_by_looking() {
        let home = tempfile::tempdir().unwrap();
        let (dirs, _) = prepare(&home);

        let found = dirs.settings_file().unwrap();

        assert!(found.file.is_none() && found.warning.is_none());
        assert!(!home.path().join(".crontray/settings.toml").exists());
    }

    #[test]
    fn a_file_deleted_while_it_is_opened_is_tried_again_a_few_times() {
        for (missing, opened) in [(1, true), (OPEN_ATTEMPTS - 1, true), (usize::MAX, false)] {
            let mut calls = 0;

            let result = retry_missing(|| {
                calls += 1;
                if calls <= missing {
                    Err(OpenError::Missing)
                } else {
                    Ok(())
                }
            });

            assert_eq!(result.is_ok(), opened, "{missing}: {result:?}");
            assert_eq!(calls, OPEN_ATTEMPTS.min(missing.saturating_add(1)));
        }
    }

    #[test]
    fn a_new_file_is_private_and_reusable_without_truncation() {
        let home = tempfile::tempdir().unwrap();
        let (dirs, _) = prepare(&home);
        let lock = home.path().join(".crontray/crontray.lock");

        let mut first = dirs
            .open(AppFile::InstanceLock, FileAccess::Create)
            .unwrap();
        first.file.write_all(b"kept").unwrap();
        let mut second = dirs
            .open(AppFile::InstanceLock, FileAccess::Create)
            .unwrap();
        let mut content = String::new();
        second.file.read_to_string(&mut content).unwrap();

        assert_eq!(mode(&lock), 0o600);
        assert_eq!(content, "kept");
        assert_eq!((first.warning, second.warning), (None, None));
    }

    #[test]
    fn an_empty_or_unset_home_variable_uses_the_account_home() {
        let account = tempfile::tempdir().unwrap();
        for variable in [None, Some(OsString::new())] {
            let env = FakeEnv {
                home: variable,
                account_home: Some(account.path().into()),
                uid: me(),
            };

            let paths = AppPaths::resolve(&env).unwrap();

            assert_eq!(paths.crontray_dir(), account.path().join(".crontray"));
        }
    }

    #[test]
    fn an_unusable_home_is_no_data_location_and_nothing_is_created() {
        let base = tempfile::tempdir().unwrap();
        let file = base.path().join("file");
        fs::write(&file, "").unwrap();
        let missing = base.path().join("missing");
        let fallback = tempfile::tempdir().unwrap();
        let cases = [
            (None, None),
            (None, Some(PathBuf::new())),
            (
                Some(OsString::from("relative")),
                Some(fallback.path().into()),
            ),
            (Some(missing.clone().into()), Some(fallback.path().into())),
            (Some(file.into()), Some(fallback.path().into())),
        ];

        for (home, account_home) in cases {
            let env = FakeEnv {
                home,
                account_home,
                uid: me(),
            };

            assert!(matches!(
                AppPaths::resolve(&env),
                Err(StartupError::NoUsableDataLocation)
            ));
        }

        assert!(!missing.exists());
        assert_eq!(fs::read_dir(fallback.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_file_in_place_of_the_directory_stops_startup() {
        let home = tempfile::tempdir().unwrap();
        let root = home.path().join(".crontray");
        make_file(&root, "keep", 0o644);

        let error = paths_in(&home).ensure_private().unwrap_err();

        assert!(matches!(&error, StartupError::NotADirectory { path } if *path == root));
        assert!(error.to_string().contains(root.to_str().unwrap()));
        assert_eq!(fs::read_to_string(&root).unwrap(), "keep");
        assert_eq!(mode(&root), 0o644);
    }

    #[test]
    fn ct_fnd_32_linked_directory_is_not_followed() {
        let home = tempfile::tempdir().unwrap();
        let target = home.path().join("elsewhere");
        make_dir(&target, 0o755);
        symlink(&target, home.path().join(".crontray")).unwrap();

        let reason = refused_root(&paths_in(&home));

        assert_eq!(reason, "it is a link");
        assert_eq!(mode(&target), 0o755);
        assert_eq!(fs::read_dir(&target).unwrap().count(), 0);
    }

    #[test]
    fn ct_fnd_32_directory_that_cannot_be_created() {
        let home = tempfile::tempdir().unwrap();
        let paths = paths_in(&home);
        set_mode(home.path(), 0o500);

        let reason = refused_root(&paths);
        set_mode(home.path(), 0o700);

        assert!(reason.contains("Permission denied"), "{reason}");
        assert!(!paths.crontray_dir().exists());
    }

    #[test]
    fn an_unusable_log_directory_affects_only_the_log() {
        type Arrange = fn(&Path);
        let cases: [(Arrange, AppWarningKind); 3] = [
            (
                |logs| make_dir(logs, 0o500),
                AppWarningKind::LogDirUnwritable,
            ),
            (
                |logs| make_file(logs, "", 0o600),
                AppWarningKind::LogDirUnwritable,
            ),
            (
                |logs| symlink(logs.parent().unwrap(), logs).unwrap(),
                AppWarningKind::PermissionsNotRepairable,
            ),
        ];

        for (arrange, kind) in cases {
            let home = tempfile::tempdir().unwrap();
            let root = home.path().join(".crontray");
            make_dir(&root, 0o700);
            arrange(&root.join("logs"));

            let (dirs, warnings) = prepare(&home);

            assert_eq!(warnings, [warning(kind, WarningSubject::LogDirectory)]);
            assert!(matches!(
                dirs.open(AppFile::DiagnosticLog, FileAccess::Append),
                Err(OpenError::DirectoryUnusable)
            ));
            dirs.open(AppFile::InstanceLock, FileAccess::Create)
                .unwrap();
        }
    }
}
