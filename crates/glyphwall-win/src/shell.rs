//! Small services for the settings window: files in Explorer, the Recycle Bin and other windows.

use crate::wide;
use std::io;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::ptr::null;
use windows_sys::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
};
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Brings the window with this title to the front. False if there is none.
pub fn focus_window(title: &str) -> bool {
    let title = wide(title);
    // SAFETY: lookup by NUL-terminated title; the calls tolerate a window that has just closed.
    unsafe {
        let hwnd = FindWindowW(null(), title.as_ptr());
        if hwnd.is_null() {
            return false;
        }
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        }
        SetForegroundWindow(hwnd);
    }
    true
}

/// Where Steam is installed, as it noted for the current user.
pub fn steam_folder() -> Option<std::path::PathBuf> {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
    let (key, value) = (crate::wide(r"Software\Valve\Steam"), crate::wide("SteamPath"));
    let mut data = [0u16; 1024];
    let mut bytes = size_of_val(&data) as u32;
    // SAFETY: NUL-terminated names; the size of the buffer is passed along.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            data.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if status != 0 {
        return None;
    }
    let units = &data[..bytes as usize / 2];
    let end = units.iter().position(|u| *u == 0).unwrap_or(units.len());
    Some(String::from_utf16_lossy(&units[..end]).replace('/', "\\").into())
}

/// Where the browser puts downloads, wherever the user has moved that folder.
pub fn downloads_folder() -> Option<std::path::PathBuf> {
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{FOLDERID_Downloads, SHGetKnownFolderPath};
    let mut path = std::ptr::null_mut::<u16>();
    // SAFETY: on success `path` is a terminated string; it is freed once, as required even on failure.
    unsafe {
        let found = SHGetKnownFolderPath(&FOLDERID_Downloads, 0, std::ptr::null_mut(), &mut path) >= 0;
        let folder = found.then(|| {
            let length = (0..).take_while(|i| *path.add(*i) != 0).count();
            String::from_utf16_lossy(std::slice::from_raw_parts(path, length)).into()
        });
        CoTaskMemFree(path.cast());
        folder
    }
}

/// Hands an address to whatever program owns it.
pub fn open_url(url: &str) -> io::Result<()> {
    Command::new("explorer.exe").arg(url).spawn().map(drop)
}

/// Asks for a folder. Blocks until answered, so call it from a thread of its own.
pub fn pick_folder(title: &str) -> Option<std::path::PathBuf> {
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::System::Ole::{OleInitialize, OleUninitialize};
    use windows_sys::Win32::UI::Shell::{
        SHBrowseForFolderW, SHGetPathFromIDListW, BIF_NEWDIALOGSTYLE, BIF_NONEWFOLDERBUTTON, BIF_RETURNONLYFSDIRS,
        BROWSEINFOW,
    };
    let title = crate::wide(title);
    let (mut name, mut path) = ([0u16; 260], [0u16; 260]);
    // SAFETY: every buffer outlives the modal call; the returned list is freed once.
    unsafe {
        OleInitialize(std::ptr::null());
        let mut ask: BROWSEINFOW = std::mem::zeroed();
        ask.pszDisplayName = name.as_mut_ptr();
        ask.lpszTitle = title.as_ptr();
        ask.ulFlags = BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE | BIF_NONEWFOLDERBUTTON;
        let list = SHBrowseForFolderW(&ask);
        let found = !list.is_null() && SHGetPathFromIDListW(list, path.as_mut_ptr()) != 0;
        CoTaskMemFree(list.cast());
        OleUninitialize();
        let end = path.iter().position(|u| *u == 0).unwrap_or(0);
        (found && end > 0).then(|| String::from_utf16_lossy(&path[..end]).into())
    }
}

/// Opens Explorer with the file selected.
pub fn reveal(path: &Path) -> io::Result<()> {
    Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", path.display())).spawn().map(drop)
}

/// Moves a file to the Recycle Bin.
pub fn recycle(path: &Path) -> io::Result<()> {
    // The list of files ends with an empty string.
    let mut from = wide(std::path::absolute(path)?);
    from.push(0);
    // SAFETY: `from` is doubly NUL-terminated and outlives the call; unused fields stay zero.
    let (code, aborted) = unsafe {
        let mut operation: SHFILEOPSTRUCTW = std::mem::zeroed();
        operation.wFunc = FO_DELETE;
        operation.pFrom = from.as_ptr();
        operation.fFlags =
            (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT | FOF_WANTNUKEWARNING) as u16;
        (SHFileOperationW(&mut operation), operation.fAnyOperationsAborted != 0)
    };
    if code != 0 || aborted {
        return Err(io::Error::other("Windows could not move the file to the Recycle Bin"));
    }
    Ok(())
}

/// For background work in a process whose window should stay responsive.
pub fn lower_thread_priority() {
    // SAFETY: affects only the calling thread.
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
}

/// Whether the user wants animated interfaces (Settings, Accessibility, Visual effects).
pub fn animations_enabled() -> bool {
    let mut on = 1i32;
    // SAFETY: the call writes one BOOL to a local.
    unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut on).cast(), 0) };
    on != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_files_and_windows_are_reported() {
        assert!(recycle(Path::new(r"C:\no such folder\nothing.gwall")).is_err());
        assert!(!focus_window("GlyphWall test: no window has this title"));
    }
}
