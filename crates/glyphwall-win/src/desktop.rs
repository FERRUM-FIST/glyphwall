//! Places windows between the desktop icons and the wallpaper, and takes them away again.
//!
//! Two shell layouts exist. Since Windows 11 24H2 the desktop is "raised": `Progman` is composited
//! without a redirection surface and directly parents both the icon view (`SHELLDLL_DefView`) and a
//! `WorkerW` that paints the static wallpaper; ours goes between the two. Before that, undocumented
//! message 0x052C makes `Progman` split off an empty top-level `WorkerW` behind the icons, which we
//! use as parent.

use crate::events::{push, Event};
use crate::monitors::Monitor;
use crate::{check, class_is, wide};
use std::io;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, Ordering};
use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::{
    MapWindowPoints, RedrawWindow, ValidateRect, RDW_ALLCHILDREN, RDW_ERASE, RDW_INVALIDATE,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemInformation::GetTickCount;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const WALLPAPER_CLASS: &str = "GlyphWallWallpaper";
const SPAWN_WORKER: u32 = 0x052c;

/// Live wallpaper windows, reachable from a panic hook on any thread.
static LIVE: [AtomicIsize; 16] = [const { AtomicIsize::new(0) }; 16];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shell {
    /// Parent is `Progman`; stay directly below the icon view.
    Raised { progman: HWND, icons: HWND },
    /// Parent is a dedicated `WorkerW` that is already behind the icons.
    Classic { worker: HWND },
}

impl Shell {
    fn parent(self) -> HWND {
        match self {
            Shell::Raised { progman, .. } => progman,
            Shell::Classic { worker } => worker,
        }
    }
}

fn find_child(parent: HWND, class: &str) -> Option<HWND> {
    let class = wide(class);
    // SAFETY: NUL-terminated class name; invalid parents yield null.
    let h = unsafe { FindWindowExW(parent, null_mut(), class.as_ptr(), null()) };
    (!h.is_null()).then_some(h)
}

fn locate() -> io::Result<Shell> {
    let missing = |what: &str| io::Error::new(io::ErrorKind::NotFound, what.to_owned());
    let progman = find_child(null_mut(), "Progman").ok_or_else(|| missing("Explorer is not running"))?;
    // SAFETY: queries and one bounded message to the shell window.
    let raised = unsafe {
        GetWindowLongPtrW(progman, GWL_EXSTYLE) as u32 & WS_EX_NOREDIRECTIONBITMAP != 0
    };
    // Skip the message if the split already happened; other wallpaper tools may depend on it.
    if !(raised && find_child(progman, "WorkerW").is_some()) {
        let mut result = 0;
        // SAFETY: as above.
        unsafe {
            SendMessageTimeoutW(progman, SPAWN_WORKER, 0xd, 1, SMTO_NORMAL, 1000, &mut result)
        };
    }
    if raised {
        let icons = find_child(progman, "SHELLDLL_DefView")
            .ok_or_else(|| missing("the desktop icon view was not found"))?;
        return Ok(Shell::Raised { progman, icons });
    }

    unsafe extern "system" fn visit(hwnd: HWND, out: LPARAM) -> BOOL {
        if find_child(hwnd, "SHELLDLL_DefView").is_none() {
            return 1;
        }
        // The wallpaper worker is the next top-level WorkerW below the one holding the icons.
        // SAFETY: `out` points at the local below; the class name is NUL-terminated.
        unsafe {
            let class = wide("WorkerW");
            *(out as *mut HWND) = FindWindowExW(null_mut(), hwnd, class.as_ptr(), null());
        }
        0
    }
    let mut worker: HWND = null_mut();
    // SAFETY: synchronous enumeration writing to a local.
    unsafe { EnumWindows(Some(visit), &raw mut worker as LPARAM) };
    if worker.is_null() {
        worker = find_child(progman, "WorkerW")
            .ok_or_else(|| missing("the shell did not create a wallpaper layer"))?;
    }
    Ok(Shell::Classic { worker })
}

/// One wallpaper window per monitor. Dropping it removes them and repaints the desktop.
pub struct Desktop {
    shell: Shell,
    windows: Vec<HWND>,
}

impl Desktop {
    /// Creates hidden windows covering `monitors`; call [`Desktop::show`] once they have content.
    pub fn attach(monitors: &[Monitor]) -> io::Result<Self> {
        let mut desktop = Self { shell: locate()?, windows: Vec::new() };
        let class = wide(WALLPAPER_CLASS);
        for m in monitors.iter().take(LIVE.len()) {
            // SAFETY: class registration and window creation with strings that outlive the calls.
            unsafe {
                let instance = GetModuleHandleW(null());
                let wc = WNDCLASSW {
                    lpfnWndProc: Some(wallpaper_proc),
                    hInstance: instance,
                    lpszClassName: class.as_ptr(),
                    ..std::mem::zeroed()
                };
                RegisterClassW(&wc);
                let mut origin = POINT { x: m.rect.left, y: m.rect.top };
                MapWindowPoints(null_mut(), desktop.shell.parent(), &mut origin, 1);
                let hwnd = CreateWindowExW(
                    WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_NOREDIRECTIONBITMAP | WS_EX_NOPARENTNOTIFY,
                    class.as_ptr(),
                    class.as_ptr(),
                    WS_CHILD | WS_CLIPSIBLINGS | WS_DISABLED,
                    origin.x,
                    origin.y,
                    m.rect.width(),
                    m.rect.height(),
                    desktop.shell.parent(),
                    null_mut(),
                    instance,
                    null(),
                );
                check(!hwnd.is_null(), "creating a wallpaper window")?;
                if let Some(slot) = LIVE.iter().find(|s| s.load(Ordering::Relaxed) == 0) {
                    slot.store(hwnd as isize, Ordering::Release);
                }
                desktop.windows.push(hwnd);
            }
        }
        desktop.fix_z_order();
        Ok(desktop)
    }

    pub fn windows(&self) -> &[HWND] {
        &self.windows
    }

    /// True while Explorer still owns the windows we are parented to.
    pub fn is_alive(&self) -> bool {
        // SAFETY: handle validity queries.
        unsafe {
            IsWindow(self.shell.parent()) != 0 && self.windows.iter().all(|w| IsWindow(*w) != 0)
        }
    }

    pub fn show(&self) {
        self.fix_z_order();
        for w in &self.windows {
            // SAFETY: our own window.
            unsafe { ShowWindow(*w, SW_SHOWNOACTIVATE) };
        }
    }

    /// Re-asserts "below the icons, above the static wallpaper". Does nothing when already right.
    pub fn fix_z_order(&self) {
        // SAFETY: sibling queries and moves of our own windows only.
        unsafe {
            for w in &self.windows {
                let above = match self.shell {
                    Shell::Raised { icons, .. } => icons,
                    Shell::Classic { .. } => HWND_TOP,
                };
                if self.is_placed(*w) {
                    continue;
                }
                let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
                SetWindowPos(*w, above, 0, 0, 0, 0, flags);
            }
        }
    }

    /// Walks up the siblings: only our own windows may sit between `hwnd` and the icon view.
    unsafe fn is_placed(&self, hwnd: HWND) -> bool {
        let mut above = hwnd;
        loop {
            // SAFETY: sibling query on a window handle.
            above = unsafe { GetWindow(above, GW_HWNDPREV) };
            match self.shell {
                _ if above.is_null() => return matches!(self.shell, Shell::Classic { .. }),
                Shell::Raised { icons, .. } if above == icons => return true,
                // Ours, or the player's on another screen.
                _ if self.windows.contains(&above) || class_is(above, &[WALLPAPER_CLASS]) => {}
                _ => return false,
            }
        }
    }
}

impl Drop for Desktop {
    fn drop(&mut self) {
        for w in self.windows.drain(..) {
            for slot in &LIVE {
                let _ = slot.compare_exchange(w as isize, 0, Ordering::AcqRel, Ordering::Relaxed);
            }
            // SAFETY: our own window on its own thread; harmless if Explorer already destroyed it.
            unsafe { DestroyWindow(w) };
        }
        repaint(self.shell);
    }
}

/// Makes the shell draw the user's own wallpaper where ours used to be.
fn repaint(shell: Shell) {
    // SAFETY: repaint requests; the wallpaper call re-applies the configured picture and writes
    // nothing to the user's profile.
    unsafe {
        let flags = RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN;
        RedrawWindow(shell.parent(), null(), null_mut(), flags);
        if matches!(shell, Shell::Classic { .. }) {
            // The classic worker never repaints by itself and would keep our last frame.
            SystemParametersInfoW(SPI_SETDESKWALLPAPER, 0, null_mut(), 0);
        }
    }
}

/// Removes our windows from a panic hook, on whatever thread the panic happened.
pub fn emergency_teardown() {
    for slot in &LIVE {
        let hwnd = slot.swap(0, Ordering::AcqRel) as HWND;
        if !hwnd.is_null() {
            // SAFETY: asynchronous hide works across threads and never blocks; the windows
            // themselves disappear with the process.
            unsafe { ShowWindowAsync(hwnd, SW_HIDE) };
        }
    }
    restore();
}

/// Marks the icon view while it is us who hid it, so that any process of ours can tell and undo
/// it, and icons the user switched off stay off.
const HIDDEN_BY_US: &str = "GlyphWallHidIcons";

/// The list that holds the desktop icons.
fn icon_list() -> Option<HWND> {
    let progman = find_child(null_mut(), "Progman")?;
    let mut view = find_child(progman, "SHELLDLL_DefView");
    let mut top = null_mut();
    while view.is_none() {
        let class = wide("WorkerW");
        // SAFETY: walks the top-level windows; the name is NUL-terminated.
        top = unsafe { FindWindowExW(null_mut(), top, class.as_ptr(), null()) };
        if top.is_null() {
            return None;
        }
        view = find_child(top, "SHELLDLL_DefView");
    }
    find_child(view?, "SysListView32")
}

/// Hides the desktop icons, or brings back those that were hidden here.
pub fn show_icons(show: bool) {
    let Some(list) = icon_list() else { return };
    let mark = wide(HIDDEN_BY_US);
    // SAFETY: plain window calls on a handle that may at worst be gone, which fails them.
    unsafe {
        if !show {
            if IsWindowVisible(list) != 0 && SetPropW(list, mark.as_ptr(), 1 as HANDLE) != 0 {
                ShowWindowAsync(list, SW_HIDE);
            }
        } else if !RemovePropW(list, mark.as_ptr()).is_null() {
            ShowWindowAsync(list, SW_SHOWNA);
        }
    }
}

/// How long ago the keyboard or mouse was last touched.
pub fn idle_time() -> std::time::Duration {
    let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    // SAFETY: fills a structure of the size it states.
    if unsafe { GetLastInputInfo(&mut last) } == 0 {
        return std::time::Duration::ZERO;
    }
    // SAFETY: a plain read; both clocks are the same 32-bit one, so the difference survives a wrap.
    let now = unsafe { GetTickCount() };
    std::time::Duration::from_millis(now.wrapping_sub(last.dwTime).into())
}

/// Repaints the desktop from any process. Used by the crash guard and `glyphwall restore`.
pub fn restore() {
    show_icons(true);
    if let Ok(shell) = locate() {
        repaint(shell);
    }
}

/// Number of GlyphWall windows currently attached to the desktop, whoever owns them.
pub fn attached_windows() -> usize {
    let Ok(shell) = locate() else { return 0 };
    let class = wide(WALLPAPER_CLASS);
    let mut previous = null_mut();
    std::iter::from_fn(|| {
        // SAFETY: sibling enumeration with a NUL-terminated class name.
        previous = unsafe { FindWindowExW(shell.parent(), previous, class.as_ptr(), null()) };
        (!previous.is_null()).then_some(())
    })
    .count()
}

unsafe extern "system" fn wallpaper_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: default handling for our own window.
    unsafe {
        match msg {
            WM_NCHITTEST => return HTTRANSPARENT as LRESULT,
            WM_ERASEBKGND => return 1,
            WM_PAINT => {
                ValidateRect(hwnd, null());
                return 0;
            }
            // `Desktop::drop` clears the slot first, so a live slot means someone else did this.
            WM_NCDESTROY if LIVE.iter().any(|s| s.load(Ordering::Acquire) == hwnd as isize) => {
                push(Event::WallpaperDestroyed);
            }
            _ => {}
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}

/// True if the window is part of the desktop itself.
pub fn is_desktop(hwnd: HWND) -> bool {
    class_is(hwnd, &["Progman", "WorkerW"])
}

#[cfg(test)]
mod icon_tests {
    use super::*;

    /// Blinks the icons of the real desktop, so it only runs when asked for.
    #[test]
    #[ignore = "touches the real desktop"]
    fn hides_and_brings_back_only_what_it_hid() {
        let list = icon_list().expect("a desktop");
        let visible = || {
            std::thread::sleep(std::time::Duration::from_millis(150));
            // SAFETY: a plain query.
            unsafe { IsWindowVisible(list) != 0 }
        };
        let before = visible();
        show_icons(false);
        assert!(!visible());
        show_icons(true);
        assert_eq!(visible(), before);
        assert!(idle_time() < std::time::Duration::from_secs(30 * 24 * 60 * 60));
    }
}
