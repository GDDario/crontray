//! Windows Task Scheduler (`platform-analysis.md` §3).

mod com;
mod event_log;
mod fallback;
mod result_codes;
mod task_map;
mod task_scheduler;

pub use com::ComTaskScheduler;
pub use event_log::{ChannelStatus, EventChannel, OperationalChannel};
pub use result_codes::interpret;
pub use task_map::{
    ActionFacts, DefinitionFacts, TaskFacts, TriggerFacts, TriggerKind, map_task, task_id,
};
pub use task_scheduler::{
    ApiError, POLL_INTERVAL, TaskSchedulerApi, TaskSchedulerProvider, TaskTree, UnreadablePlace,
};
