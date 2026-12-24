//! "Start with Windows" through the per-user `Run` key. The registry is the only record of this
//! setting, so what we show always matches what Windows is going to do.

use crate::wide;
use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::path::Path;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::*;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Where Task Manager and Settings note that the user switched an entry off.
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const VALUE: &str = "GlyphWall";

pub struct Autostart {
    run: String,
    approved: String,
}

impl Default for Autostart {
    fn default() -> Self {
        Self { run: RUN.into(), approved: APPROVED.into() }
    }
}

impl Autostart {
    /// True if Windows will start this very `daemon` at the next sign-in.
    pub fn is_enabled(&self, daemon: &Path) -> bool {
        let Ok(Some(data)) = read(&self.run, REG_SZ) else { return false };
        let units: Vec<u16> =
            data.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
        let end = units.iter().position(|u| *u == 0).unwrap_or(units.len());
        let command = OsString::from_wide(&units[..end]).to_string_lossy().to_lowercase();
        let ours = format!("\"{}\"", daemon.display()).to_lowercase();
        let rest = command.strip_prefix(&ours);
        // An odd first byte means disabled; no entry means nobody ever touched it.
        let vetoed = read(&self.approved, REG_BINARY)
            .is_ok_and(|d| d.is_some_and(|d| d.first().is_some_and(|b| b & 1 == 1)));
        rest.is_some_and(|r| r.is_empty() || r.starts_with(' ')) && !vetoed
    }

    /// Adds or replaces the entry. As this is an explicit wish, it also lifts a veto from Task Manager.
    pub fn enable(&self, daemon: &Path, args: &[&str]) -> io::Result<()> {
        let mut command = OsString::from("\"");
        command.push(daemon);
        command.push("\"");
        for arg in args {
            command.push(" ");
            command.push(arg);
        }
        let (key, name, data) = (wide(&self.run), wide(VALUE), wide(command));
        // SAFETY: NUL-terminated strings; the size is given in bytes including the terminator.
        status(unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                REG_SZ,
                data.as_ptr().cast(),
                (data.len() * 2) as u32,
            )
        })?;
        delete(&self.approved)
    }

    /// Removes the entry; fine if there is none.
    pub fn disable(&self) -> io::Result<()> {
        delete(&self.run)?;
        delete(&self.approved)
    }
}

fn status(code: u32) -> io::Result<()> {
    match code {
        ERROR_SUCCESS => Ok(()),
        code => Err(io::Error::from_raw_os_error(code as i32)),
    }
}

fn read(key: &str, kind: REG_VALUE_TYPE) -> io::Result<Option<Vec<u8>>> {
    let (key, name) = (wide(key), wide(VALUE));
    let flags = if kind == REG_SZ { RRF_RT_REG_SZ } else { RRF_RT_REG_BINARY };
    let mut data = vec![0u8; 1024];
    loop {
        let mut len = data.len() as u32;
        // SAFETY: the buffer length is passed along and updated by the call.
        let code = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                flags,
                null_mut(),
                data.as_mut_ptr().cast(),
                &mut len,
            )
        };
        match code {
            ERROR_FILE_NOT_FOUND => return Ok(None),
            ERROR_MORE_DATA => data.resize(data.len() * 2, 0),
            code => {
                status(code)?;
                data.truncate(len as usize);
                return Ok(Some(data));
            }
        }
    }
}

fn delete(key: &str) -> io::Result<()> {
    let (key, name) = (wide(key), wide(VALUE));
    // SAFETY: NUL-terminated strings; removes only the value with our own name.
    match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) } {
        ERROR_FILE_NOT_FOUND => Ok(()),
        code => status(code),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A throwaway key, so tests never touch the real startup list.
    struct Scratch(String);

    impl Drop for Scratch {
        fn drop(&mut self) {
            // SAFETY: deletes only the key this test made up.
            unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(&self.0).as_ptr()) };
        }
    }

    fn veto(key: &str, first: u8) {
        let (key, name, data) = (wide(key), wide(VALUE), [first, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        // SAFETY: as in `enable`.
        let code = unsafe {
            let (key, name) = (key.as_ptr(), name.as_ptr());
            RegSetKeyValueW(HKEY_CURRENT_USER, key, name, REG_BINARY, data.as_ptr().cast(), 12)
        };
        status(code).unwrap();
    }

    #[test]
    fn follows_the_registry() {
        let scratch = Scratch(format!(r"Software\GlyphWall-test-{}", std::process::id()));
        let auto = Autostart {
            run: format!(r"{}\Run", scratch.0),
            approved: format!(r"{}\Approved", scratch.0),
        };
        let exe = Path::new(r"D:\Wällpaper Tool\glyphwalld.exe");
        assert!(!auto.is_enabled(exe));
        auto.disable().unwrap();

        auto.enable(exe, &[]).unwrap();
        assert!(auto.is_enabled(exe));
        assert!(auto.is_enabled(Path::new(r"d:\WÄLLPAPER tool\GlyphWalld.exe")));
        assert!(!auto.is_enabled(Path::new(r"D:\old\glyphwalld.exe")), "points somewhere else");

        auto.enable(exe, &["--no-tray"]).unwrap();
        assert!(auto.is_enabled(exe));

        veto(&auto.approved, 3);
        assert!(!auto.is_enabled(exe), "switched off in Task Manager");
        veto(&auto.approved, 2);
        assert!(auto.is_enabled(exe));
        veto(&auto.approved, 3);
        auto.enable(exe, &[]).unwrap();
        assert!(auto.is_enabled(exe));

        auto.disable().unwrap();
        assert!(!auto.is_enabled(exe));
    }
}
