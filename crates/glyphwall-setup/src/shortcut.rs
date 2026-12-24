//! Shortcut files, made the way Explorer makes them.

use std::io;
use std::path::{Path, PathBuf};
use windows::core::{Interface, HSTRING};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Shell::{FOLDERID_Desktop, IShellLinkW, SHGetKnownFolderPath, ShellLink, KF_FLAG_DEFAULT};

pub fn create(at: &Path, target: &Path) -> io::Result<()> {
    let make = || -> windows::core::Result<()> {
        // SAFETY: standard shell link setup; the strings outlive the calls that read them.
        unsafe {
            // Already initialised by the window toolkit serves as well.
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.SetPath(&HSTRING::from(target.as_os_str()))?;
            if let Some(folder) = target.parent() {
                link.SetWorkingDirectory(&HSTRING::from(folder.as_os_str()))?;
            }
            link.SetDescription(&HSTRING::from("Live wallpapers"))?;
            link.cast::<IPersistFile>()?.Save(&HSTRING::from(at.as_os_str()), true)
        }
    };
    make().map_err(|e| io::Error::other(format!("no shortcut at {}: {e}", at.display())))
}

/// The desktop, wherever OneDrive or the user has put it.
pub fn desktop() -> Option<PathBuf> {
    // SAFETY: the returned string is read once and freed.
    unsafe {
        let text = SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None).ok()?;
        let path = text.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(text.0.cast()));
        path
    }
}
