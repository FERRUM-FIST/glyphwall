//! Offline baking of images, animations and video into `.gwall`.
//!
//! All decoding lives here, on the far side of the process boundary from the always-on daemon.

mod cells;
mod clip;
mod ffmpeg;
#[cfg(windows)]
mod media_foundation;
mod pictures;
mod timeline;

pub use cells::{Charset, Fit};
pub use clip::{Clip, Sketch, FITS};
use cells::{Picture, Quantizer};
use glyphwall_core::cache::{self, Cache};
use glyphwall_core::format::{ColorMode, Header};
use glyphwall_core::reader::Reader;
use glyphwall_core::writer::{Spec, Writer};
use std::path::{Path, PathBuf};
use std::{fmt, fs, io, time::UNIX_EPOCH};
use timeline::Timeline;

#[derive(Debug)]
pub enum Error {
    Format(glyphwall_core::Error),
    Image(image::ImageError),
    Video(String),
    Options(String),
    /// The caller asked to stop; nothing was written.
    Cancelled,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Format(e) => write!(f, "{e}"),
            Error::Image(e) => write!(f, "{e}"),
            Error::Video(e) | Error::Options(e) => f.write_str(e),
            Error::Cancelled => f.write_str("cancelled"),
        }
    }
}

impl std::error::Error for Error {}

impl From<glyphwall_core::Error> for Error {
    fn from(e: glyphwall_core::Error) -> Self {
        Error::Format(e)
    }
}

impl From<image::ImageError> for Error {
    fn from(e: image::ImageError) -> Self {
        Error::Image(e)
    }
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Format(e.into())
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Which program decodes video.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Decoder {
    /// FFmpeg when it is installed, otherwise the decoders built into Windows.
    #[default]
    Auto,
    /// Windows Media Foundation, in-process, on the graphics card if it can.
    MediaFoundation,
    /// The same without the graphics card.
    Software,
    /// An external `ffmpeg.exe`, as a child process.
    Ffmpeg,
}

#[derive(Clone, Debug)]
pub struct Options {
    /// Screen size the grid is laid out for, in pixels.
    pub canvas: (u32, u32),
    /// Cell size in canvas pixels.
    pub cell: (u16, u16),
    pub charset: Charset,
    pub color: ColorMode,
    pub tint: u32,
    pub background: u32,
    /// Light around the characters, 0-1.
    pub glow: f32,
    pub fit: Fit,
    pub gamma: f32,
    pub contrast: f32,
    pub invert: bool,
    /// 0 turns pictures grey, 1 keeps their colours, more makes them vivid.
    pub saturation: f32,
    /// How much `Charset::Match` prefers the right shape over the right brightness, 0-1.
    pub edges: f32,
    /// Frame rate cap for animations and video.
    pub fps: u32,
    pub start_secs: f64,
    pub max_secs: Option<f64>,
    /// Changes smaller than this (0-255) are treated as noise and dropped between frames.
    pub stability: u8,
    pub keyframe_interval: u16,
    pub looping: bool,
    pub decoder: Decoder,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            canvas: (1920, 1080),
            cell: (8, 16),
            charset: Charset::letters(),
            color: ColorMode::Mono,
            tint: 0xff_ffff,
            background: 0,
            glow: glyphwall_core::format::DEFAULT_GLOW,
            fit: Fit::Cover,
            gamma: 1.0,
            contrast: 1.0,
            invert: false,
            saturation: 1.0,
            edges: 0.6,
            fps: 15,
            start_secs: 0.0,
            max_secs: None,
            stability: 6,
            keyframe_interval: 120,
            looping: true,
            decoder: Decoder::Auto,
        }
    }
}

impl Options {
    /// Grid size: enough whole cells to cover the canvas.
    pub fn grid(&self) -> Result<(u16, u16)> {
        let bad = |why: &str| Err(Error::Options(why.into()));
        if self.cell.0 == 0 || self.cell.1 == 0 {
            return bad("cell size must not be zero");
        }
        if !self.gamma.is_finite() || self.gamma <= 0.0 || !self.contrast.is_finite() || self.contrast < 0.0 {
            return bad("gamma must be positive and contrast must not be negative");
        }
        if !self.saturation.is_finite() || self.saturation < 0.0 || !self.edges.is_finite() {
            return bad("saturation and edges must not be negative");
        }
        if !(0.0..=1.0).contains(&self.glow) {
            return bad("glow must be between 0 and 1");
        }
        if !(1..=120).contains(&self.fps) {
            return bad("fps must be between 1 and 120");
        }
        if !self.start_secs.is_finite() || self.start_secs < 0.0 {
            return bad("start must not be negative");
        }
        if self.max_secs.is_some_and(|s| !s.is_finite() || s <= 0.0) {
            return bad("duration must be positive");
        }
        let cols = self.canvas.0.div_ceil(self.cell.0 as u32);
        let rows = self.canvas.1.div_ceil(self.cell.1 as u32);
        match (u16::try_from(cols), u16::try_from(rows)) {
            (Ok(c), Ok(r)) if c > 0 && r > 0 => Ok((c, r)),
            _ => bad("canvas size is out of range"),
        }
    }

    /// How the finished file describes itself.
    fn spec(&self) -> Result<Spec> {
        let (cols, rows) = self.grid()?;
        Ok(Spec {
            cols,
            rows,
            cell_w: self.cell.0,
            cell_h: self.cell.1,
            color: self.color,
            tint: self.tint,
            background: self.background,
            glow: self.glow,
            looping: self.looping,
            keyframe_interval: self.keyframe_interval,
            glyphs: self.charset.glyphs()?,
        })
    }

    /// Pixel size of the whole grid; at least the canvas.
    fn grid_px(&self) -> Result<(u32, u32)> {
        let (cols, rows) = self.grid()?;
        Ok((cols as u32 * self.cell.0 as u32, rows as u32 * self.cell.1 as u32))
    }
}

/// How far a conversion has come.
#[derive(Clone, Copy, Debug)]
pub struct Progress {
    /// Source frames handled so far.
    pub frames: u64,
    /// Position in the source, in seconds.
    pub secs: f64,
}

/// Bakes `input` into `output`. `progress` receives the number of source frames handled so far.
pub fn bake(
    input: &Path,
    output: &Path,
    options: &Options,
    progress: &mut dyn FnMut(u64),
) -> Result<Header> {
    bake_while(input, output, options, &mut |p| {
        progress(p.frames);
        true
    })
}

/// Like [`bake`], but stops with [`Error::Cancelled`] once `keep_going` returns false. An existing
/// `output` is only replaced on success.
pub fn bake_while(
    input: &Path,
    output: &Path,
    options: &Options,
    keep_going: &mut dyn FnMut(Progress) -> bool,
) -> Result<Header> {
    let writer = Writer::create(output, options.spec()?)?;
    let mut timeline = Timeline::new(writer, Quantizer::new(options)?, options);
    let (mut frames, mut cancelled) = (0, false);
    // The sink returns false once the requested section is complete.
    decode_any(input, options, &mut |picture, start_us, end_us| {
        frames += 1;
        if !keep_going(Progress { frames, secs: start_us as f64 / 1e6 }) {
            cancelled = true;
            return Ok(false);
        }
        timeline.push(picture, start_us, end_us)
    })?;
    if cancelled {
        return Err(Error::Cancelled);
    }
    timeline.finish()
}

/// `(picture, start, end)` in microseconds; returns whether more frames are wanted.
type Sink<'a> = dyn FnMut(&Picture, u64, u64) -> Result<bool> + 'a;

/// Feeds every frame of a picture or video to `sink` and tells whether it was a video.
fn decode_any(input: &Path, options: &Options, sink: &mut Sink) -> Result<bool> {
    match pictures::detect(input)? {
        Some(format) => pictures::decode(input, format, sink).map(|()| false),
        None => decode_video(input, options, sink).map(|()| true),
    }
}

/// Length of a video in seconds, if Windows can tell.
pub fn duration(input: &Path) -> Option<f64> {
    #[cfg(windows)]
    return media_foundation::duration(input).ok();
    #[cfg(not(windows))]
    return input.metadata().ok().and(None);
}

fn decode_video(input: &Path, options: &Options, sink: &mut Sink) -> Result<()> {
    match options.decoder {
        Decoder::Ffmpeg => {
            let exe = ffmpeg::find().ok_or_else(|| {
                Error::Video("ffmpeg.exe was not found on PATH or in GLYPHWALL_FFMPEG".into())
            })?;
            ffmpeg::decode(&exe, input, options, sink)
        }
        Decoder::MediaFoundation | Decoder::Software => native_decode(input, options, sink),
        Decoder::Auto => match ffmpeg::find() {
            Some(exe) => ffmpeg::decode(&exe, input, options, sink),
            None => native_decode(input, options, sink),
        },
    }
}

#[cfg(windows)]
fn native_decode(input: &Path, options: &Options, sink: &mut Sink) -> Result<()> {
    media_foundation::decode(input, options, sink)
}

#[cfg(not(windows))]
fn native_decode(_: &Path, _: &Options, _: &mut Sink) -> Result<()> {
    Err(Error::Video("video needs ffmpeg on this platform".into()))
}

/// Cache key: source identity plus every option that influences the output.
pub fn cache_key(input: &Path, options: &Options) -> Result<String> {
    let path = fs::canonicalize(input)?;
    let meta = fs::metadata(&path)?;
    let modified = meta.modified()?.duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    Ok(cache::key(&[
        env!("CARGO_PKG_VERSION").as_bytes(),
        path.as_os_str().as_encoded_bytes(),
        &meta.len().to_le_bytes(),
        &modified.to_le_bytes(),
        format!("{options:?}").as_bytes(),
    ]))
}

pub struct Baked {
    pub path: PathBuf,
    pub hit: bool,
    pub evicted: cache::Evicted,
}

/// Returns the cached bake of `input`, creating it (and evicting old entries) if necessary.
pub fn bake_cached(
    input: &Path,
    options: &Options,
    cache: &Cache,
    progress: &mut dyn FnMut(u64),
) -> Result<Baked> {
    let key = cache_key(input, options)?;
    if let Some(path) = cache.get(&key) {
        // A damaged entry is simply baked again.
        if Reader::open(&path).is_ok() {
            return Ok(Baked { path, hit: true, evicted: Default::default() });
        }
    }
    let path = cache.path_for(&key);
    bake(input, &path, options, progress)?;
    let evicted = cache.evict(Some(&path))?;
    Ok(Baked { path, hit: false, evicted })
}
