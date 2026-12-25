//! A still picture or an animated GIF, decoded to no more pixels than the screen has.

use crate::Span;
use image::codecs::gif::GifDecoder;
use image::imageops::FilterType;
use image::{AnimationDecoder, DynamicImage, Frames, ImageDecoder, Limits, RgbaImage};
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Pixels ready for the card: blue first, opaque.
pub struct Frame {
    pub size: (u32, u32),
    pub data: Vec<u8>,
}

pub struct Picture {
    path: PathBuf,
    room: (u32, u32),
    span: Span,
    /// The rest of an animation; `None` for a still picture.
    frames: Option<Frames<'static>>,
}

/// The visible part, no larger than the screen.
fn fit(image: RgbaImage, room: (u32, u32), span: Span) -> Frame {
    let (x, y, w, h) = span.part(image.dimensions(), room);
    let mut image = image::imageops::crop_imm(&image, x, y, w, h).to_image();
    if w > room.0 || h > room.1 {
        image = image::imageops::resize(&image, room.0, room.1, FilterType::CatmullRom);
    }
    let size = image.dimensions();
    let mut data = image.into_raw();
    for pixel in data.chunks_exact_mut(4) {
        // Transparent parts show black.
        let alpha = pixel[3] as u32;
        let [r, g, b] = [0, 1, 2].map(|i| (pixel[i] as u32 * alpha / 255) as u8);
        pixel.copy_from_slice(&[b, g, r, 255]);
    }
    Frame { size, data }
}

fn animation(path: &Path) -> Result<Frames<'static>, String> {
    let file = BufReader::new(File::open(path).map_err(|e| e.to_string())?);
    let mut decoder = GifDecoder::new(file).map_err(|e| e.to_string())?;
    // A tiny file may claim an enormous canvas; refuse it rather than run out of memory.
    decoder.set_limits(Limits::default()).map_err(|e| e.to_string())?;
    Ok(decoder.into_frames())
}

fn is_gif(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("gif"))
}

impl Picture {
    /// Opens the file and decodes its first frame for a screen of `room` pixels.
    pub fn open(path: &Path, room: (u32, u32), span: Span) -> Result<(Self, Frame), String> {
        let mut frames = is_gif(path).then(|| animation(path)).transpose()?;
        let first = match &mut frames {
            Some(frames) => frames.next().ok_or("an empty animation")?.map_err(|e| e.to_string())?.into_buffer(),
            None => image::ImageReader::open(path)
                .and_then(image::ImageReader::with_guessed_format)
                .map_err(|e| e.to_string())?
                .decode()
                .map(DynamicImage::into_rgba8)
                .map_err(|e| e.to_string())?,
        };
        Ok((Self { path: path.into(), room, span, frames }, fit(first, room, span)))
    }

    /// The next frame of an animation and how long it stays; `None` for a still.
    pub fn advance(&mut self) -> Result<Option<(Frame, Duration)>, String> {
        let Some(frames) = &mut self.frames else { return Ok(None) };
        let frame = match frames.next() {
            Some(frame) => frame,
            None => {
                *frames = animation(&self.path)?;
                frames.next().ok_or("an empty animation")?
            }
        }
        .map_err(|e| e.to_string())?;
        let (numerator, denominator) = frame.delay().numer_denom_ms();
        // Files that ask for no pause at all mean "as fast as usual".
        let millis = (numerator / denominator.max(1)) as u64;
        let stays = Duration::from_millis(if millis < 20 { 100 } else { millis });
        Ok(Some((fit(frame.into_buffer(), self.room, self.span), stays)))
    }

    pub fn is_animated(&self) -> bool {
        self.frames.is_some()
    }
}
