//! A program without a console, as Crontray is when released, has no standard
//! error unless its caller gave it one.
#![allow(unsafe_code)]

use std::{io, os::windows::io::AsRawHandle};

use windows::{
    Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MessageBoxW},
    core::{HSTRING, w},
};

/// Shows `sentence` and waits until the user has closed it. Does nothing when
/// there is a standard error, which has then been written.
pub(in crate::app) fn show_without_stderr(sentence: &str) {
    if !io::stderr().as_raw_handle().is_null() {
        return;
    }

    let style = MB_OK | MB_ICONERROR | MB_SETFOREGROUND;
    // SAFETY: both texts are terminated and outlive the call.
    unsafe { MessageBoxW(None, &HSTRING::from(sentence), w!("Crontray"), style) };
}
