//! The programs that Windows starts for the current user.
#![allow(unsafe_code)]

use std::{env, ffi::c_void, io, mem::size_of_val, path::Path, ptr};

use windows::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, WIN32_ERROR},
        System::Registry::{
            HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_SZ, RegDeleteKeyValueW,
            RegGetValueW, RegSetKeyValueW,
        },
    },
    core::HSTRING,
};

use super::{Autostart, AutostartError};

const NAME: &str = "Crontray";
const PROGRAM: &str = "crontray.exe";

/// The `Run` entry of Crontray.
pub struct RunEntry {
    /// Below the part of the registry that belongs to the user.
    run: HSTRING,
    /// Where Windows notes what the user turned off in the Task Manager.
    approved: HSTRING,
}

impl Default for RunEntry {
    fn default() -> Self {
        Self::below(r"Software\Microsoft\Windows\CurrentVersion")
    }
}

impl Autostart for RunEntry {
    fn is_on(&self) -> Result<bool, AutostartError> {
        Ok(self.registered()? && !self.is_turned_off()?)
    }

    fn set(&self, on: bool) -> Result<(), AutostartError> {
        let registered = self.registered()?;
        if on {
            let program = env::current_exe()?;
            let command = HSTRING::from(format!("\"{}\"", program.display()));
            self.write(&command)?;
            // The user has changed their mind.
            delete(&self.approved)?;
        } else if registered {
            delete(&self.run)?;
        }

        Ok(())
    }
}

impl RunEntry {
    fn below(key: &str) -> Self {
        Self {
            run: HSTRING::from(format!(r"{key}\Run")),
            approved: HSTRING::from(format!(r"{key}\Explorer\StartupApproved\Run")),
        }
    }

    /// Whether there is an entry, which must be of Crontray.
    fn registered(&self) -> Result<bool, AutostartError> {
        match self.read()? {
            None => Ok(false),
            Some(command) if starts_crontray(&command) => Ok(true),
            Some(_) => Err(AutostartError::Foreign),
        }
    }

    fn read(&self) -> io::Result<Option<String>> {
        // Longer than any path that Windows starts a program from.
        let mut text = vec![0_u16; 32 * 1024];
        let mut size = size_of_val(text.as_slice()) as u32;
        let name = HSTRING::from(NAME);
        // SAFETY: the names are terminated, and the buffer has `size` bytes.
        let read = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                &self.run,
                &name,
                RRF_RT_REG_SZ,
                None,
                Some(text.as_mut_ptr().cast()),
                Some(&mut size),
            )
        };
        if !found(read)? {
            return Ok(None);
        }
        text.truncate(size as usize / 2);
        let text = String::from_utf16_lossy(&text);

        Ok(Some(text.trim_end_matches('\0').to_owned()))
    }

    fn write(&self, command: &HSTRING) -> io::Result<()> {
        let name = HSTRING::from(NAME);
        // With the zero at its end.
        let size = (command.len() + 1) * 2;
        // SAFETY: the texts are terminated, and the command has `size` bytes.
        let written = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                &self.run,
                &name,
                REG_SZ.0,
                Some(command.as_ptr().cast::<c_void>()),
                size as u32,
            )
        };

        written.ok().map_err(io::Error::from)
    }

    /// The first byte of the note is odd when it is turned off.
    fn is_turned_off(&self) -> io::Result<bool> {
        let mut note = [0_u8; 64];
        let mut size = note.len() as u32;
        let name = HSTRING::from(NAME);
        // SAFETY: as in `read`.
        let read = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                &self.approved,
                &name,
                RRF_RT_REG_BINARY,
                None,
                Some(ptr::from_mut(&mut note).cast()),
                Some(&mut size),
            )
        };

        Ok(found(read)? && note[0] & 1 == 1)
    }
}

/// Whether a value was there. Fails for every other error.
fn found(result: WIN32_ERROR) -> io::Result<bool> {
    if result == ERROR_FILE_NOT_FOUND {
        return Ok(false);
    }
    result.ok()?;

    Ok(true)
}

fn delete(key: &HSTRING) -> io::Result<()> {
    let name = HSTRING::from(NAME);
    // SAFETY: the names are terminated.
    found(unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key, &name) }).map(|_| ())
}

/// Whether the program of the command has the name of Crontray, wherever it is.
fn starts_crontray(command: &str) -> bool {
    let program = match command.trim_start().strip_prefix('"') {
        Some(quoted) => quoted.split('"').next(),
        None => Some(command.trim()),
    };
    let name = program.map(Path::new).and_then(Path::file_name);

    name.is_some_and(|name| name.eq_ignore_ascii_case(PROGRAM))
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::Registry::{REG_BINARY, RegDeleteTreeW};

    use super::*;

    /// A place of its own instead of the real one.
    struct Registry(String);

    impl Registry {
        fn new(test: &str) -> Self {
            Self(format!(
                r"Software\Crontray-test-{}-{test}",
                std::process::id()
            ))
        }

        fn entry(&self) -> RunEntry {
            RunEntry::below(&self.0)
        }
    }

    impl Drop for Registry {
        fn drop(&mut self) {
            let key = HSTRING::from(&self.0);
            // SAFETY: the name is terminated, and the key is of this test.
            let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &key) };
        }
    }

    #[test]
    fn ct_win_13_user_autostart() {
        let registry = Registry::new("own");
        let entry = registry.entry();
        assert!(!entry.is_on().unwrap());
        // Nothing to remove.
        entry.set(false).unwrap();

        // The test has another name than the program.
        entry
            .write(&HSTRING::from(r#""C:\Old place\Crontray.exe""#))
            .unwrap();
        assert!(entry.is_on().unwrap());
        entry.set(true).unwrap();
        let program = env::current_exe().unwrap();
        let expected = format!("\"{}\"", program.display());
        assert_eq!(entry.read().unwrap(), Some(expected));

        entry.write(&HSTRING::from(r"C:\crontray.exe")).unwrap();
        entry.set(false).unwrap();
        assert_eq!(entry.read().unwrap(), None);
    }

    #[test]
    fn ct_win_13_a_foreign_entry_is_left_alone() {
        let registry = Registry::new("foreign");
        let entry = registry.entry();
        let other = r#""C:\Other\tool.exe" C:\crontray.exe"#;
        entry.write(&HSTRING::from(other)).unwrap();

        for result in [entry.is_on().map(|_| ()), entry.set(true), entry.set(false)] {
            assert!(matches!(result, Err(AutostartError::Foreign)));
        }
        assert_eq!(entry.read().unwrap().as_deref(), Some(other));
    }

    #[test]
    fn what_the_task_manager_turned_off_is_off() {
        let registry = Registry::new("approved");
        let entry = registry.entry();
        entry.write(&HSTRING::from(r"C:\crontray.exe")).unwrap();
        let note = [3_u8; 12];
        // SAFETY: the names are terminated, and the note is of the size given.
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                &entry.approved,
                &HSTRING::from(NAME),
                REG_BINARY.0,
                Some(note.as_ptr().cast()),
                note.len() as u32,
            )
        }
        .ok()
        .unwrap();
        assert!(!entry.is_on().unwrap());

        entry.set(true).unwrap();

        assert!(!entry.is_turned_off().unwrap());
    }
}
