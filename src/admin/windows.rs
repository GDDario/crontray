//! Runs the event log tool of Windows as administrator.
#![allow(unsafe_code)]

use std::{ffi::c_void, mem::size_of, path::PathBuf, thread};

use windows::{
    Win32::{
        Foundation::{CloseHandle, ERROR_CANCELLED, HANDLE, MAX_PATH, WAIT_OBJECT_0},
        Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation},
        System::{
            Com::{
                COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
            },
            SystemInformation::GetSystemDirectoryW,
            Threading::{
                GetCurrentProcess, GetExitCodeProcess, OpenProcessToken, WaitForSingleObject,
            },
        },
        UI::{
            Shell::{
                SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
                ShellExecuteExW,
            },
            WindowsAndMessaging::SW_HIDE,
        },
    },
    core::{Error, HSTRING, PCWSTR, w},
};

use super::{SwitchError, TaskHistorySwitch};

const TOOL: &str = "wevtutil.exe";
const ARGUMENTS: PCWSTR =
    w!("set-log Microsoft-Windows-TaskScheduler/Operational /enabled:true /quiet:true");
/// For the tool to end, which takes a moment. The user has answered by then.
const TOOL_MILLIS: u32 = 30_000;

/// The history of Task Scheduler on this computer.
pub struct WindowsTaskHistory;

impl TaskHistorySwitch for WindowsTaskHistory {
    fn is_elevated(&self) -> bool {
        is_elevated().unwrap_or(false)
    }

    fn turn_on(&self) -> Result<(), SwitchError> {
        // The shell needs COM in a mode that other work on a shared thread may
        // not expect.
        let asked = thread::Builder::new()
            .name("admin".into())
            .spawn(run_tool)
            .map(thread::JoinHandle::join);

        match asked {
            Ok(Ok(result)) => result,
            Ok(Err(_)) | Err(_) => Err(SwitchError::Failed(0)),
        }
    }
}

struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: whoever makes a `Handle` has just been given it, so it is
        // closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn is_elevated() -> Result<bool, Error> {
    let mut token = HANDLE::default();
    let mut elevation = TOKEN_ELEVATION::default();
    let mut used = 0;
    // SAFETY: `token` receives a handle, and `elevation` is of the size given.
    unsafe {
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        let token = Handle(token);
        GetTokenInformation(
            token.0,
            TokenElevation,
            Some((&raw mut elevation).cast::<c_void>()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut used,
        )?;
    }

    Ok(elevation.TokenIsElevated != 0)
}

/// The tool in the directory of Windows, never another one of that name.
fn tool() -> Result<PathBuf, Error> {
    let mut path = [0; MAX_PATH as usize];
    // SAFETY: the function is given the room that there is.
    let length = unsafe { GetSystemDirectoryW(Some(&mut path)) } as usize;
    match path.get(..length) {
        Some(directory) if length > 0 => {
            Ok(PathBuf::from(String::from_utf16_lossy(directory)).join(TOOL))
        }
        _ => Err(Error::from_thread()),
    }
}

fn run_tool() -> Result<(), SwitchError> {
    let failed = |error: Error| {
        if error.code() == ERROR_CANCELLED.to_hresult() {
            SwitchError::Declined
        } else {
            SwitchError::Failed(error.code().0.cast_unsigned())
        }
    };
    let tool = HSTRING::from(tool().map_err(failed)?.as_path());
    let mut request = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        // Makes Windows ask the user, unless Crontray is elevated.
        lpVerb: w!("runas"),
        lpFile: PCWSTR(tool.as_ptr()),
        lpParameters: ARGUMENTS,
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: the thread is new and ends after this, so COM is set up and left
    // once. The texts are terminated and outlive the call.
    let started = unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let started = ShellExecuteExW(&mut request);
        if com.is_ok() {
            CoUninitialize();
        }
        started
    };
    started.map_err(failed)?;
    if request.hProcess.is_invalid() {
        return Err(SwitchError::Failed(0));
    }

    let process = Handle(request.hProcess);
    let mut code = 0;
    // SAFETY: the handle is open, and `code` receives the result.
    unsafe {
        if WaitForSingleObject(process.0, TOOL_MILLIS) != WAIT_OBJECT_0 {
            return Err(SwitchError::Timeout);
        }
        GetExitCodeProcess(process.0, &mut code).map_err(failed)?;
    }

    match code {
        0 => Ok(()),
        code => Err(SwitchError::Failed(code)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tool_is_the_one_of_windows() {
        let tool = tool().unwrap();

        assert!(tool.is_absolute());
        assert!(tool.is_file(), "{tool:?}");
    }

    #[test]
    fn the_rights_of_the_process_can_be_read() {
        assert!(is_elevated().is_ok());
    }
}
