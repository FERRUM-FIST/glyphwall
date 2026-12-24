//! Presented-frames counter for telemetry.

use std::time::{Duration, Instant};

const WINDOW: Duration = Duration::from_secs(1);

#[derive(Debug, Default)]
pub struct FpsMeter {
    window: Option<Instant>,
    frames: u32,
    last: f32,
}

impl FpsMeter {
    pub fn frame(&mut self, now: Instant) {
        let start = *self.window.get_or_insert(now);
        let elapsed = now.saturating_duration_since(start);
        if elapsed >= WINDOW {
            // A gap longer than two windows was a pause, not a slow frame.
            self.last = if elapsed < WINDOW * 2 { self.frames as f32 / elapsed.as_secs_f32() } else { 0.0 };
            self.window = Some(now);
            self.frames = 0;
        }
        self.frames += 1;
    }

    /// Current rate; zero once frames have stopped arriving.
    pub fn read(&self, now: Instant) -> f32 {
        match self.window {
            Some(start) if now.saturating_duration_since(start) < WINDOW * 2 => self.last,
            _ => 0.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_steady_rates_and_drops_to_zero() {
        let mut m = FpsMeter::default();
        let t = Instant::now();
        for i in 0..100 {
            m.frame(t + Duration::from_millis(i * 40));
        }
        let end = t + Duration::from_millis(99 * 40);
        assert!((m.read(end) - 25.0).abs() < 0.5, "{}", m.read(end));
        assert_eq!(m.read(end + Duration::from_secs(5)), 0.0);
        m.frame(end + Duration::from_secs(60));
        assert_eq!(m.read(end + Duration::from_secs(60)), 0.0, "a pause is not a slow frame");
    }
}
