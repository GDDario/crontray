//! Diagnostic logging of the application: where it goes and at which level.

use std::{
    io::{self, Write},
    sync::Arc,
};

use super::{
    paths::{EnvSource, OpenError, PrivateDirs},
    state::{AppWarning, AppWarningKind, WarningSubject},
};
use crate::core::logging::{
    self, FlushGuard, LOG_FILE_LIMIT, LogLevel, LogSubscriber, RotatingWriter,
};

/// The environment variable that overrides the log level of the settings file.
pub const LOG_LEVEL_VARIABLE: &str = "CRONTRAY_LOG";

/// What standard error is connected to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Stderr {
    Terminal,
    Redirected,
}

/// Logging that is ready to be installed.
pub struct Diagnostics {
    /// Not installed yet: events reach the log only after it is.
    pub subscriber: LogSubscriber,
    /// Keep until exit; dropping it writes what is still queued.
    pub guard: FlushGuard,
    /// The level in effect.
    pub level: LogLevel,
    /// What the user must be told.
    pub warnings: Vec<AppWarning>,
}

/// Prepares logging to the diagnostic log, and to standard error when that is a
/// terminal or the log file cannot be used. `configured` is the level of the
/// settings file.
pub fn prepare(
    dirs: Arc<PrivateDirs>,
    configured: LogLevel,
    env: &dyn EnvSource,
    stderr: Stderr,
) -> Diagnostics {
    prepare_with(dirs, configured, env, stderr, io::stderr())
}

fn prepare_with<E>(
    dirs: Arc<PrivateDirs>,
    configured: LogLevel,
    env: &dyn EnvSource,
    stderr: Stderr,
    stderr_writer: E,
) -> Diagnostics
where
    E: Write + Send + 'static,
{
    let mut warnings = Vec::new();
    let override_value = env.var(LOG_LEVEL_VARIABLE);
    let level =
        logging::effective_level(override_value.as_deref(), configured).unwrap_or_else(|_| {
            warnings.push(AppWarning {
                kind: AppWarningKind::InvalidLogLevelOverride,
                subject: WarningSubject::LogLevelOverride,
            });
            configured
        });
    let file = open_log(dirs, &mut warnings);
    let stderr_writer = (stderr == Stderr::Terminal || file.is_none()).then_some(stderr_writer);
    let (subscriber, guard) = logging::subscriber(level, file, stderr_writer);

    Diagnostics {
        subscriber,
        guard,
        level,
        warnings,
    }
}

/// The writer of the diagnostic log, or `None` with the reason in `warnings`.
fn open_log(
    dirs: Arc<PrivateDirs>,
    warnings: &mut Vec<AppWarning>,
) -> Option<RotatingWriter<impl logging::LogFiles + Send + 'static + use<>>> {
    let unwritable = AppWarning {
        kind: AppWarningKind::LogDirUnwritable,
        subject: WarningSubject::LogDirectory,
    };
    let (files, tightened) = match dirs.log_files(LOG_FILE_LIMIT) {
        Ok(checked) => checked,
        Err(error) => {
            warnings.extend(match error {
                // Reported when the directory was prepared.
                OpenError::DirectoryUnusable => None,
                OpenError::Unsafe(warning) => Some(warning),
                OpenError::Missing | OpenError::Io(_) => Some(unwritable),
            });
            return None;
        }
    };
    warnings.extend(tightened);

    RotatingWriter::open(files, LOG_FILE_LIMIT)
        .inspect_err(|_| warnings.push(unwritable))
        .ok()
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use std::{
        ffi::OsString,
        fs,
        io::Write,
        os::unix::{
            ffi::OsStringExt,
            fs::{MetadataExt, PermissionsExt, symlink},
        },
        path::PathBuf,
        sync::Mutex,
    };

    use tempfile::TempDir;

    use super::*;
    use crate::app::paths::{AppFile, AppPaths, ProcessEnv};

    const NAMES: [&str; 3] = ["crontray.log", "crontray.log.1", "crontray.log.2"];
    const LIMIT: usize = LOG_FILE_LIMIT as usize;
    const MIB: usize = 1024 * 1024;

    struct FakeEnv {
        home: PathBuf,
        level: Option<OsString>,
    }

    impl EnvSource for FakeEnv {
        fn var(&self, name: &str) -> Option<OsString> {
            match name {
                "HOME" => Some(self.home.clone().into()),
                LOG_LEVEL_VARIABLE => self.level.clone(),
                _ => None,
            }
        }

        fn account_home(&self) -> Option<PathBuf> {
            None
        }

        fn effective_user_id(&self) -> u32 {
            ProcessEnv.effective_user_id()
        }
    }

    /// Stands in for standard error.
    #[derive(Clone, Default)]
    struct Captured(Arc<Mutex<Vec<u8>>>);

    impl Captured {
        fn text(&self) -> String {
            String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
        }
    }

    impl Write for Captured {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// A temporary home with a log directory that exists.
    struct Home {
        dir: TempDir,
    }

    impl Home {
        fn new() -> Self {
            let home = Self {
                dir: tempfile::tempdir().unwrap(),
            };
            home.dirs();
            home
        }

        fn env(&self, level: Option<OsString>) -> FakeEnv {
            FakeEnv {
                home: self.dir.path().into(),
                level,
            }
        }

        fn dirs(&self) -> Arc<PrivateDirs> {
            let paths = AppPaths::resolve(&self.env(None)).unwrap();
            Arc::new(paths.ensure_private().unwrap().0)
        }

        fn logs(&self) -> PathBuf {
            self.dir.path().join(".crontray/logs")
        }

        fn log(&self, name: &str) -> PathBuf {
            self.logs().join(name)
        }

        fn write(&self, name: &str, content: &[u8], mode: u32) {
            fs::write(self.log(name), content).unwrap();
            set_mode(&self.log(name), mode);
        }

        fn read(&self, name: &str) -> String {
            fs::read_to_string(self.log(name)).unwrap()
        }

        fn entries(&self) -> Vec<String> {
            let mut names: Vec<String> = fs::read_dir(self.logs())
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        }

        fn prepare(&self, configured: LogLevel, level: Option<&str>) -> Diagnostics {
            self.prepare_captured(configured, level.map(OsString::from), Stderr::Redirected)
                .0
        }

        fn prepare_captured(
            &self,
            configured: LogLevel,
            level: Option<OsString>,
            stderr: Stderr,
        ) -> (Diagnostics, Captured) {
            let captured = Captured::default();
            let diagnostics = prepare_with(
                self.dirs(),
                configured,
                &self.env(level),
                stderr,
                captured.clone(),
            );
            (diagnostics, captured)
        }
    }

    fn set_mode(path: &std::path::Path, mode: u32) {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    fn mode(path: &std::path::Path) -> u32 {
        fs::symlink_metadata(path).unwrap().mode() & 0o7777
    }

    /// Emits with the subscriber in place, then flushes.
    fn log(diagnostics: Diagnostics, emit: impl FnOnce()) {
        tracing::subscriber::with_default(diagnostics.subscriber, emit);
        drop(diagnostics.guard);
    }

    fn one_of_each_level() {
        tracing::error!("at error");
        tracing::warn!("at warn");
        tracing::info!("at info");
        tracing::debug!("at debug");
        tracing::trace!("at trace");
    }

    fn levels_in(text: &str) -> Vec<&str> {
        ["error", "warn", "info", "debug", "trace"]
            .into_iter()
            .filter(|level| text.contains(&format!("at {level}")))
            .collect()
    }

    /// Events of about 1 KiB each, numbered from zero.
    fn numbered_events(count: usize) {
        let padding = "x".repeat(1000);
        for number in 0..count {
            tracing::info!(task_id = number, source = padding.as_str(), "event");
        }
    }

    /// The numbers of the events in `text`, which must hold complete lines only.
    fn numbers_in(text: &str) -> Vec<usize> {
        assert!(text.is_empty() || text.ends_with('\n'));
        text.lines()
            .map(|line| {
                assert!(line.ends_with("x\""), "incomplete line");
                let (_, rest) = line.split_once("task_id=").expect("not an event");
                rest.split(' ').next().unwrap().parse().unwrap()
            })
            .collect()
    }

    /// Lines of 1 KiB that fill exactly `size` bytes.
    fn filler(letter: char, size: usize) -> Vec<u8> {
        let line = format!("{}\n", letter.to_string().repeat(1023));
        line.bytes().cycle().take(size).collect()
    }

    fn log_warning(kind: AppWarningKind) -> AppWarning {
        AppWarning {
            kind,
            subject: WarningSubject::File(AppFile::DiagnosticLog),
        }
    }

    /// The level of the file, the override, the effective level, the events
    /// that reach the log, and the warnings.
    type Row = (
        LogLevel,
        Option<&'static str>,
        LogLevel,
        &'static [&'static str],
        Vec<AppWarning>,
    );

    #[test]
    fn ct_fnd_08_log_level_precedence() {
        let invalid = AppWarning {
            kind: AppWarningKind::InvalidLogLevelOverride,
            subject: WarningSubject::LogLevelOverride,
        };
        let rows: [Row; 3] = [
            (
                LogLevel::Info,
                None,
                LogLevel::Info,
                &["error", "warn", "info"],
                vec![],
            ),
            (
                LogLevel::Info,
                Some("debug"),
                LogLevel::Debug,
                &["error", "warn", "info", "debug"],
                vec![],
            ),
            (
                LogLevel::Warn,
                Some("verbose"),
                LogLevel::Warn,
                &["error", "warn"],
                vec![invalid],
            ),
        ];

        for (file, env, effective, written, warnings) in rows {
            let home = Home::new();

            let diagnostics = home.prepare(file, env);

            assert_eq!(diagnostics.level, effective);
            assert_eq!(diagnostics.warnings, warnings);
            log(diagnostics, one_of_each_level);
            assert_eq!(levels_in(&home.read(NAMES[0])), written);
        }
    }

    #[test]
    fn only_the_names_of_the_settings_file_override_the_level() {
        let cases = [
            (OsString::new(), 0),
            (OsString::from("DEBUG"), 1),
            (OsString::from(" debug"), 1),
            (OsString::from_vec(vec![0xff]), 1),
        ];

        for (value, warnings) in cases {
            let home = Home::new();

            let (diagnostics, _) =
                home.prepare_captured(LogLevel::Warn, Some(value), Stderr::Redirected);

            assert_eq!(diagnostics.level, LogLevel::Warn);
            assert_eq!(diagnostics.warnings.len(), warnings);
        }
    }

    #[test]
    fn ct_fnd_25_log_rotation_bounded() {
        let home = Home::new();
        for (name, letter) in NAMES.into_iter().zip(['a', 'b', 'c']) {
            home.write(name, &filler(letter, LIMIT), 0o600);
        }
        let count = 6 * MIB / 1024;

        log(home.prepare(LogLevel::Info, None), || {
            numbered_events(count)
        });

        assert_eq!(home.entries(), NAMES);
        let sizes = NAMES.map(|name| fs::metadata(home.log(name)).unwrap().len());
        assert!(
            sizes.iter().all(|size| *size <= LOG_FILE_LIMIT),
            "{sizes:?}"
        );
        assert!(sizes.iter().sum::<u64>() <= 15 * MIB as u64, "{sizes:?}");
        // The newest of the old files is the oldest one left.
        assert_eq!(home.read(NAMES[2]).into_bytes(), filler('a', LIMIT));
        let kept = [home.read(NAMES[1]), home.read(NAMES[0])].concat();
        assert_eq!(numbers_in(&kept), (0..count).collect::<Vec<_>>());
    }

    #[test]
    fn a_partly_filled_log_is_continued() {
        let home = Home::new();
        home.write(NAMES[0], b"earlier\n", 0o600);

        log(home.prepare(LogLevel::Info, None), one_of_each_level);

        assert!(home.read(NAMES[0]).starts_with("earlier\n"));
        assert_eq!(levels_in(&home.read(NAMES[0])), ["error", "warn", "info"]);
        assert_eq!(home.entries(), [NAMES[0]]);
        assert_eq!(mode(&home.log(NAMES[0])), 0o600);
    }

    #[test]
    fn events_have_a_utc_time_a_level_a_target_and_no_colour() {
        let home = Home::new();

        log(home.prepare(LogLevel::Info, None), || {
            tracing::info!(source = "settings", "loaded");
        });

        let text = home.read(NAMES[0]);
        let fields: Vec<&str> = text.split_whitespace().collect();
        assert!(
            fields[0].ends_with('Z') && fields[0].contains('T'),
            "{text}"
        );
        assert_eq!(fields[1], "INFO");
        assert_eq!(fields[2], "crontray::app::diagnostics::tests:");
        assert_eq!(fields[3..], ["loaded", "source=\"settings\""]);
        assert!(!text.contains('\u{1b}'));
    }

    #[test]
    fn an_oversized_event_is_cut_to_the_limit() {
        let home = Home::new();
        home.write(NAMES[0], b"earlier\n", 0o600);

        log(home.prepare(LogLevel::Info, None), || {
            tracing::info!(source = "x".repeat(LIMIT).as_str(), "event");
            tracing::info!("next");
        });

        assert_eq!(home.read(NAMES[2]), "earlier\n");
        let cut = home.read(NAMES[1]);
        assert_eq!(cut.len(), LIMIT);
        assert!(cut.ends_with("x\n"));
        assert!(home.read(NAMES[0]).ends_with("next\n"));
    }

    #[test]
    fn a_failed_rotation_does_not_grow_the_log_and_is_tried_again() {
        let home = Home::new();
        let full = filler('a', LIMIT - 10);
        home.write(NAMES[0], &full, 0o600);
        let diagnostics = home.prepare(LogLevel::Info, None);
        let logs = home.logs();
        let guard = diagnostics.guard;

        tracing::subscriber::with_default(diagnostics.subscriber, || {
            set_mode(&logs, 0o500);
            tracing::info!("dropped");
        });
        drop(guard);
        set_mode(&logs, 0o700);

        assert_eq!(home.read(NAMES[0]).into_bytes(), full);
        assert_eq!(home.entries(), [NAMES[0]]);
    }

    #[test]
    fn the_writer_rotates_once_it_can_again() {
        let home = Home::new();
        let full = filler('a', LIMIT);
        home.write(NAMES[0], &full, 0o600);
        let (files, _) = home.dirs().log_files(LOG_FILE_LIMIT).unwrap();
        let mut writer = RotatingWriter::open(files, LOG_FILE_LIMIT).unwrap();

        set_mode(&home.logs(), 0o500);
        let refused = writer.write_all(b"lost\n");
        set_mode(&home.logs(), 0o700);
        writer.write_all(b"kept\n").unwrap();

        assert!(refused.is_err());
        assert_eq!(home.read(NAMES[0]), "kept\n");
        assert_eq!(home.read(NAMES[1]).into_bytes(), full);
    }

    #[test]
    fn a_rotated_name_taken_by_a_link_is_left_alone_while_running() {
        let home = Home::new();
        let full = filler('a', LIMIT);
        home.write(NAMES[0], &full, 0o600);
        let (files, _) = home.dirs().log_files(LOG_FILE_LIMIT).unwrap();
        let mut writer = RotatingWriter::open(files, LOG_FILE_LIMIT).unwrap();
        symlink("elsewhere", home.log(NAMES[2])).unwrap();

        let refused = writer.write_all(b"lost\n");

        assert!(refused.is_err());
        assert_eq!(home.read(NAMES[0]).into_bytes(), full);
        assert_eq!(
            fs::read_link(home.log(NAMES[2])).unwrap(),
            PathBuf::from("elsewhere")
        );
        assert_eq!(home.entries(), [NAMES[0], NAMES[2]]);
    }

    #[test]
    fn an_unsafe_rotated_file_turns_file_logging_off_and_nothing_changes() {
        for name in [NAMES[1], NAMES[2]] {
            let home = Home::new();
            let target = home.dir.path().join("notes");
            fs::write(&target, "mine").unwrap();
            set_mode(&target, 0o644);
            home.write(NAMES[0], b"earlier\n", 0o644);
            symlink(&target, home.log(name)).unwrap();

            let (diagnostics, stderr) =
                home.prepare_captured(LogLevel::Info, None, Stderr::Redirected);

            assert_eq!(
                diagnostics.warnings,
                [log_warning(AppWarningKind::UnsafeFile)]
            );
            log(diagnostics, one_of_each_level);
            assert_eq!(levels_in(&stderr.text()), ["error", "warn", "info"]);
            assert_eq!(home.read(NAMES[0]), "earlier\n");
            assert_eq!(mode(&home.log(NAMES[0])), 0o644);
            assert_eq!(fs::read_link(home.log(name)).unwrap(), target);
            assert_eq!(fs::read_to_string(&target).unwrap(), "mine");
            assert_eq!(mode(&target), 0o644);
        }
    }

    #[test]
    fn broad_log_files_are_tightened_with_one_warning() {
        let home = Home::new();
        home.write(NAMES[1], b"one\n", 0o644);
        home.write(NAMES[2], b"two\n", 0o640);

        let diagnostics = home.prepare(LogLevel::Info, None);

        assert_eq!(
            diagnostics.warnings,
            [log_warning(AppWarningKind::PermissionsTooBroad)]
        );
        assert_eq!(mode(&home.log(NAMES[1])), 0o600);
        assert_eq!(mode(&home.log(NAMES[2])), 0o600);
        assert_eq!(home.read(NAMES[1]), "one\n");
    }

    #[test]
    fn files_left_over_the_limit_are_cut_to_it() {
        let home = Home::new();
        for name in NAMES {
            home.write(name, &filler('a', LIMIT + 1), 0o600);
        }

        drop(home.prepare(LogLevel::Info, None));

        for name in NAMES {
            assert_eq!(fs::metadata(home.log(name)).unwrap().len(), LOG_FILE_LIMIT);
        }
    }

    #[test]
    fn an_unusable_directory_means_no_file_and_no_second_warning() {
        let home = Home::new();
        set_mode(&home.logs(), 0o500);

        let (diagnostics, stderr) = home.prepare_captured(LogLevel::Info, None, Stderr::Redirected);

        assert_eq!(diagnostics.warnings, []);
        log(diagnostics, one_of_each_level);
        assert_eq!(levels_in(&stderr.text()), ["error", "warn", "info"]);
        assert_eq!(home.entries(), Vec::<String>::new());
        set_mode(&home.logs(), 0o700);
    }

    #[test]
    fn a_log_that_cannot_be_opened_is_reported_as_unwritable() {
        let home = Home::new();
        home.write(NAMES[0], b"earlier\n", 0o000);

        let (diagnostics, stderr) = home.prepare_captured(LogLevel::Info, None, Stderr::Redirected);

        assert_eq!(
            diagnostics.warnings,
            [AppWarning {
                kind: AppWarningKind::LogDirUnwritable,
                subject: WarningSubject::LogDirectory,
            }]
        );
        log(diagnostics, one_of_each_level);
        assert_eq!(levels_in(&stderr.text()), ["error", "warn", "info"]);
    }

    #[test]
    fn standard_error_is_written_only_when_it_is_a_terminal() {
        for (stderr, written) in [
            (Stderr::Terminal, &["error", "warn", "info"][..]),
            (Stderr::Redirected, &[][..]),
        ] {
            let home = Home::new();

            let (diagnostics, captured) = home.prepare_captured(LogLevel::Info, None, stderr);
            log(diagnostics, one_of_each_level);

            assert_eq!(levels_in(&captured.text()), written);
            assert_eq!(levels_in(&home.read(NAMES[0])), ["error", "warn", "info"]);
        }
    }
}
