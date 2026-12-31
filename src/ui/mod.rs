//! The window. What it shows is prepared by view models that know no toolkit.

use crate::app::events::Page;

pub mod about;
pub mod labels;
pub mod tasks;

/// Only Windows has the window so far; Linux gets it with Feature 5.
#[cfg(target_os = "windows")]
pub mod gtk;

/// The place that shows the window.
pub trait WindowHost: Send + Sync {
    /// Brings the window forward on `page`, or as it is with `None`, creating
    /// it if there is none. Must not block.
    fn open(&self, page: Option<Page>);
}
