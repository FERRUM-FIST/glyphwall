//! The hidden controller window. Window procedures only translate messages into [`Event`]s on a
//! queue; the daemon handles them from its main loop, so nothing ever re-enters its state.

use crate::{check, ipc, wide};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::io;
use std::ptr::{null, null_mut};
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Power::*;
use windows_sys::Win32::System::RemoteDesktop::*;
use windows_sys::Win32::System::SystemServices::{
    GUID_CONSOLE_DISPLAY_STATE, GUID_POWER_SAVING_STATUS,
};
use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows_sys::Win32::UI::Shell::{NINF_KEY, NIN_SELECT};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const CONTROLLER_CLASS: &str = "GlyphWallController";
pub(crate) const WM_TRAY: u32 = WM_APP + 1;
const MODAL_TIMER: usize = 1;
/// Windows 11 24H2 energy saver, which can also be active on mains power.
const GUID_ENERGY_SAVER_STATUS: GUID = GUID::from_u128(0x550e8400_e29b_41d4_a716_446655440000);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// Explorer (re)started: desktop windows and tray icons have to be recreated.
    ShellRestarted,
    /// Resolution, arrangement or scaling changed.
    DisplayChanged,
    /// Session state changed; query it again.
    SessionChanged,
    DisplayPower(bool),
    BatterySaver(bool),
    /// True before sleep, false after wake-up.
    Suspend(bool),
    /// Windows were moved, activated, minimised or cloaked.
    WindowsChanged,
    /// Another process destroyed one of our wallpaper windows.
    WallpaperDestroyed,
    TrayMenu { x: i32, y: i32 },
    /// A left click on the icon, or Enter on it.
    TrayOpen,
    TrayHover,
    /// A shortcut registered with this id was pressed.
    Hotkey(u16),
    Command { text: String, reply_to: isize },
    Quit,
}

thread_local! {
    static QUEUE: RefCell<VecDeque<Event>> = const { RefCell::new(VecDeque::new()) };
    static SHELL_RESTARTED: Cell<u32> = const { Cell::new(0) };
    static MODAL_TICK: Cell<Option<*mut (dyn FnMut() + 'static)>> = const { Cell::new(None) };
}

/// Queues an event unless it repeats the newest one. Comparing against older entries would lose the
/// final state of an on/off/on sequence. Every key press counts, though: two of them cancel out.
pub(crate) fn push(event: Event) {
    QUEUE.with_borrow_mut(|q| {
        if matches!(event, Event::Hotkey(_)) || q.back() != Some(&event) {
            q.push_back(event);
        }
    });
}

pub fn next() -> Option<Event> {
    QUEUE.with_borrow_mut(VecDeque::pop_front)
}

/// Owns the controller window and every notification registered on it.
pub struct Controller {
    hwnd: HWND,
    power: Vec<HPOWERNOTIFY>,
    hooks: Vec<HWINEVENTHOOK>,
}

impl Controller {
    pub fn new() -> io::Result<Self> {
        let class = wide(CONTROLLER_CLASS);
        // SAFETY: standard window setup with NUL-terminated strings that outlive the calls.
        unsafe {
            SHELL_RESTARTED.set(RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()));
            let instance = GetModuleHandleW(null());
            let wc = WNDCLASSW {
                lpfnWndProc: Some(controller_proc),
                hInstance: instance,
                lpszClassName: class.as_ptr(),
                ..std::mem::zeroed()
            };
            RegisterClassW(&wc);
            // A real (hidden) top-level window: message-only windows miss broadcasts such as
            // TaskbarCreated and WM_DISPLAYCHANGE.
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                class.as_ptr(),
                class.as_ptr(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
            check(!hwnd.is_null(), "creating the controller window")?;

            WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION);
            // Each registration immediately reports the current value.
            let power = [GUID_CONSOLE_DISPLAY_STATE, GUID_POWER_SAVING_STATUS, GUID_ENERGY_SAVER_STATUS]
                .iter()
                .map(|g| RegisterPowerSettingNotification(hwnd, g, DEVICE_NOTIFY_WINDOW_HANDLE))
                .filter(|h| *h != 0)
                .collect();
            // Narrow ranges on purpose: EVENT_OBJECT_LOCATIONCHANGE would wake us on every mouse move.
            let hooks = [
                (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
                (EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND),
                (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
                (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
            ]
            .into_iter()
            .map(|(from, to)| {
                let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
                SetWinEventHook(from, to, null_mut(), Some(window_event), 0, 0, flags)
            })
            .filter(|h| !h.is_null())
            .collect();
            Ok(Self { hwnd, power, hooks })
        }
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    /// Runs `body` (a modal Win32 loop such as a popup menu) while calling `tick` periodically, so
    /// the wallpaper keeps moving behind an open menu.
    pub fn modal<R>(&self, interval_ms: u32, tick: &mut dyn FnMut(), body: impl FnOnce() -> R) -> R {
        struct Reset(HWND);
        impl Drop for Reset {
            fn drop(&mut self) {
                MODAL_TICK.set(None);
                // SAFETY: removes our own timer.
                unsafe { KillTimer(self.0, MODAL_TIMER) };
            }
        }
        let tick: *mut (dyn FnMut() + '_) = tick;
        // SAFETY: only the lifetime is erased; `Reset` clears the pointer before `tick` expires.
        let tick: *mut (dyn FnMut() + 'static) = unsafe { std::mem::transmute(tick) };
        MODAL_TICK.set(Some(tick));
        let _reset = Reset(self.hwnd);
        // SAFETY: timer on our own window, handled by `controller_proc`.
        unsafe { SetTimer(self.hwnd, MODAL_TIMER, interval_ms.max(10), None) };
        body()
    }
}

impl Drop for Controller {
    fn drop(&mut self) {
        // SAFETY: releases exactly what `new` registered, on the same thread.
        unsafe {
            for h in &self.hooks {
                UnhookWinEvent(*h);
            }
            for h in &self.power {
                UnregisterPowerSettingNotification(*h);
            }
            WTSUnRegisterSessionNotification(self.hwnd);
            DestroyWindow(self.hwnd);
        }
    }
}

/// Lock and remote state of the current session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SessionState {
    /// Locked, or disconnected by fast user switching.
    pub locked: bool,
    pub remote: bool,
}

pub fn session_state() -> SessionState {
    let mut state = SessionState::default();
    // SAFETY: the returned buffer is checked, read as documented and freed.
    unsafe {
        state.remote = GetSystemMetrics(SM_REMOTESESSION) != 0;
        let (mut buffer, mut bytes) = (null_mut(), 0);
        let ok = WTSQuerySessionInformationW(
            WTS_CURRENT_SERVER_HANDLE,
            WTS_CURRENT_SESSION,
            WTSSessionInfoEx,
            &mut buffer,
            &mut bytes,
        );
        if ok != 0 && !buffer.is_null() {
            if bytes as usize >= size_of::<WTSINFOEXW>() {
                let info = buffer.cast::<WTSINFOEXW>().read_unaligned();
                if info.Level == 1 {
                    let level = info.Data.WTSInfoExLevel1;
                    state.locked = level.SessionFlags as u32 == WTS_SESSIONSTATE_LOCK
                        || level.SessionState == WTSDisconnected;
                }
            }
            WTSFreeMemory(buffer.cast());
        }
    }
    state
}

unsafe extern "system" fn window_event(
    _: HWINEVENTHOOK,
    _: u32,
    _: HWND,
    object: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    if object == OBJID_WINDOW {
        push(Event::WindowsChanged);
    }
}

unsafe extern "system" fn controller_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: `lp` is interpreted only as documented for each message.
    unsafe {
        match msg {
            WM_DISPLAYCHANGE | WM_DPICHANGED => push(Event::DisplayChanged),
            WM_SETTINGCHANGE if wp == SPI_SETWORKAREA as usize => push(Event::DisplayChanged),
            WM_WTSSESSION_CHANGE => push(Event::SessionChanged),
            WM_POWERBROADCAST => {
                match wp as u32 {
                    PBT_APMSUSPEND => push(Event::Suspend(true)),
                    PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND => push(Event::Suspend(false)),
                    PBT_POWERSETTINGCHANGE if lp != 0 => {
                        let setting = &*(lp as *const POWERBROADCAST_SETTING);
                        if setting.DataLength >= 4 {
                            let value = setting.Data.as_ptr().cast::<u32>().read_unaligned();
                            power_setting(&setting.PowerSetting, value);
                        }
                    }
                    _ => {}
                }
                return 1;
            }
            WM_COPYDATA if lp != 0 => {
                let Some(text) = ipc::decode(&*(lp as *const COPYDATASTRUCT)) else { return 0 };
                push(Event::Command { text, reply_to: wp as isize });
                return 1;
            }
            WM_TRAY => {
                const KEY_SELECT: u32 = NIN_SELECT | NINF_KEY;
                match lp as u32 & 0xffff {
                    NIN_SELECT | KEY_SELECT => push(Event::TrayOpen),
                    WM_CONTEXTMENU => push(Event::TrayMenu {
                        x: (wp & 0xffff) as i16 as i32,
                        y: (wp >> 16 & 0xffff) as i16 as i32,
                    }),
                    WM_MOUSEMOVE => push(Event::TrayHover),
                    _ => {}
                }
            }
            WM_HOTKEY => push(Event::Hotkey(wp as u16)),
            WM_TIMER if wp == MODAL_TIMER => {
                // Taken while running, so a nested message pump cannot call it recursively.
                if let Some(tick) = MODAL_TICK.take() {
                    (*tick)();
                    MODAL_TICK.set(Some(tick));
                }
            }
            WM_QUERYENDSESSION => return 1,
            WM_ENDSESSION if wp != 0 => push(Event::Quit),
            WM_CLOSE => push(Event::Quit),
            _ if msg == SHELL_RESTARTED.get() && msg != 0 => push(Event::ShellRestarted),
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
    0
}

fn power_setting(guid: &GUID, value: u32) {
    let is = |other: &GUID| {
        (guid.data1, guid.data2, guid.data3, guid.data4)
            == (other.data1, other.data2, other.data3, other.data4)
    };
    if is(&GUID_CONSOLE_DISPLAY_STATE) {
        // 0 = off, 1 = on, 2 = dimmed.
        push(Event::DisplayPower(value != 0));
    } else if is(&GUID_POWER_SAVING_STATUS) || is(&GUID_ENERGY_SAVER_STATUS) {
        push(Event::BatterySaver(value != 0));
    }
}
