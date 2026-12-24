//! Encodes a real H.264 clip with Windows' own encoder, then bakes it with the native decoder.
#![cfg(windows)]

use glyphwall_convert::{bake, Charset, Decoder, Options};
use glyphwall_core::{Player, Reader};
use std::path::Path;
use std::time::Duration;
use windows::core::{Result, HSTRING};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

/// Not multiples of 16 on purpose: the decoder pads such frames and the padding must not show.
const W: u32 = 312;
const H: u32 = 232;
const FPS: u32 = 10;

fn pair(a: u32, b: u32) -> u64 {
    (a as u64) << 32 | b as u64
}

/// Two seconds: top-left quadrant white, then bottom-right quadrant white. `rotation` is the note
/// that phones add to a video filmed sideways.
fn encode(path: &Path, rotation: u32) -> Result<()> {
    // SAFETY: straightforward Media Foundation calls on locally owned objects.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
        let writer = MFCreateSinkWriterFromURL(&HSTRING::from(path), None, None)?;
        let ty = |subtype| -> Result<IMFMediaType> {
            let t = MFCreateMediaType()?;
            t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            t.SetGUID(&MF_MT_SUBTYPE, subtype)?;
            t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            t.SetUINT64(&MF_MT_FRAME_SIZE, pair(W, H))?;
            t.SetUINT64(&MF_MT_FRAME_RATE, pair(FPS, 1))?;
            t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
            Ok(t)
        };
        let output = ty(&MFVideoFormat_H264)?;
        output.SetUINT32(&MF_MT_AVG_BITRATE, 2_000_000)?;
        output.SetUINT32(&MF_MT_VIDEO_ROTATION, rotation)?;
        let stream = writer.AddStream(&output)?;
        let input = ty(&MFVideoFormat_RGB32)?;
        input.SetUINT32(&MF_MT_DEFAULT_STRIDE, W * 4)?;
        writer.SetInputMediaType(stream, &input, None)?;
        writer.BeginWriting()?;
        for i in 0..2 * FPS {
            let buffer = MFCreateMemoryBuffer(W * H * 4)?;
            let mut data = std::ptr::null_mut();
            buffer.Lock(&mut data, None, None)?;
            let pixels = std::slice::from_raw_parts_mut(data.cast::<u32>(), (W * H) as usize);
            for (at, px) in pixels.iter_mut().enumerate() {
                let (left, top) = (at as u32 % W < W / 2, at as u32 / W < H / 2);
                let lit = if i < FPS { left && top } else { !left && !top };
                *px = if lit { 0xffff_ffff } else { 0xff00_0000 };
            }
            buffer.Unlock()?;
            buffer.SetCurrentLength(W * H * 4)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime((i * 10_000_000 / FPS) as i64)?;
            sample.SetSampleDuration((10_000_000 / FPS) as i64)?;
            writer.WriteSample(stream, &sample)?;
        }
        writer.Finalize()
    }
}

/// Which quadrants (tl, tr, bl, br) are lit, sampled at their centres.
fn quadrants(player: &Player) -> [bool; 4] {
    let (cols, rows) = (player.header().cols as usize, player.header().rows as usize);
    [(1, 1), (3, 1), (1, 3), (3, 3)]
        .map(|(x, y)| player.words()[rows * y / 4 * cols + cols * x / 4] & 0x1ff != 0)
}

#[test]
fn bakes_h264_without_ffmpeg() {
    let dir = tempfile::tempdir().unwrap();
    let clip = dir.path().join("clip.mp4");
    if let Err(e) = encode(&clip, 0) {
        // Windows N editions ship without media codecs.
        eprintln!("skipped, no H.264 encoder: {e}");
        return;
    }
    // The second one also stands in for every computer without a usable graphics card.
    for decoder in [Decoder::MediaFoundation, Decoder::Software] {
        plays_as_filmed(dir.path(), &clip, decoder);
    }
}

#[test]
fn sideways_videos_are_turned_upright() {
    let dir = tempfile::tempdir().unwrap();
    let clip = dir.path().join("phone.mp4");
    let out = dir.path().join("phone.gwall");
    let first = [
        (90, (H, W), [false, true, false, false]),
        (180, (W, H), [false, false, false, true]),
        (270, (H, W), [false, false, true, false]),
    ];
    for (rotation, canvas, lit) in first {
        if let Err(e) = encode(&clip, rotation) {
            eprintln!("skipped, no H.264 encoder: {e}");
            return;
        }
        for decoder in [Decoder::MediaFoundation, Decoder::Software] {
            let options =
                Options { canvas, cell: (4, 4), charset: Charset::Blocks, decoder, ..Options::default() };
            bake(&clip, &out, &options, &mut |_| {}).unwrap();
            let mut player = Player::new(Reader::open(&out).unwrap());
            player.advance(Duration::from_millis(500)).unwrap();
            assert_eq!(quadrants(&player), lit, "{rotation} degrees, {decoder:?}");
            // The whole canvas is used: a picture of the wrong shape would be cut or leave bars.
            let (cols, rows) = (player.header().cols as usize, player.header().rows as usize);
            let on = |x: usize, y: usize| player.words()[y * cols + x] & 0x1ff != 0;
            let corner = lit.iter().position(|l| *l).unwrap();
            let (x, y) = ((corner % 2) * (cols - 1), (corner / 2) * (rows - 1));
            assert!(on(x, y), "{rotation} degrees, {decoder:?}: corner");
        }
    }
}

fn plays_as_filmed(dir: &Path, clip: &Path, decoder: Decoder) {
    let options = Options {
        canvas: (W, H),
        cell: (4, 4),
        charset: Charset::Blocks,
        fps: FPS,
        stability: 40,
        decoder,
        ..Options::default()
    };
    let out = dir.join("clip.gwall");
    let mut seen = 0;
    bake(clip, &out, &options, &mut |n| seen = n).unwrap();
    assert_eq!(seen, 2 * FPS as u64);

    let mut reader = Reader::open(&out).unwrap();
    reader.verify().unwrap();
    let total = reader.total_duration_us();
    assert!(total.abs_diff(2_000_000) <= 100_000, "duration {total}");
    let mut player = Player::new(reader);
    player.advance(Duration::from_millis(500)).unwrap();
    assert_eq!(quadrants(&player), [true, false, false, false], "right way up");
    player.advance(Duration::from_millis(1000)).unwrap();
    assert_eq!(quadrants(&player), [false, false, false, true]);
    // The lower right quadrant is lit up to the very last cell and begins in the middle.
    let (cols, rows) = (player.header().cols as usize, player.header().rows as usize);
    let lit = |x: usize, y: usize| player.words()[y * cols + x] & 0x1ff != 0;
    assert!((0..rows).all(|y| lit(cols - 1, y) == (y >= rows / 2)), "right edge");
    assert!((0..cols).all(|x| lit(x, rows - 1) == (x >= cols / 2)), "bottom edge");
    // An open wallpaper cannot be overwritten.
    drop(player);

    let cut = Options { start_secs: 1.2, max_secs: Some(0.5), ..options };
    bake(clip, &out, &cut, &mut |_| {}).unwrap();
    let mut player = Player::new(Reader::open(&out).unwrap());
    player.advance(Duration::ZERO).unwrap();
    assert_eq!(quadrants(&player), [false, false, false, true], "starts inside the second half");
}
