//! Requests to the running application.

/// What the application can be asked to do.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AppCommand {
    /// Stop everything and end the process.
    Exit,
    /// Bring the application forward.
    Activate,
}
