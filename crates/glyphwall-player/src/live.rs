//! One wallpaper as it lives: the source, its effects, the pointer and the clock. The player runs it
//! on the desktop and the editor runs it in memory, so what is previewed is what is shown.

use crate::stage::Uniforms;
use crate::{face, Picture, Span, Stage, Video, VideoEvent};
use glyphwall_core::config::{Plain, Tune};
use glyphwall_core::design::{ClockStyle, Design, Spot};
use glyphwall_core::mouse::Mouse;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::Win32::System::SystemInformation::GetLocalTime;

const RIPPLE_LIFE: f32 = 1.8;

/// Where the pointer is, as a part of the screen from the top left, and whether its button is down.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pointer {
    pub x: f32,
    pub y: f32,
    pub down: bool,
}

enum Source {
    Still,
    Moving { picture: Picture, due: Option<Instant> },
    Video(Box<Video>),
}

pub struct Live {
    pub stage: Stage,
    file: PathBuf,
    /// Whether `design` speaks for itself, as in a scene.
    own: bool,
    /// The scene in the file, or the plain one that reacts as `mouse` says.
    design: Design,
    mouse: Mouse,
    tint: u32,
    source: Source,
    started: Instant,
    /// x, y, start.
    ripples: [(f32, f32, Option<Instant>); 4],
    next_ripple: usize,
    was_down: bool,
    /// Where the effects are, following the pointer smoothly: x, y and how strong.
    eased: (f32, f32, f32),
    stepped: Option<Instant>,
    /// The time between frames.
    interval: Duration,
    face: String,
    words: String,
    drawn: Option<Uniforms>,
    changed: bool,
    playing: bool,
    tune: Tune,
}

fn rgb(color: u32) -> [f32; 4] {
    [(color >> 16 & 255) as f32 / 255.0, (color >> 8 & 255) as f32 / 255.0, (color & 255) as f32 / 255.0, 1.0]
}

impl Live {
    /// Opens a picture, video or `.gscene`. `tell` hears from a video, on a thread of Windows'.
    pub fn open(
        stage: Stage,
        file: &Path,
        mouse: Mouse,
        tint: Option<u32>,
        tune: Tune,
        span: Span,
        tell: impl Fn(VideoEvent) + Send + Sync + 'static,
    ) -> Result<Self, String> {
        if Plain::of(file) != Some(Plain::Design) {
            return Self::start(stage, file, file, None, mouse, tint, tune, span, tell);
        }
        let design = Design::load(file).map_err(|e| format!("{}: {e}", file.display()))?;
        let picture = design.image_path(file);
        Self::start(stage, file, &picture, Some(design), mouse, tint, tune, span, tell)
    }

    /// The editor's view of a picture or video with effects that are not saved yet.
    pub fn edit(
        stage: Stage,
        picture: &Path,
        design: Design,
        tell: impl Fn(VideoEvent) + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let span = Span::alone(stage.size());
        Self::start(stage, picture, picture, Some(design), Mouse::All, None, Tune::default(), span, tell)
    }

    fn start(
        mut stage: Stage,
        file: &Path,
        picture: &Path,
        design: Option<Design>,
        mouse: Mouse,
        tint: Option<u32>,
        tune: Tune,
        span: Span,
        tell: impl Fn(VideoEvent) + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let source = match Plain::of(picture) {
            Some(Plain::Picture) => {
                let (picture, first) = Picture::open(picture, stage.size(), span)?;
                stage.set_photo(first.size, &first.data).map_err(|e| e.to_string())?;
                match picture.is_animated() {
                    true => Source::Moving { picture, due: Some(Instant::now()) },
                    false => Source::Still,
                }
            }
            Some(Plain::Video) => {
                Source::Video(Box::new(Video::new(&stage, picture, tune, span, tell).map_err(|e| e.to_string())?))
            }
            _ => return Err(format!("{} is not a picture or video", picture.display())),
        };
        Ok(Self {
            stage,
            file: file.to_path_buf(),
            own: design.is_some(),
            design: design.unwrap_or_default(),
            mouse,
            tint: tint.unwrap_or(0xff_ff_ff),
            source,
            started: Instant::now(),
            ripples: Default::default(),
            next_ripple: 0,
            was_down: false,
            eased: (0.5, 0.5, 0.0),
            stepped: None,
            interval: Duration::from_secs(1) / 60,
            face: String::new(),
            words: String::new(),
            drawn: None,
            changed: true,
            playing: true,
            tune,
        })
    }

    /// Uses other effects for the same picture, as the editor does while sliders move.
    pub fn set_design(&mut self, design: Design) {
        if self.design != design {
            self.design = design;
            self.face.clear();
            self.words.clear();
            self.changed = true;
        }
    }

    pub fn set_mouse(&mut self, mouse: Mouse, tint: Option<u32>) {
        self.mouse = mouse;
        self.tint = tint.unwrap_or(0xff_ff_ff);
        self.changed = true;
    }

    /// The most frames drawn in a second.
    pub fn set_fps(&mut self, fps: u32) {
        self.interval = Duration::from_secs(1) / fps.clamp(10, 60);
    }

    /// Reads the scene file again, after it was saved anew.
    pub fn reload(&mut self) {
        if Plain::of(&self.file) == Some(Plain::Design) {
            if let Ok(design) = Design::load(&self.file) {
                self.set_design(design);
            }
        }
    }

    fn effects(&self) -> Design {
        let mut d = if self.own { self.design.clone() } else { Design::for_mouse(self.mouse) };
        if self.mouse == Mouse::Off {
            (d.parallax, d.spotlight, d.ripples) = (0.0, 0.0, 0.0);
        }
        d
    }

    pub fn play(&mut self, on: bool) {
        self.playing = on;
        if let Source::Video(v) = &self.source {
            v.play(on);
        }
    }

    pub fn is_video(&self) -> bool {
        matches!(self.source, Source::Video(_))
    }

    /// True when the pointer matters, so it is worth watching.
    pub fn reacts(&self) -> bool {
        let d = self.effects();
        d.parallax > 0.0 || d.spotlight > 0.0 || d.ripples > 0.0
    }

    /// How long until [`Live::step`] may have something new to show; `None` while nothing can change.
    pub fn pause_for(&self) -> Option<Duration> {
        if !self.playing {
            return None;
        }
        let frame = self.interval;
        match &self.source {
            Source::Video(_) => Some(frame),
            Source::Moving { due, .. } => {
                Some(due.map_or(frame, |d| d.saturating_duration_since(Instant::now())).min(frame))
            }
            Source::Still => {
                let d = self.effects();
                if d.moves() || self.reacts() {
                    Some(frame)
                } else {
                    (d.clock != Spot::Off).then_some(Duration::from_millis(if d.seconds { 200 } else { 1000 }))
                }
            }
        }
    }

    /// Moves the eased pointer towards the real one; the same speed at any frame rate.
    fn follow(&mut self, pointer: Option<Pointer>, smoothing: f32, now: Instant) {
        let passed = self.stepped.map_or(1.0, |s| (now - s).as_secs_f32());
        self.stepped = Some(now);
        let share = 1.0 - (-passed / (0.015 + smoothing * 0.3)).exp();
        let toward = |from: &mut f32, to: f32| {
            *from += (to - *from) * share;
            if (to - *from).abs() < 0.001 {
                *from = to;
            }
        };
        if let Some(p) = pointer {
            // Coming in from outside, the light starts where the pointer is.
            if self.eased.2 == 0.0 {
                (self.eased.0, self.eased.1) = (p.x, p.y);
            }
            toward(&mut self.eased.0, p.x);
            toward(&mut self.eased.1, p.y);
        }
        toward(&mut self.eased.2, if pointer.is_some() { 1.0 } else { 0.0 });
    }

    /// Draws the lettering of a box if its words changed, and returns where the box stands.
    fn letters(&mut self, spot: Spot, size: f32, wide: f32, lines: &[face::Line], clock: bool) -> Result<([f32; 4], bool), String> {
        let (w, h) = self.stage.size();
        let tall = (h as f32 * size).round().max(16.0);
        let size = ((tall * wide).min(w as f32 * 0.96) as u32, tall as u32);
        let (fw, fh) = (size.0 as f32 / w as f32, size.1 as f32 / h as f32);
        let (x, y, align) = match spot {
            Spot::TopLeft => (0.05, 0.08, -1),
            Spot::Top => (0.5 - fw / 2.0, 0.07, 0),
            Spot::Center => (0.5 - fw / 2.0, 0.5 - fh / 2.0, 0),
            Spot::TopRight => (0.95 - fw, 0.08, 1),
            Spot::BottomLeft => (0.05, 0.9 - fh, -1),
            Spot::Bottom => (0.5 - fw / 2.0, 0.9 - fh, 0),
            _ => (0.95 - fw, 0.9 - fh, 1),
        };
        let font = self.design.font;
        let thick = clock && self.design.clock_style == ClockStyle::Glass;
        let key = format!("{lines:?}|{font:?}|{align}|{size:?}|{thick}");
        let drawn = if clock { &mut self.face } else { &mut self.words };
        let changed = *drawn != key;
        if changed {
            *drawn = key;
            let pixels = face::draw(size, lines, font, align, thick).map_err(|e| e.to_string())?;
            match clock {
                true => self.stage.set_face(size, &pixels),
                false => self.stage.set_words(size, &pixels),
            }
            .map_err(|e| e.to_string())?;
        }
        Ok(([x, y, fw, fh], changed))
    }

    /// Draws if anything changed. Returns whether it did.
    pub fn step(&mut self, pointer: Option<Pointer>) -> Result<bool, String> {
        let now = Instant::now();
        let mut fresh = std::mem::take(&mut self.changed);
        match &mut self.source {
            Source::Video(video) => fresh |= video.frame(&mut self.stage).map_err(|e| e.to_string())?,
            Source::Moving { picture, due } => {
                if due.is_some_and(|d| d <= now) {
                    if let Some((frame, stays)) = picture.advance()? {
                        self.stage.set_photo(frame.size, &frame.data).map_err(|e| e.to_string())?;
                        *due = Some(now + stays * 100 / u32::from(self.tune.speed));
                        fresh = true;
                    }
                }
            }
            Source::Still => {}
        }
        // Nothing to show before a video's first frame.
        if matches!(&self.source, Source::Video(v) if v.position() == 0.0) && self.drawn.is_none() && !fresh {
            return Ok(false);
        }
        let d = self.effects();
        if let Some(p) = pointer {
            if p.down && !self.was_down && d.ripples > 0.0 {
                self.ripples[self.next_ripple] = (p.x, p.y, Some(now));
                self.next_ripple = (self.next_ripple + 1) % self.ripples.len();
            }
            self.was_down = p.down;
        }
        self.follow(pointer, d.smoothing, now);
        let (x, y, here) = self.eased;
        let (w, h) = self.stage.size();
        let time = if d.moves() { self.started.elapsed().as_secs_f32() } else { 0.0 };
        let mut u = Uniforms {
            view: [w as f32, h as f32, time, 0.0],
            // The lean settles back to the middle once the pointer has left.
            mouse: [0.5 + (x - 0.5) * here, 0.5 + (y - 0.5) * here, d.spotlight * here, d.parallax],
            color: [d.brightness, d.saturation, d.hue.to_radians(), d.vignette],
            grade: [d.contrast, d.warmth, d.grain, d.aberration],
            fx: [d.flow, d.dust, d.glow, d.ripples],
            sky: [d.rain, d.snow, d.fireflies, d.rays],
            cam: [d.zoom, d.pan_x, d.pan_y, d.drift],
            extra: [d.sweep, d.clock_style as u8 as f32, f32::from(u8::from(self.tune.flip)), 0.0],
            tint: rgb(self.tint),
            air: rgb(d.particle_color),
            rect: [0.0; 4],
            ink: rgb(d.clock_color),
            trect: [0.0; 4],
            tink: rgb(d.text_color),
            ripple: Default::default(),
        };
        for (to, (x, y, start)) in u.ripple.iter_mut().zip(self.ripples) {
            let age = start.map(|s| (now - s).as_secs_f32()).filter(|a| *a < RIPPLE_LIFE);
            if let Some(age) = age {
                *to = [x, y, age, 1.0];
            }
        }
        if d.clock != Spot::Off {
            // SAFETY: fills a structure and returns it.
            let (time, day) = face::lines(&unsafe { GetLocalTime() }, &d);
            let lines = [(day.as_str(), 0, 15), (time.as_str(), 17, 62)];
            let wide = if d.seconds || d.half_day { 3.6 } else { 2.7 };
            let (rect, changed) = self.letters(d.clock, 0.22 * d.clock_size, wide, &lines, true)?;
            u.rect = rect;
            fresh |= changed;
        }
        if d.text_at != Spot::Off && !d.text.trim().is_empty() {
            let wide = d.text.chars().count() as f32 * 0.55 + 1.0;
            let lines = [(d.text.trim(), 12, 64)];
            let (rect, changed) = self.letters(d.text_at, 0.07 * d.text_size, wide, &lines, false)?;
            u.trect = rect;
            fresh |= changed;
        }
        if !fresh && self.drawn == Some(u) {
            return Ok(false);
        }
        self.stage.draw(&u).map_err(|e| e.to_string())?;
        self.drawn = Some(u);
        Ok(true)
    }
}
