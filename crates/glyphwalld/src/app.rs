//! The daemon's single-threaded main loop: events in, at most one frame out, back to sleep.

use crate::add::STYLES;
use crate::log;
use crate::menu::{self, Choice, Menu};
use crate::plain;
use glyphwall_core::config::{
    color_text, parse_apps, parse_cell_px, parse_color, parse_effect_secs, parse_fps, parse_playlist,
    parse_playlist_minutes, Config, Paths, Wallpaper,
};
use glyphwall_core::effect::Bursts;
use glyphwall_core::interaction::IMPULSE_LIFE;
use glyphwall_core::mouse::Mouse;
use glyphwall_core::meter::FpsMeter;
use glyphwall_core::policy::{PauseReason, PowerState, Signals, StateMachine};
use glyphwall_core::{Effect, Interaction, Player, Reader};
use glyphwall_render::{FrameInput, Renderer, Scene};
use glyphwall_core::update::updatable;
use glyphwall_win::activity;
use glyphwall_win::autostart::Autostart;
use glyphwall_win::desktop::{self, Desktop};
use glyphwall_win::events::{self, Controller, Event};
use glyphwall_win::hotkeys::Hotkeys;
use glyphwall_win::monitors::{self, Monitor};
use glyphwall_win::probe::WindowProbe;
use glyphwall_win::process::{self, MemoryUsage};
use glyphwall_win::timer::Waiter;
use glyphwall_win::tray::{self, Tray};
use glyphwall_win::{font, ipc};
use std::num::NonZeroIsize;
use std::path::Path;
use std::time::{Duration, Instant};

/// How often window coverage is re-checked in addition to window events.
const PROBE_INTERVAL: Duration = Duration::from_millis(1000);
/// Further looks after a window event, while the maximise/minimise animation runs: the wallpaper
/// is back as soon as any of it shows.
const PROBE_STEP: Duration = Duration::from_millis(90);
const PROBE_SETTLE: Duration = Duration::from_millis(450);
/// Cursor sampling while a static wallpaper is on screen and nothing moves.
const CURSOR_POLL: Duration = Duration::from_millis(100);
const DISPLAY_SETTLE: Duration = Duration::from_millis(400);
/// After this long behind a game, a lock screen or a dark monitor, all GPU memory is given back.
const RELEASE_AFTER: Duration = Duration::from_secs(20);
const TOOLTIP_INTERVAL: Duration = Duration::from_secs(1);
/// Not at once after sign-in, when the network may not be there yet and much else is starting.
const UPDATE_FIRST: Duration = Duration::from_secs(120);
const UPDATE_EVERY: Duration = Duration::from_secs(24 * 60 * 60);
/// The shader clock wraps here, before `f32` seconds lose sub-frame precision.
const CLOCK_WRAP: f64 = 8192.0;
const MAX_RETRY: Duration = Duration::from_secs(30);
/// Shortcut ids: positions in the list given to `Hotkeys::set`.
const HOTKEY_PAUSE: usize = 0;
const HOTKEY_NEXT: usize = 1;
/// How long a wallpaper stays on approval.
const TRIAL: Duration = Duration::from_secs(60);
/// Silence has to last this long, or the gap between two songs would wake the wallpaper.
const SOUND_HOLD: Duration = Duration::from_secs(3);

/// What goes back onto the screens unless the wallpaper on approval is kept.
struct Trial {
    until: Instant,
    wallpaper: Wallpaper,
    screens: Vec<(String, Wallpaper)>,
}

/// A wallpaper that is on at least one screen. Screens with the same one share it.
struct Show {
    wallpaper: Wallpaper,
    scene: Scene,
    /// Only for files; gone while the converter replaces the file that is playing.
    player: Option<Player>,
    /// Has to be drawn in this tick.
    fresh: bool,
}

impl Show {
    fn open(wallpaper: &Wallpaper, config: &Config) -> Result<Self, String> {
        let (scene, player) = match wallpaper {
            Wallpaper::File(path) if wallpaper.plain().is_some() => {
                std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
                // Drawn by a player of its own; this one only holds its place and is never seen.
                let id = "starfield";
                (Scene::Builtin { id, cell_px: config.cell_px, tint: None, letters: true }, None)
            }
            Wallpaper::Builtin(id) => {
                let Config { cell_px, tint, letters, .. } = *config;
                (Scene::Builtin { id, cell_px, tint, letters }, None)
            }
            Wallpaper::File(path) => {
                let problem = |e| format!("{}: {e}", path.display());
                let mut player = Player::new(Reader::open(path).map_err(problem)?);
                player.advance(Duration::ZERO).map_err(problem)?;
                (Scene::from_header(player.header()), Some(player))
            }
        };
        Ok(Self { wallpaper: wallpaper.clone(), scene, player, fresh: true })
    }

    fn words(&self) -> &[u32] {
        self.player.as_ref().map_or(&[], Player::words)
    }

    fn is_builtin(&self) -> bool {
        matches!(self.scene, Scene::Builtin { .. }) && self.wallpaper.plain().is_none()
    }
}

pub struct App {
    // Declaration order is drop order: the renderer must go before the windows it draws into.
    renderer: Option<Renderer>,
    desktop: Option<Desktop>,
    /// For the screens that show a picture or video as it is.
    players: Vec<plain::Player>,
    /// The monitor behind each of the renderer's outputs.
    outputs: Vec<usize>,
    tray: Option<Tray>,
    hotkeys: Hotkeys,
    paths: Paths,
    config: Config,
    /// Never empty.
    shows: Vec<Show>,
    /// Which of them is on which monitor.
    on: Vec<usize>,
    monitors: Vec<Monitor>,
    covered: Vec<bool>,
    was_covered: Vec<bool>,
    probe: WindowProbe,
    machine: StateMachine,
    signals: Signals,
    interaction: Interaction,
    bursts: Bursts,
    waiter: Waiter,
    meter: FpsMeter,
    /// Wallpaper clock in seconds; stands still while paused.
    clock: f64,
    last_tick: Instant,
    /// When the next frame (or cursor sample) is due; `None` = nothing scheduled.
    next_tick: Option<Instant>,
    next_probe: Option<Instant>,
    settle_probe: Option<Instant>,
    settle_until: Instant,
    /// When to (re)build windows and swap chains.
    rebuild_at: Option<Instant>,
    retry_delay: Duration,
    release_at: Option<Instant>,
    tooltip_until: Option<Instant>,
    /// When to look for a newer release; `None` for a copy built from source.
    next_update: Option<Instant>,
    next_tooltip: Option<Instant>,
    /// When the playlist moves on.
    next_switch: Option<Instant>,
    trial: Option<Trial>,
    last_sound: Option<Instant>,
    /// When to look again whether the user is away.
    next_idle: Option<Instant>,
    icons_hidden: bool,
    /// Draw even if nothing changed: new scene, new windows or a dropped frame.
    redraw: bool,
    shown: bool,
    menu_at: Option<(i32, i32)>,
    menu_open: bool,
    quit: bool,
}

impl App {
    pub fn new(controller: &Controller, paths: Paths, config: Config, with_tray: bool) -> Self {
        let now = Instant::now();
        let session = events::session_state();
        let mut app = Self {
            renderer: None,
            desktop: None,
            players: Vec::new(),
            outputs: Vec::new(),
            tray: with_tray.then(|| Tray::new(controller.hwnd(), "GlyphWall")),
            hotkeys: Hotkeys::new(controller.hwnd()),
            machine: StateMachine::new(config.rules),
            paths,
            config,
            shows: Vec::new(),
            on: Vec::new(),
            monitors: monitors::all(),
            covered: Vec::new(),
            was_covered: Vec::new(),
            probe: WindowProbe::default(),
            signals: Signals {
                session_locked: session.locked,
                remote_session: session.remote,
                ..Default::default()
            },
            interaction: Interaction::default(),
            bursts: Bursts::default(),
            waiter: Waiter::default(),
            meter: FpsMeter::default(),
            clock: 0.0,
            last_tick: now,
            next_tick: None,
            next_probe: None,
            settle_probe: None,
            settle_until: now,
            rebuild_at: Some(now),
            retry_delay: Duration::from_secs(1),
            release_at: None,
            tooltip_until: None,
            next_update: install_folder().filter(|f| updatable(f)).map(|_| now + UPDATE_FIRST),
            next_tooltip: None,
            next_switch: None,
            trial: None,
            last_sound: None,
            next_idle: Some(now),
            icons_hidden: false,
            redraw: true,
            shown: false,
            menu_at: None,
            menu_open: false,
            quit: false,
        };
        // Cannot fail: nothing in particular is asked for.
        let _ = app.arrange(None);
        app.bursts.assemble(app.config.effect);
        app.bind_hotkeys();
        app.plan_switch();
        app
    }

    pub fn run(&mut self, controller: &Controller) {
        while !self.quit {
            let deadline = self.step();
            if let Some((x, y)) = self.menu_at.take() {
                self.show_menu(controller, x, y);
                continue;
            }
            if self.quit || !self.waiter.wait(deadline) {
                break;
            }
        }
        desktop::show_icons(true);
    }

    /// Handles everything that is due and returns when to wake up next.
    fn step(&mut self) -> Option<Instant> {
        while let Some(event) = events::next() {
            self.handle(event);
        }
        let now = Instant::now();
        if due(self.next_probe, now) || due(self.settle_probe, now) {
            self.probe_windows(now);
        }
        self.update_power(now);
        if due(self.rebuild_at, now) && self.may_present() {
            self.rebuild(now);
        }
        if due(self.release_at, now) {
            self.release_gpu();
        }
        if self.may_tick() && due(self.next_tick, now) {
            self.tick(now);
            self.check_health();
        }
        if due(self.next_tooltip, now) {
            self.refresh_tooltip();
            let more = self.tooltip_until.is_some_and(|t| t > now);
            self.next_tooltip = more.then(|| now + TOOLTIP_INTERVAL);
        }
        if due(self.next_update, now) {
            self.next_update = Some(now + UPDATE_EVERY);
            if self.config.auto_update {
                if let Err(e) = update(&[]) {
                    log::write(&e);
                }
            }
        }
        // A wallpaper nobody can see waits its turn until it can be.
        if due(self.next_idle, now) {
            self.watch_idle(now);
        }
        if due(self.trial.as_ref().map(|t| t.until), now) {
            self.end_trial(false);
        }
        if due(self.next_switch, now) && !self.machine.is_paused() && self.trial.is_none() {
            self.plan_switch();
            self.switch_by_itself();
        }
        self.feed_players();
        self.deadline()
    }

    /// The user's own pause and battery saver freeze a desktop that is still visible. A change made in
    /// that state (another wallpaper, a new resolution) is shown as a single still frame.
    fn may_present(&self) -> bool {
        !matches!(
            self.machine.state(),
            PowerState::Paused(r) if !matches!(
                r,
                PauseReason::User | PauseReason::BatterySaver | PauseReason::App | PauseReason::Sound
            )
        )
    }

    fn may_tick(&self) -> bool {
        self.renderer.is_some()
            && (!self.machine.is_paused() || (self.redraw && self.may_present()))
    }

    fn deadline(&self) -> Option<Instant> {
        [
            self.next_probe,
            self.settle_probe,
            self.machine.wake_at(),
            self.release_at,
            self.next_tooltip,
            self.next_update,
            self.next_idle,
            self.next_switch.filter(|_| !self.machine.is_paused() && self.trial.is_none()),
            self.trial.as_ref().map(|t| t.until),
            self.rebuild_at.filter(|_| self.may_present()),
            self.next_tick.filter(|_| self.may_tick()),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    fn handle(&mut self, event: Event) {
        let now = Instant::now();
        match event {
            Event::ShellRestarted => {
                if let Some(tray) = &mut self.tray {
                    tray.add();
                }
                self.detach();
                self.rebuild_at = Some(now + DISPLAY_SETTLE);
            }
            Event::WallpaperDestroyed => {
                self.detach();
                self.rebuild_at = Some(now + Duration::from_secs(1));
            }
            Event::DisplayChanged => self.rebuild_at = Some(now + DISPLAY_SETTLE),
            Event::SessionChanged => {
                let s = events::session_state();
                self.signals.session_locked = s.locked;
                self.signals.remote_session = s.remote;
            }
            Event::DisplayPower(on) => self.signals.display_off = !on,
            Event::BatterySaver(on) => self.signals.battery_saver = on,
            Event::Suspend(on) => self.signals.suspended = on,
            Event::WindowsChanged => {
                self.next_probe = Some(now);
                self.settle_probe = Some(now + PROBE_STEP);
                self.settle_until = now + PROBE_SETTLE;
            }
            Event::TrayMenu { x, y } => {
                if !self.menu_open {
                    self.menu_at = Some((x, y));
                }
            }
            Event::TrayOpen => {
                if let Err(e) = open_window() {
                    log::write(&e);
                }
            }
            Event::TrayHover => {
                self.tooltip_until = Some(now + Duration::from_secs(5));
                self.next_tooltip.get_or_insert(now);
            }
            Event::Hotkey(id) => match id as usize {
                HOTKEY_PAUSE => self.set_paused(!self.signals.user_paused),
                HOTKEY_NEXT => {
                    if let Err(e) = self.next_wallpaper() {
                        log::write(&e);
                    }
                }
                _ => {}
            },
            Event::Command { text, reply_to } => {
                let answer = self.command(&text);
                ipc::reply(reply_to, &answer);
            }
            Event::Quit => self.quit = true,
        }
    }

    // ---- power ----------------------------------------------------------------------------------

    /// Whether knowing about other windows could change anything right now.
    fn needs_probe(&self) -> bool {
        match self.machine.state() {
            PowerState::Active => true,
            // A video has to stop while it is covered.
            PowerState::Idle if !self.players.is_empty() => true,
            // A motionless picture costs nothing, covered or not; only cursor effects draw.
            PowerState::Idle => self.config.mouse != Mouse::Off,
            PowerState::Paused(r) => matches!(
                r,
                PauseReason::Fullscreen | PauseReason::Occluded | PauseReason::App | PauseReason::Sound
            ),
        }
    }

    fn probe_windows(&mut self, now: Instant) {
        if due(self.settle_probe, now) {
            self.settle_probe = (now < self.settle_until).then(|| now + PROBE_STEP);
        }
        std::mem::swap(&mut self.covered, &mut self.was_covered);
        self.signals.fullscreen = self.probe.sample(&self.monitors, &mut self.covered);
        self.probe_activity(now);
        // A monitor that comes back into view may have missed a wallpaper change.
        if self.was_covered.iter().zip(&self.covered).any(|(was, is)| *was && !is) {
            self.redraw = true;
            self.next_tick = Some(now);
        }
        // Before the first enumeration there is nothing to be hidden.
        self.signals.occluded = !self.covered.is_empty() && self.covered.iter().all(|c| *c);
        self.next_probe = None;
        // One that could not play its file has said so and is not tried again.
        self.players.retain_mut(|p| match p.ended() {
            Some(status) => {
                log::write(&format!("the player for screen {} ended: {status}", p.monitor + 1));
                false
            }
            None => true,
        });
        if self.desktop.as_ref().is_some_and(|d| !d.is_alive()) {
            self.detach();
            self.rebuild_at = Some(now + Duration::from_secs(1));
        }
    }

    fn probe_activity(&mut self, now: Instant) {
        let apps = &self.config.pause_apps;
        self.signals.listed_app = !apps.is_empty()
            && activity::foreground_program().is_some_and(|p| apps.iter().any(|a| a.eq_ignore_ascii_case(&p)));
        if !self.config.pause_sound {
            self.last_sound = None;
        } else {
            let mut own: Vec<u32> = self.players.iter().map(plain::Player::id).collect();
            own.push(std::process::id());
            if activity::others_playing(&own) {
                self.last_sound = Some(now);
            }
        }
        self.signals.other_sound = self.last_sound.is_some_and(|at| now.duration_since(at) < SOUND_HOLD);
    }

    fn update_power(&mut self, now: Instant) {
        let before = self.machine.state();
        let after = self.machine.update(&self.signals, now);
        if self.needs_probe() {
            self.next_probe.get_or_insert(now + PROBE_INTERVAL);
        } else {
            self.next_probe = None;
        }
        if before == after {
            return;
        }
        let was_paused = matches!(before, PowerState::Paused(_));
        match after {
            PowerState::Paused(reason) => {
                // The user's own pause and battery saver leave the last frame on a visible desktop.
                let hidden = !matches!(
                    reason,
                    PauseReason::User
                        | PauseReason::BatterySaver
                        | PauseReason::Occluded
                        | PauseReason::App
                        | PauseReason::Sound
                );
                self.release_at = hidden.then(|| now + RELEASE_AFTER);
                if !was_paused {
                    if let Some(r) = &mut self.renderer {
                        r.settle();
                    }
                    process::trim_working_set();
                }
            }
            _ if was_paused => {
                self.release_at = None;
                self.last_tick = now;
                self.next_tick = Some(now);
                self.redraw = true;
                if let Some(d) = &self.desktop {
                    d.fix_z_order();
                }
            }
            _ => {}
        }
        self.refresh_tooltip();
    }

    /// Frees every GPU resource and the wallpaper windows; resuming rebuilds them.
    fn release_gpu(&mut self) {
        self.release_at = None;
        self.detach();
        self.rebuild_at = Some(Instant::now());
        process::trim_working_set();
        self.refresh_tooltip();
    }

    // ---- windows and GPU ------------------------------------------------------------------------

    fn detach(&mut self) {
        self.renderer = None;
        self.desktop = None;
        self.players.clear();
        self.shown = false;
    }

    /// The picture or video each monitor shows as it is.
    fn plain_layout(&self) -> Vec<Option<std::path::PathBuf>> {
        let file = |s: &usize| self.shows.get(*s)?.wallpaper.plain().map(Path::to_path_buf);
        self.on.iter().map(file).collect()
    }

    fn feed_players(&mut self) {
        let resting = self.machine.is_paused();
        let mouse = (self.config.mouse, self.config.mouse_color);
        for player in &mut self.players {
            player.mouse(mouse);
            player.fps(self.config.fps);
            let covered = self.config.rules.occluded && self.covered.get(player.monitor) == Some(&true);
            player.play(!resting && !covered);
        }
    }

    fn rebuild(&mut self, now: Instant) {
        self.rebuild_at = None;
        let monitors = monitors::all();
        let drawing = self.desktop.as_ref().is_some_and(Desktop::is_alive) && self.renderer.is_some();
        let playing = !self.players.is_empty() && self.desktop.is_none();
        let intact = drawing || playing;
        if intact && monitors == self.monitors {
            if let Some(d) = &self.desktop {
                d.fix_z_order();
            }
            return;
        }
        self.detach();
        self.monitors = monitors;
        self.covered.clear();
        let _ = self.arrange(None);
        match self.build() {
            Ok(()) => {
                self.retry_delay = Duration::from_secs(1);
                self.next_probe = Some(now);
                self.schedule_redraw();
            }
            Err(e) => {
                log::write(&format!("{e}; retrying in {} s", self.retry_delay.as_secs()));
                self.detach();
                self.rebuild_at = Some(now + self.retry_delay);
                self.retry_delay = (self.retry_delay * 2).min(MAX_RETRY);
            }
        }
    }

    fn build(&mut self) -> Result<(), String> {
        if self.monitors.is_empty() {
            return Err("no monitor is connected".into());
        }
        let layout = self.plain_layout();
        for ((i, m), file) in self.monitors.iter().enumerate().zip(&layout) {
            if let Some(file) = file {
                let mut tune = self.config.tune(file);
                // The same video on two screens is heard once.
                if layout[..i].iter().any(|other| other.as_ref() == Some(file)) {
                    tune.volume = 0;
                }
                let mouse = (self.config.mouse, self.config.mouse_color);
                let spread = if self.config.stretch { spread(&self.monitors, i) } else { String::new() };
                let player = plain::Player::start(i, &m.id, file, mouse, self.config.fps, tune, &spread)
                    .map_err(|e| format!("could not start the player: {e}"))?;
                self.players.push(player);
            }
        }
        self.outputs = (0..self.monitors.len()).filter(|i| layout.get(*i).is_some_and(Option::is_none)).collect();
        if self.outputs.is_empty() {
            return Ok(());
        }
        let drawn: Vec<Monitor> = self.outputs.iter().map(|i| self.monitors[*i].clone()).collect();
        let desktop = Desktop::attach(&drawn).map_err(|e| e.to_string())?;
        let scenes: Vec<Scene> = self.shows.iter().map(|s| s.scene.clone()).collect();
        let first = scenes.first().cloned().ok_or("no wallpaper")?;
        let mut renderer =
            Renderer::new(first, Box::new(font::rasterizer())).map_err(|e| e.to_string())?;
        renderer.set_scenes(scenes, &[]).map_err(|e| e.to_string())?;
        for ((hwnd, m), i) in desktop.windows().iter().zip(&drawn).zip(&self.outputs) {
            let show = &self.on[*i];
            let hwnd = NonZeroIsize::new(*hwnd as isize).ok_or("invalid window")?;
            let (w, h) = (m.rect.width() as u32, m.rect.height() as u32);
            // SAFETY: `self.renderer` is always dropped before `self.desktop`, see `detach` and the
            // field order of `App`.
            unsafe { renderer.add_output(*show, hwnd, w, h, m.scale) }.map_err(|e| e.to_string())?;
        }
        for (i, show) in self.shows.iter().enumerate() {
            renderer.update_cells(i, 0..show.words().len());
        }
        self.renderer = Some(renderer);
        self.desktop = Some(desktop);
        Ok(())
    }

    fn check_health(&mut self) {
        if let Some(problem) = self.renderer.as_ref().and_then(Renderer::failure) {
            log::write(&problem);
            self.detach();
            self.rebuild_at = Some(Instant::now() + self.retry_delay);
            self.retry_delay = (self.retry_delay * 2).min(MAX_RETRY);
        }
    }

    // ---- frames ---------------------------------------------------------------------------------

    fn schedule_redraw(&mut self) {
        let now = Instant::now();
        self.redraw = true;
        self.last_tick = now;
        self.next_tick = Some(now);
    }

    fn tick(&mut self, now: Instant) {
        let scheduled = self.next_tick.take().unwrap_or(now);
        let elapsed = now.saturating_duration_since(self.last_tick);
        self.last_tick = now;
        self.clock = (self.clock + elapsed.as_secs_f64()) % CLOCK_WRAP;

        let was_lively = self.interaction.is_lively(self.clock as f32);
        if self.config.mouse != Mouse::Off {
            if let Some(pos) = monitors::cursor() {
                self.interaction.sample(pos, self.clock as f32, elapsed.as_secs_f32());
            }
        }
        let lively = self.interaction.is_lively(self.clock as f32);

        let was_playing = self.bursts.is_playing();
        if self.machine.is_paused() {
            // The still frame shown during a pause is the finished picture.
            self.bursts.cancel();
        } else {
            self.bursts.advance(elapsed, self.config.effect, self.config.effect_secs);
        }
        let playing = self.bursts.is_playing();

        let all = self.redraw || lively || was_lively || playing || was_playing;
        for (i, show) in self.shows.iter_mut().enumerate() {
            show.fresh = all || show.is_builtin();
            match show.player.as_mut().map(|p| p.advance(elapsed)) {
                Some(Ok(changed)) => {
                    show.fresh |= !changed.is_empty();
                    if let Some(r) = &mut self.renderer {
                        r.update_cells(i, changed);
                    }
                }
                Some(Err(e)) => log::write(&format!("{}: {e}", show.wallpaper)),
                None => {}
            }
        }
        if self.shows.iter().any(|s| s.fresh) {
            self.redraw = !self.render();
            self.meter.frame(now);
        }

        let interval = Duration::from_secs(1) / self.config.fps;
        let animating = self.shows.iter().any(Show::is_builtin)
            || lively
            || playing
            || self.redraw;
        let players = self.shows.iter().filter_map(|s| s.player.as_ref());
        let until_change = players.filter_map(Player::until_next).min();
        self.machine.set_animating(animating || until_change.is_some());
        let delay = if animating {
            Some(interval)
        } else {
            let poll = (self.config.mouse != Mouse::Off).then_some(CURSOR_POLL);
            let burst = self.bursts.until_next(self.config.effect, self.config.effect_secs);
            until_change.into_iter().chain(poll).chain(burst).min().map(|d| d.max(interval))
        };
        // Schedule from the planned time, not the actual one, so rounding does not lower the rate.
        self.next_tick = delay.map(|d| (scheduled + d).max(now));
    }

    /// Draws fresh wallpapers on every monitor that shows any desktop. False if some output needs another attempt.
    fn render(&mut self) -> bool {
        let Some(renderer) = &mut self.renderer else { return true };
        let (shows, on) = (&self.shows, &self.on);
        let (time, effect) = (self.clock as f32, self.bursts.uniform());
        let (monitors, covered, outputs) = (&self.monitors, &self.covered, &self.outputs);
        let (interaction, config) = (&self.interaction, &self.config);
        // Covered monitors are skipped, except for the very first frame that fills the swap chain.
        let skip = self.config.rules.occluded && self.shown;
        let mut wanted = 0;
        let presented = renderer.render(|show| shows[show].words(), |output| {
            let i = *outputs.get(output)?;
            if !shows[on[i]].fresh {
                return None;
            }
            if skip && covered.get(i).copied().unwrap_or(false) {
                return None;
            }
            wanted += 1;
            let mut frame = FrameInput {
                time,
                effect,
                effect_color: config.effect_color,
                hold: config.effect == Effect::Off || config.effect_secs == 0,
                mouse_color: config.mouse_color,
                ..Default::default()
            };
            add_interaction(&mut frame, interaction, &monitors[i], config.mouse);
            Some(frame)
        });
        if !self.shown {
            if let Some(d) = &self.desktop {
                d.show();
            }
            self.shown = true;
        }
        presented == wanted
    }

    // ---- settings -------------------------------------------------------------------------------

    /// Works out what every monitor shows now. A file that cannot be opened gives way to the
    /// starfield, unless it is the one `asked` for: that is an error and nothing changes.
    fn arrange(&mut self, asked: Option<&Wallpaper>) -> Result<(), String> {
        let on_monitors = self.monitors.iter().map(|m| self.config.wallpaper_on(&m.id));
        let mut wanted: Vec<Wallpaper> = on_monitors.cloned().collect();
        if wanted.is_empty() {
            wanted.push(self.config.wallpaper.clone());
        }
        let mut unique: Vec<&Wallpaper> = Vec::new();
        for w in &wanted {
            if !unique.contains(&w) {
                unique.push(w);
            }
        }
        // What plays already goes on undisturbed; whatever was asked for starts from the beginning.
        let plays = |s: &Show, w: &Wallpaper| s.wallpaper == *w && s.player.is_some() && asked != Some(w);
        let mut opened = Vec::new();
        for w in &unique {
            if self.shows.iter().any(|s| plays(s, w)) {
                opened.push(None);
                continue;
            }
            opened.push(match Show::open(w, &self.config) {
                Ok(show) => Some(show),
                Err(e) if asked == Some(*w) => return Err(e),
                // Its last frame may still be on the screen while the converter works on it.
                Err(_) if self.shows.iter().any(|s| s.wallpaper == **w) => None,
                Err(e) => {
                    log::write(&format!("{e}; showing the starfield instead"));
                    let show = Show::open(&Wallpaper::Builtin("starfield"), &self.config)?;
                    Some(Show { wallpaper: (*w).clone(), ..show })
                }
            });
        }
        let mut before = std::mem::take(&mut self.shows);
        for (w, show) in unique.iter().zip(opened) {
            let kept = before.iter().position(|s| s.wallpaper == **w);
            self.shows.extend(show.or_else(|| kept.map(|i| before.swap_remove(i))));
        }
        let number = |w: &Wallpaper| unique.iter().position(|u| *u == w).unwrap_or(0);
        self.on = self.monitors.iter().zip(&wanted).map(|(_, w)| number(w)).collect();
        Ok(())
    }

    /// Brings the screens in line with the settings.
    fn present(&mut self, asked: Option<&Wallpaper>) -> Result<(), String> {
        let before = self.plain_layout();
        self.arrange(asked)?;
        if before != self.plain_layout() {
            // Players and windows are set up afresh.
            self.detach();
            self.rebuild_at = Some(Instant::now());
        }
        if let Some(r) = &mut self.renderer {
            let scenes = self.shows.iter().map(|s| s.scene.clone()).collect();
            let shown: Vec<usize> = self.outputs.iter().filter_map(|i| self.on.get(*i).copied()).collect();
            match r.set_scenes(scenes, &shown) {
                Ok(()) => {
                    for (i, show) in self.shows.iter().enumerate() {
                        r.update_cells(i, 0..show.words().len());
                    }
                }
                Err(e) => {
                    // Start over with a fresh renderer rather than guessing what is still valid.
                    log::write(&e.to_string());
                    self.detach();
                    self.rebuild_at = Some(Instant::now());
                }
            }
        }
        self.schedule_redraw();
        Ok(())
    }

    /// Changes one monitor, or with `None` all of them; or nothing if the wallpaper is damaged.
    fn set_wallpaper(&mut self, wallpaper: &Wallpaper, monitor: Option<usize>) -> Result<(), String> {
        let before = (self.config.wallpaper.clone(), self.config.screens.clone());
        let screen = monitor.and_then(|i| self.monitors.get(i)).map(|m| m.id.clone());
        self.config.put(wallpaper.clone(), screen.as_deref());
        if let Err(e) = self.present(Some(wallpaper)) {
            (self.config.wallpaper, self.config.screens) = before;
            return Err(e);
        }
        if before != (self.config.wallpaper.clone(), self.config.screens.clone()) {
            self.bursts.assemble(self.config.effect);
            self.plan_switch();
        }
        // A wallpaper chosen outright ends a trial.
        self.trial = None;
        self.save();
        Ok(())
    }

    /// Shows a wallpaper without saving it; [`TRIAL`] later the old one is back, unless kept.
    fn try_wallpaper(&mut self, wallpaper: &Wallpaper, monitor: Option<usize>) -> Result<(), String> {
        let before = (self.config.wallpaper.clone(), self.config.screens.clone());
        let screen = monitor.and_then(|i| self.monitors.get(i)).map(|m| m.id.clone());
        self.config.put(wallpaper.clone(), screen.as_deref());
        if let Err(e) = self.present(Some(wallpaper)) {
            (self.config.wallpaper, self.config.screens) = before;
            return Err(e);
        }
        // Trying one after another still goes back to what was there first.
        let (old, screens) = self.trial.take().map_or(before, |t| (t.wallpaper, t.screens));
        self.trial = Some(Trial { until: Instant::now() + TRIAL, wallpaper: old, screens });
        self.bursts.assemble(self.config.effect);
        Ok(())
    }

    fn end_trial(&mut self, keep: bool) {
        let Some(trial) = self.trial.take() else { return };
        if !keep {
            (self.config.wallpaper, self.config.screens) = (trial.wallpaper, trial.screens);
            if let Err(e) = self.present(None) {
                log::write(&e);
            }
            self.bursts.assemble(self.config.effect);
        }
        self.plan_switch();
        self.save();
    }

    /// Moves on in menu order, skipping files that do not load. When the screens differ, only the
    /// one with the cursor moves on.
    fn next_wallpaper(&mut self) -> Result<(), String> {
        let differ = self.on.iter().any(|s| *s != 0);
        let under = |(x, y): (i32, i32)| {
            let inside = |m: &Monitor| {
                (m.rect.left..m.rect.right).contains(&x) && (m.rect.top..m.rect.bottom).contains(&y)
            };
            self.monitors.iter().position(inside)
        };
        let monitor = differ.then(|| monitors::cursor().and_then(under).unwrap_or(0));
        self.advance(monitor)
    }

    /// The playlist's turn: every screen moves on, each from what it shows.
    fn switch_by_itself(&mut self) {
        let differ = self.on.iter().any(|s| *s != 0);
        let screens: Vec<Option<usize>> =
            if differ { (0..self.monitors.len()).map(Some).collect() } else { vec![None] };
        for screen in screens {
            if let Err(e) = self.advance(screen) {
                log::write(&e);
            }
        }
    }

    /// Hides the icons once the user has been away long enough and brings them back on return.
    fn watch_idle(&mut self, now: Instant) {
        let wanted = Duration::from_secs(u64::from(self.config.hide_icons_minutes) * 60);
        let idle = desktop::idle_time();
        let away = !wanted.is_zero() && idle >= wanted;
        if away != self.icons_hidden {
            desktop::show_icons(!away);
            self.icons_hidden = away;
        }
        // While away, the return has to be noticed quickly; before that, nothing happens sooner than
        // the time still missing.
        let next = if away { Duration::from_millis(200) } else { wanted.saturating_sub(idle) };
        self.next_idle = (!wanted.is_zero()).then(|| now + next.max(Duration::from_millis(200)));
    }

    fn plan_switch(&mut self) {
        let minutes = u64::from(self.config.playlist_minutes);
        self.next_switch = (minutes > 0).then(|| Instant::now() + Duration::from_secs(minutes * 60));
    }

    fn advance(&mut self, monitor: Option<usize>) -> Result<(), String> {
        let current = self.wallpaper_on(monitor.unwrap_or(0)).clone();
        let mut result = Ok(());
        for wallpaper in menu::following(&current, &self.config, &self.paths) {
            result = self.set_wallpaper(&wallpaper, monitor);
            match &result {
                Ok(()) => break,
                Err(e) => log::write(e),
            }
        }
        result
    }

    fn wallpaper_on(&self, monitor: usize) -> &Wallpaper {
        self.monitors.get(monitor).map_or(&self.config.wallpaper, |m| self.config.wallpaper_on(&m.id))
    }

    /// Understands the number shown to the user, counted from one, and the id.
    fn monitor(&self, name: &str) -> Option<usize> {
        let number = name.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
        number.filter(|i| *i < self.monitors.len()).or_else(|| self.monitors.iter().position(|m| m.id == name))
    }

    fn bind_hotkeys(&mut self) {
        let c = &self.config;
        let wanted = if c.hotkeys { [c.hotkey_pause, c.hotkey_next] } else { [None, None] };
        for hotkey in self.hotkeys.set(&wanted) {
            log::write(&format!("shortcut {hotkey} is already used by another program"));
        }
    }

    fn save(&mut self) {
        // What is only on approval does not reach the file.
        let mut config = self.config.clone();
        if let Some(trial) = &self.trial {
            (config.wallpaper, config.screens) = (trial.wallpaper.clone(), trial.screens.clone());
        }
        if let Err(e) = config.save(&self.paths.config()) {
            log::write(&format!("could not save settings: {e}"));
        }
        self.refresh_tooltip();
    }

    fn set_paused(&mut self, paused: bool) {
        self.signals.user_paused = paused;
        self.update_power(Instant::now());
    }

    /// Takes over settings that changed outside `set_wallpaper`.
    fn apply_config(&mut self, config: Config) -> Result<(), String> {
        let before = (self.config.wallpaper.clone(), self.config.screens.clone());
        if config.effect != self.config.effect || config.effect_color != self.config.effect_color {
            // Shows at once what was chosen.
            self.bursts.play(config.effect);
        }
        // A player takes these when it starts.
        if config.tunes != self.config.tunes || config.stretch != self.config.stretch {
            self.detach();
            self.rebuild_at = Some(Instant::now());
        }
        if config.hide_icons_minutes != self.config.hide_icons_minutes {
            self.next_idle = Some(Instant::now());
        }
        let pace_changed = config.playlist_minutes != self.config.playlist_minutes;
        self.config = config;
        if pace_changed {
            self.plan_switch();
        }
        self.machine.rules = self.config.rules;
        if self.config.mouse == Mouse::Off {
            self.interaction.reset();
        }
        self.bind_hotkeys();
        let after = (self.config.wallpaper.clone(), self.config.screens.clone());
        // Another wallpaper has to be good, or the old one stays.
        let changed = before != after;
        let result = self.present(changed.then_some(&after.0));
        if result.is_err() {
            (self.config.wallpaper, self.config.screens) = before;
            self.present(None)?;
        } else if changed {
            self.bursts.assemble(self.config.effect);
        }
        self.save();
        result
    }

    fn command(&mut self, text: &str) -> String {
        let (verb, arg) = text.trim().split_once(' ').unwrap_or((text.trim(), ""));
        let arg = arg.trim();
        let done = |r: Result<(), String>| r.map_or_else(|e| format!("error: {e}"), |()| "ok".into());
        match verb {
            "status" => self.status().join("\n"),
            "set" if !arg.is_empty() => done(self.set_wallpaper(&Wallpaper::parse(arg), None)),
            // Only on one screen, given by number or id.
            "set_on" => match arg.split_once(' ').map(|(name, w)| (name, self.monitor(name), w.trim())) {
                Some((_, Some(i), w)) if !w.is_empty() => {
                    done(self.set_wallpaper(&Wallpaper::parse(w), Some(i)))
                }
                Some((name, None, _)) => format!("error: there is no screen {name}"),
                _ => "error: usage: set_on SCREEN WALLPAPER".into(),
            },
            "try" if !arg.is_empty() => done(self.try_wallpaper(&Wallpaper::parse(arg), None)),
            "try_on" => match arg.split_once(' ').map(|(name, w)| (name, self.monitor(name), w.trim())) {
                Some((_, Some(i), w)) if !w.is_empty() => {
                    done(self.try_wallpaper(&Wallpaper::parse(w), Some(i)))
                }
                Some((name, None, _)) => format!("error: there is no screen {name}"),
                _ => "error: usage: try_on SCREEN WALLPAPER".into(),
            },
            "keep" | "revert" if self.trial.is_some() => {
                self.end_trial(verb == "keep");
                "ok".into()
            }
            "keep" | "revert" => "error: no wallpaper is being tried".into(),
            "pause_sound" => {
                done(self.apply_config(Config { pause_sound: arg == "on", ..self.config.clone() }))
            }
            // `none`, or program names separated by |.
            "pause_apps" if !arg.is_empty() => {
                let pause_apps = if arg == "none" { Vec::new() } else { parse_apps(arg) };
                done(self.apply_config(Config { pause_apps, ..self.config.clone() }))
            }
            "fps" => match parse_fps(arg) {
                Some(fps) => done(self.apply_config(Config { fps, ..self.config.clone() })),
                None => format!("error: unsupported frame rate {arg:?}"),
            },
            "cell" => match parse_cell_px(arg) {
                Some(cell_px) => done(self.apply_config(Config { cell_px, ..self.config.clone() })),
                None => format!("error: unsupported cell size {arg:?}"),
            },
            "mouse" => match Mouse::parse(arg) {
                Some(mouse) => done(self.apply_config(Config { mouse, ..self.config.clone() })),
                None => format!("error: unknown mouse effect {arg:?}"),
            },
            "mouse_color" => match parse_color(arg) {
                Some(mouse_color) => done(self.apply_config(Config { mouse_color, ..self.config.clone() })),
                None => format!("error: {arg:?} is not auto or #rrggbb"),
            },
            "effect_color" => match parse_color(arg) {
                Some(effect_color) => done(self.apply_config(Config { effect_color, ..self.config.clone() })),
                None => format!("error: {arg:?} is not auto or #rrggbb"),
            },
            // Without a name: play it now.
            "effect" if arg.is_empty() => {
                self.bursts.play(match self.config.effect {
                    Effect::Off => Effect::Mixed,
                    chosen => chosen,
                });
                self.schedule_redraw();
                "ok".into()
            }
            "effect" => match Effect::parse(arg) {
                Some(effect) => done(self.apply_config(Config { effect, ..self.config.clone() })),
                None => format!("error: unknown effect {arg:?}"),
            },
            "effect_secs" => match parse_effect_secs(arg) {
                Some(effect_secs) => {
                    done(self.apply_config(Config { effect_secs, ..self.config.clone() }))
                }
                None => format!("error: unsupported pause {arg:?}"),
            },
            "next" => done(self.next_wallpaper()),
            "playlist_every" => match parse_playlist_minutes(arg) {
                Some(playlist_minutes) => {
                    done(self.apply_config(Config { playlist_minutes, ..self.config.clone() }))
                }
                None => format!("error: unsupported pause {arg:?}"),
            },
            "playlist_shuffle" => {
                done(self.apply_config(Config { playlist_shuffle: arg == "on", ..self.config.clone() }))
            }
            // `all`, or names and paths separated by |.
            "playlist" if !arg.is_empty() => {
                let playlist = if arg == "all" { Vec::new() } else { parse_playlist(arg) };
                done(self.apply_config(Config { playlist, ..self.config.clone() }))
            }
            "pause" => {
                self.set_paused(true);
                "ok".into()
            }
            "resume" => {
                self.set_paused(false);
                "ok".into()
            }
            "toggle" => {
                self.set_paused(!self.signals.user_paused);
                "ok".into()
            }
            "reload" => {
                let (mut config, problems) = Config::load(&self.paths.config());
                // Another setting changed during a trial: the trial goes on.
                match &self.trial {
                    Some(t) if (&t.wallpaper, &t.screens) == (&config.wallpaper, &config.screens) => {
                        config.wallpaper = self.config.wallpaper.clone();
                        config.screens = self.config.screens.clone();
                    }
                    _ => self.trial = None,
                }
                match problems.first() {
                    Some(p) => format!("error: config.ini {p}"),
                    None => done(self.apply_config(config)),
                }
            }
            // From the import process, which has no icon of its own.
            "notice" => {
                if let Some(tray) = &self.tray {
                    tray.notify(arg);
                }
                "ok".into()
            }
            // Lets the converter replace the file that is playing; the last frame stays visible.
            "unload" => {
                let file = Wallpaper::File(Path::new(arg).into());
                for show in self.shows.iter_mut().filter(|s| s.wallpaper == file) {
                    show.player = None;
                }
                "ok".into()
            }
            // The replacement is there: play it wherever the old one was.
            "reopen" => done(self.present(Some(&Wallpaper::File(Path::new(arg).into())))),
            "stop" => {
                self.quit = true;
                "ok".into()
            }
            _ => format!("error: unknown command {verb:?}"),
        }
    }

    // ---- tray -----------------------------------------------------------------------------------

    fn show_menu(&mut self, controller: &Controller, x: i32, y: i32) {
        let state = menu::State {
            user_paused: self.signals.user_paused,
            autostart: std::env::current_exe().is_ok_and(|exe| Autostart::default().is_enabled(&exe)),
            pause_key: self.hotkeys.is_active(HOTKEY_PAUSE),
            next_key: self.hotkeys.is_active(HOTKEY_NEXT),
            updatable: self.next_update.is_some(),
            trying: self.trial.is_some(),
        };
        let screens: Vec<_> = (0..self.monitors.len())
            .map(|i| (self.monitors[i].label(i), self.wallpaper_on(i).clone()))
            .collect();
        let menu = Menu::build(&self.config, &self.paths, state, &self.summary(), &screens);
        self.menu_open = true;
        let interval = 1000 / self.config.fps;
        let picked = controller.modal(
            interval,
            &mut || {
                self.step();
            },
            || tray::show_menu(controller.hwnd(), x, y, &menu.items),
        );
        self.menu_open = false;
        self.menu_at = None;
        if let Some(choice) = picked.and_then(|id| menu.resolve(id)) {
            self.choose(choice);
        }
    }

    fn choose(&mut self, choice: Choice) {
        let mut config = self.config.clone();
        let result = match choice {
            Choice::TogglePause => {
                self.set_paused(!self.signals.user_paused);
                Ok(())
            }
            Choice::Exit => {
                self.quit = true;
                Ok(())
            }
            Choice::OpenLibrary => {
                let dir = self.paths.library();
                let _ = std::fs::create_dir_all(&dir);
                tray::open_folder(&dir);
                Ok(())
            }
            Choice::OpenFile => helper(&["--pick"]),
            Choice::Add(style) => helper(&["--add", STYLES[style].0]),
            Choice::NextWallpaper => self.next_wallpaper(),
            Choice::EndTrial(keep) => {
                self.end_trial(keep);
                Ok(())
            }
            Choice::TogglePauseSound => {
                config.pause_sound = !config.pause_sound;
                self.apply_config(config)
            }
            Choice::PlaylistEvery(minutes) => {
                config.playlist_minutes = minutes;
                self.apply_config(config)
            }
            Choice::ToggleShuffle => {
                config.playlist_shuffle = !config.playlist_shuffle;
                self.apply_config(config)
            }
            Choice::ToggleAutostart => std::env::current_exe()
                .and_then(|exe| {
                    let auto = Autostart::default();
                    if auto.is_enabled(&exe) { auto.disable() } else { auto.enable(&exe, &[]) }
                })
                .map_err(|e| format!("could not change the startup entry: {e}")),
            Choice::ToggleHotkeys => {
                config.hotkeys = !config.hotkeys;
                self.apply_config(config)
            }
            Choice::ToggleAutoUpdate => {
                config.auto_update = !config.auto_update;
                self.apply_config(config)
            }
            Choice::CheckUpdate => update(&["--say"]),
            Choice::Effect(effect) => self.apply_config(Config { effect, ..config }),
            Choice::EffectPause(effect_secs) => {
                self.apply_config(Config { effect_secs, ..config })
            }
            Choice::OpenWindow => open_window(),
            Choice::CellSize(cell_px) => self.apply_config(Config { cell_px, ..config }),
            Choice::Mouse(mouse) => self.apply_config(Config { mouse, ..config }),
            Choice::MouseColor(mouse_color) => self.apply_config(Config { mouse_color, ..config }),
            Choice::EffectColor(effect_color) => self.apply_config(Config { effect_color, ..config }),
            Choice::ToggleRule(i) => {
                let r = &mut config.rules;
                let flags =
                    [&mut r.fullscreen, &mut r.occluded, &mut r.battery_saver, &mut r.remote];
                if let Some(flag) = flags.into_iter().nth(i) {
                    *flag = !*flag;
                }
                self.apply_config(config)
            }
            Choice::Fps(fps) => self.apply_config(Config { fps, ..config }),
            Choice::Set(wallpaper) => self.set_wallpaper(&wallpaper, None),
            Choice::SetOn(monitor, wallpaper) => self.set_wallpaper(&wallpaper, Some(monitor)),
        };
        if let Err(e) = result {
            log::write(&e);
        }
    }

    fn fps(&self) -> f32 {
        if self.machine.is_paused() { 0.0 } else { self.meter.read(Instant::now()) }
    }

    fn vram(&self) -> u64 {
        self.renderer.as_ref().map_or(0, Renderer::estimated_vram)
    }

    /// The lines shown in the tooltip and on top of the menu.
    fn summary(&self) -> Vec<String> {
        let MemoryUsage { working_set, private_bytes } = process::memory_usage();
        let fps = self.fps();
        // Tooltips hold 127 characters, so a long file name has to give way.
        let names: Vec<_> = self.shows.iter().map(|s| s.wallpaper.name()).collect();
        let mut name = names.join(", ");
        if name.chars().count() > 28 {
            name = name.chars().take(27).chain(['…']).collect();
        }
        vec![
            format!("GlyphWall: {name}"),
            format!("{} at {fps:.0} of {} FPS", self.machine.state(), self.config.fps),
            format!("RAM {:.0} MB, private {:.0} MB", mb(working_set), mb(private_bytes)),
            format!("VRAM about {:.0} MB", mb(self.vram())),
        ]
    }

    fn refresh_tooltip(&mut self) {
        if self.tray.is_none() {
            return;
        }
        let tip = self.summary().join("\n");
        let paused = self.machine.is_paused();
        if let Some(tray) = &mut self.tray {
            tray.update(&tip, paused);
        }
    }

    fn hotkey_status(&self) -> String {
        if !self.config.hotkeys {
            return "off".into();
        }
        let keys = [("pause", self.config.hotkey_pause), ("next", self.config.hotkey_next)];
        let describe = |(id, (name, key)): (usize, (&str, Option<_>))| match key {
            Some(key) if self.hotkeys.is_active(id) => format!("{name} {key}"),
            Some(key) => format!("{name} {key} (used by another program)"),
            None => format!("{name} none"),
        };
        keys.into_iter().enumerate().map(describe).collect::<Vec<_>>().join(", ")
    }

    /// Everything that is on a screen right now.
    fn shown(&self) -> String {
        let shown: Vec<_> = self.shows.iter().map(|s| s.wallpaper.to_string()).collect();
        shown.join(", ")
    }

    fn status(&self) -> Vec<String> {
        let memory = process::memory_usage();
        let mut lines = vec![
            format!("state: {}", self.machine.state()),
            format!("wallpaper: {}", self.shown()),
            format!("fps: {:.1}", self.fps()),
            format!("fps_cap: {}", self.config.fps),
            format!("cell_px: {}", self.config.cell_px),
            format!("effect: {}", self.config.effect.id()),
            format!("effect_secs: {}", self.config.effect_secs),
            format!("effect_color: {}", color_text(self.config.effect_color)),
            format!("mouse: {}", self.config.mouse.id()),
            format!("mouse_color: {}", color_text(self.config.mouse_color)),
            format!("hotkeys: {}", self.hotkey_status()),
            format!("working_set_mb: {:.1}", mb(memory.working_set)),
            format!("private_bytes_mb: {:.1}", mb(memory.private_bytes)),
            format!("estimated_vram_mb: {:.1}", mb(self.vram())),
            format!("gpu: {}", self.renderer.as_ref().map_or("released".into(), Renderer::adapter_name)),
            format!("pid: {}", std::process::id()),
            format!("tray: {}", if self.tray.is_some() { "on" } else { "off" }),
        ];
        if let Some(trial) = &self.trial {
            let left = trial.until.saturating_duration_since(Instant::now()).as_secs();
            lines.push(format!("trying: {left}"));
        }
        for (i, m) in self.monitors.iter().enumerate() {
            let covered = self.covered.get(i).copied().unwrap_or(false);
            lines.push(format!(
                "screen_{}: {}x{} at {},{} scale {:.2} {}, {}",
                i + 1,
                m.rect.width(),
                m.rect.height(),
                m.rect.left,
                m.rect.top,
                m.scale,
                if covered { "covered" } else { "visible" },
                self.wallpaper_on(i),
            ));
        }
        lines
    }
}

/// Starts another copy of this program for a dialog or an import.
fn helper(args: &[&str]) -> Result<(), String> {
    std::env::current_exe()
        .and_then(|exe| std::process::Command::new(exe).args(args).spawn())
        .map(drop)
        .map_err(|e| e.to_string())
}

fn install_folder() -> Option<std::path::PathBuf> {
    std::env::current_exe().ok()?.parent().map(Path::to_path_buf)
}

/// `glyphwall update` does the work in a process of its own, so none of it stays in the daemon.
fn update(args: &[&str]) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?.with_file_name("glyphwall.exe");
    std::process::Command::new(&exe)
        .arg("update")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(drop)
        .map_err(|e| format!("the updater could not be started: {e}"))
}

/// The settings window is a program of its own: closing it gives back everything it used.
fn open_window() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?.with_file_name("glyphwall-ui.exe");
    std::process::Command::new(&exe)
        .spawn()
        .map(drop)
        .map_err(|e| format!("{} could not be opened: {e}", exe.display()))
}

/// `X,Y,W,H`: where screen `i` lies within all screens together, and how large those are.
fn spread(monitors: &[Monitor], i: usize) -> String {
    let edge = |pick: fn(&Monitor) -> i32, best: fn(i32, i32) -> i32| {
        monitors.iter().map(pick).reduce(best).unwrap_or(0)
    };
    let (left, top) = (edge(|m| m.rect.left, i32::min), edge(|m| m.rect.top, i32::min));
    let (right, bottom) = (edge(|m| m.rect.right, i32::max), edge(|m| m.rect.bottom, i32::max));
    let own = &monitors[i].rect;
    format!("{},{},{},{}", own.left - left, own.top - top, right - left, bottom - top)
}

fn due(at: Option<Instant>, now: Instant) -> bool {
    at.is_some_and(|t| t <= now)
}

fn mb(bytes: u64) -> f64 {
    bytes as f64 / (1 << 20) as f64
}

/// Converts the shared cursor state into one monitor's pixel space, with only what the chosen
/// effect needs: the wallpapers react to whatever they are given.
fn add_interaction(frame: &mut FrameInput, interaction: &Interaction, monitor: &Monitor, mouse: Mouse) {
    if mouse == Mouse::Off {
        return;
    }
    let r = &monitor.rect;
    let (left, top) = (r.left as f32, r.top as f32);
    let (w, h) = (r.width() as f32, r.height() as f32);
    let (x, y) = interaction.smooth();
    frame.mouse = mouse as u32;
    frame.cursor = [x - left, y - top];
    if matches!(mouse, Mouse::All | Mouse::Depth) {
        let offset = |v: f32, size: f32| (2.0 * v / size - 1.0).clamp(-1.0, 1.0);
        frame.parallax = [offset(x - left, w), offset(y - top, h)];
    }
    if matches!(mouse, Mouse::All | Mouse::Spotlight) {
        frame.glow = interaction.glow();
    }
    // Ages turn negative when the clock wraps; such impulses are simply dropped.
    let time = frame.time;
    let alive = interaction.impulses().iter().filter_map(|i| {
        let age = time - i.born;
        let shows = i.strength > 0.0 && (0.0..IMPULSE_LIFE).contains(&age);
        shows.then_some([i.x - left, i.y - top, age, i.strength])
    });
    if matches!(mouse, Mouse::All | Mouse::Ripples) {
        for (dst, i) in frame.impulses.iter_mut().zip(alive) {
            *dst = i;
        }
    } else if matches!(mouse, Mouse::Trail | Mouse::Scatter) {
        let mut way: Vec<_> = alive.collect();
        way.sort_by(|a, b| a[2].total_cmp(&b[2]));
        way.insert(0, [x - left, y - top, 0.0, interaction.glow()]);
        for (dst, i) in frame.trail.iter_mut().zip(way) {
            *dst = i;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyphwall_core::occlusion::Rect;

    #[test]
    fn interaction_is_translated_per_monitor() {
        let mut i = Interaction::default();
        i.sample((2000, 540), 1.0, 0.0);
        i.sample((2100, 540), 1.2, 0.2);
        let right = Monitor { id: "right".into(), rect: Rect::new(1920, 0, 3840, 1080), scale: 1.0 };
        let left = Monitor { id: "left".into(), rect: Rect::new(0, 0, 1920, 1080), scale: 1.0 };

        let mut frame = FrameInput { time: 1.5, ..Default::default() };
        add_interaction(&mut frame, &i, &right, Mouse::All);
        assert_eq!(frame.impulses[0][0], 180.0);
        assert!((frame.impulses[0][2] - 0.3).abs() < 1e-4);
        assert!(frame.parallax[0] < -0.8 && frame.parallax[1] == 0.0);
        add_interaction(&mut frame, &i, &left, Mouse::All);
        assert_eq!(frame.parallax[0], 1.0, "clamped at the edge facing the cursor");

        let mut expired = FrameInput { time: 100.0, ..Default::default() };
        add_interaction(&mut expired, &i, &right, Mouse::All);
        assert_eq!(expired.impulses[0], [0.0; 4]);

        // Each effect gets only what it needs.
        let given = |mouse| {
            let mut frame = FrameInput { time: 1.5, ..Default::default() };
            add_interaction(&mut frame, &i, &right, mouse);
            let pulses = frame.impulses[0][3] > 0.0;
            (frame.mouse, pulses, frame.parallax[0] != 0.0, frame.trail[1][3] > 0.0)
        };
        assert_eq!(given(Mouse::Off), (0, false, false, false));
        assert_eq!(given(Mouse::Ripples), (3, true, false, false));
        assert_eq!(given(Mouse::Trail), (4, false, false, true));
        assert_eq!(given(Mouse::Depth), (6, false, true, false));
    }
}
