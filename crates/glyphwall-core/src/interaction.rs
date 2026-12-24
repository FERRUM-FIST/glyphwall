//! Throttled cursor input: smoothing, impulses and the "is anything still moving?" question that
//! lets static wallpapers go back to sleep.

/// Impulses kept alive for the ripple-style effects.
pub const MAX_IMPULSES: usize = 8;
/// Seconds during which the shaders draw a ripple; it has faded out by then.
const RIPPLE_SHOWS: f32 = 2.0;
/// Seconds after which an impulse has fully faded.
pub const IMPULSE_LIFE: f32 = 4.0;

const MIN_IMPULSE_GAP: f32 = 0.09;
const MIN_IMPULSE_TRAVEL: f32 = 24.0;
/// Seconds the cursor glow lingers after the last movement.
const GLOW_HOLD: f32 = 0.6;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Impulse {
    pub x: f32,
    pub y: f32,
    pub born: f32,
    pub strength: f32,
}

/// Cursor state in virtual-screen pixels. Time is the wallpaper clock in seconds.
#[derive(Debug, Default)]
pub struct Interaction {
    raw: Option<(i32, i32)>,
    smooth: (f32, f32),
    glow: f32,
    moved_at: f32,
    last_impulse: Option<(f32, f32, f32)>,
    impulses: [Impulse; MAX_IMPULSES],
    next: usize,
}

impl Interaction {
    /// Feeds a cursor sample and advances the easing by `dt` seconds. Returns true if the cursor
    /// moved since the previous sample.
    pub fn sample(&mut self, pos: (i32, i32), now: f32, dt: f32) -> bool {
        let target = (pos.0 as f32, pos.1 as f32);
        let Some(previous) = self.raw.replace(pos) else {
            self.smooth = target;
            self.moved_at = now - GLOW_HOLD;
            return false;
        };
        let moved = previous != pos;
        if moved {
            self.moved_at = now;
            self.add_impulse((previous.0 as f32, previous.1 as f32), target, now);
        }
        // Frame-rate independent easing; long gaps (after a pause) simply snap.
        let ease = 1.0 - (-dt * 7.0).exp();
        self.smooth.0 += (target.0 - self.smooth.0) * ease;
        self.smooth.1 += (target.1 - self.smooth.1) * ease;
        let lit = now - self.moved_at < GLOW_HOLD;
        self.glow += (if lit { 1.0 } else { 0.0 } - self.glow) * (1.0 - (-dt * 6.0).exp());
        if !lit && self.glow < 0.01 {
            self.glow = 0.0;
        }
        moved
    }

    fn add_impulse(&mut self, from: (f32, f32), at: (f32, f32), now: f32) {
        let first = (from.0, from.1, now - 2.0 * MIN_IMPULSE_GAP);
        let (x, y, born) = *self.last_impulse.get_or_insert(first);
        let travel = (at.0 - x).hypot(at.1 - y);
        let elapsed = now - born;
        // `elapsed` turns negative when the wallpaper clock wraps around.
        if travel < MIN_IMPULSE_TRAVEL || (0.0..MIN_IMPULSE_GAP).contains(&elapsed) {
            return;
        }
        let strength = (travel / 160.0).clamp(0.25, 1.0);
        self.impulses[self.next] = Impulse { x: at.0, y: at.1, born: now, strength };
        self.next = (self.next + 1) % MAX_IMPULSES;
        self.last_impulse = Some((at.0, at.1, now));
    }

    pub fn smooth(&self) -> (f32, f32) {
        self.smooth
    }

    pub fn glow(&self) -> f32 {
        self.glow
    }

    pub fn impulses(&self) -> &[Impulse; MAX_IMPULSES] {
        &self.impulses
    }

    /// True while the glow around the cursor, or a ripple it left, is still visible.
    pub fn is_lively(&self, now: f32) -> bool {
        let young = |i: &Impulse| i.strength > 0.0 && (0.0..RIPPLE_SHOWS).contains(&(now - i.born));
        self.glow > 0.0 || self.impulses.iter().any(young)
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_resting_cursor_does_nothing() {
        let mut i = Interaction::default();
        for n in 0..100 {
            assert!(!i.sample((500, 500), n as f32 * 0.1, 0.1));
        }
        assert!(!i.is_lively(10.0));
        assert!(i.impulses().iter().all(|p| p.strength == 0.0));
    }

    #[test]
    fn glow_appears_on_movement_and_fully_settles() {
        let mut i = Interaction::default();
        i.sample((0, 0), 0.0, 0.0);
        assert!(i.sample((100, 0), 0.1, 0.1));
        assert!(i.is_lively(0.1));
        let mut t = 0.1;
        while i.is_lively(t) {
            t += 0.05;
            i.sample((100, 0), t, 0.05);
            assert!(t < 3.0, "must go back to sleep");
        }
        assert!((i.smooth().0 - 100.0).abs() < 1.0);
        assert!(t > 2.0, "awake while its ripple can still be seen");
    }

    #[test]
    fn impulses_are_throttled() {
        let mut i = Interaction::default();
        i.sample((0, 0), 0.0, 0.0);
        // A 1000 Hz mouse for a quarter of a second.
        for n in 1..=250 {
            i.sample((n * 5, 0), n as f32 * 0.001, 0.001);
        }
        let count = i.impulses().iter().filter(|p| p.strength > 0.0).count();
        assert!((1..=3).contains(&count), "got {count}");
    }

    #[test]
    fn a_clock_wrap_does_not_block_impulses() {
        let mut i = Interaction::default();
        i.sample((0, 0), 8000.0, 0.0);
        i.sample((100, 0), 8000.1, 0.1);
        i.sample((300, 0), 0.1, 0.1);
        assert!(i.impulses().iter().any(|p| p.born == 0.1 && p.strength > 0.0));
    }
}
