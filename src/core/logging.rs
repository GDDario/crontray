//! Diagnostic logging.

use std::{
    borrow::Cow,
    ffi::OsStr,
    fs::File,
    io::{self, Write},
};

use serde::{
    Deserialize, Serialize,
    de::{
        IntoDeserializer,
        value::{self, StrDeserializer},
    },
};
use thiserror::Error;
use tracing::{Level, Subscriber, level_filters::LevelFilter};
use tracing_appender::non_blocking::{NonBlocking, NonBlockingBuilder, WorkerGuard};
use tracing_subscriber::{
    Layer, filter::filter_fn, fmt, layer::SubscriberExt, registry::LookupSpan,
};

/// How much is written to the diagnostic log, from least to most. Written in
/// lowercase in the settings file.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Error,
    Warn,
    #[default]
    Info,
    Debug,
    Trace,
}

/// The size a diagnostic log file must not exceed.
pub const LOG_FILE_LIMIT: u64 = 5 * 1024 * 1024;

/// A subscriber that is ready to be installed.
pub type LogSubscriber = Box<dyn Subscriber + Send + Sync>;

/// Writes what is still queued when dropped: to the file first, then to
/// standard error. Dropping it may block, so callers bound it.
pub struct FlushGuard {
    // Fields are dropped in the order written here.
    _file: Option<WorkerGuard>,
    _stderr: Option<WorkerGuard>,
}

/// Builds the subscriber that writes Crontray's events, and no others, at
/// `level`.
///
/// Each of `file` and `stderr` is written by a thread of its own, so that
/// logging never blocks the caller: events for one are dropped while its queue
/// is full.
pub fn subscriber<F, E>(
    level: LogLevel,
    file: Option<F>,
    stderr: Option<E>,
) -> (LogSubscriber, FlushGuard)
where
    F: Write + Send + 'static,
    E: Write + Send + 'static,
{
    let (file, file_guard) = file.map(off_thread).unzip();
    let (stderr, stderr_guard) = stderr.map(off_thread).unzip();
    let file = file.map(layer);
    let stderr = stderr.map(layer);
    let level = LevelFilter::from(level);
    let own_events = filter_fn(move |metadata| enables(level, metadata.target(), metadata.level()))
        .with_max_level_hint(level);
    let subscriber = tracing_subscriber::registry()
        .with(own_events)
        .with(file)
        .with(stderr);

    let guard = FlushGuard {
        _file: file_guard,
        _stderr: stderr_guard,
    };

    (Box::new(subscriber), guard)
}

/// A queue to `writer` that drops what does not fit, and the guard of the
/// thread that empties it.
fn off_thread(writer: impl Write + Send + 'static) -> (NonBlocking, WorkerGuard) {
    NonBlockingBuilder::default().lossy(true).finish(writer)
}

fn layer<S>(writer: NonBlocking) -> impl Layer<S>
where
    S: Subscriber + for<'span> LookupSpan<'span>,
{
    fmt::layer()
        .with_ansi(false)
        // Such a report is written by the caller, to a stream that may block
        // or be gone.
        .log_internal_errors(false)
        .with_writer(writer)
}

/// Whether an event is logged: only Crontray's own, up to `level`.
///
/// A dependency's events are off at every level, errors included, because
/// their texts are outside Crontray's control and may quote data that must not
/// be logged (REQ-FND-006). What goes wrong in a dependency reaches the log
/// through Crontray's own events.
fn enables(level: LevelFilter, target: &str, event: &Level) -> bool {
    let own = target
        .strip_prefix(env!("CARGO_CRATE_NAME"))
        .is_some_and(|rest| rest.is_empty() || rest.starts_with("::"));

    own && *event <= level
}

impl From<LogLevel> for LevelFilter {
    fn from(level: LogLevel) -> Self {
        match level {
            LogLevel::Error => Self::ERROR,
            LogLevel::Warn => Self::WARN,
            LogLevel::Info => Self::INFO,
            LogLevel::Debug => Self::DEBUG,
            LogLevel::Trace => Self::TRACE,
        }
    }
}

/// An override of the log level that names no level.
#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
#[error("the log level override is not a level")]
pub struct InvalidLogLevel;

/// The level to log at: the one named by `override_value`, or `configured` when
/// it is unset or empty. An override that names no level is an error, and the
/// caller then keeps `configured`.
pub fn effective_level(
    override_value: Option<&OsStr>,
    configured: LogLevel,
) -> Result<LogLevel, InvalidLogLevel> {
    let Some(value) = override_value.filter(|value| !value.is_empty()) else {
        return Ok(configured);
    };
    let name: StrDeserializer<'_, value::Error> =
        value.to_str().ok_or(InvalidLogLevel)?.into_deserializer();

    LogLevel::deserialize(name).map_err(|_| InvalidLogLevel)
}

/// The files of the diagnostic log.
pub trait LogFiles {
    /// Opens the current log for appending, creating it if missing.
    fn open_current(&self) -> io::Result<File>;

    /// Moves every file one place toward the oldest, discarding the oldest, so
    /// that the current log is then missing.
    fn rotate(&self) -> io::Result<()>;
}

/// Appends events to the current log and rotates the files before one of them
/// would exceed the limit. Each call to `write` is taken as one event: it is
/// never split between files, is cut if it alone exceeds the limit, and is
/// dropped with an error if there is no room that can be made for it.
pub struct RotatingWriter<F> {
    files: F,
    limit: u64,
    current: Option<File>,
}

impl<F: LogFiles> RotatingWriter<F> {
    /// Opens the current log, so that a failure is known at once.
    pub fn open(files: F, limit: u64) -> io::Result<Self> {
        let current = Some(files.open_current()?);

        Ok(Self {
            files,
            limit,
            current,
        })
    }
}

impl<F: LogFiles> RotatingWriter<F> {
    /// The current log, rotated first if `length` more bytes would not fit.
    /// After a failure the next call starts over.
    fn file_with_room(&mut self, length: u64) -> io::Result<&mut File> {
        let mut file = match self.current.take() {
            Some(file) => file,
            None => self.files.open_current()?,
        };

        // Asked of the file itself, so that a partial write is counted.
        if file.metadata()?.len() + length > self.limit {
            self.files.rotate()?;
            file = self.files.open_current()?;
        }

        Ok(self.current.insert(file))
    }
}

impl<F: LogFiles> Write for RotatingWriter<F> {
    fn write(&mut self, event: &[u8]) -> io::Result<usize> {
        let kept = cut(event, self.limit);
        self.file_with_room(kept.len() as u64)?.write_all(&kept)?;

        Ok(event.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.current.as_mut().map_or(Ok(()), Write::flush)
    }
}

/// `event`, or as much of it as fits in `limit` bytes with its line ending,
/// without splitting a character.
fn cut(event: &[u8], limit: u64) -> Cow<'_, [u8]> {
    let limit = usize::try_from(limit).unwrap_or(usize::MAX);
    if event.len() <= limit {
        return Cow::Borrowed(event);
    }

    let mut end = limit.saturating_sub(1);
    // Bytes of the form 10xxxxxx continue a UTF-8 character.
    while end > 0 && event[end] & 0b1100_0000 == 0b1000_0000 {
        end -= 1;
    }

    Cow::Owned([&event[..end], b"\n"].concat())
}

#[cfg(test)]
mod tests {
    use std::{io::Seek, sync::mpsc, thread, time::Duration};

    use super::*;

    #[test]
    fn dependencies_are_never_logged() {
        let levels = [
            LogLevel::Error,
            LogLevel::Warn,
            LogLevel::Info,
            LogLevel::Debug,
            LogLevel::Trace,
        ];

        for level in levels {
            for own in ["crontray", "crontray::app"] {
                assert!(enables(level.into(), own, &Level::ERROR), "{own}");
            }
            for other in ["zbus::connection", "crontray_other", "crontrayx::app"] {
                for event in [Level::ERROR, Level::WARN] {
                    assert!(!enables(level.into(), other, &event), "{level:?} {other}");
                }
            }
        }
        assert!(enables(LevelFilter::TRACE, "crontray::app", &Level::TRACE));
        assert!(!enables(LevelFilter::WARN, "crontray::app", &Level::INFO));
    }

    /// Standard error of a stopped terminal.
    struct Stuck;

    impl Write for Stuck {
        fn write(&mut self, _bytes: &[u8]) -> io::Result<usize> {
            loop {
                thread::park();
            }
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_stuck_standard_error_blocks_neither_the_caller_nor_the_file() {
        let mut file = tempfile::tempfile().unwrap();
        let writer = file.try_clone().unwrap();
        let (sender, done) = mpsc::channel();

        thread::spawn(move || {
            let (subscriber, guard) = subscriber(LogLevel::Info, Some(writer), Some(Stuck));
            tracing::subscriber::with_default(subscriber, || {
                tracing::info!("one");
                tracing::info!("two");
            });
            // Gives up on the stuck stream after its own timeout.
            drop(guard);
            sender.send(()).unwrap();
        });

        done.recv_timeout(Duration::from_secs(10)).unwrap();
        file.rewind().unwrap();
        let text = io::read_to_string(file).unwrap();
        assert!(text.contains("one") && text.contains("two"), "{text}");
    }

    #[test]
    fn a_cut_event_keeps_whole_characters_and_its_line_ending() {
        assert_eq!(cut(b"short\n", 6).as_ref(), b"short\n");
        assert_eq!(
            cut("a\u{e9}\u{e9}\n".as_bytes(), 5).as_ref(),
            "a\u{e9}\n".as_bytes()
        );
        assert_eq!(cut("a\u{e9}\u{e9}\n".as_bytes(), 3).as_ref(), b"a\n");
    }
}
