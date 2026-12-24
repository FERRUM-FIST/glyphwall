//! Still images and animated GIF / WebP / APNG.

use crate::cells::{Layout, Picture};
use crate::{Result, Sink};
use image::codecs::{gif::GifDecoder, png::PngDecoder, webp::WebPDecoder};
use image::{AnimationDecoder, DynamicImage, Frames, ImageDecoder, ImageFormat, ImageReader, Limits, RgbaImage};
use std::fs::File;
use std::io::BufReader;
use std::path::Path;

/// Display time of a still. It never matters for playback because a one-frame file is static.
const STILL_US: u64 = 1_000_000;
/// Browsers show GIF frames with a delay below 20 ms for 100 ms; match them.
const MIN_DELAY_MS: u64 = 20;
const FALLBACK_DELAY_MS: u64 = 100;

/// Identifies supported pictures by content, not extension. `None` means "try it as a video".
pub fn detect(path: &Path) -> Result<Option<ImageFormat>> {
    let format = ImageReader::open(path)?.with_guessed_format()?.format();
    Ok(format.filter(|f| f.reading_enabled()))
}

pub fn decode(path: &Path, format: ImageFormat, sink: &mut Sink) -> Result<()> {
    let file = || Ok::<_, std::io::Error>(BufReader::new(File::open(path)?));
    match format {
        ImageFormat::Gif => {
            let mut decoder = GifDecoder::new(file()?)?;
            // A tiny file may claim an enormous canvas; refuse it rather than run out of memory.
            decoder.set_limits(Limits::default())?;
            return animate(decoder.into_frames(), sink);
        }
        ImageFormat::WebP => {
            let decoder = WebPDecoder::new(file()?)?;
            if decoder.has_animation() {
                return animate(decoder.into_frames(), sink);
            }
        }
        ImageFormat::Png => {
            let decoder = PngDecoder::new(file()?)?;
            if decoder.is_apng()? {
                return animate(decoder.apng()?.into_frames(), sink);
            }
        }
        _ => {}
    }
    let mut reader = ImageReader::open(path)?;
    reader.set_format(format);
    let mut decoder = reader.into_decoder()?;
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    sink(&picture(&image.into_rgba8()), 0, STILL_US).map(drop)
}

fn animate(frames: Frames, sink: &mut Sink) -> Result<()> {
    let mut start = 0;
    for frame in frames {
        let frame = frame?;
        let (num, den) = frame.delay().numer_denom_ms();
        let mut ms = num as u64 / den.max(1) as u64;
        if ms < MIN_DELAY_MS {
            ms = FALLBACK_DELAY_MS;
        }
        let end = start + ms * 1000;
        if !sink(&picture(frame.buffer()), start, end)? {
            break;
        }
        start = end;
    }
    Ok(())
}

fn picture(image: &RgbaImage) -> Picture<'_> {
    Picture {
        width: image.width() as usize,
        height: image.height() as usize,
        stride: image.width() as usize * 4,
        bottom_up: false,
        layout: Layout::Rgba,
        data: image.as_raw(),
    }
}
