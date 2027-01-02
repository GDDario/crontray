//! Starting Crontray when the user signs in.

use std::io;

use thiserror::Error;

#[cfg(target_os = "windows")]
pub mod windows;

pub trait Autostart: Send + Sync {
    fn is_on(&self) -> Result<bool, AutostartError>;

    /// For the current user only.
    fn set(&self, on: bool) -> Result<(), AutostartError>;
}

#[derive(Debug, Error)]
pub enum AutostartError {
    /// The registration with the name of Crontray starts something else, and is
    /// left alone.
    #[error("the registration belongs to another program")]
    Foreign,

    #[error("the registration cannot be used")]
    Io(#[from] io::Error),
}
