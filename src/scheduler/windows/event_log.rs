//! The event channel in which Task Scheduler records its history.
//!
//! Of each event only the values that say something about a run are read. The
//! others, which name programs, are never asked for.
#![allow(unsafe_code)]

use std::{io, mem::size_of, sync::Arc, thread};

use jiff::Timestamp;
use tokio::sync::mpsc;
use windows::{
    Win32::{
        Foundation::{
            CloseHandle, E_ACCESSDENIED, ERROR_ACCESS_DENIED, ERROR_NO_MORE_ITEMS, ERROR_TIMEOUT,
            HANDLE, WAIT_OBJECT_0,
        },
        System::{
            EventLog::{
                EVT_HANDLE, EVT_VARIANT, EVT_VARIANT_TYPE_MASK, EvtChannelConfigEnabled, EvtClose,
                EvtCreateRenderContext, EvtGetChannelConfigProperty, EvtNext, EvtOpenChannelConfig,
                EvtRender, EvtRenderContextValues, EvtRenderEventValues, EvtSubscribe,
                EvtSubscribeStartAtOldestRecord, EvtVarTypeFileTime, EvtVarTypeGuid,
                EvtVarTypeHexInt32, EvtVarTypeString, EvtVarTypeUInt16, EvtVarTypeUInt32,
                EvtVarTypeUInt64,
            },
            Threading::{CreateEventW, INFINITE, ResetEvent, SetEvent, WaitForMultipleObjects},
        },
    },
    core::{Error, HSTRING, PCWSTR, w},
};

use super::event_map::EventFacts;
use crate::core::clock::UtcTimestamp;

const CHANNEL: PCWSTR = w!("Microsoft-Windows-TaskScheduler/Operational");
/// How far back events are read at the start, in milliseconds: 7 days.
const BACKFILL_MILLIS: u64 = 7 * 24 * 60 * 60 * 1000;
/// Events read at once.
const BATCH: usize = 64;
/// Batches waiting to be processed. Reading waits while it is full; Windows
/// keeps the events meanwhile.
const QUEUE: usize = 16;
/// For the event log to hand over events that it already has.
const NEXT_MILLIS: u32 = 1000;
/// An event that needs more room than this is not read.
const LARGEST: u32 = 64 * 1024;

/// What is read of each event, in the order of `facts`.
const VALUES: [PCWSTR; 8] = [
    w!("Event/System/EventID"),
    w!("Event/System/EventRecordID"),
    w!("Event/System/TimeCreated/@SystemTime"),
    w!("Event/EventData/Data[@Name='TaskName']"),
    w!("Event/EventData/Data[@Name='InstanceId']"),
    w!("Event/EventData/Data[@Name='TaskInstanceId']"),
    w!("Event/EventData/Data[@Name='StoppedTaskInstanceId']"),
    w!("Event/EventData/Data[@Name='ResultCode']"),
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChannelStatus {
    Enabled,
    /// The usual state. Only an administrator can change it.
    Disabled,
    AccessDenied,
    /// It cannot be found or asked.
    Missing,
}

pub trait EventChannel: Send + Sync {
    /// Whether Windows records the history of tasks at the moment.
    fn status(&self) -> ChannelStatus;

    /// The events after `last`, or those of the last 7 days, and then every new
    /// one. May block for a short time.
    fn subscribe(&self, last: Option<Bookmark>) -> Result<EventStream, ChannelStatus>;
}

/// The last event that was read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Bookmark {
    pub record: u64,
    /// The numbers start again when the channel is made anew.
    pub at: UtcTimestamp,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum EventBatch {
    /// In the order in which they were recorded.
    Events(Vec<EventFacts>),
    /// Every event from before the subscription has been given.
    CaughtUp,
}

/// Events as they are recorded, until it is dropped.
pub struct EventStream {
    batches: mpsc::Receiver<EventBatch>,
    /// Ends the reading when it is dropped.
    _reading: Box<dyn Send + Sync>,
}

impl EventStream {
    pub fn new(batches: mpsc::Receiver<EventBatch>, reading: impl Send + Sync + 'static) -> Self {
        Self {
            batches,
            _reading: Box::new(reading),
        }
    }

    /// `None` when events can no longer be read.
    pub async fn next(&mut self) -> Option<EventBatch> {
        self.batches.recv().await
    }
}

/// `Microsoft-Windows-TaskScheduler/Operational`
pub struct OperationalChannel;

impl EventChannel for OperationalChannel {
    fn status(&self) -> ChannelStatus {
        match is_enabled() {
            Ok(true) => ChannelStatus::Enabled,
            Ok(false) => ChannelStatus::Disabled,
            Err(error) => refused(&error),
        }
    }

    fn subscribe(&self, last: Option<Bookmark>) -> Result<EventStream, ChannelStatus> {
        let stop = Arc::new(Signal::new().map_err(|error| refused(&error))?);
        let reader = Reader::new(last, stop.clone()).map_err(|error| refused(&error))?;
        let (sender, batches) = mpsc::channel(QUEUE);
        thread::Builder::new()
            .name("task-events".into())
            .spawn(move || {
                if reader.run(&sender).is_err() {
                    tracing::warn!("task events can no longer be read");
                }
            })
            .map_err(|_: io::Error| ChannelStatus::Missing)?;

        Ok(EventStream::new(batches, SetOnDrop(stop)))
    }
}

fn refused(error: &Error) -> ChannelStatus {
    if [E_ACCESSDENIED, ERROR_ACCESS_DENIED.to_hresult()].contains(&error.code()) {
        ChannelStatus::AccessDenied
    } else {
        ChannelStatus::Missing
    }
}

/// A handle of the event log, closed when it is no longer needed.
struct Handle(EVT_HANDLE);

// SAFETY: handles of the event log are not bound to a thread, and each one here
// is used by one thread at a time.
unsafe impl Send for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: whoever makes a `Handle` has just been given it, so it is
        // closed once.
        let _ = unsafe { EvtClose(self.0) };
    }
}

/// An event object, which stays set until it is reset.
struct Signal(HANDLE);

// SAFETY: the handle can be used from any thread, also by several at once.
unsafe impl Send for Signal {}
// SAFETY: as above.
unsafe impl Sync for Signal {}

impl Signal {
    fn new() -> Result<Self, Error> {
        // SAFETY: no name and no other security than the default.
        Ok(Self(unsafe { CreateEventW(None, true, false, None) }?))
    }
}

impl Drop for Signal {
    fn drop(&mut self) {
        // SAFETY: made by `Signal::new` and closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

struct SetOnDrop(Arc<Signal>);

impl Drop for SetOnDrop {
    fn drop(&mut self) {
        // SAFETY: the handle is open for as long as the `Arc`.
        let _ = unsafe { SetEvent(self.0.0) };
    }
}

/// Reads the events on a thread of its own.
struct Reader {
    subscription: Handle,
    values: Handle,
    /// Set by Windows when there are events.
    available: Signal,
    stop: Arc<Signal>,
}

impl Reader {
    fn new(last: Option<Bookmark>, stop: Arc<Signal>) -> Result<Self, Error> {
        // SAFETY: the paths are constant, terminated strings.
        let values = unsafe { EvtCreateRenderContext(Some(&VALUES), EvtRenderContextValues.0) };
        let values = Handle(values?);
        let available = Signal::new()?;
        // SAFETY: the texts are terminated, and the signal is closed after the
        // subscription, as the fields of `Self` are dropped in order.
        let subscription = unsafe {
            EvtSubscribe(
                None,
                Some(available.0),
                CHANNEL,
                &HSTRING::from(query(last)),
                None,
                None,
                None,
                EvtSubscribeStartAtOldestRecord.0,
            )
        };

        Ok(Self {
            subscription: Handle(subscription?),
            values,
            available,
            stop,
        })
    }

    /// Returns when nobody listens any more.
    fn run(&self, batches: &mpsc::Sender<EventBatch>) -> Result<(), Error> {
        let mut caught_up = false;
        loop {
            // First, so that an event recorded during the reading sets it again.
            // SAFETY: the handle is open.
            unsafe { ResetEvent(self.available.0) }?;
            while let Some(events) = self.next()? {
                if batches.blocking_send(EventBatch::Events(events)).is_err() {
                    return Ok(());
                }
            }
            if !std::mem::replace(&mut caught_up, true)
                && batches.blocking_send(EventBatch::CaughtUp).is_err()
            {
                return Ok(());
            }

            // Without a limit: both come from events of Windows.
            // SAFETY: both handles are open.
            let set = unsafe {
                WaitForMultipleObjects(&[self.stop.0, self.available.0], false, INFINITE)
            };
            if set == WAIT_OBJECT_0 {
                return Ok(());
            }
            if set.0 != WAIT_OBJECT_0.0 + 1 {
                return Err(Error::from_thread());
            }
        }
    }

    /// The next events, or `None` when there are none at the moment.
    fn next(&self) -> Result<Option<Vec<EventFacts>>, Error> {
        let mut events = [0_isize; BATCH];
        let mut count = 0;
        // SAFETY: there is room for as many handles as the slice has.
        let read = unsafe { EvtNext(self.subscription.0, &mut events, NEXT_MILLIS, 0, &mut count) };
        if let Err(error) = read {
            let none = [ERROR_NO_MORE_ITEMS, ERROR_TIMEOUT].map(|code| code.to_hresult());
            return if none.contains(&error.code()) {
                Ok(None)
            } else {
                Err(error)
            };
        }

        let events = events[..count as usize]
            .iter()
            .map(|event| Handle(EVT_HANDLE(*event as _)))
            .filter_map(|event| self.facts(&event))
            .collect();
        Ok(Some(events))
    }

    /// `None` for an event that cannot be read, which says nothing then.
    fn facts(&self, event: &Handle) -> Option<EventFacts> {
        let (mut size, mut count) = (0, 0);
        let flags = EvtRenderEventValues.0;
        // Fails, but says how much room is needed.
        // SAFETY: no buffer is given, and its size is 0.
        let _ = unsafe {
            EvtRender(
                Some(self.values.0),
                event.0,
                flags,
                0,
                None,
                &mut size,
                &mut count,
            )
        };
        if size == 0 || size > LARGEST {
            return None;
        }
        // Of variants, for the alignment. What they point to comes after them.
        let room = (size as usize).div_ceil(size_of::<EVT_VARIANT>());
        let mut buffer = vec![EVT_VARIANT::default(); room];
        // SAFETY: the buffer has at least `size` bytes.
        unsafe {
            EvtRender(
                Some(self.values.0),
                event.0,
                flags,
                size,
                Some(buffer.as_mut_ptr().cast()),
                &mut size,
                &mut count,
            )
        }
        .ok()?;
        let values = buffer
            .get(..VALUES.len())
            .filter(|_| count as usize == VALUES.len())?;

        // SAFETY: the values were just written, and the buffer they point into
        // is alive.
        unsafe {
            Some(EventFacts {
                id: u16::try_from(number(&values[0])?).ok()?,
                record: number(&values[1])?,
                at: time(&values[2])?,
                task: text(&values[3]),
                instance: values[4..7].iter().find_map(|value| guid(value)),
                code: number(&values[7]).and_then(|code| u32::try_from(code).ok()),
            })
        }
    }
}

/// Selects the events of Task Scheduler itself.
fn query(last: Option<Bookmark>) -> String {
    let after = match last {
        None => format!("TimeCreated[timediff(@SystemTime) <= {BACKFILL_MILLIS}]"),
        Some(Bookmark { record, at }) => {
            let at = at.as_timestamp();
            format!("(EventRecordID > {record} or TimeCreated[@SystemTime > '{at:.9}'])")
        }
    };

    format!("*[System[Provider[@Name='Microsoft-Windows-TaskScheduler'] and {after}]]")
}

fn kind(value: &EVT_VARIANT) -> i32 {
    (value.Type & EVT_VARIANT_TYPE_MASK) as i32
}

/// # Safety
/// The event log must have written the value.
unsafe fn number(value: &EVT_VARIANT) -> Option<u64> {
    let kind = kind(value);
    // SAFETY: the kind says which member is set.
    unsafe {
        if kind == EvtVarTypeUInt16.0 {
            Some(value.Anonymous.UInt16Val.into())
        } else if kind == EvtVarTypeUInt32.0 || kind == EvtVarTypeHexInt32.0 {
            Some(value.Anonymous.UInt32Val.into())
        } else if kind == EvtVarTypeUInt64.0 {
            Some(value.Anonymous.UInt64Val)
        } else {
            None
        }
    }
}

/// # Safety
/// As for `number`.
unsafe fn time(value: &EVT_VARIANT) -> Option<UtcTimestamp> {
    /// From 1601, where Windows starts to count, to 1970.
    const EPOCH: i128 = 116_444_736_000_000_000;
    if kind(value) != EvtVarTypeFileTime.0 {
        return None;
    }
    // SAFETY: the kind says that this member is set.
    let ticks = unsafe { value.Anonymous.FileTimeVal };
    let time = Timestamp::from_nanosecond((i128::from(ticks) - EPOCH) * 100);

    time.ok().map(UtcTimestamp::new)
}

/// # Safety
/// As for `number`, and the buffer it was written to must be alive.
unsafe fn text(value: &EVT_VARIANT) -> Option<String> {
    if kind(value) != EvtVarTypeString.0 {
        return None;
    }
    // SAFETY: the kind says that this member is set, to a terminated string in
    // the buffer.
    unsafe { value.Anonymous.StringVal.to_string() }.ok()
}

/// # Safety
/// As for `text`.
unsafe fn guid(value: &EVT_VARIANT) -> Option<u128> {
    if kind(value) != EvtVarTypeGuid.0 {
        return None;
    }
    // SAFETY: the kind says that this member is set, to an identifier in the
    // buffer.
    unsafe { value.Anonymous.GuidVal.as_ref() }.map(|guid| guid.to_u128())
}

fn is_enabled() -> Result<bool, Error> {
    // SAFETY: the name is a constant, terminated string.
    let config = Handle(unsafe { EvtOpenChannelConfig(None, CHANNEL, 0) }?);

    let mut value = EVT_VARIANT::default();
    let mut used = 0;
    // SAFETY: `value` has room for one variant, as its size says, and this
    // property is a boolean, which needs no room beyond it.
    unsafe {
        EvtGetChannelConfigProperty(
            config.0,
            EvtChannelConfigEnabled,
            0,
            size_of::<EVT_VARIANT>() as u32,
            Some(&mut value),
            &mut used,
        )?;
        Ok(value.Anonymous.BooleanVal.as_bool())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scheduler::models::tests::instant;

    #[test]
    fn events_are_asked_for_by_age_and_then_by_number() {
        let first = query(None);
        let later = query(Some(Bookmark {
            record: 42,
            at: instant("2026-03-01T02:30:00.5Z"),
        }));

        assert!(
            first.contains("timediff(@SystemTime) <= 604800000"),
            "{first}"
        );
        assert!(
            later.contains("EventRecordID > 42 or")
                && later.contains("@SystemTime > '2026-03-01T02:30:00.500000000Z'"),
            "{later}"
        );
    }

    #[test]
    #[ignore = "asks the event log of this computer"]
    fn the_channel_exists_on_a_real_system() {
        let status = OperationalChannel.status();

        assert!(
            matches!(status, ChannelStatus::Enabled | ChannelStatus::Disabled),
            "{status:?}"
        );
    }
}
