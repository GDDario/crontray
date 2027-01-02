//! Windows implementation. The Crontray directories are held open without
//! letting anyone delete or rename them, so that a path below them leads to the
//! same place for as long as Crontray runs. Files are checked on their own
//! handle, and a link or junction is opened itself rather than followed.

use std::{
    ffi::OsString,
    fs::{self, File, Metadata, OpenOptions},
    io::{self, Write},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use sha2::{Digest, Sha256};
use windows::Win32::Storage::FileSystem::{
    FILE_APPEND_DATA, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_READ_ATTRIBUTES,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, READ_CONTROL, SYNCHRONIZE, WRITE_DAC,
};

use super::{AppFile, EnvSource, FileAccess, OpenError, OpenedFile, ProcessEnv, StartupError};
use crate::{
    app::state::{AppWarning, AppWarningKind, WarningSubject},
    core::logging::LogFiles,
};

mod security;

use security::current_user;

const CRONTRAY_DIR: &str = ".crontray";
const LOG_DIR: &str = "logs";
/// The diagnostic log and its rotated files, from newest to oldest.
const LOG_NAMES: [&str; 3] = ["crontray.log", "crontray.log.1", "crontray.log.2"];
const TEMP_SUFFIX: &str = ".crontray-tmp";
static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);
/// How many names are tried for a temporary file.
const TEMP_ATTEMPTS: usize = 8;

/// To read and tighten who has access.
const CHECK: u32 = READ_CONTROL.0 | WRITE_DAC.0 | FILE_READ_ATTRIBUTES.0;
/// To write at the end only.
const APPEND: u32 = FILE_APPEND_DATA.0 | SYNCHRONIZE.0;

impl EnvSource for ProcessEnv {
    fn var(&self, name: &str) -> Option<OsString> {
        std::env::var_os(name)
    }

    fn account_home(&self) -> Option<PathBuf> {
        std::env::home_dir()
    }

    fn effective_user_id(&self) -> u32 {
        0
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
}

impl AppPaths {
    /// Uses `%USERPROFILE%`, or the profile of the account when it is unset or
    /// empty. A home that is relative or not an existing directory is refused
    /// rather than replaced, and is never created.
    pub fn resolve(env: &dyn EnvSource) -> Result<Self, StartupError> {
        let home = env
            .var("USERPROFILE")
            .filter(|home| !home.is_empty())
            .map(PathBuf::from)
            .or_else(|| env.account_home())
            .filter(|home| home.is_absolute() && home.is_dir())
            .ok_or(StartupError::NoUsableDataLocation)?;

        Ok(Self { home })
    }

    /// The Crontray directory.
    pub fn crontray_dir(&self) -> PathBuf {
        self.home.join(CRONTRAY_DIR)
    }

    /// Creates the missing directories and removes other users' access from
    /// those the user owns.
    ///
    /// Fails when the Crontray directory cannot be used, as the instance lock
    /// cannot then be held. An unusable log directory is left untouched,
    /// reported in the warnings, and refused by [`PrivateDirs::open`].
    pub fn ensure_private(&self) -> Result<(PrivateDirs, Vec<AppWarning>), StartupError> {
        let path = self.crontray_dir();
        let unusable = |source| StartupError::InstanceCheck {
            path: path.clone(),
            source,
        };
        let user = current_user().map_err(unusable)?;
        let root = match private_dir(&path, &user) {
            Ok(root) => root,
            Err(DirError::NotADirectory) => return Err(StartupError::NotADirectory { path }),
            Err(DirError::Refused(source) | DirError::Uncreatable(source)) => {
                return Err(unusable(source));
            }
        };

        let mut warnings: Vec<_> = root
            .warning(WarningSubject::CrontrayDirectory)
            .into_iter()
            .collect();
        let subject = WarningSubject::LogDirectory;
        let logs = match private_dir(&path.join(LOG_DIR), &user) {
            Ok(logs) => {
                warnings.extend(logs.warning(subject));
                Some(logs.handle)
            }
            Err(error) => {
                let kind = match error {
                    DirError::Refused(_) => AppWarningKind::PermissionsNotRepairable,
                    DirError::NotADirectory | DirError::Uncreatable(_) => {
                        AppWarningKind::LogDirUnwritable
                    }
                };
                warnings.push(AppWarning { kind, subject });
                None
            }
        };

        let dirs = PrivateDirs {
            user,
            path,
            _root: root.handle,
            logs,
        };
        Ok((dirs, warnings))
    }
}

/// A directory that is the user's alone.
struct PrivateDir {
    handle: File,
    tightened: bool,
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

/// Opens the directory at `path`, creating it if missing, and makes it private.
/// It cannot be deleted or renamed while the handle is open.
fn private_dir(path: &Path, user: &str) -> Result<PrivateDir, DirError> {
    match security::create_private_dir(path, user) {
        Err(error) if fs::symlink_metadata(path).is_err() => {
            return Err(DirError::Uncreatable(error));
        }
        // Whatever has the name is looked at below.
        Ok(()) | Err(_) => {}
    }

    let handle = OpenOptions::new()
        .access_mode(FILE_GENERIC_READ.0 | CHECK)
        .share_mode(FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0 | FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(path)
        .map_err(DirError::Refused)?;
    let found = handle.metadata().map_err(DirError::Refused)?;
    if is_link(&found) {
        return Err(DirError::Refused(io::Error::other("it is a link")));
    }
    if !found.is_dir() {
        return Err(DirError::NotADirectory);
    }

    let access = security::access(&handle, user).map_err(DirError::Refused)?;
    if !access.own {
        let reason = io::Error::other("it belongs to another user");
        return Err(DirError::Refused(reason));
    }
    if access.broad {
        security::make_private(&handle, user).map_err(DirError::Refused)?;
    }

    Ok(PrivateDir {
        handle,
        tightened: access.broad,
    })
}

/// Also a junction, a mount point, or a file kept in a cloud.
fn is_link(found: &Metadata) -> bool {
    found.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
}

/// The prepared directories. Holding one is the only way to open a Crontray
/// file, and a log directory that is not safe to use is simply not held.
#[derive(Debug)]
pub struct PrivateDirs {
    user: String,
    path: PathBuf,
    /// Keeps the directory in its place.
    _root: File,
    logs: Option<File>,
}

impl PrivateDirs {
    /// Opens `file` after checking, on the open handle, that it is a regular
    /// file of the user that nobody else can access. New files are private, as
    /// their directory is.
    pub fn open(&self, file: AppFile, access: FileAccess) -> Result<OpenedFile, OpenError> {
        if file == AppFile::DiagnosticLog && self.logs.is_none() {
            return Err(OpenError::DirectoryUnusable);
        }

        let mut options = OpenOptions::new();
        options.create(true);
        match access {
            FileAccess::Append => options.append(true).access_mode(APPEND | CHECK),
            FileAccess::Create => options
                .write(true)
                .truncate(false)
                .access_mode(FILE_GENERIC_READ.0 | FILE_GENERIC_WRITE.0 | CHECK),
        };

        self.open_checked(&self.path_of(file), file, &mut options)
    }

    /// Opens what is at `path` as `options` say, and checks it. Nothing is
    /// changed unless it is a regular file of the user.
    fn open_checked(
        &self,
        path: &Path,
        file: AppFile,
        options: &mut OpenOptions,
    ) -> Result<OpenedFile, OpenError> {
        // The lock is of use only while its file has its name. The log is
        // renamed while it is open.
        let share = match file {
            AppFile::InstanceLock => FILE_SHARE_READ | FILE_SHARE_WRITE,
            AppFile::DiagnosticLog | AppFile::Settings => {
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE
            }
        };
        let opened = options
            .share_mode(share.0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
            .open(path);
        let handle = match opened {
            Ok(handle) => handle,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Err(OpenError::Missing);
            }
            // Tell an unsafe object apart from an ordinary failure.
            Err(error) => {
                return Err(match fs::symlink_metadata(path) {
                    Ok(found) if !is_regular_file(&found) => unsafe_file(file),
                    _ => OpenError::Io(error),
                });
            }
        };

        let access = security::access(&handle, &self.user)?;
        if !is_regular_file(&handle.metadata()?) || !access.own {
            return Err(unsafe_file(file));
        }
        if access.broad {
            security::make_private(&handle, &self.user).map_err(|_| unsafe_file(file))?;
        }

        Ok(OpenedFile {
            file: handle,
            warning: access.broad.then_some(AppWarning {
                kind: AppWarningKind::PermissionsTooBroad,
                subject: WarningSubject::File(file),
            }),
        })
    }

    /// Where a file of the Crontray directory is.
    pub(in crate::app) fn path_of(&self, file: AppFile) -> PathBuf {
        match file {
            AppFile::DiagnosticLog => self.path.join(LOG_DIR).join(file_name(file)),
            AppFile::Settings | AppFile::InstanceLock => self.path.join(file_name(file)),
        }
    }

    /// A name for this directory of this user, the same in every process and
    /// however the path is written.
    pub(in crate::app) fn unique_name(&self) -> String {
        let path = fs::canonicalize(&self.path).unwrap_or_else(|_| self.path.clone());
        let digest = Sha256::digest(path.to_string_lossy().to_lowercase());
        let digits: String = digest[..8]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();

        format!("{}.{digits}", self.user)
    }

    /// Why the lock file that could not be opened is not used, in words for
    /// the user.
    pub(in crate::app) fn lock_refusal(&self, error: OpenError) -> io::Error {
        let found = fs::symlink_metadata(self.path_of(AppFile::InstanceLock));
        match (found, error) {
            (Ok(found), _) if is_link(&found) => io::Error::other("it is a link"),
            (Ok(found), _) if found.is_dir() => io::Error::other("it is a directory"),
            (_, OpenError::Unsafe(_)) => io::Error::other("it belongs to another user"),
            (_, OpenError::Io(error)) => error,
            (_, error) => io::Error::other(error),
        }
    }

    /// The files of the diagnostic log, after checking all of them: if one is
    /// unsafe none is renamed or deleted. Those that are used are made private,
    /// with one warning for all, and cut to `limit` bytes if something left
    /// them longer.
    pub(in crate::app) fn log_files(
        self: Arc<Self>,
        limit: u64,
    ) -> Result<(DiagnosticLogFiles, Option<AppWarning>), OpenError> {
        let dir = self.log_dir().ok_or(OpenError::DirectoryUnusable)?;
        check_log_names(&dir)?;

        let mut warning = None;
        for name in LOG_NAMES {
            let mut options = OpenOptions::new();
            options
                .write(true)
                .access_mode(FILE_GENERIC_WRITE.0 | CHECK);
            let path = dir.join(name);
            let found = match self.open_checked(&path, AppFile::DiagnosticLog, &mut options) {
                Ok(found) => found,
                Err(OpenError::Missing) => continue,
                Err(error) => return Err(error),
            };
            warning = warning.or(found.warning);
            if found.file.metadata()?.len() > limit {
                found.file.set_len(limit)?;
            }
        }

        Ok((DiagnosticLogFiles(self), warning))
    }

    fn log_dir(&self) -> Option<PathBuf> {
        self.logs.as_ref().map(|_| self.path.join(LOG_DIR))
    }

    /// Finds the settings file, which unlike the other files may be a link to
    /// a file that the user keeps elsewhere. Such a target is used only when it
    /// is a regular file of the user, and its permissions are the user's own.
    pub(in crate::app) fn settings_file(&self) -> Result<SettingsFile, OpenError> {
        let settings = AppFile::Settings;
        let path = self.path_of(settings);
        if fs::symlink_metadata(&path).is_ok_and(|found| is_link(&found)) {
            return self.linked_settings_file(&path);
        }

        let mut options = OpenOptions::new();
        options.read(true).access_mode(FILE_GENERIC_READ.0 | CHECK);
        let (file, warning) = match self.open_checked(&path, settings, &mut options) {
            Ok(opened) => (Some(opened.file), opened.warning),
            Err(OpenError::Missing) => (None, None),
            Err(error) => return Err(error),
        };

        Ok(SettingsFile {
            file,
            warning,
            path,
        })
    }

    fn linked_settings_file(&self, link: &Path) -> Result<SettingsFile, OpenError> {
        // Fails for a link that leads nowhere or around in circles.
        let path = fs::canonicalize(link).map_err(|_| unsafe_file(AppFile::Settings))?;
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0 | FILE_FLAG_BACKUP_SEMANTICS.0)
            .open(&path)?;
        let own = security::access(&file, &self.user)?.own;
        if !own || !is_regular_file(&file.metadata()?) {
            return Err(unsafe_file(AppFile::Settings));
        }

        Ok(SettingsFile {
            file: Some(file),
            warning: None,
            path,
        })
    }
}

/// Fails if something that is not a regular file has one of the names of the
/// log, because rotation would rename or delete it. Changes nothing.
fn check_log_names(dir: &Path) -> Result<(), OpenError> {
    for name in LOG_NAMES {
        match fs::symlink_metadata(dir.join(name)) {
            Ok(found) if !is_regular_file(&found) => {
                return Err(unsafe_file(AppFile::DiagnosticLog));
            }
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.into()),
            Ok(_) | Err(_) => {}
        }
    }

    Ok(())
}

/// The diagnostic log and its rotated files.
pub struct DiagnosticLogFiles(Arc<PrivateDirs>);

impl LogFiles for DiagnosticLogFiles {
    fn open_current(&self) -> io::Result<File> {
        let opened = self.0.open(AppFile::DiagnosticLog, FileAccess::Append);

        opened.map(|opened| opened.file).map_err(io::Error::other)
    }

    fn rotate(&self) -> io::Result<()> {
        let dir = self.0.log_dir().ok_or(io::ErrorKind::NotFound)?;
        // Checked again: a name may have been taken since the start.
        check_log_names(&dir).map_err(io::Error::other)?;

        let [current, previous, oldest] = LOG_NAMES;
        // Oldest first, so that each rename replaces only what is discarded.
        for (from, to) in [(previous, oldest), (current, previous)] {
            match fs::rename(dir.join(from), dir.join(to)) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                Ok(()) | Err(_) => {}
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
    path: PathBuf,
}

impl SettingsFile {
    /// Replaces the file in one step, so that it is always complete: the old
    /// content or the new one. A link that led here is not touched.
    pub fn replace(&self, content: &[u8]) -> io::Result<()> {
        for _ in 0..TEMP_ATTEMPTS {
            let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let name = format!("{TEMP_SUFFIX}-{}-{sequence}", std::process::id());
            let temp = self.path.with_file_name(name);
            let file = match File::create_new(&temp) {
                Ok(file) => file,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            };

            let result = self.write_and_replace(&temp, file, content);
            if result.is_err() {
                // Only remove the entry created by this attempt.
                let _ = fs::remove_file(&temp);
            }
            return result;
        }

        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "temporary file names exhausted",
        ))
    }

    fn write_and_replace(&self, temp: &Path, mut file: File, content: &[u8]) -> io::Result<()> {
        file.write_all(content)?;
        file.sync_all()?;
        drop(file);

        if self.file.is_some() {
            security::replace_file(&self.path, temp)
        } else {
            fs::rename(temp, &self.path)
        }
    }
}

fn is_regular_file(found: &Metadata) -> bool {
    found.is_file() && !is_link(found)
}

fn unsafe_file(file: AppFile) -> OpenError {
    OpenError::Unsafe(AppWarning {
        kind: AppWarningKind::UnsafeFile,
        subject: WarningSubject::File(file),
    })
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use tempfile::TempDir;

    use super::*;
    use crate::{
        app::{
            instance::{InstanceError, InstanceLock},
            settings::{Settings, SettingsStore},
        },
        core::logging::{LogLevel, RotatingWriter},
    };

    struct FakeEnv(PathBuf);

    impl EnvSource for FakeEnv {
        fn var(&self, name: &str) -> Option<OsString> {
            (name == "USERPROFILE").then(|| self.0.clone().into())
        }

        fn account_home(&self) -> Option<PathBuf> {
            None
        }

        fn effective_user_id(&self) -> u32 {
            0
        }
    }

    fn paths_in(home: &TempDir) -> AppPaths {
        AppPaths::resolve(&FakeEnv(home.path().into())).unwrap()
    }

    fn prepare(home: &TempDir) -> (PrivateDirs, Vec<AppWarning>) {
        paths_in(home).ensure_private().unwrap()
    }

    fn root(home: &TempDir) -> PathBuf {
        home.path().join(".crontray")
    }

    /// Everyone with access to `path`, as Windows itself tells.
    fn granted(path: &Path) -> Vec<String> {
        let script = "(Get-Acl -LiteralPath $env:CRONTRAY_TEST_PATH).Access | ForEach-Object { \
             $_.IdentityReference.Translate([Security.Principal.SecurityIdentifier]).Value }";
        let output = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .env("CRONTRAY_TEST_PATH", path)
            // One set by a newer PowerShell keeps this one from starting right.
            .env_remove("PSModulePath")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let mut found: Vec<_> = String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect();
        found.sort();
        found.dedup();
        found
    }

    /// Lets every user read what is at `path`.
    fn open_to_everyone(path: &Path) {
        let output = Command::new("icacls.exe")
            .arg(path)
            .args(["/grant", "*S-1-1-0:R"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    }

    fn only_me() -> Vec<String> {
        let mut expected = vec![current_user().unwrap(), "S-1-5-18".to_owned()];
        expected.sort();
        expected
    }

    /// Makes a junction, which unlike a symbolic link needs no privilege.
    fn junction(link: &Path, target: &Path) {
        let output = Command::new("cmd.exe")
            .args(["/C", "mklink", "/J"])
            .args([link, target])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    }

    #[test]
    fn ct_win_12_unelevated_private_storage() {
        let home = tempfile::tempdir().unwrap();

        let (dirs, warnings) = prepare(&home);
        dirs.open(AppFile::DiagnosticLog, FileAccess::Append)
            .unwrap();

        assert_eq!(warnings, []);
        for path in [
            root(&home),
            root(&home).join("logs"),
            root(&home).join("logs/crontray.log"),
        ] {
            assert_eq!(granted(&path), only_me(), "{}", path.display());
        }
    }

    #[test]
    fn broad_access_is_taken_away() {
        let home = tempfile::tempdir().unwrap();
        fs::create_dir(root(&home)).unwrap();
        open_to_everyone(&root(&home));

        let (dirs, warnings) = prepare(&home);

        let subject = WarningSubject::CrontrayDirectory;
        let kind = AppWarningKind::PermissionsTooBroad;
        assert_eq!(warnings, [AppWarning { kind, subject }]);
        assert_eq!(granted(&root(&home)), only_me());

        let lock = root(&home).join("crontray.lock");
        fs::write(&lock, "").unwrap();
        open_to_everyone(&lock);
        let opened = dirs
            .open(AppFile::InstanceLock, FileAccess::Create)
            .unwrap();
        assert_eq!(opened.warning.unwrap().kind, kind);
        assert_eq!(granted(&lock), only_me());
    }

    #[test]
    fn a_junction_in_place_of_the_directory_is_not_followed() {
        let home = tempfile::tempdir().unwrap();
        let target = home.path().join("elsewhere");
        fs::create_dir(&target).unwrap();
        junction(&root(&home), &target);

        let error = paths_in(&home).ensure_private().unwrap_err();

        assert!(
            matches!(&error, StartupError::InstanceCheck { source, .. }
                if source.to_string() == "it is a link"),
            "{error:?}"
        );
        assert_eq!(fs::read_dir(&target).unwrap().count(), 0);
    }

    #[test]
    fn a_file_in_place_of_the_directory_stops_startup() {
        let home = tempfile::tempdir().unwrap();
        fs::write(root(&home), "keep").unwrap();

        let error = paths_in(&home).ensure_private().unwrap_err();

        assert!(matches!(error, StartupError::NotADirectory { .. }));
        assert_eq!(fs::read_to_string(root(&home)).unwrap(), "keep");
    }

    #[test]
    fn an_unusable_log_directory_affects_only_the_log() {
        let home = tempfile::tempdir().unwrap();
        let target = home.path().join("elsewhere");
        fs::create_dir(&target).unwrap();
        drop(prepare(&home));
        fs::remove_dir(root(&home).join("logs")).unwrap();
        junction(&root(&home).join("logs"), &target);

        let (dirs, warnings) = prepare(&home);

        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].subject, WarningSubject::LogDirectory);
        assert!(matches!(
            dirs.open(AppFile::DiagnosticLog, FileAccess::Append),
            Err(OpenError::DirectoryUnusable)
        ));
        dirs.open(AppFile::InstanceLock, FileAccess::Create)
            .unwrap();
        assert_eq!(fs::read_dir(&target).unwrap().count(), 0);
    }

    #[test]
    fn a_directory_in_place_of_a_file_is_unsafe() {
        let home = tempfile::tempdir().unwrap();
        let (dirs, _) = prepare(&home);
        fs::create_dir(root(&home).join("logs/crontray.log")).unwrap();

        let opened = dirs.open(AppFile::DiagnosticLog, FileAccess::Append);

        assert!(matches!(opened, Err(OpenError::Unsafe(_))), "{opened:?}");
    }

    #[test]
    fn the_held_lock_keeps_others_out_and_cannot_be_deleted() {
        let home = tempfile::tempdir().unwrap();
        let (dirs, _) = prepare(&home);
        let held = InstanceLock::acquire(&dirs).unwrap();

        let second = InstanceLock::acquire(&dirs);

        assert!(matches!(second, Err(InstanceError::AlreadyRunning(None))));
        fs::remove_file(root(&home).join("crontray.lock")).unwrap_err();
        fs::rename(root(&home), home.path().join("moved")).unwrap_err();
        drop(held);
        InstanceLock::acquire(&dirs).unwrap();
    }

    #[test]
    fn the_log_rotates_while_it_is_open() {
        let home = tempfile::tempdir().unwrap();
        let (dirs, _) = prepare(&home);
        let (files, _) = Arc::new(dirs).log_files(10).unwrap();
        let mut writer = RotatingWriter::open(files, 10).unwrap();

        for line in ["first....\n", "second...\n", "third....\n", "fourth...\n"] {
            writer.write_all(line.as_bytes()).unwrap();
        }

        let read = |name| fs::read_to_string(root(&home).join("logs").join(name)).unwrap();
        assert_eq!(
            LOG_NAMES.map(read),
            ["fourth...\n", "third....\n", "second...\n"]
        );
    }

    #[test]
    fn settings_are_saved_and_keep_what_is_not_known() {
        let home = tempfile::tempdir().unwrap();
        let (dirs, _) = prepare(&home);
        let store = SettingsStore::new(Arc::new(dirs));
        let file = root(&home).join("settings.toml");
        assert_eq!(store.load(), (Settings::default(), vec![]));
        assert!(!file.exists());

        let debug = Settings {
            log_level: LogLevel::Debug,
            ..Settings::default()
        };
        store.save(&Settings::default()).unwrap();
        fs::write(&file, "future_option = 7\n").unwrap();
        store.save(&debug).unwrap();

        assert_eq!(store.load(), (debug, vec![]));
        let content = fs::read_to_string(&file).unwrap();
        assert!(content.contains("future_option = 7"), "{content}");
        assert_eq!(granted(&file), only_me());
        assert_eq!(fs::read_dir(root(&home)).unwrap().count(), 2);
    }

    #[test]
    fn an_unusable_home_is_no_data_location() {
        let home = tempfile::tempdir().unwrap();
        for path in [home.path().join("missing"), "relative".into()] {
            assert!(matches!(
                AppPaths::resolve(&FakeEnv(path)),
                Err(StartupError::NoUsableDataLocation)
            ));
        }
    }
}
