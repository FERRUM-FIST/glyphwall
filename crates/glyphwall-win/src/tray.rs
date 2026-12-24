//! Notification-area icon, popup menu and the "open file" dialog.

use crate::events::WM_TRAY;
use crate::wide;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_HIDEREADONLY, OFN_NOCHANGEDIR,
    OPENFILENAMEW,
};
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const ICON_ID: u32 = 1;

pub struct Tray {
    hwnd: HWND,
    active: HICON,
    paused: HICON,
    shown_paused: bool,
    tip: String,
    added: bool,
}

impl Tray {
    pub fn new(hwnd: HWND, tip: &str) -> Self {
        let mut tray = Self {
            hwnd,
            active: draw_icon(true),
            paused: draw_icon(false),
            shown_paused: false,
            tip: tip.to_owned(),
            added: false,
        };
        tray.add();
        tray
    }

    fn data(&self) -> NOTIFYICONDATAW {
        // SAFETY: all-zero is a valid NOTIFYICONDATAW.
        let mut d: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        d.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        d.hWnd = self.hwnd;
        d.uID = ICON_ID;
        d.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        d.uCallbackMessage = WM_TRAY;
        d.hIcon = if self.shown_paused { self.paused } else { self.active };
        fill(&mut d.szTip, &self.tip);
        d
    }

    /// Shows a short notification. Windows holds it back during games and focus sessions.
    pub fn notify(&self, text: &str) {
        if self.added {
            let mut d = self.data();
            d.uFlags |= NIF_INFO;
            d.dwInfoFlags = NIIF_NONE | NIIF_RESPECT_QUIET_TIME;
            fill(&mut d.szInfoTitle, "GlyphWall");
            fill(&mut d.szInfo, text);
            // SAFETY: as in `add`.
            unsafe { Shell_NotifyIconW(NIM_MODIFY, &d) };
        }
    }

    /// Adds the icon; also used after Explorer restarted. Without a running shell this does nothing
    /// and is repeated on the next `ShellRestarted` event.
    pub fn add(&mut self) {
        let mut d = self.data();
        // SAFETY: a fully initialised structure of the declared size.
        unsafe {
            self.added = Shell_NotifyIconW(NIM_ADD, &d) != 0;
            d.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            Shell_NotifyIconW(NIM_SETVERSION, &d);
        }
    }

    /// Updates tooltip and icon if they changed.
    pub fn update(&mut self, tip: &str, paused: bool) {
        if self.tip == tip && self.shown_paused == paused {
            return;
        }
        self.tip.clear();
        self.tip.push_str(tip);
        self.shown_paused = paused;
        if self.added {
            // SAFETY: as in `add`.
            unsafe { Shell_NotifyIconW(NIM_MODIFY, &self.data()) };
        }
    }
}

/// Copies text into a zeroed fixed-size field: the last unit stays zero, characters stay whole.
fn fill(field: &mut [u16], text: &str) {
    let mut at = 0;
    for ch in text.chars() {
        if at + ch.len_utf16() >= field.len() {
            break;
        }
        at += ch.encode_utf16(&mut field[at..]).len();
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        // SAFETY: removes our icon, then frees the handles it used.
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &self.data());
            DestroyIcon(self.active);
            DestroyIcon(self.paused);
        }
    }
}

/// Draws a "G" prompt out of cells, in the spirit of the product, at the system's icon size.
fn draw_icon(lit: bool) -> HICON {
    // SAFETY: GDI objects are created, used and released locally; the icon copies the bitmaps.
    unsafe {
        let size = GetSystemMetrics(SM_CXSMICON).max(16);
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size,
            biHeight: -size,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..std::mem::zeroed()
        };
        let mut bits = null_mut();
        let color = CreateDIBSection(null_mut(), &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if color.is_null() || bits.is_null() {
            return null_mut();
        }
        let pixels = std::slice::from_raw_parts_mut(bits.cast::<u32>(), (size * size) as usize);
        let logo = glyphwall_core::logo::rgba(size as usize, lit);
        for (px, c) in pixels.iter_mut().zip(logo.chunks_exact(4)) {
            *px = u32::from_be_bytes([c[3], c[0], c[1], c[2]]);
        }
        let mask = CreateBitmap(size, size, 1, 1, null());
        let icon = CreateIconIndirect(&ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask,
            hbmColor: color,
        });
        DeleteObject(color);
        DeleteObject(mask);
        icon
    }
}

/// Declarative popup menu entry.
#[derive(Clone, Debug)]
pub enum Item {
    Action { id: u16, label: String, checked: bool },
    /// Greyed-out text.
    Info(String),
    Separator,
    Submenu { label: String, items: Vec<Item> },
}

impl Item {
    pub fn action(id: u16, label: impl Into<String>) -> Self {
        Item::Action { id, label: label.into(), checked: false }
    }

    pub fn check(id: u16, label: impl Into<String>, checked: bool) -> Self {
        Item::Action { id, label: label.into(), checked }
    }
}

/// Shows the menu and blocks until it closes. Returns the chosen action.
// The handle is only passed on to Windows, which checks it; nothing here reads through it.
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub fn show_menu(hwnd: HWND, x: i32, y: i32, items: &[Item]) -> Option<u16> {
    // SAFETY: the menu is built, shown and destroyed here; submenus are owned by their parent.
    unsafe {
        let menu = build(items);
        // Without foreground activation the menu would not close when clicking elsewhere.
        SetForegroundWindow(hwnd);
        let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN;
        let id = TrackPopupMenuEx(menu, flags, x, y, hwnd, null());
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
        u16::try_from(id).ok().filter(|id| *id != 0)
    }
}

unsafe fn build(items: &[Item]) -> HMENU {
    // SAFETY: strings are NUL-terminated and copied by AppendMenuW.
    unsafe {
        let menu = CreatePopupMenu();
        for item in items {
            // A single ampersand would underline the next letter.
            let text = |s: &str| wide(s.replace('&', "&&"));
            match item {
                Item::Action { id, label, checked } => {
                    let state = if *checked { MF_CHECKED } else { MF_UNCHECKED };
                    AppendMenuW(menu, MF_STRING | state, *id as usize, text(label).as_ptr());
                }
                Item::Info(label) => {
                    AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, text(label).as_ptr());
                }
                Item::Separator => {
                    AppendMenuW(menu, MF_SEPARATOR, 0, null());
                }
                Item::Submenu { label, items } => {
                    AppendMenuW(menu, MF_POPUP, build(items) as usize, text(label).as_ptr());
                }
            }
        }
        menu
    }
}

/// Default position for a menu opened without coordinates.
pub fn cursor_position() -> (i32, i32) {
    let mut p = POINT { x: 0, y: 0 };
    // SAFETY: writes to a local.
    unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}

/// Lets the user pick a file. `filter` holds pairs of name and pattern, each ending in a NUL, and one
/// more NUL at the end. Without `start_in` Windows opens the folder used last.
pub fn pick_file(title: &str, filter: &str, start_in: Option<&Path>) -> Option<PathBuf> {
    assert!(filter.ends_with("\0\0"));
    let filter: Vec<u16> = filter.encode_utf16().collect();
    let title = wide(title);
    let dir = start_in.map(wide);
    let mut file = vec![0u16; 4096];
    // SAFETY: every pointer refers to a buffer that outlives the modal call.
    let picked = unsafe {
        let mut dialog: OPENFILENAMEW = std::mem::zeroed();
        dialog.lStructSize = size_of::<OPENFILENAMEW>() as u32;
        dialog.lpstrFilter = filter.as_ptr();
        dialog.lpstrFile = file.as_mut_ptr();
        dialog.nMaxFile = file.len() as u32;
        dialog.lpstrTitle = title.as_ptr();
        dialog.lpstrInitialDir = dir.as_ref().map_or(null(), |d| d.as_ptr());
        dialog.Flags = OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_HIDEREADONLY | OFN_NOCHANGEDIR;
        GetOpenFileNameW(&mut dialog) != 0
    };
    let len = file.iter().position(|c| *c == 0)?;
    picked.then(|| PathBuf::from(std::ffi::OsString::from_wide(&file[..len])))
}

/// Shows an error message and waits until it is closed.
pub fn show_error(text: &str) {
    let (text, title) = (wide(text), wide("GlyphWall"));
    // SAFETY: NUL-terminated strings that outlive the call.
    unsafe { MessageBoxW(null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONWARNING) };
}

/// Tells something and waits until it is closed; `warning` picks the icon.
pub fn show_message(title: &str, text: &str, warning: bool) {
    let (text, title) = (wide(text), wide(title));
    let icon = if warning { MB_ICONWARNING } else { MB_ICONINFORMATION };
    // SAFETY: NUL-terminated strings that outlive the call.
    unsafe { MessageBoxW(null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | icon) };
}

/// Opens a folder in Explorer.
pub fn open_folder(path: &Path) {
    let (verb, path) = (wide("open"), wide(path));
    // SAFETY: NUL-terminated strings that outlive the call.
    unsafe {
        ShellExecuteW(null_mut(), verb.as_ptr(), path.as_ptr(), null(), null(), SW_SHOWNORMAL)
    };
}
