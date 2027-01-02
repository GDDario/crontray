//! The one thing that needs an administrator: turning on the history that
//! Windows keeps of the runs of tasks (ADR 0008). Crontray itself is never
//! elevated. No other code may ask for more rights, which
//! `tests/architecture.rs` checks.

use thiserror::Error;

#[cfg(target_os = "windows")]
pub mod windows;

pub trait TaskHistorySwitch: Send + Sync {
    /// Whether Crontray was started as administrator, so that Windows does not
    /// ask the user again.
    fn is_elevated(&self) -> bool;

    /// Turns it on. Blocks while Windows asks the user, and then for a limited
    /// time.
    fn turn_on(&self) -> Result<(), SwitchError>;
}

#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
pub enum SwitchError {
    #[error("the user declined")]
    Declined,

    /// The code is that of Windows or of its tool.
    #[error("Windows reported {0:#010x}")]
    Failed(u32),

    #[error("the tool of Windows did not end in time")]
    Timeout,
}

impl SwitchError {
    /// A name without data, for the diagnostic log.
    pub fn kind(self) -> &'static str {
        match self {
            Self::Declined => "Declined",
            Self::Failed(_) => "Failed",
            Self::Timeout => "Timeout",
        }
    }
}
