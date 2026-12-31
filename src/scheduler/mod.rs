//! What Crontray knows about schedulers: the normalized model, and the ports
//! that the integrations of each operating system implement.

pub mod capabilities;
#[cfg(any(test, feature = "mock-provider"))]
pub mod mock;
pub mod models;
pub mod traits;

#[cfg(target_os = "windows")]
pub mod windows;
