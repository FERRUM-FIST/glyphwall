//! The entry under "Installed apps": a few values in the current user's registry.

use crate::wide;
use std::io;
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::*;

pub const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\GlyphWall";

fn status(code: u32) -> io::Result<()> {
    match code {
        ERROR_SUCCESS => Ok(()),
        code => Err(io::Error::from_raw_os_error(code as i32)),
    }
}

fn set(key: &str, name: &str, kind: REG_VALUE_TYPE, data: &[u8]) -> io::Result<()> {
    let (key, name) = (wide(key), wide(name));
    // SAFETY: NUL-terminated names; the size of the data is passed along.
    status(unsafe {
        RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), kind, data.as_ptr().cast(), data.len() as u32)
    })
}

pub fn set_text(key: &str, name: &str, value: &str) -> io::Result<()> {
    let data: Vec<u8> = wide(value).iter().flat_map(|u| u.to_le_bytes()).collect();
    set(key, name, REG_SZ, &data)
}

pub fn set_number(key: &str, name: &str, value: u32) -> io::Result<()> {
    set(key, name, REG_DWORD, &value.to_le_bytes())
}

/// `None` when there is no such value.
pub fn text(key: &str, name: &str) -> Option<String> {
    let (key, name) = (wide(key), wide(name));
    let mut data = [0u16; 1024];
    let mut bytes = size_of_val(&data) as u32;
    // SAFETY: NUL-terminated names; the size of the buffer is passed along.
    let code = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            data.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    (code == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&data[..(bytes as usize / 2).saturating_sub(1)]))
}

/// Removes the key with everything under it; fine if there is none.
pub fn remove(key: &str) -> io::Result<()> {
    let key = wide(key);
    // SAFETY: a NUL-terminated name of one of our own keys.
    match unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key.as_ptr()) } {
        ERROR_FILE_NOT_FOUND => Ok(()),
        code => status(code),
    }
}
