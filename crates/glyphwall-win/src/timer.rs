//! Precise, low-power waiting on "a message arrived or this instant passed".

use std::ptr::{null, null_mut};
use std::time::Instant;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::Threading::{
    CancelWaitableTimer, CreateWaitableTimerExW, SetWaitableTimer,
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, INFINITE, TIMER_ALL_ACCESS,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MsgWaitForMultipleObjectsEx, PeekMessageW, TranslateMessage, MSG,
    MWMO_INPUTAVAILABLE, PM_REMOVE, QS_ALLINPUT, WM_QUIT,
};

/// Uses a high-resolution waitable timer, so frame pacing is accurate without raising the
/// system-wide timer frequency.
pub struct Waiter {
    timer: HANDLE,
}

impl Default for Waiter {
    fn default() -> Self {
        // SAFETY: anonymous timer; a null handle falls back to millisecond timeouts below.
        let timer = unsafe {
            CreateWaitableTimerExW(
                null(),
                null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS,
            )
        };
        Self { timer }
    }
}

impl Waiter {
    /// Blocks until a message is available or `deadline` passes (`None` = only messages), then
    /// dispatches everything queued. Returns false after `WM_QUIT`.
    pub fn wait(&self, deadline: Option<Instant>) -> bool {
        let left = deadline.map(|d| d.saturating_duration_since(Instant::now()));
        // SAFETY: the timer handle is ours and the message struct is local.
        unsafe {
            if left.is_none_or(|l| !l.is_zero()) {
                let mut timeout = INFINITE;
                let mut handles = 0;
                if let Some(left) = left {
                    // Negative means relative, in 100 ns units.
                    let due = -((left.as_nanos() / 100) as i64).max(1);
                    if !self.timer.is_null()
                        && SetWaitableTimer(self.timer, &due, 0, None, null(), 0) != 0
                    {
                        handles = 1;
                    } else {
                        timeout = left.as_millis().min(u32::MAX as u128 - 1) as u32;
                    }
                }
                MsgWaitForMultipleObjectsEx(
                    handles,
                    &self.timer,
                    timeout,
                    QS_ALLINPUT,
                    MWMO_INPUTAVAILABLE,
                );
                if handles == 1 {
                    CancelWaitableTimer(self.timer);
                }
            }
            let mut msg: MSG = std::mem::zeroed();
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                if msg.message == WM_QUIT {
                    return false;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        true
    }
}

impl Drop for Waiter {
    fn drop(&mut self) {
        if !self.timer.is_null() {
            // SAFETY: closing our own handle once.
            unsafe { CloseHandle(self.timer) };
        }
    }
}
