//! What the last result of a task means. The only place where codes are
//! interpreted.
//!
//! The names in the comments are those of the Windows headers. A code is either
//! a status of Task Scheduler, an error of Windows, or whatever the program
//! returned: only the known ones are described.

use crate::scheduler::models::{FailureReason, ResultMeaning, TaskResultCode};

/// Reads a last result. A code that is not known is a failure, as every program
/// that succeeds returns 0.
pub fn interpret(code: u32) -> TaskResultCode {
    let (meaning, description) = match code {
        0 => (ResultMeaning::Success, None),
        // SCHED_S_TASK_RUNNING
        0x0004_1301 => (ResultMeaning::Running, None),
        // SCHED_S_TASK_HAS_NOT_RUN
        0x0004_1303 => (ResultMeaning::NeverRun, None),
        // SCHED_S_TASK_TERMINATED
        0x0004_1306 => (ResultMeaning::StoppedByUser, None),
        // SCHED_E_ALREADY_RUNNING
        0x8004_131F => (ResultMeaning::AlreadyRunning, None),
        // SCHED_S_TASK_READY, _DISABLED, _NO_MORE_RUNS, _NOT_SCHEDULED,
        // _NO_VALID_TRIGGERS, SCHED_S_EVENT_TRIGGER, _SOME_TRIGGERS_FAILED,
        // _BATCH_LOGON_PROBLEM and _TASK_QUEUED
        0x0004_1300 | 0x0004_1302 | 0x0004_1304 | 0x0004_1305 | 0x0004_1307 | 0x0004_1308
        | 0x0004_131B | 0x0004_131C | 0x0004_1325 => (ResultMeaning::NotAResult, None),
        _ => match launch_failure(code) {
            Some(text) => (
                ResultMeaning::Failure(FailureReason::LaunchFailed),
                Some(text),
            ),
            None => (
                ResultMeaning::Failure(FailureReason::SchedulerReported),
                error_text(code),
            ),
        },
    };

    TaskResultCode {
        code,
        meaning,
        description,
    }
}

/// Codes with which Task Scheduler says that the program was never started.
fn launch_failure(code: u32) -> Option<&'static str> {
    let text = match code {
        // SCHED_E_ACCOUNT_INFORMATION_NOT_SET
        0x8004_130F => "no account information is set for the task",
        // SCHED_E_ACCOUNT_NAME_NOT_FOUND
        0x8004_1310 => "the account of the task does not exist",
        // SCHED_E_SERVICE_NOT_RUNNING
        0x8004_1315 => "the Task Scheduler service is not running",
        // SCHED_E_USER_NOT_LOGGED_ON
        0x8004_1320 => "the user is not signed in",
        // SCHED_E_SERVICE_NOT_AVAILABLE
        0x8004_1322 => "the Task Scheduler service is not available",
        // SCHED_E_SERVICE_TOO_BUSY
        0x8004_1323 => "the Task Scheduler service is too busy",
        // SCHED_E_TASK_DISABLED
        0x8004_1326 => "the task is disabled",
        // ERROR_REQUEST_REFUSED
        0x8007_10E0 => "the request was refused, often because a condition was not met",
        _ => return None,
    };

    Some(text)
}

/// Common errors of Windows, which either Task Scheduler or the program
/// reported.
fn error_text(code: u32) -> Option<&'static str> {
    let text = match code {
        // ERROR_FILE_NOT_FOUND
        0x8007_0002 => "a file was not found",
        // ERROR_PATH_NOT_FOUND
        0x8007_0003 => "a path was not found",
        // ERROR_ACCESS_DENIED
        0x8007_0005 => "access was denied",
        // ERROR_PROCESS_ABORTED
        0x8007_042B => "the process ended unexpectedly",
        // ERROR_LOGON_FAILURE
        0x8007_052E => "the user name or password is incorrect",
        // REGDB_E_CLASSNOTREG
        0x8004_0154 => "a component is not registered",
        // STATUS_ACCESS_VIOLATION
        0xC000_0005 => "the program crashed",
        // STATUS_CONTROL_C_EXIT
        0xC000_013A => "the program was interrupted",
        _ => return None,
    };

    Some(text)
}

#[cfg(test)]
mod tests {
    use windows::Win32::Foundation as codes;

    use super::*;

    #[test]
    fn ct_win_04_result_codes() {
        let failed = ResultMeaning::Failure(FailureReason::SchedulerReported);

        for (code, meaning) in [
            (0x0, ResultMeaning::Success),
            (0x41303, ResultMeaning::NeverRun),
            (0x41301, ResultMeaning::Running),
            (0x41306, ResultMeaning::StoppedByUser),
            (0x8004131F, ResultMeaning::AlreadyRunning),
            (0x1, failed),
        ] {
            assert_eq!(interpret(code).meaning, meaning, "{code:#x}");
            assert_eq!(interpret(code).code, code);
        }
    }

    #[test]
    fn the_codes_are_those_of_the_windows_headers() {
        for (code, expected) in [
            (codes::SCHED_S_TASK_RUNNING, ResultMeaning::Running),
            (codes::SCHED_S_TASK_HAS_NOT_RUN, ResultMeaning::NeverRun),
            (codes::SCHED_S_TASK_TERMINATED, ResultMeaning::StoppedByUser),
            (
                codes::SCHED_E_ALREADY_RUNNING,
                ResultMeaning::AlreadyRunning,
            ),
            (codes::SCHED_S_TASK_READY, ResultMeaning::NotAResult),
            (codes::SCHED_S_TASK_DISABLED, ResultMeaning::NotAResult),
            (codes::SCHED_S_TASK_NO_MORE_RUNS, ResultMeaning::NotAResult),
            (codes::SCHED_S_TASK_NOT_SCHEDULED, ResultMeaning::NotAResult),
            (
                codes::SCHED_S_TASK_NO_VALID_TRIGGERS,
                ResultMeaning::NotAResult,
            ),
            (codes::SCHED_S_EVENT_TRIGGER, ResultMeaning::NotAResult),
            (
                codes::SCHED_S_SOME_TRIGGERS_FAILED,
                ResultMeaning::NotAResult,
            ),
            (
                codes::SCHED_S_BATCH_LOGON_PROBLEM,
                ResultMeaning::NotAResult,
            ),
            (codes::SCHED_S_TASK_QUEUED, ResultMeaning::NotAResult),
        ] {
            assert_eq!(interpret(code.0 as u32).meaning, expected, "{code:?}");
        }
        for code in [
            codes::SCHED_E_ACCOUNT_INFORMATION_NOT_SET,
            codes::SCHED_E_ACCOUNT_NAME_NOT_FOUND,
            codes::SCHED_E_SERVICE_NOT_RUNNING,
            codes::SCHED_E_USER_NOT_LOGGED_ON,
            codes::SCHED_E_SERVICE_NOT_AVAILABLE,
            codes::SCHED_E_SERVICE_TOO_BUSY,
            codes::SCHED_E_TASK_DISABLED,
            codes::ERROR_REQUEST_REFUSED.to_hresult(),
        ] {
            let meaning = interpret(code.0 as u32).meaning;
            let expected = ResultMeaning::Failure(FailureReason::LaunchFailed);
            assert_eq!(meaning, expected, "{code:?}");
        }
        for code in [
            codes::ERROR_FILE_NOT_FOUND.to_hresult(),
            codes::ERROR_PATH_NOT_FOUND.to_hresult(),
            codes::ERROR_ACCESS_DENIED.to_hresult(),
            codes::ERROR_PROCESS_ABORTED.to_hresult(),
            codes::ERROR_LOGON_FAILURE.to_hresult(),
            codes::REGDB_E_CLASSNOTREG,
        ] {
            assert!(interpret(code.0 as u32).description.is_some(), "{code:?}");
        }
    }
}
