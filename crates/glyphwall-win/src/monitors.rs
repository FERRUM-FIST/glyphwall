//! Monitor enumeration in physical pixels.

use glyphwall_core::occlusion::Rect;
use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::{LPARAM, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayDevicesW, EnumDisplayMonitors, GetMonitorInfoW, DISPLAY_DEVICEW, HDC, HMONITOR, MONITORINFOEXW,
};
use windows_sys::Win32::UI::HiDpi::{
    GetDpiForMonitor, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    MDT_EFFECTIVE_DPI,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetCursorPos, EDD_GET_DEVICE_INTERFACE_NAME};

#[derive(Clone, Debug, PartialEq)]
pub struct Monitor {
    /// Names this screen on this socket, today and after a restart. Without spaces.
    pub id: String,
    /// Position in virtual-screen coordinates.
    pub rect: Rect,
    /// 1.0 = 96 dpi.
    pub scale: f32,
}

impl Monitor {
    /// What people see; `index` is the position in the list from [`all`].
    pub fn label(&self, index: usize) -> String {
        format!("Screen {} ({} × {})", index + 1, self.rect.width(), self.rect.height())
    }
}

/// Opts into per-monitor DPI so every coordinate is a real pixel. Call before creating windows.
pub fn enable_dpi_awareness() {
    // SAFETY: no pointers involved. Fails harmlessly if a manifest already decided.
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}

fn id(monitor: HMONITOR) -> String {
    let text = |w: &[u16]| String::from_utf16_lossy(w.split(|c| *c == 0).next().unwrap_or_default());
    // SAFETY: zeroed structures with their size filled in, as both functions demand; `szDevice` is
    // terminated by Windows.
    let (socket, path) = unsafe {
        let mut info: MONITORINFOEXW = std::mem::zeroed();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        GetMonitorInfoW(monitor, (&raw mut info).cast());
        let mut device: DISPLAY_DEVICEW = std::mem::zeroed();
        device.cb = size_of::<DISPLAY_DEVICEW>() as u32;
        EnumDisplayDevicesW(info.szDevice.as_ptr(), 0, &mut device, EDD_GET_DEVICE_INTERFACE_NAME);
        (text(&info.szDevice), text(&device.DeviceID))
    };
    // \\?\DISPLAY#GSM5B08#5&2e1a0d2&0&UID4352#{e6f07b5f-...}: model and connection.
    let mut parts = path.split('#').skip(1);
    let id = match (parts.next(), parts.next()) {
        (Some(model), Some(port)) if !model.is_empty() => format!("{model}#{port}"),
        _ => socket.trim_start_matches(['\\', '.']).to_owned(),
    };
    // It becomes part of a line in the settings and of a command.
    id.replace([' ', '=', '\t'], "_")
}

/// Every screen, from left to right.
pub fn all() -> Vec<Monitor> {
    unsafe extern "system" fn add(m: HMONITOR, _: HDC, r: *mut RECT, out: LPARAM) -> BOOL {
        // SAFETY: `out` is the vector below and `r` is valid for the duration of the callback.
        unsafe {
            let out = &mut *(out as *mut Vec<Monitor>);
            let (mut x, mut y) = (96, 96);
            GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y);
            out.push(Monitor { id: id(m), rect: from_win(*r), scale: x as f32 / 96.0 });
        }
        1
    }
    let mut monitors: Vec<Monitor> = Vec::new();
    // SAFETY: the callback runs synchronously, while `monitors` is alive.
    unsafe {
        EnumDisplayMonitors(std::ptr::null_mut(), std::ptr::null(), Some(add), &raw mut monitors as LPARAM)
    };
    monitors.retain(|m| !m.rect.is_empty());
    monitors.sort_by_key(|m| (m.rect.left, m.rect.top));
    monitors
}

pub fn cursor() -> Option<(i32, i32)> {
    let mut p = POINT { x: 0, y: 0 };
    // SAFETY: writes to a local. Fails on the secure desktop.
    (unsafe { GetCursorPos(&mut p) } != 0).then_some((p.x, p.y))
}

pub(crate) fn from_win(r: RECT) -> Rect {
    Rect::new(r.left, r.top, r.right, r.bottom)
}
