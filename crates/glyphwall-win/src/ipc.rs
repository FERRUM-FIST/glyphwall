//! Request/response between `glyphwall.exe` and the daemon over `WM_COPYDATA`.
//!
//! No pipe, thread or socket sits around waiting: an idle daemon pays nothing for being scriptable.

use crate::events::CONTROLLER_CLASS;
use crate::{check, wide};
use std::cell::RefCell;
use std::io;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const MAGIC: usize = 0x474c_5957;
const MAX_LEN: u32 = 64 << 10;

/// Extracts the text of one of our messages; rejects anything else.
///
/// # Safety
/// `data` must come from a `WM_COPYDATA` message that is still being processed.
pub(crate) unsafe fn decode(data: &COPYDATASTRUCT) -> Option<String> {
    if data.dwData != MAGIC || data.lpData.is_null() || data.cbData > MAX_LEN {
        return None;
    }
    // SAFETY: Windows marshals exactly cbData bytes for the duration of the message.
    let bytes = unsafe { std::slice::from_raw_parts(data.lpData.cast::<u8>(), data.cbData as usize) };
    String::from_utf8(bytes.to_vec()).ok()
}

fn send(to: HWND, from: HWND, text: &str, timeout: Duration) -> bool {
    let data = COPYDATASTRUCT {
        dwData: MAGIC,
        cbData: text.len() as u32,
        lpData: text.as_ptr() as *mut _,
    };
    let mut accepted = 0;
    // SAFETY: `data` and `text` outlive the synchronous call.
    let sent = unsafe {
        SendMessageTimeoutW(
            to,
            WM_COPYDATA,
            from as WPARAM,
            &raw const data as LPARAM,
            SMTO_ABORTIFHUNG,
            timeout.as_millis() as u32,
            &mut accepted,
        )
    };
    sent != 0 && accepted == 1
}

/// Daemon side: answers a command.
pub fn reply(to: isize, text: &str) {
    if to != 0 {
        // An empty payload has no pointer to marshal, so always send at least one byte.
        let text = if text.is_empty() { " " } else { text };
        send(to as HWND, null_mut(), text, Duration::from_secs(1));
    }
}

pub fn daemon_window() -> Option<HWND> {
    let class = wide(CONTROLLER_CLASS);
    // SAFETY: lookup by NUL-terminated class name.
    let hwnd = unsafe { FindWindowW(class.as_ptr(), null()) };
    (!hwnd.is_null()).then_some(hwnd)
}

thread_local!(static ANSWER: RefCell<Option<String>> = const { RefCell::new(None) });

unsafe extern "system" fn client_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: `lp` is a COPYDATASTRUCT for WM_COPYDATA.
    unsafe {
        if msg == WM_COPYDATA && lp != 0 {
            let text = decode(&*(lp as *const COPYDATASTRUCT));
            let ok = text.is_some();
            ANSWER.set(text);
            return ok as LRESULT;
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}

/// Client side: sends a command and waits for the answer. `Ok(None)` means no daemon is running.
pub fn request(text: &str, timeout: Duration) -> io::Result<Option<String>> {
    let Some(daemon) = daemon_window() else { return Ok(None) };
    let class = wide("GlyphWallClient");
    // SAFETY: a message-only window that lives until the end of this function.
    unsafe {
        let instance = GetModuleHandleW(null());
        let wc = WNDCLASSW {
            lpfnWndProc: Some(client_proc),
            hInstance: instance,
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassW(&wc);
        let me = CreateWindowExW(
            0,
            class.as_ptr(),
            null(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            null_mut(),
            instance,
            null(),
        );
        check(!me.is_null(), "creating the client window")?;
        // From an administrator's terminal the daemon ranks lower, and Windows would drop its answer.
        ChangeWindowMessageFilterEx(me, WM_COPYDATA, MSGFLT_ALLOW, null_mut());
        ANSWER.set(None);
        let deadline = Instant::now() + timeout;
        let mut answer = None;
        if send(daemon, me, text, timeout) {
            loop {
                let mut msg: MSG = std::mem::zeroed();
                while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    DispatchMessageW(&msg);
                }
                answer = ANSWER.take();
                let left = deadline.saturating_duration_since(Instant::now());
                if answer.is_some() || left.is_zero() {
                    break;
                }
                MsgWaitForMultipleObjectsEx(
                    0,
                    null(),
                    left.as_millis() as u32 + 1,
                    QS_ALLINPUT,
                    MWMO_INPUTAVAILABLE,
                );
            }
        }
        DestroyWindow(me);
        answer.map(Some).ok_or_else(|| {
            io::Error::new(io::ErrorKind::TimedOut, "the GlyphWall daemon did not answer")
        })
    }
}
