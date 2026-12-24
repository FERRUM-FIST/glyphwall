//! A short piece of a picture or video, decoded once and kept in memory, so an editor can redraw it
//! in another style without decoding again.

use crate::cells::{Layout, Picture, Quantizer};
use crate::{decode_any, timeline::Timeline, Decoder, Error, Fit, Options, Result};
use glyphwall_core::format::Header;
use glyphwall_core::glyphs;
use glyphwall_core::writer::Writer;
use std::path::Path;

/// Frames are kept this wide at most: about two pixels per cell at the smallest sizes on offer.
const MAX_WIDTH: usize = 800;

struct Frame {
    /// RGBA.
    data: Vec<u8>,
    end_us: u64,
}

pub struct Clip {
    width: usize,
    height: usize,
    frames: Vec<Frame>,
    /// Length of the whole source in seconds, if known.
    pub duration: Option<f64>,
    /// False if the source goes on after the last frame in here.
    pub complete: bool,
    /// The decoder already cropped the picture for `Options::fit`; another fit needs a new clip.
    pub fitted: bool,
}

impl Clip {
    /// The first picture, as width, height and RGBA.
    pub fn first_frame(&self) -> Option<(usize, usize, &[u8])> {
        self.frames.first().map(|f| (self.width, self.height, f.data.as_slice()))
    }

    /// Reads up to `max_frames` from `options.start_secs` on, at `options.fps` or less.
    /// `keep_going` is asked after every source frame.
    pub fn open(
        input: &Path,
        options: &Options,
        max_frames: usize,
        keep_going: &mut dyn FnMut() -> bool,
    ) -> Result<Self> {
        match Self::read(input, options, max_frames, keep_going) {
            // The decoders in Windows deliver whole pictures, which lets the editor try every fit.
            // FFmpeg knows more formats, so it gets a chance at whatever they refuse.
            Err(Error::Video(e)) if options.decoder == Decoder::MediaFoundation => {
                let other = Options { decoder: Decoder::Ffmpeg, ..options.clone() };
                Self::read(input, &other, max_frames, keep_going).map_err(|other| match other {
                    Error::Cancelled => other,
                    _ => Error::Video(e),
                })
            }
            result => result,
        }
    }

    fn read(
        input: &Path,
        options: &Options,
        max_frames: usize,
        keep_going: &mut dyn FnMut() -> bool,
    ) -> Result<Self> {
        let mut clip = Self {
            width: 0,
            height: 0,
            frames: Vec::new(),
            duration: None,
            complete: true,
            fitted: false,
        };
        let from = (options.start_secs * 1e6) as u64;
        let step = 1_000_000 / options.fps.max(1) as u64;
        let mut cancelled = false;
        let video = decode_any(input, options, &mut |picture, start, end| {
            if !keep_going() {
                cancelled = true;
                return Ok(false);
            }
            if end <= from {
                return Ok(true);
            }
            let (start, end) = (start.saturating_sub(from), end - from);
            // The next frame to keep is the first one that begins a full step after the last.
            let due = clip.frames.len() as u64 * step;
            if let Some(last) = clip.frames.last_mut() {
                if start + step / 4 < due {
                    last.end_us = last.end_us.max(end);
                    return Ok(true);
                }
            }
            if clip.frames.len() == max_frames {
                clip.complete = false;
                return Ok(false);
            }
            clip.push(picture, end);
            Ok(true)
        })?;
        if cancelled {
            return Err(Error::Cancelled);
        }
        if clip.frames.is_empty() {
            return Err(Error::Options("the selected section contains no frames".into()));
        }
        if video {
            clip.duration = crate::duration(input);
            clip.fitted = !matches!(options.decoder, Decoder::MediaFoundation | Decoder::Software);
        } else if clip.complete && clip.frames.len() > 1 {
            clip.duration = Some(options.start_secs + clip.length_us() as f64 / 1e6);
        }
        Ok(clip)
    }

    /// Frames of equal length that are computed rather than decoded.
    pub fn generate(
        (width, height): (usize, usize),
        count: usize,
        fps: u32,
        mut pixel: impl FnMut(usize, usize, usize) -> [u8; 3],
    ) -> Self {
        let frames = (0..count)
            .map(|i| Frame {
                data: (0..width * height)
                    .flat_map(|p| {
                        let [r, g, b] = pixel(i, p % width, p / width);
                        [r, g, b, 255]
                    })
                    .collect(),
                end_us: (i as u64 + 1) * 1_000_000 / fps as u64,
            })
            .collect();
        let duration = Some(count as f64 / fps as f64);
        Self { width, height, frames, duration, complete: true, fitted: false }
    }

    fn push(&mut self, p: &Picture, end_us: u64) {
        if self.frames.is_empty() {
            let shrink = (p.width as f64 / MAX_WIDTH as f64).max(1.0);
            self.width = ((p.width as f64 / shrink) as usize).max(1);
            self.height = ((p.height as f64 / shrink) as usize).max(1);
        }
        // A video that changes size midway is stretched into the size it started with.
        let (w, h) = (self.width, self.height);
        let span = |i: usize, n: usize, size: usize| {
            let first = (i * size / n).min(size - 1);
            (first, ((i + 1) * size / n).clamp(first + 1, size))
        };
        let (bpp, order) = match p.layout {
            Layout::Rgb => (3, [0, 1, 2]),
            Layout::Rgba => (4, [0, 1, 2]),
            Layout::Bgrx => (4, [2, 1, 0]),
        };
        let mut data = Vec::with_capacity(w * h * 4);
        for row in 0..h {
            let (y0, y1) = span(row, h, p.height);
            for col in 0..w {
                let (x0, x1) = span(col, w, p.width);
                let (mut sum, mut opacity) = ([0u32; 3], 0u32);
                for y in y0..y1 {
                    let y = if p.bottom_up { p.height - 1 - y } else { y };
                    for px in p.data[y * p.stride + x0 * bpp..y * p.stride + x1 * bpp].chunks_exact(bpp) {
                        let alpha = if p.layout == Layout::Rgba { px[3] as u32 } else { 255 };
                        (0..3).for_each(|c| sum[c] += px[order[c]] as u32 * alpha);
                        opacity += alpha;
                    }
                }
                let n = ((y1 - y0) * (x1 - x0)) as u32;
                data.extend(sum.map(|s| (s / opacity.max(1)) as u8));
                data.push((opacity / n) as u8);
            }
        }
        self.frames.push(Frame { data, end_us });
    }

    pub fn len(&self) -> usize {
        self.frames.len()
    }

    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    pub fn length_us(&self) -> u64 {
        self.frames.last().map_or(0, |f| f.end_us)
    }

    /// When a frame disappears again, counted from the start of the clip.
    pub fn end_us(&self, frame: usize) -> u64 {
        self.frames[frame].end_us
    }

    fn picture(&self, frame: usize) -> Picture<'_> {
        Picture {
            width: self.width,
            height: self.height,
            stride: self.width * 4,
            bottom_up: false,
            layout: Layout::Rgba,
            data: &self.frames[frame].data,
        }
    }

    /// Writes the clip itself, for pictures that exist only in memory.
    pub fn bake(&self, output: &Path, options: &Options) -> Result<Header> {
        let options = Options { start_secs: 0.0, max_secs: None, ..options.clone() };
        let writer = Writer::create(output, options.spec()?)?;
        let mut timeline = Timeline::new(writer, Quantizer::new(&options)?, &options);
        let mut start = 0;
        for (i, frame) in self.frames.iter().enumerate() {
            timeline.push(&self.picture(i), start, frame.end_us)?;
            start = frame.end_us;
        }
        timeline.finish()
    }
}

/// Turns frames of a clip into cells exactly as a conversion would, ready for the renderer.
pub struct Sketch {
    quantizer: Quantizer,
    slots: Vec<u32>,
    words: Vec<u32>,
}

impl Sketch {
    pub fn new(options: &Options) -> Result<Self> {
        let glyphs = options.charset.glyphs()?;
        let slots = glyphs
            .iter()
            .map(|c| glyphs::word(*c).map(u32::from))
            .collect::<Option<Vec<u32>>>()
            .ok_or_else(|| Error::Options("the wallpaper font lacks one of these characters".into()))?;
        // The frame may have been cropped already; cropping to the same shape again changes nothing.
        Ok(Self { quantizer: Quantizer::new(options)?, slots, words: Vec::new() })
    }

    pub fn draw(&mut self, clip: &Clip, frame: usize) -> &[u32] {
        self.quantizer.convert(&clip.picture(frame));
        let slots = &self.slots;
        self.words.clear();
        self.words.extend(
            self.quantizer.cells().iter().map(|c| slots[c.glyph as usize] | (c.value as u32) << 16),
        );
        &self.words
    }
}

/// What the editor offers as "whole picture", "fill" and "stretch".
pub const FITS: [(Fit, &str); 3] =
    [(Fit::Cover, "Fill"), (Fit::Contain, "Whole"), (Fit::Stretch, "Stretch")];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{bake, Charset};
    use glyphwall_core::format::ColorMode;
    use glyphwall_core::{Player, Reader};
    use std::time::Duration;

    fn options() -> Options {
        Options {
            canvas: (160, 96),
            color: ColorMode::Full,
            fps: 10,
            decoder: Decoder::MediaFoundation,
            ..Options::default()
        }
    }

    fn gif(path: &Path, frames: u8) {
        let mut encoder =
            image::codecs::gif::GifEncoder::new(std::fs::File::create(path).unwrap());
        for i in 0..frames {
            let image = image::RgbaImage::from_fn(160, 96, |x, _| {
                image::Rgba([if x < 80 { 250 } else { 20 }, i * 20, 40, 255])
            });
            let delay = image::Delay::from_numer_denom_ms(100, 1);
            encoder.encode_frame(image::Frame::from_parts(image, 0, 0, delay)).unwrap();
        }
    }

    /// The editor promises that what it shows is what the wallpaper will look like.
    #[test]
    fn a_sketch_equals_the_finished_wallpaper() {
        let dir = tempfile::tempdir().unwrap();
        let (input, output) = (dir.path().join("a.gif"), dir.path().join("a.gwall"));
        gif(&input, 5);
        for charset in [Charset::letters(), Charset::Ascii, Charset::Braille] {
            let options = Options { charset, ..options() };
            bake(&input, &output, &options, &mut |_| ()).unwrap();
            let mut player = Player::new(Reader::open(&output).unwrap());
            player.advance(Duration::ZERO).unwrap();
            let clip = Clip::open(&input, &options, 40, &mut || true).unwrap();
            assert_eq!((clip.len(), clip.length_us(), clip.complete), (5, 500_000, true));
            assert_eq!(clip.duration, Some(0.5));
            let mut sketch = Sketch::new(&options).unwrap();
            assert_eq!(sketch.draw(&clip, 0), player.words());

            let second = dir.path().join("b.gwall");
            clip.bake(&second, &options).unwrap();
            let mut again = Player::new(Reader::open(&second).unwrap());
            again.advance(Duration::ZERO).unwrap();
            assert_eq!(again.words(), player.words());
            assert_eq!(again.header().frame_count, player.header().frame_count);
        }
    }

    #[test]
    fn long_and_fast_sources_are_thinned_out_and_cut() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("a.gif");
        gif(&input, 12);
        let clip = Clip::open(&input, &options(), 4, &mut || true).unwrap();
        assert_eq!((clip.len(), clip.complete), (4, false));
        let slow = Options { fps: 5, ..options() };
        let clip = Clip::open(&input, &slow, 40, &mut || true).unwrap();
        assert_eq!((clip.len(), clip.end_us(0), clip.length_us()), (6, 200_000, 1_200_000));
        let late = Options { start_secs: 0.9, ..options() };
        assert_eq!(Clip::open(&input, &late, 40, &mut || true).unwrap().len(), 3);
        let stopped = Clip::open(&input, &options(), 4, &mut || false);
        assert!(matches!(stopped, Err(Error::Cancelled)));
    }

    #[test]
    fn big_transparent_pictures_shrink_without_dark_fringes() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("a.png");
        image::RgbaImage::from_fn(1600, 400, |x, _| {
            image::Rgba(if x % 2 == 0 { [200, 100, 50, 255] } else { [0, 0, 0, 0] })
        })
        .save(&input)
        .unwrap();
        let clip = Clip::open(&input, &options(), 4, &mut || true).unwrap();
        assert_eq!((clip.width, clip.height, clip.len()), (800, 200, 1));
        assert_eq!(clip.frames[0].data[..4], [200, 100, 50, 127]);
    }
}
