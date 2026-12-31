//! Released as a program without a console, so that Windows opens none for it.
//! Other systems ignore this.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::process::ExitCode;

fn main() -> ExitCode {
    crontray::app::run()
}
