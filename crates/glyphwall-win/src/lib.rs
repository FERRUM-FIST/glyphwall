//! Everything GlyphWall asks of Win32, wrapped so the daemon itself stays free of `unsafe`.
#![cfg(windows)]

pub mod activity;
pub mod autostart;
pub mod desktop;
pub mod events;
pub mod font;
pub mod hotkeys;
pub mod installed;
pub mod ipc;
pub mod monitors;
pub mod probe;
pub mod process;
pub mod shell;
pub mod timer;
pub mod tray;

pub use windows_sys::Win32::Foundation::HWND;

use std::ffi::OsStr;
use std::io;
use std::os::windows::ffi::OsStrExt;

/// NUL-terminated UTF-16.
pub(crate) fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

/// Turns a zero/null Win32 result into the thread's last error.
pub(crate) fn check(ok: bool, what: &str) -> io::Result<()> {
    if ok {
        return Ok(());
    }
    let e = io::Error::last_os_error();
    Err(io::Error::new(e.kind(), format!("{what}: {e}")))
}

/// The class name of a window, compared without allocating.
pub(crate) fn class_is(hwnd: HWND, names: &[&str]) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetClassNameW;
    let mut buf = [0u16; 64];
    // SAFETY: the buffer length is passed along; invalid windows yield zero.
    let len = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) } as usize;
    names.iter().any(|n| n.encode_utf16().eq(buf[..len].iter().copied()))
}
