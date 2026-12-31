//! Tells the user why Crontray did not start when nothing else can.

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub(super) use windows::show_without_stderr;

#[cfg(not(target_os = "windows"))]
mod other;
#[cfg(not(target_os = "windows"))]
pub(super) use other::show_without_stderr;
