//! Draws previews on a thread of its own, with the same renderer the wallpaper uses, so what the
//! window shows is what the desktop will get.

use eframe::egui::{Color32, ColorImage};
use glyphwall_convert::{Clip, Options, Sketch};
use glyphwall_core::config::Wallpaper;
use glyphwall_core::{Bursts, Effect, Player, Reader};
use glyphwall_render::{FrameInput, Renderer, Scene};
use glyphwall_win::font;
use std::collections::VecDeque;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

/// Wider previews only cost time; the window is smaller than this anyway.
const MAX_WIDTH: u32 = 2560;
pub const LOOK_SIZE: (u32, u32) = (264, 148);
const CARD_SIZE: (u32, u32) = (640, 360);
/// A moment of the built-in wallpapers at which all of them look good.
const BUILTIN_TIME: f32 = 42.0;
/// This many built-in wallpapers are compiled at the same time.
const TOGETHER: usize = 4;

enum Ask {
    Clip(Arc<Clip>),
    Options(Options),
    Play(bool),
    Seek(usize),
    /// Break apart and rebuild once.
    Burst(Effect, Option<u32>),
    /// Upper limit in frames per second; zero while the window is not visible.
    Rate(f32),
    Looks(Arc<Clip>, Vec<Options>),
    Card(Wallpaper, bool, Option<u32>),
}

pub enum News {
    Look(usize, ColorImage),
    Card(Wallpaper, Result<ColorImage, String>),
    /// The preview cannot be drawn with the current settings.
    Failed(String),
}

/// The first picture of a picture or video that is shown as it is.
fn plain_card(path: &std::path::Path) -> Result<ColorImage, String> {
    use glyphwall_core::design::Design;
    let path = match glyphwall_core::config::Plain::of(path) {
        Some(glyphwall_core::config::Plain::Design) => Design::load(path).map_err(|e| e.to_string())?.image_path(path),
        _ => path.to_path_buf(),
    };
    let path = &path;
    let options = crate::looks::preview_options(&Options::default());
    let clip = Clip::open(path, &options, 1, &mut || true).map_err(|e| e.to_string())?;
    let (w, h, data) = clip.first_frame().ok_or("no picture")?;
    Ok(ColorImage::from_rgba_unmultiplied([w, h], data))
}

pub struct Frame {
    pub image: ColorImage,
    pub index: usize,
}

pub struct Engine {
    ask: Sender<Ask>,
    pub news: Receiver<News>,
    /// The latest frame only: a slow window skips frames instead of falling behind.
    latest: Arc<Mutex<Option<Frame>>>,
}

impl Engine {
    pub fn start(repaint: impl Fn() + Send + 'static) -> Self {
        let (ask, asked) = channel();
        let (tell, news) = channel();
        let latest = Arc::new(Mutex::new(None));
        let slot = latest.clone();
        thread::spawn(move || {
            let mut worker = Worker {
                tell,
                slot,
                repaint: Box::new(repaint),
                clip: None,
                options: None,
                sketch: None,
                renderer: None,
                small: None,
                jobs: VecDeque::new(),
                position_us: 0,
                last: Instant::now(),
                next: Instant::now(),
                playing: true,
                rate: 24.0,
                dirty: false,
                bursts: Bursts::default(),
                effect_color: None,
                clock: 0.0,
            };
            worker.run(&asked);
        });
        Self { ask, news, latest }
    }

    fn send(&self, ask: Ask) {
        // The worker only ends together with the program.
        let _ = self.ask.send(ask);
    }

    pub fn frame(&self) -> Option<Frame> {
        self.latest.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    pub fn show(&self, clip: Arc<Clip>) {
        self.send(Ask::Clip(clip));
    }

    pub fn style(&self, options: Options) {
        self.send(Ask::Options(options));
    }

    pub fn play(&self, on: bool) {
        self.send(Ask::Play(on));
    }

    pub fn seek(&self, frame: usize) {
        self.send(Ask::Seek(frame));
    }

    pub fn burst(&self, effect: Effect, color: Option<u32>) {
        self.send(Ask::Burst(effect, color));
    }

    pub fn rate(&self, fps: f32) {
        self.send(Ask::Rate(fps));
    }

    /// Asks for one small picture per look; replaces an earlier request.
    pub fn looks(&self, clip: Arc<Clip>, options: Vec<Options>) {
        self.send(Ask::Looks(clip, options));
    }

    pub fn card(&self, wallpaper: Wallpaper, letters: bool, tint: Option<u32>) {
        self.send(Ask::Card(wallpaper, letters, tint));
    }
}

enum Job {
    Look(usize, Arc<Clip>, Box<Options>),
    Card(Wallpaper, bool, Option<u32>),
}

struct Worker {
    tell: Sender<News>,
    slot: Arc<Mutex<Option<Frame>>>,
    repaint: Box<dyn Fn() + Send>,
    clip: Option<Arc<Clip>>,
    options: Option<Options>,
    sketch: Option<Sketch>,
    renderer: Option<Renderer>,
    /// Draws the small pictures; released when there are none left to draw.
    small: Option<Renderer>,
    jobs: VecDeque<Job>,
    position_us: u64,
    last: Instant,
    next: Instant,
    playing: bool,
    rate: f32,
    dirty: bool,
    bursts: Bursts,
    effect_color: Option<u32>,
    clock: f32,
}

impl Worker {
    fn run(&mut self, asked: &Receiver<Ask>) {
        loop {
            let visible = self.rate > 0.0;
            let moving = self.bursts.is_playing()
                || self.playing && self.clip.as_ref().is_some_and(|c| c.len() > 1);
            let wait = if visible && (self.dirty || !self.jobs.is_empty()) {
                Duration::ZERO
            } else if visible && moving {
                self.next.saturating_duration_since(Instant::now())
            } else {
                Duration::from_secs(3600)
            };
            match asked.recv_timeout(wait) {
                Ok(ask) => {
                    self.take(ask);
                    // Dragging a slider queues many requests; only the last state matters.
                    while let Ok(ask) = asked.try_recv() {
                        self.take(ask);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            if self.rate <= 0.0 {
                self.last = Instant::now();
                continue;
            }
            let now = Instant::now();
            if self.dirty || (moving && now >= self.next) {
                self.advance(now);
                if let Err(e) = self.draw() {
                    self.renderer = None;
                    self.report(News::Failed(e));
                }
                self.dirty = false;
            }
            // Even while the preview keeps a slow computer busy, the small pictures get their turn.
            if let Some(job) = self.jobs.pop_front() {
                self.work(job);
                if self.jobs.is_empty() {
                    self.small = None;
                }
            }
        }
    }

    fn report(&self, news: News) {
        let _ = self.tell.send(news);
        (self.repaint)();
    }

    fn take(&mut self, ask: Ask) {
        match ask {
            Ask::Clip(clip) => {
                self.clip = Some(clip);
                self.position_us = 0;
                self.last = Instant::now();
                self.dirty = true;
            }
            Ask::Options(options) => {
                self.options = Some(options);
                self.sketch = None;
                self.dirty = true;
            }
            Ask::Play(on) => {
                self.playing = on;
                self.last = Instant::now();
                self.next = self.last;
            }
            Ask::Seek(frame) => {
                let clip = self.clip.as_ref();
                self.position_us = clip.map_or(0, |c| start_us(c, frame.min(c.len() - 1)));
                self.last = Instant::now();
                self.dirty = true;
            }
            Ask::Burst(effect, color) => {
                self.effect_color = color;
                self.bursts.play(effect);
                self.dirty = true;
            }
            Ask::Rate(rate) => {
                self.dirty |= self.rate <= 0.0 && rate > 0.0;
                self.rate = rate;
            }
            Ask::Looks(clip, options) => {
                self.jobs.retain(|j| !matches!(j, Job::Look(..)));
                let looks = options.into_iter().enumerate();
                self.jobs.extend(looks.map(|(i, o)| Job::Look(i, clip.clone(), Box::new(o))));
            }
            Ask::Card(wallpaper, letters, tint) => {
                self.jobs.push_back(Job::Card(wallpaper, letters, tint));
            }
        }
    }

    /// Moves the playing position by the time that has passed and plans the next frame.
    fn advance(&mut self, now: Instant) {
        let elapsed = now.saturating_duration_since(self.last);
        // A preview that stood still does not jump to the end of the effect.
        let step = elapsed.min(Duration::from_millis(100));
        self.bursts.advance(step, Effect::Off, 0);
        self.clock = (self.clock + step.as_secs_f32()) % 4096.0;
        let elapsed = elapsed.as_micros() as u64;
        self.last = now;
        self.next = now + Duration::from_secs_f32(1.0 / self.rate.max(1.0));
        if let Some(clip) = self.clip.as_ref().filter(|_| self.playing) {
            self.position_us = (self.position_us + elapsed) % clip.length_us().max(1);
            let left = clip.end_us(frame_at(clip, self.position_us)) - self.position_us;
            if !self.bursts.is_playing() {
                self.next = self.next.max(now + Duration::from_micros(left));
            }
        }
    }

    fn draw(&mut self) -> Result<(), String> {
        let (Some(clip), Some(options)) = (&self.clip, &self.options) else { return Ok(()) };
        if self.sketch.is_none() {
            self.sketch = Some(Sketch::new(options).map_err(|e| e.to_string())?);
        }
        let Some(sketch) = &mut self.sketch else { return Ok(()) };
        let index = frame_at(clip, self.position_us);
        let words = sketch.draw(clip, index);
        let (w, h) = options.canvas;
        let shrink = (MAX_WIDTH as f32 / w as f32).min(1.0);
        let size = ((w as f32 * shrink) as u32, (h as f32 * shrink) as u32);
        let frame = FrameInput { time: self.clock, effect: self.bursts.uniform(), effect_color: self.effect_color, ..Default::default() };
        let image = picture(&mut self.renderer, scene(options)?, size, words, &frame)?;
        *self.slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(Frame { image, index });
        (self.repaint)();
        Ok(())
    }

    fn work(&mut self, job: Job) {
        match job {
            Job::Look(index, clip, options) => {
                let image = Sketch::new(&options).map_err(|e| e.to_string()).and_then(|mut sketch| {
                    let words = sketch.draw(&clip, clip.len() / 3);
                    picture(&mut self.small, scene(&options)?, LOOK_SIZE, words, &FrameInput::default())
                });
                // A look that cannot be drawn keeps its name and an empty picture.
                if let Ok(image) = image {
                    self.report(News::Look(index, image));
                }
            }
            Job::Card(Wallpaper::Builtin(id), letters, tint) => {
                // Together with the ones right behind it, since they can be compiled together.
                let mut ids = vec![id];
                while let Some(Job::Card(Wallpaper::Builtin(next), l, t)) = self.jobs.front() {
                    if ids.len() == TOGETHER || (*l, *t) != (letters, tint) {
                        break;
                    }
                    ids.push(next);
                    self.jobs.pop_front();
                }
                self.built_in_cards(&ids, letters, tint);
            }
            Job::Card(Wallpaper::File(path), ..) => {
                let image = match glyphwall_core::config::Plain::of(&path) {
                    Some(_) => plain_card(&path),
                    None => self.card(&path),
                };
                self.report(News::Card(Wallpaper::File(path), image));
            }
        }
    }

    fn built_in_cards(&mut self, ids: &[&'static str], letters: bool, tint: Option<u32>) {
        let scenes: Vec<_> =
            ids.iter().map(|id| Scene::Builtin { id, cell_px: 10, tint, letters }).collect();
        let frame = FrameInput { time: BUILTIN_TIME, ..Default::default() };
        for (i, id) in ids.iter().enumerate() {
            // The one to draw goes first, the ones still to come stay compiled.
            let image = pictures(&mut self.small, scenes[i..].to_vec(), CARD_SIZE, &[], &frame);
            self.report(News::Card(Wallpaper::Builtin(id), image));
        }
    }

    fn card(&mut self, path: &std::path::Path) -> Result<ColorImage, String> {
        let mut player = Player::new(Reader::open(path).map_err(|e| e.to_string())?);
        // Clips often fade in from black; a second later there is something to see.
        for step in [Duration::ZERO, Duration::from_secs(1)] {
            player.advance(step).map_err(|e| e.to_string())?;
        }
        let scene = Scene::from_header(player.header());
        let header = player.header();
        let (w, h) = (header.cols as u32 * header.cell_w as u32, header.rows as u32 * header.cell_h as u32);
        // At its own size, so every letter gets whole pixels, and only then made smaller.
        let size = (w.clamp(64, 4096), h.clamp(64, 4096));
        let full = picture(&mut self.small, scene, size, player.words(), &FrameInput::default())?;
        Ok(shrink(&full, size.0 as usize / CARD_SIZE.0 as usize))
    }
}

fn start_us(clip: &Clip, frame: usize) -> u64 {
    frame.checked_sub(1).map_or(0, |before| clip.end_us(before))
}

fn frame_at(clip: &Clip, position_us: u64) -> usize {
    (0..clip.len()).find(|i| clip.end_us(*i) > position_us).unwrap_or(clip.len() - 1)
}

fn scene(options: &Options) -> Result<Scene, String> {
    let (cols, rows) = options.grid().map_err(|e| e.to_string())?;
    Ok(Scene::Cells {
        cols,
        rows,
        cell_w: options.cell.0,
        cell_h: options.cell.1,
        color: options.color,
        tint: options.tint,
        background: options.background,
        glow: options.glow,
    })
}

/// Averages squares of `by` x `by` pixels.
fn shrink(image: &ColorImage, by: usize) -> ColorImage {
    if by < 2 {
        return image.clone();
    }
    let [width, height] = image.resolution();
    let (w, h) = (width / by, height / by);
    let mut pixels = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let mut sum = [0u32; 3];
            for row in y * by..(y + 1) * by {
                for c in &image.pixels()[row * width + x * by..row * width + (x + 1) * by] {
                    sum = [sum[0] + c.r() as u32, sum[1] + c.g() as u32, sum[2] + c.b() as u32];
                }
            }
            let [r, g, b] = sum.map(|s| (s / (by * by) as u32) as u8);
            pixels.push(Color32::from_rgb(r, g, b));
        }
    }
    ColorImage::new([w, h], pixels)
}

fn picture(
    slot: &mut Option<Renderer>,
    scene: Scene,
    size: (u32, u32),
    words: &[u32],
    frame: &FrameInput,
) -> Result<ColorImage, String> {
    pictures(slot, vec![scene], size, words, frame)
}

/// Draws the first scene and keeps the others ready.
fn pictures(
    slot: &mut Option<Renderer>,
    scenes: Vec<Scene>,
    (w, h): (u32, u32),
    words: &[u32],
    frame: &FrameInput,
) -> Result<ColorImage, String> {
    // A renderer that failed once is not trusted again.
    let mut renderer = match slot.take() {
        Some(mut renderer) => {
            renderer.set_scenes(scenes, &[]).map_err(|e| e.to_string())?;
            renderer
        }
        None => {
            let first = scenes[0].clone();
            let mut renderer = Renderer::new(first, Box::new(font::rasterizer())).map_err(|e| e.to_string())?;
            renderer.set_scenes(scenes, &[]).map_err(|e| e.to_string())?;
            renderer
        }
    };
    renderer.update_cells(0, 0..words.len());
    let rgba = renderer.capture((w, h), 1.0, words, frame).map_err(|e| e.to_string())?;
    *slot = Some(renderer);
    Ok(ColorImage::from_rgba_premultiplied([w as usize, h as usize], &rgba))
}
