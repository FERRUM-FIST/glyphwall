//! Wallpapers that break into characters and rebuild themselves: which way, how often, and how far
//! along a run is. The drawing happens in the shader; between runs nothing is drawn at all.

use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Effect {
    Off,
    /// Each run uses the next of the effects below.
    Mixed,
    Scramble,
    Fall,
    Slide,
    Burn,
}

impl Effect {
    /// `(effect, name in settings, label)`
    pub const ALL: [(Effect, &'static str, &'static str); 6] = [
        (Effect::Off, "off", "Off"),
        (Effect::Mixed, "mixed", "A different one each time"),
        (Effect::Scramble, "scramble", "Scatter into letters"),
        (Effect::Fall, "fall", "Fall like rain"),
        (Effect::Slide, "slide", "Slide apart in rows"),
        (Effect::Burn, "burn", "Burn away"),
    ];
    const REAL: [Effect; 4] = [Effect::Scramble, Effect::Fall, Effect::Slide, Effect::Burn];

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.iter().find(|(_, id, _)| name.eq_ignore_ascii_case(id)).map(|(e, ..)| *e)
    }

    pub fn id(self) -> &'static str {
        Self::ALL.iter().find(|(e, ..)| *e == self).map_or("off", |(_, id, _)| id)
    }

    pub fn label(self) -> &'static str {
        Self::ALL.iter().find(|(e, ..)| *e == self).map_or("Off", |(.., label)| label)
    }
}

/// Seconds between two runs, as offered in menus. Zero: only when the wallpaper changes.
pub const EFFECT_PAUSES: [(u32, &str); 5] =
    [(0, "Only for a new wallpaper"), (15, "15 seconds"), (30, "30 seconds"), (60, "1 minute"), (300, "5 minutes")];
pub const EFFECT_PAUSE_RANGE: std::ops::RangeInclusive<u32> = 0..=86_400;

/// Breaking apart and rebuilding together.
const RUN: Duration = Duration::from_millis(3000);
/// Where the picture is gone; the shader uses the same number.
const GONE: f32 = 0.5;

/// Counts the time to the next run and through the current one.
#[derive(Debug, Default)]
pub struct Bursts {
    playing: Option<(Effect, Duration)>,
    waited: Duration,
    turn: usize,
}

impl Bursts {
    /// Plays a whole run now.
    pub fn play(&mut self, effect: Effect) {
        self.start(effect, Duration::ZERO);
    }

    /// Lets a new picture assemble itself: the second half of a run.
    pub fn assemble(&mut self, effect: Effect) {
        self.start(effect, RUN.mul_f32(GONE));
    }

    fn start(&mut self, effect: Effect, at: Duration) {
        self.waited = Duration::ZERO;
        let effect = match effect {
            Effect::Off => {
                self.playing = None;
                return;
            }
            Effect::Mixed => {
                self.turn = (self.turn + 1) % Effect::REAL.len();
                Effect::REAL[self.turn]
            }
            one => one,
        };
        self.playing = Some((effect, at));
    }

    /// Shows the finished picture again and starts counting from zero.
    pub fn cancel(&mut self) {
        self.playing = None;
        self.waited = Duration::ZERO;
    }

    pub fn is_playing(&self) -> bool {
        self.playing.is_some()
    }

    /// Moves on by `elapsed`; `pause` seconds after a run ends the next one starts.
    pub fn advance(&mut self, elapsed: Duration, effect: Effect, pause: u32) {
        if let Some((_, at)) = &mut self.playing {
            *at += elapsed;
            if *at >= RUN {
                self.cancel();
            }
        } else {
            self.waited += elapsed;
            if self.until_next(effect, pause).is_some_and(|left| left.is_zero()) {
                self.play(effect);
            }
        }
    }

    /// Time until the next run starts by itself.
    pub fn until_next(&self, effect: Effect, pause: u32) -> Option<Duration> {
        let waits = effect != Effect::Off && pause > 0 && !self.is_playing();
        waits.then(|| Duration::from_secs(pause as u64).saturating_sub(self.waited))
    }

    /// What the shader gets: the kind in the upper half, 0..=65535 progress in the lower. Zero is
    /// the plain picture.
    pub fn uniform(&self) -> u32 {
        let Some((effect, at)) = self.playing else { return 0 };
        let kind = Effect::REAL.iter().position(|e| *e == effect).map_or(0, |i| i as u32 + 1);
        let progress = (at.as_secs_f32() / RUN.as_secs_f32()).clamp(0.0, 1.0);
        kind << 16 | (progress * 65535.0) as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn names_are_unique_and_parse_back() {
        for (effect, id, _) in Effect::ALL {
            assert_eq!(Effect::parse(id), Some(effect));
            assert_eq!(effect.id(), id);
        }
        assert_eq!(Effect::parse("explode"), None);
    }

    #[test]
    fn runs_repeat_after_the_pause_and_rest_in_between() {
        let mut b = Bursts::default();
        assert_eq!(b.until_next(Effect::Fall, 15), Some(15_000 * MS));
        b.advance(14_000 * MS, Effect::Fall, 15);
        assert_eq!((b.uniform(), b.until_next(Effect::Fall, 15)), (0, Some(1000 * MS)));
        b.advance(1000 * MS, Effect::Fall, 15);
        assert!(b.is_playing() && b.until_next(Effect::Fall, 15).is_none());
        assert_eq!(b.uniform(), 2 << 16);
        b.advance(RUN / 2, Effect::Fall, 15);
        assert_eq!(b.uniform(), 2 << 16 | 32767);
        b.advance(RUN, Effect::Fall, 15);
        assert_eq!((b.uniform(), b.until_next(Effect::Fall, 15)), (0, Some(15_000 * MS)));
    }

    #[test]
    fn nothing_starts_by_itself_when_off_or_without_a_pause() {
        let mut b = Bursts::default();
        for (effect, pause) in [(Effect::Off, 15), (Effect::Burn, 0)] {
            b.advance(100_000 * MS, effect, pause);
            assert!(!b.is_playing() && b.until_next(effect, pause).is_none());
        }
        b.assemble(Effect::Off);
        assert!(!b.is_playing());
    }

    #[test]
    fn a_new_picture_only_assembles_and_mixed_takes_turns() {
        let mut b = Bursts::default();
        let mut seen = Vec::new();
        for _ in 0..4 {
            b.assemble(Effect::Mixed);
            assert_eq!(b.uniform() & 0xffff, 32767);
            seen.push(b.uniform() >> 16);
        }
        seen.sort();
        assert_eq!(seen, [1, 2, 3, 4]);
    }
}
