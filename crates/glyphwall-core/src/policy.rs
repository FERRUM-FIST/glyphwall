//! Decides when the wallpaper may use the GPU. Pure logic: every input is a plain value.

use std::fmt;
use std::time::{Duration, Instant};

/// Everything the policy looks at, sampled by the platform layer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Signals {
    pub user_paused: bool,
    pub session_locked: bool,
    pub remote_session: bool,
    pub display_off: bool,
    /// The machine is entering sleep or hibernation.
    pub suspended: bool,
    pub battery_saver: bool,
    /// A fullscreen or borderless-fullscreen app is on some monitor.
    pub fullscreen: bool,
    /// No monitor shows any part of the desktop.
    pub occluded: bool,
    /// A program the user named is in front.
    pub listed_app: bool,
    /// Another program can be heard.
    pub other_sound: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PauseReason {
    Suspended,
    DisplayOff,
    Locked,
    Remote,
    User,
    BatterySaver,
    Fullscreen,
    Occluded,
    App,
    Sound,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerState {
    /// Frames are being produced.
    Active,
    /// Visible, but the picture is static: nothing is drawn until something changes.
    Idle,
    Paused(PauseReason),
}

impl fmt::Display for PowerState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            PowerState::Active => "Active",
            PowerState::Idle => "Idle",
            PowerState::Paused(reason) => match reason {
                PauseReason::Suspended => "Paused-Sleep",
                PauseReason::DisplayOff => "Paused-DisplayOff",
                PauseReason::Locked => "Paused-Locked",
                PauseReason::Remote => "Paused-Remote",
                PauseReason::User => "Paused-User",
                PauseReason::BatterySaver => "Paused-BatterySaver",
                PauseReason::Fullscreen => "Paused-Fullscreen",
                PauseReason::Occluded => "Paused-Occluded",
                PauseReason::App => "Paused-App",
                PauseReason::Sound => "Paused-Sound",
            },
        })
    }
}

/// User-selectable rules. Lock, display-off and sleep always pause.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rules {
    pub fullscreen: bool,
    pub occluded: bool,
    pub battery_saver: bool,
    pub remote: bool,
    /// How long automatic pause conditions must stay clear before rendering resumes, so Alt+Tab and
    /// window animations do not make the wallpaper stutter in and out.
    pub resume_delay: Duration,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            fullscreen: true,
            occluded: true,
            battery_saver: true,
            remote: true,
            resume_delay: Duration::from_millis(60),
        }
    }
}

impl Rules {
    /// The most significant reason to pause, if any.
    pub fn reason(&self, s: &Signals) -> Option<PauseReason> {
        [
            (s.suspended, PauseReason::Suspended),
            (s.display_off, PauseReason::DisplayOff),
            (s.session_locked, PauseReason::Locked),
            (s.remote_session && self.remote, PauseReason::Remote),
            (s.user_paused, PauseReason::User),
            (s.battery_saver && self.battery_saver, PauseReason::BatterySaver),
            (s.fullscreen && self.fullscreen, PauseReason::Fullscreen),
            (s.occluded && self.occluded, PauseReason::Occluded),
            (s.listed_app, PauseReason::App),
            (s.other_sound, PauseReason::Sound),
        ]
        .into_iter()
        .find_map(|(hit, reason)| hit.then_some(reason))
    }
}

/// Pauses instantly, resumes after a short settling time.
#[derive(Debug)]
pub struct StateMachine {
    pub rules: Rules,
    paused: Option<PauseReason>,
    clear_since: Option<Instant>,
    animating: bool,
}

impl StateMachine {
    pub fn new(rules: Rules) -> Self {
        Self { rules, paused: None, clear_since: None, animating: true }
    }

    /// Tells the machine whether the current wallpaper has anything left to animate.
    pub fn set_animating(&mut self, animating: bool) {
        self.animating = animating;
    }

    pub fn state(&self) -> PowerState {
        match self.paused {
            Some(reason) => PowerState::Paused(reason),
            None if self.animating => PowerState::Active,
            None => PowerState::Idle,
        }
    }

    pub fn is_paused(&self) -> bool {
        self.paused.is_some()
    }

    /// Feeds fresh signals. Call again at [`StateMachine::wake_at`] to complete a delayed resume.
    pub fn update(&mut self, signals: &Signals, now: Instant) -> PowerState {
        match (self.rules.reason(signals), self.paused) {
            (Some(reason), _) => {
                self.paused = Some(reason);
                self.clear_since = None;
            }
            (None, None) => {}
            // Someone just clicked "Resume"; making them wait would feel broken.
            (None, Some(PauseReason::User)) => self.paused = None,
            (None, Some(_)) => {
                let since = *self.clear_since.get_or_insert(now);
                if now.saturating_duration_since(since) >= self.rules.resume_delay {
                    self.paused = None;
                    self.clear_since = None;
                }
            }
        }
        self.state()
    }

    /// When a pending resume becomes due.
    pub fn wake_at(&self) -> Option<Instant> {
        self.clear_since.map(|t| t + self.rules.resume_delay)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLEAR: Signals = Signals {
        user_paused: false,
        session_locked: false,
        remote_session: false,
        display_off: false,
        suspended: false,
        battery_saver: false,
        fullscreen: false,
        occluded: false,
        listed_app: false,
        other_sound: false,
    };

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn every_signal_pauses_immediately_with_its_own_reason() {
        let cases = [
            (Signals { suspended: true, ..CLEAR }, PauseReason::Suspended),
            (Signals { display_off: true, ..CLEAR }, PauseReason::DisplayOff),
            (Signals { session_locked: true, ..CLEAR }, PauseReason::Locked),
            (Signals { remote_session: true, ..CLEAR }, PauseReason::Remote),
            (Signals { user_paused: true, ..CLEAR }, PauseReason::User),
            (Signals { battery_saver: true, ..CLEAR }, PauseReason::BatterySaver),
            (Signals { fullscreen: true, ..CLEAR }, PauseReason::Fullscreen),
            (Signals { occluded: true, ..CLEAR }, PauseReason::Occluded),
            (Signals { listed_app: true, ..CLEAR }, PauseReason::App),
            (Signals { other_sound: true, ..CLEAR }, PauseReason::Sound),
        ];
        for (signals, reason) in cases {
            let mut m = StateMachine::new(Rules::default());
            assert_eq!(m.state(), PowerState::Active);
            assert_eq!(m.update(&signals, Instant::now()), PowerState::Paused(reason));
        }
    }

    #[test]
    fn automatic_resume_waits_for_the_condition_to_settle() {
        let mut m = StateMachine::new(Rules::default());
        let t = Instant::now();
        let full = Signals { fullscreen: true, ..CLEAR };
        m.update(&full, t);
        assert!(m.is_paused());
        assert_eq!(m.wake_at(), None, "nothing to wake for while the game is still up");

        m.update(&CLEAR, t + ms(1000));
        assert!(m.is_paused());
        assert_eq!(m.wake_at(), Some(t + ms(1060)));

        // A flicker back to fullscreen restarts the settling period.
        m.update(&full, t + ms(1100));
        assert_eq!(m.wake_at(), None);
        m.update(&CLEAR, t + ms(1200));
        m.update(&CLEAR, t + ms(1259));
        assert!(m.is_paused());
        assert_eq!(m.update(&CLEAR, t + ms(1260)), PowerState::Active);
        assert_eq!(m.wake_at(), None);
    }

    #[test]
    fn manual_resume_is_instant_but_respects_other_reasons() {
        let mut m = StateMachine::new(Rules::default());
        let t = Instant::now();
        m.update(&Signals { user_paused: true, ..CLEAR }, t);
        assert_eq!(m.update(&CLEAR, t), PowerState::Active);

        m.update(&Signals { user_paused: true, fullscreen: true, ..CLEAR }, t);
        let state = m.update(&Signals { fullscreen: true, ..CLEAR }, t);
        assert_eq!(state, PowerState::Paused(PauseReason::Fullscreen));
    }

    #[test]
    fn the_strongest_reason_wins() {
        let all = Signals {
            user_paused: true,
            session_locked: true,
            remote_session: true,
            display_off: true,
            suspended: true,
            battery_saver: true,
            fullscreen: true,
            occluded: true,
            listed_app: true,
            other_sound: true,
        };
        let rules = Rules::default();
        assert_eq!(rules.reason(&all), Some(PauseReason::Suspended));
        let awake = Signals { suspended: false, display_off: false, ..all };
        assert_eq!(rules.reason(&awake), Some(PauseReason::Locked));
    }

    #[test]
    fn optional_rules_can_be_disabled_but_lock_and_display_off_cannot() {
        let rules = Rules {
            fullscreen: false,
            occluded: false,
            battery_saver: false,
            remote: false,
            ..Rules::default()
        };
        let optional = Signals {
            fullscreen: true,
            occluded: true,
            battery_saver: true,
            remote_session: true,
            ..CLEAR
        };
        assert_eq!(rules.reason(&optional), None);
        assert!(rules.reason(&Signals { session_locked: true, ..CLEAR }).is_some());
        assert!(rules.reason(&Signals { display_off: true, ..CLEAR }).is_some());
        assert!(rules.reason(&Signals { suspended: true, ..CLEAR }).is_some());
    }

    #[test]
    fn static_wallpapers_report_idle() {
        let mut m = StateMachine::new(Rules::default());
        m.set_animating(false);
        assert_eq!(m.update(&CLEAR, Instant::now()), PowerState::Idle);
        let paused = m.update(&Signals { occluded: true, ..CLEAR }, Instant::now());
        assert_eq!(paused.to_string(), "Paused-Occluded");
    }
}
