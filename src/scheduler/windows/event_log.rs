//! The event channel in which Task Scheduler records its history. So far only
//! whether it is there; reading it is Task 4 of Feature 14.
#![allow(unsafe_code)]

use std::mem::size_of;

use windows::{
    Win32::{
        Foundation::{E_ACCESSDENIED, ERROR_ACCESS_DENIED},
        System::EventLog::{
            EVT_HANDLE, EVT_VARIANT, EvtChannelConfigEnabled, EvtClose,
            EvtGetChannelConfigProperty, EvtOpenChannelConfig,
        },
    },
    core::{Error, w},
};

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
}

/// `Microsoft-Windows-TaskScheduler/Operational`
pub struct OperationalChannel;

impl EventChannel for OperationalChannel {
    fn status(&self) -> ChannelStatus {
        match is_enabled() {
            Ok(true) => ChannelStatus::Enabled,
            Ok(false) => ChannelStatus::Disabled,
            Err(error)
                if [E_ACCESSDENIED, ERROR_ACCESS_DENIED.to_hresult()].contains(&error.code()) =>
            {
                ChannelStatus::AccessDenied
            }
            Err(_) => ChannelStatus::Missing,
        }
    }
}

struct Config(EVT_HANDLE);

impl Drop for Config {
    fn drop(&mut self) {
        // SAFETY: the handle was opened by `is_enabled` and is closed once.
        let _ = unsafe { EvtClose(self.0) };
    }
}

fn is_enabled() -> Result<bool, Error> {
    let channel = w!("Microsoft-Windows-TaskScheduler/Operational");
    // SAFETY: the name is a constant, terminated string.
    let config = Config(unsafe { EvtOpenChannelConfig(None, channel, 0) }?);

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
