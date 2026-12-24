//! Is any of the desktop still visible? Rectangle arithmetic on window bounds.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self { left, top, right, bottom }
    }

    pub fn width(&self) -> i32 {
        self.right - self.left
    }

    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }

    pub fn is_empty(&self) -> bool {
        self.right <= self.left || self.bottom <= self.top
    }

    pub fn area(&self) -> i64 {
        if self.is_empty() {
            0
        } else {
            self.width() as i64 * self.height() as i64
        }
    }

    pub fn intersect(&self, o: &Rect) -> Rect {
        Rect {
            left: self.left.max(o.left),
            top: self.top.max(o.top),
            right: self.right.min(o.right),
            bottom: self.bottom.min(o.bottom),
        }
    }

    pub fn contains(&self, o: &Rect) -> bool {
        self.left <= o.left && self.top <= o.top && self.right >= o.right && self.bottom >= o.bottom
    }
}

/// Reusable scratch space, so periodic probes settle into zero allocations.
#[derive(Default)]
pub struct Coverage {
    visible: Vec<Rect>,
    next: Vec<Rect>,
}

impl Coverage {
    /// True when `windows` hide `monitor` except for at most 1/`slack` of its area. The slack absorbs
    /// rounded corners, resize borders and one-pixel gaps from snapping.
    pub fn is_covered(&mut self, monitor: Rect, windows: &[Rect], slack: i64) -> bool {
        self.visible.clear();
        self.visible.push(monitor);
        for w in windows {
            let w = w.intersect(&monitor);
            if w.is_empty() {
                continue;
            }
            self.next.clear();
            for v in &self.visible {
                let cut = v.intersect(&w);
                if cut.is_empty() {
                    self.next.push(*v);
                    continue;
                }
                let pieces = [
                    Rect { bottom: cut.top, ..*v },
                    Rect { top: cut.bottom, ..*v },
                    Rect { top: cut.top, bottom: cut.bottom, right: cut.left, ..*v },
                    Rect { top: cut.top, bottom: cut.bottom, left: cut.right, ..*v },
                ];
                self.next.extend(pieces.into_iter().filter(|r| !r.is_empty()));
            }
            std::mem::swap(&mut self.visible, &mut self.next);
            if self.visible.is_empty() {
                return true;
            }
        }
        let left: i64 = self.visible.iter().map(Rect::area).sum();
        left * slack <= monitor.area()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MONITOR: Rect = Rect::new(0, 0, 1920, 1080);

    fn covered(windows: &[Rect]) -> bool {
        Coverage::default().is_covered(MONITOR, windows, 200)
    }

    #[test]
    fn maximised_window_plus_taskbar_hides_the_desktop() {
        let window = Rect::new(-8, -8, 1928, 1032);
        let taskbar = Rect::new(0, 1032, 1920, 1080);
        assert!(!covered(&[window]));
        assert!(covered(&[window, taskbar]));
    }

    #[test]
    fn overlapping_windows_add_up() {
        let left = Rect::new(0, 0, 1000, 1080);
        let right = Rect::new(900, 0, 1920, 1080);
        assert!(!covered(&[left]) && !covered(&[right]));
        assert!(covered(&[left, right]));
        // Duplicates must not be counted twice.
        assert!(!covered(&[left, left, left]));
    }

    #[test]
    fn slivers_are_tolerated_but_real_gaps_are_not() {
        assert!(covered(&[Rect::new(2, 0, 1920, 1080)]));
        assert!(!covered(&[Rect::new(100, 0, 1920, 1080)]));
    }

    #[test]
    fn windows_on_other_monitors_do_not_count() {
        assert!(!covered(&[Rect::new(1920, 0, 3840, 1080)]));
        assert!(!covered(&[]));
    }

    #[test]
    fn a_hole_in_the_middle_is_visible() {
        let frame = [
            Rect::new(0, 0, 1920, 300),
            Rect::new(0, 700, 1920, 1080),
            Rect::new(0, 0, 600, 1080),
            Rect::new(1300, 0, 1920, 1080),
        ];
        assert!(!covered(&frame));
        assert!(covered(&[&frame[..], &[Rect::new(600, 300, 1300, 700)]].concat()));
    }
}
