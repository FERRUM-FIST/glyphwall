//! Looks at the windows on screen: is an app fullscreen, and is any desktop left to see?

use crate::class_is;
use crate::monitors::{from_win, Monitor};
use glyphwall_core::occlusion::{Coverage, Rect};
use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
use windows_sys::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
};
use windows_sys::Win32::UI::Shell::{
    SHQueryUserNotificationState, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const DESKTOP: [&str; 2] = ["Progman", "WorkerW"];
const TASKBAR: [&str; 2] = ["Shell_TrayWnd", "Shell_SecondaryTrayWnd"];
/// Up to 1/200 of a monitor may show through and still count as covered.
const SLACK: i64 = 200;

#[derive(Default)]
pub struct WindowProbe {
    windows: Vec<Rect>,
    coverage: Coverage,
}

impl WindowProbe {
    /// Fills `covered` with one flag per monitor and returns whether an app is fullscreen.
    /// Allocation-free once the buffers have grown to the usual window count.
    pub fn sample(&mut self, monitors: &[Monitor], covered: &mut Vec<bool>) -> bool {
        self.windows.clear();
        // SAFETY: the callback runs synchronously, while `self.windows` is alive.
        unsafe { EnumWindows(Some(collect), &raw mut self.windows as LPARAM) };
        covered.clear();
        for m in monitors {
            covered.push(self.coverage.is_covered(m.rect, &self.windows, SLACK));
        }
        fullscreen(monitors)
    }
}

fn fullscreen(monitors: &[Monitor]) -> bool {
    let mut state = 0;
    // SAFETY: both calls only write to locals or return a handle.
    unsafe {
        if SHQueryUserNotificationState(&mut state) >= 0
            && (state == QUNS_RUNNING_D3D_FULL_SCREEN || state == QUNS_PRESENTATION_MODE)
        {
            return true;
        }
        let hwnd = GetForegroundWindow();
        opaque_bounds(hwnd).is_some_and(|b| monitors.iter().any(|m| b.contains(&m.rect)))
    }
}

unsafe extern "system" fn collect(hwnd: HWND, out: LPARAM) -> BOOL {
    if let Some(rect) = opaque_bounds(hwnd) {
        // SAFETY: `out` is the vector owned by the caller of EnumWindows.
        unsafe { (*(out as *mut Vec<Rect>)).push(rect) };
    }
    1
}

/// Visible bounds of a window that really hides what is behind it.
fn opaque_bounds(hwnd: HWND) -> Option<Rect> {
    // SAFETY: queries about a window that may vanish at any time; failures return None.
    unsafe {
        if hwnd.is_null() || IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
            return None;
        }
        let taskbar = class_is(hwnd, &TASKBAR);
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        if !taskbar {
            // Click-through windows are overlays: HUDs, dimmers, capture frames.
            if ex & WS_EX_TRANSPARENT != 0 {
                return None;
            }
            if ex & WS_EX_LAYERED != 0 {
                let (mut key, mut alpha, mut flags) = (0, 0, 0);
                // Fails for per-pixel alpha windows, which must be assumed see-through.
                if GetLayeredWindowAttributes(hwnd, &mut key, &mut alpha, &mut flags) == 0
                    || flags & LWA_COLORKEY != 0
                    || (flags & LWA_ALPHA != 0 && alpha < 255)
                {
                    return None;
                }
            }
        }
        // Cloaked: on another virtual desktop, or a suspended store app.
        let mut cloaked = 0u32;
        DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED as u32, (&raw mut cloaked).cast(), 4);
        if cloaked != 0 || class_is(hwnd, &DESKTOP) {
            return None;
        }
        let mut r: RECT = std::mem::zeroed();
        let size = size_of::<RECT>() as u32;
        let bounds = DWMWA_EXTENDED_FRAME_BOUNDS as u32;
        if DwmGetWindowAttribute(hwnd, bounds, (&raw mut r).cast(), size) < 0
            && GetWindowRect(hwnd, &mut r) == 0
        {
            return None;
        }
        Some(from_win(r)).filter(|r| !r.is_empty())
    }
}
