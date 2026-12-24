//! System-wide keyboard shortcuts, delivered as [`Event::Hotkey`](crate::events::Event::Hotkey).

use glyphwall_core::Hotkey;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, MOD_NOREPEAT,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Slot {
    wanted: Option<Hotkey>,
    active: bool,
}

/// Shortcuts of the controller window. The position in the list is the id reported by the event.
pub struct Hotkeys {
    hwnd: HWND,
    slots: Vec<Slot>,
}

impl Hotkeys {
    pub fn new(hwnd: HWND) -> Self {
        Self { hwnd, slots: Vec::new() }
    }

    /// Replaces all shortcuts. Returns those another program already owns; they are tried again on
    /// the next call.
    pub fn set(&mut self, wanted: &[Option<Hotkey>]) -> Vec<Hotkey> {
        let unchanged = self.slots.iter().map(|s| s.wanted).eq(wanted.iter().copied());
        if unchanged && self.slots.iter().all(|s| s.active || s.wanted.is_none()) {
            return Vec::new();
        }
        self.clear();
        for (id, wanted) in wanted.iter().enumerate() {
            let active = wanted.is_some_and(|h| {
                let modifiers = h.modifiers as u32 | MOD_NOREPEAT;
                // SAFETY: registers on our own window, on the thread that created it.
                unsafe { RegisterHotKey(self.hwnd, id as i32, modifiers, h.key as u32) != 0 }
            });
            self.slots.push(Slot { wanted: *wanted, active });
        }
        self.slots.iter().filter(|s| !s.active).filter_map(|s| s.wanted).collect()
    }

    /// Whether pressing the shortcut with this id reaches us.
    pub fn is_active(&self, id: usize) -> bool {
        self.slots.get(id).is_some_and(|s| s.active)
    }

    fn clear(&mut self) {
        for (id, slot) in self.slots.drain(..).enumerate() {
            if slot.active {
                // SAFETY: undoes our own registration.
                unsafe { UnregisterHotKey(self.hwnd, id as i32) };
            }
        }
    }
}

impl Drop for Hotkeys {
    fn drop(&mut self) {
        self.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyphwall_core::hotkey::{ALT, CTRL, SHIFT, WIN};

    #[test]
    fn registers_reports_conflicts_and_releases() {
        // A null window ties the shortcuts to this thread. Nobody uses F22 with all modifiers.
        let null = std::ptr::null_mut();
        let all = CTRL | ALT | SHIFT | WIN;
        let (a, b) = (Hotkey::new(all, 0x85), Hotkey::new(all, 0x86));
        let mut first = Hotkeys::new(null);
        assert_eq!(first.set(&[Some(a), None]), []);
        assert!(first.is_active(0) && !first.is_active(1));

        let other = std::thread::spawn(move || {
            let mut second = Hotkeys::new(std::ptr::null_mut());
            let taken = second.set(&[Some(a), Some(b)]);
            (taken, second.is_active(0), second.is_active(1))
        });
        assert_eq!(other.join().unwrap(), (vec![a], false, true));

        // Both are free again: one replaced here, one dropped with the other thread's set.
        assert_eq!(first.set(&[Some(b)]), []);
        drop(first);
        let mut third = Hotkeys::new(null);
        assert_eq!(third.set(&[Some(a), Some(b)]), []);
    }
}
