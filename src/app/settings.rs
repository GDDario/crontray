//! The settings file, `settings.toml`.

use std::{
    io,
    sync::{Arc, Mutex, PoisonError},
};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use toml::Table;

use super::{
    paths::{AppFile, OpenError, PrivateDirs, SettingsFile},
    state::{AppWarning, AppWarningKind, WarningSubject},
};
use crate::{core::logging::LogLevel, notifications::Preferences};

/// What the user can configure. A key missing from the file has its default.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct Settings {
    pub log_level: LogLevel,
    /// Not written, as nothing changes them yet: what the file says stays.
    #[serde(skip_serializing)]
    pub notifications: NotificationSettings,
}

/// The kinds of problems that the user is told of.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct NotificationSettings {
    pub failure: bool,
    pub unexpected_termination: bool,
    pub missed_run: bool,
    pub scheduler_error: bool,
}

impl Default for NotificationSettings {
    fn default() -> Self {
        Self {
            failure: true,
            unexpected_termination: true,
            missed_run: true,
            scheduler_error: true,
        }
    }
}

impl From<NotificationSettings> for Preferences {
    fn from(settings: NotificationSettings) -> Self {
        Self {
            failure: settings.failure,
            termination: settings.unexpected_termination,
            missed: settings.missed_run,
            scheduler: settings.scheduler_error,
            ..Self::default()
        }
    }
}

/// Why the settings were not saved. The file is then as it was, except after a
/// failure to make an already replaced file durable.
#[derive(Debug, Error)]
pub enum SettingsError {
    /// There is no file that may be used.
    #[error("the settings file cannot be used")]
    Open(#[from] OpenError),

    /// The current file cannot be read, so it is not replaced.
    #[error("the current settings file cannot be read")]
    Unreadable(#[source] io::Error),

    /// The current file cannot be understood, so it is not replaced. The
    /// parser's message is dropped because it quotes the file.
    #[error("the current settings file is invalid")]
    Invalid,

    #[error("the settings cannot be encoded")]
    Encode(#[from] toml::ser::Error),

    #[error("the settings file cannot be written")]
    Write(#[source] io::Error),
}

/// Loads and saves the settings file.
pub struct SettingsStore {
    dirs: Arc<PrivateDirs>,
    /// A save reads before it writes, so two must not overlap.
    saving: Mutex<()>,
}

impl SettingsStore {
    pub fn new(dirs: Arc<PrivateDirs>) -> Self {
        Self {
            dirs,
            saving: Mutex::new(()),
        }
    }

    /// The settings in the file, or the defaults when it is missing or cannot
    /// be used, together with what the user must be told. Never changes the
    /// content of the file, but removes other users' access to it.
    pub fn load(&self) -> (Settings, Vec<AppWarning>) {
        let found = match self.dirs.settings_file() {
            Ok(found) => found,
            Err(OpenError::DirectoryUnusable | OpenError::Missing) => {
                return (Settings::default(), Vec::new());
            }
            Err(OpenError::Unsafe(warning)) => return (Settings::default(), vec![warning]),
            Err(OpenError::Io(_)) => {
                let warning = settings_warning(AppWarningKind::SettingsUnreadable);
                return (Settings::default(), vec![warning]);
            }
        };

        let mut warnings: Vec<AppWarning> = found.warning.into_iter().collect();
        let settings = match read(&found) {
            Ok((_, settings)) => settings,
            Err(error) => {
                let kind = match error {
                    SettingsError::Invalid => AppWarningKind::SettingsInvalid,
                    _ => AppWarningKind::SettingsUnreadable,
                };
                warnings.push(settings_warning(kind));
                Settings::default()
            }
        };

        (settings, warnings)
    }

    /// Writes `settings` over the current file, keeping the keys that this
    /// version does not know, including those added since the load. Comments
    /// and layout are not kept. A file that cannot be read or understood is
    /// refused and left as it is.
    pub fn save(&self, settings: &Settings) -> Result<(), SettingsError> {
        let _saving = self.saving.lock().unwrap_or_else(PoisonError::into_inner);
        let found = self.dirs.settings_file()?;
        let (mut table, _) = read(&found)?;
        table.extend(Table::try_from(settings)?);
        let content = toml::to_string(&table)?;

        found
            .replace(content.as_bytes())
            .map_err(SettingsError::Write)
    }
}

/// Every key in the file and the settings among them; both are empty or default
/// when there is no file.
fn read(found: &SettingsFile) -> Result<(Table, Settings), SettingsError> {
    let text = match &found.file {
        Some(file) => io::read_to_string(file).map_err(SettingsError::Unreadable)?,
        None => String::new(),
    };
    let table: Table = toml::from_str(&text).map_err(|_| SettingsError::Invalid)?;
    let settings = table
        .clone()
        .try_into()
        .map_err(|_| SettingsError::Invalid)?;

    Ok((table, settings))
}

fn settings_warning(kind: AppWarningKind) -> AppWarning {
    AppWarning {
        kind,
        subject: WarningSubject::File(AppFile::Settings),
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use std::{
        ffi::OsString,
        fs,
        os::unix::fs::{MetadataExt, PermissionsExt, symlink},
        path::{Path, PathBuf},
        sync::mpsc,
        thread,
        time::Duration,
    };

    use nix::{sys::stat::Mode, unistd::mkfifo};
    use tempfile::TempDir;

    use super::*;
    use crate::app::paths::{AppPaths, EnvSource, ProcessEnv};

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

    /// A temporary home with its prepared Crontray directory.
    struct Home {
        dir: TempDir,
        store: SettingsStore,
    }

    impl Home {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let env = FakeEnv(dir.path().into());
            let (dirs, _) = AppPaths::resolve(&env).unwrap().ensure_private().unwrap();
            let store = SettingsStore::new(Arc::new(dirs));
            Self { dir, store }
        }

        fn root(&self) -> PathBuf {
            self.dir.path().join(".crontray")
        }

        fn file(&self) -> PathBuf {
            self.root().join("settings.toml")
        }

        fn write(&self, content: &str) {
            make_file(&self.file(), content, 0o600);
        }

        fn link_to(&self, target: &Path) {
            symlink(target, self.file()).unwrap();
        }

        fn entries(&self) -> Vec<String> {
            entries(&self.root())
        }
    }

    fn entries(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn make_file(path: &Path, content: &str, mode: u32) {
        fs::write(path, content).unwrap();
        set_mode(path, mode);
    }

    fn set_mode(path: &Path, mode: u32) {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    fn mode(path: &Path) -> u32 {
        fs::symlink_metadata(path).unwrap().mode() & 0o7777
    }

    fn warning(kind: AppWarningKind) -> AppWarning {
        AppWarning {
            kind,
            subject: WarningSubject::File(AppFile::Settings),
        }
    }

    fn level(log_level: LogLevel) -> Settings {
        Settings {
            log_level,
            ..Settings::default()
        }
    }

    fn defaults_with(kind: AppWarningKind) -> (Settings, Vec<AppWarning>) {
        (Settings::default(), vec![warning(kind)])
    }

    #[test]
    fn ct_fnd_11_missing_settings_defaults() {
        let home = Home::new();

        let loaded = home.store.load();

        assert_eq!(loaded, (level(LogLevel::Info), vec![]));
        assert!(!home.file().exists());

        home.store.save(&loaded.0).unwrap();

        assert_eq!(
            fs::read_to_string(home.file()).unwrap(),
            "log_level = \"info\"\n"
        );
        assert_eq!(mode(&home.file()), 0o600);
        assert_eq!(home.entries(), ["logs", "settings.toml"]);
    }

    #[test]
    fn ct_fnd_12_invalid_settings_untouched() {
        let home = Home::new();
        home.write("log_level = [unclosed");

        let loaded = home.store.load();

        assert_eq!(loaded, defaults_with(AppWarningKind::SettingsInvalid));
        assert_eq!(fs::read(home.file()).unwrap(), b"log_level = [unclosed");
    }

    #[test]
    fn ct_fnd_13_save_preserves_unknown_keys() {
        let home = Home::new();
        home.write("future_option = 7\n");

        home.store.save(&level(LogLevel::Debug)).unwrap();

        let content = fs::read_to_string(home.file()).unwrap();
        assert!(content.contains("log_level = \"debug\""), "{content}");
        assert!(content.contains("future_option = 7"), "{content}");
        assert_eq!(mode(&home.file()), 0o600);
        assert_eq!(home.entries(), ["logs", "settings.toml"]);
    }

    #[test]
    fn ct_fnd_24_linked_settings_followed() {
        let home = Home::new();
        fs::create_dir(home.dir.path().join("dotfiles")).unwrap();
        let target = home.dir.path().join("dotfiles/crontray.toml");
        make_file(&target, "log_level = \"debug\"\n", 0o644);
        home.link_to(&target);

        let loaded = home.store.load();

        assert_eq!(loaded, (level(LogLevel::Debug), vec![]));
        assert_eq!(fs::read_link(home.file()).unwrap(), target);
        assert_eq!(mode(&target), 0o644);
    }

    #[test]
    fn every_level_is_written_in_lowercase_and_read_back() {
        let cases = [
            (LogLevel::Error, "error"),
            (LogLevel::Warn, "warn"),
            (LogLevel::Info, "info"),
            (LogLevel::Debug, "debug"),
            (LogLevel::Trace, "trace"),
        ];
        let home = Home::new();

        for (log_level, name) in cases {
            home.store.save(&level(log_level)).unwrap();

            let content = fs::read_to_string(home.file()).unwrap();
            assert_eq!(content, format!("log_level = \"{name}\"\n"));
            assert_eq!(home.store.load(), (level(log_level), vec![]));
        }
    }

    #[test]
    fn a_known_key_with_a_bad_value_is_invalid_and_is_not_overwritten() {
        for content in [
            "log_level = \"verbose\"\n",
            "log_level = \"DEBUG\"\n",
            "log_level = 3\n",
            "log_level = [unclosed",
        ] {
            let home = Home::new();
            home.write(content);

            assert_eq!(
                home.store.load(),
                defaults_with(AppWarningKind::SettingsInvalid)
            );
            assert!(matches!(
                home.store.save(&level(LogLevel::Debug)),
                Err(SettingsError::Invalid)
            ));
            assert_eq!(fs::read_to_string(home.file()).unwrap(), content);
            assert_eq!(home.entries(), ["logs", "settings.toml"]);
        }
    }

    #[test]
    fn a_file_that_is_not_text_is_unreadable_and_is_not_overwritten() {
        let home = Home::new();
        fs::write(home.file(), [0xff, 0xfe]).unwrap();
        set_mode(&home.file(), 0o600);

        assert_eq!(
            home.store.load(),
            defaults_with(AppWarningKind::SettingsUnreadable)
        );
        assert!(matches!(
            home.store.save(&Settings::default()),
            Err(SettingsError::Unreadable(_))
        ));
        assert_eq!(fs::read(home.file()).unwrap(), [0xff, 0xfe]);
    }

    #[test]
    fn a_file_without_read_permission_is_unreadable_and_is_not_overwritten() {
        let home = Home::new();
        make_file(&home.file(), "log_level = \"debug\"\n", 0o000);

        let loaded = home.store.load();
        let saved = home.store.save(&Settings::default());
        set_mode(&home.file(), 0o600);

        assert_eq!(loaded, defaults_with(AppWarningKind::SettingsUnreadable));
        assert!(matches!(saved, Err(SettingsError::Open(OpenError::Io(_)))));
        assert_eq!(
            fs::read_to_string(home.file()).unwrap(),
            "log_level = \"debug\"\n"
        );
    }

    #[test]
    fn a_broad_and_invalid_file_gives_both_warnings() {
        let home = Home::new();
        make_file(&home.file(), "log_level = 3\n", 0o644);

        let (_, warnings) = home.store.load();

        assert_eq!(
            warnings,
            [
                warning(AppWarningKind::PermissionsTooBroad),
                warning(AppWarningKind::SettingsInvalid)
            ]
        );
        assert_eq!(mode(&home.file()), 0o600);
        assert_eq!(fs::read_to_string(home.file()).unwrap(), "log_level = 3\n");
    }

    #[test]
    fn keys_added_after_the_load_survive_a_save() {
        let home = Home::new();
        home.write("log_level = \"warn\"\n");
        let (mut settings, _) = home.store.load();
        home.write("log_level = \"warn\"\nadded = \"by hand\"\n[future]\nx = 1\n");
        settings.log_level = LogLevel::Trace;

        home.store.save(&settings).unwrap();

        let content = fs::read_to_string(home.file()).unwrap();
        assert!(content.contains("log_level = \"trace\""), "{content}");
        assert!(content.contains("added = \"by hand\""), "{content}");
        assert!(content.contains("[future]\nx = 1"), "{content}");
    }

    #[test]
    fn a_failed_save_leaves_the_file_complete_and_nothing_behind() {
        let home = Home::new();
        home.write("log_level = \"warn\"\n");
        set_mode(&home.root(), 0o500);

        let saved = home.store.save(&level(LogLevel::Debug));
        set_mode(&home.root(), 0o700);

        assert!(matches!(saved, Err(SettingsError::Write(_))));
        assert_eq!(
            fs::read_to_string(home.file()).unwrap(),
            "log_level = \"warn\"\n"
        );
        assert_eq!(home.entries(), ["logs", "settings.toml"]);
    }

    #[test]
    fn a_stale_temporary_file_does_not_block_a_save() {
        let home = Home::new();
        make_file(
            &home.root().join("settings.toml.crontray-tmp"),
            "half",
            0o400,
        );

        home.store.save(&level(LogLevel::Debug)).unwrap();

        assert_eq!(home.store.load(), (level(LogLevel::Debug), vec![]));
        assert_eq!(
            fs::read_to_string(home.root().join("settings.toml.crontray-tmp")).unwrap(),
            "half"
        );
        assert_eq!(
            home.entries(),
            ["logs", "settings.toml", "settings.toml.crontray-tmp"]
        );
    }

    #[test]
    fn a_link_with_the_temporary_name_is_not_written_through() {
        let home = Home::new();
        let victim = home.dir.path().join("victim");
        make_file(&victim, "mine", 0o644);
        symlink(&victim, home.root().join("settings.toml.crontray-tmp")).unwrap();

        home.store.save(&level(LogLevel::Debug)).unwrap();

        assert_eq!(fs::read_to_string(&victim).unwrap(), "mine");
        assert_eq!(mode(&victim), 0o644);
        assert_eq!(mode(&home.file()), 0o600);
        assert_eq!(
            fs::read_link(home.root().join("settings.toml.crontray-tmp")).unwrap(),
            victim
        );
        assert_eq!(
            home.entries(),
            ["logs", "settings.toml", "settings.toml.crontray-tmp"]
        );
    }

    #[test]
    fn ct_fnd_36_save_through_link_with_long_target_name() {
        let home = Home::new();
        let dotfiles = home.dir.path().join("dotfiles");
        fs::create_dir(&dotfiles).unwrap();
        let target = dotfiles.join("x".repeat(255));
        make_file(&target, "log_level = \"info\"\n", 0o644);
        home.link_to(&target);

        home.store.save(&level(LogLevel::Debug)).unwrap();

        assert_eq!(
            fs::read_to_string(&target).unwrap(),
            "log_level = \"debug\"\n"
        );
        assert_eq!(mode(&target), 0o644);
        assert_eq!(fs::read_link(home.file()).unwrap(), target);
        assert_eq!(entries(&dotfiles), ["x".repeat(255)]);
    }

    #[test]
    fn ct_fnd_36_save_through_link_preserves_existing_adjacent_file() {
        let home = Home::new();
        let dotfiles = home.dir.path().join("dotfiles");
        fs::create_dir(&dotfiles).unwrap();
        let target = dotfiles.join("crontray.toml");
        let adjacent = dotfiles.join("crontray.toml.crontray-tmp");
        make_file(&target, "log_level = \"info\"\n", 0o644);
        make_file(&adjacent, "personal data", 0o400);
        home.link_to(&target);

        home.store.save(&level(LogLevel::Debug)).unwrap();

        assert_eq!(fs::read_to_string(&adjacent).unwrap(), "personal data");
        assert_eq!(mode(&adjacent), 0o400);
        assert_eq!(
            fs::read_to_string(&target).unwrap(),
            "log_level = \"debug\"\n"
        );
        assert_eq!(fs::read_link(home.file()).unwrap(), target);
    }

    #[test]
    fn ct_fnd_36_save_through_link() {
        let home = Home::new();
        let dotfiles = home.dir.path().join("dotfiles");
        fs::create_dir(&dotfiles).unwrap();
        let target = dotfiles.join("crontray.toml");
        make_file(&target, "log_level = \"info\"\n", 0o644);
        home.link_to(&target);

        home.store.save(&level(LogLevel::Debug)).unwrap();

        assert_eq!(
            fs::read_to_string(&target).unwrap(),
            "log_level = \"debug\"\n"
        );
        assert_eq!(mode(&target), 0o644);
        assert_eq!(fs::read_link(home.file()).unwrap(), target);
        assert_eq!(entries(&dotfiles), ["crontray.toml"]);
    }

    #[test]
    fn ct_fnd_36_save_through_a_chain_of_links() {
        let home = Home::new();
        let dotfiles = home.dir.path().join("dotfiles");
        fs::create_dir(&dotfiles).unwrap();
        let target = dotfiles.join("crontray.toml");
        make_file(&target, "future_option = 7\n", 0o640);
        // A chain of two relative links.
        symlink("crontray.toml", dotfiles.join("current")).unwrap();
        home.link_to(Path::new("../dotfiles/current"));

        home.store.save(&level(LogLevel::Debug)).unwrap();

        let content = fs::read_to_string(&target).unwrap();
        assert!(content.contains("log_level = \"debug\""), "{content}");
        assert!(content.contains("future_option = 7"), "{content}");
        assert_eq!(mode(&target), 0o640);
        assert_eq!(
            fs::read_link(home.file()).unwrap(),
            Path::new("../dotfiles/current")
        );
        assert_eq!(
            fs::read_link(dotfiles.join("current")).unwrap(),
            Path::new("crontray.toml")
        );
        assert_eq!(entries(&dotfiles), ["crontray.toml", "current"]);
        assert_eq!(home.entries(), ["logs", "settings.toml"]);
    }

    #[test]
    fn a_link_that_does_not_end_at_an_own_regular_file_is_not_used() {
        type Arrange = fn(&Path);
        let cases: [Arrange; 4] = [
            // Dangling.
            |_target| {},
            |target| fs::create_dir(target).unwrap(),
            |target| mkfifo(target, Mode::from_bits_truncate(0o600)).unwrap(),
            // A loop.
            |target| symlink(target, target).unwrap(),
        ];

        for arrange in cases {
            let home = Home::new();
            let target = home.dir.path().join("target");
            arrange(&target);
            home.link_to(&target);
            let store = home.store;
            let (sender, receiver) = mpsc::channel();

            thread::spawn(move || {
                let loaded = store.load();
                let saved = store.save(&level(LogLevel::Debug));
                sender.send((loaded, saved)).unwrap();
            });
            let (loaded, saved) = receiver.recv_timeout(Duration::from_secs(5)).unwrap();

            assert_eq!(loaded, defaults_with(AppWarningKind::UnsafeFile));
            assert!(matches!(
                saved,
                Err(SettingsError::Open(OpenError::Unsafe(found)))
                    if found == warning(AppWarningKind::UnsafeFile)
            ));
            let file = home.dir.path().join(".crontray/settings.toml");
            assert_eq!(fs::read_link(file).unwrap(), target);
        }
    }
}
