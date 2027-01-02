//! The window. What it shows is prepared by view models that know no toolkit.

use crate::{app::events::Page, scheduler::models::TaskId};

pub mod about;
pub mod labels;
pub mod tasks;

/// Only Windows has the window so far; Linux gets it with Feature 5.
#[cfg(target_os = "windows")]
pub mod gtk;

/// What the window is opened on.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum View {
    /// What it showed last.
    Last,
    Page(Page),
    Task(TaskId),
}

/// The place that shows the window.
pub trait WindowHost: Send + Sync {
    /// Brings the window forward on `view`, creating it if there is none. Must
    /// not block.
    fn open(&self, view: View);
}
