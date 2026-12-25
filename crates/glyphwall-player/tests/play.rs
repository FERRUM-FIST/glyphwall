//! Plays into a hidden window of its own, never the desktop.
#![cfg(windows)]


use glyphwall_core::config::Tune;
use glyphwall_core::design::{ClockStyle, Design, Spot};
use glyphwall_core::mouse::Mouse;
use glyphwall_player::{Live, Pointer, Span, Stage, VideoEvent};
use std::path::Path;
use windows::Win32::UI::WindowsAndMessaging::*;

const ROOM: (u32, u32) = (320, 180);

fn open(file: &Path, mouse: Mouse) -> Live {
    tuned(file, mouse, Tune::default())
}

fn tuned(file: &Path, mouse: Mouse, tune: Tune) -> Live {
    let failed = |e| assert_ne!(e, VideoEvent::Failed);
    Live::open(Stage::new(None, ROOM).unwrap(), file, mouse, None, tune, Span::alone(ROOM), failed).unwrap()
}

#[test]
fn two_screens_share_one_picture() {
    let source = (3840, 1080);
    let span = |x| Span { at: (x, 0), canvas: (3840, 1080) };
    assert_eq!(span(0).part(source, (1920, 1080)), (0, 0, 1920, 1080));
    assert_eq!(span(1920).part(source, (1920, 1080)), (1920, 0, 1920, 1080));
    // A source of another shape is cut to the canvas first, and each screen takes its half.
    assert_eq!(span(1920).part((1920, 1080), (1920, 1080)), (960, 270, 960, 540));
    assert_eq!(Span::alone((320, 180)).part((640, 480), (320, 180)), (0, 60, 640, 360));
}

#[test]
fn a_mirrored_picture_swaps_left_and_right() {
    let dir = tempfile::tempdir().unwrap();
    let halves = dir.path().join("halves.png");
    image::RgbaImage::from_fn(320, 180, |x, _| image::Rgba([if x < 160 { 200 } else { 20 }, 0, 0, 255]))
        .save(&halves)
        .unwrap();
    for (flip, left) in [(false, 200), (true, 20)] {
        let mut live = tuned(&halves, Mouse::Off, Tune { flip, ..Tune::default() });
        assert!(live.step(None).unwrap());
        let shade = red(&live.stage.read().unwrap(), 40, 90);
        assert!(shade.abs_diff(left) <= 2, "flip {flip}: {shade}");
    }
}

fn red(pixels: &[u8], x: u32, y: u32) -> u8 {
    pixels[((y * ROOM.0 + x) * 4) as usize]
}

#[test]
fn a_still_picture_is_drawn_once_and_reacts_only_when_asked() {
    let dir = tempfile::tempdir().unwrap();
    let still = dir.path().join("still.png");
    image::RgbaImage::from_pixel(640, 360, image::Rgba([120, 40, 40, 255])).save(&still).unwrap();
    let mut calm = open(&still, Mouse::Off);
    assert!(!calm.reacts() && calm.pause_for().is_none());
    assert!(calm.step(None).unwrap());
    assert!(!calm.step(None).unwrap(), "nothing changed, nothing drawn");
    let plain = calm.stage.read().unwrap();
    assert!(red(&plain, 160, 90).abs_diff(120) <= 1);

    calm.set_mouse(Mouse::Spotlight, Some(0xffffff));
    assert!(calm.reacts() && calm.pause_for().is_some());
    let at = Pointer { x: 0.25, y: 0.5, down: false };
    calm.step(Some(at)).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(900));
    assert!(calm.step(Some(at)).unwrap(), "the light fades in");
    let lit = calm.stage.read().unwrap();
    assert!(red(&lit, 80, 90) > 150 && red(&lit, 310, 90) < 125, "light around the pointer only");
}

#[test]
fn a_scene_draws_its_effects_clock_and_click_rings_and_follows_edits() {
    let dir = tempfile::tempdir().unwrap();
    image::RgbaImage::from_pixel(320, 180, image::Rgba([60, 60, 60, 255])).save(dir.path().join("p.png")).unwrap();
    let scene = dir.path().join("s.gscene");
    let mut design = Design { image: "p.png".into(), ripples: 1.0, clock: Spot::Center, smoothing: 0.0, ..Default::default() };
    std::fs::write(&scene, design.text()).unwrap();
    let mut live = open(&scene, Mouse::All);
    live.step(None).unwrap();
    let with_clock = live.stage.read().unwrap();
    assert!(with_clock.chunks(4).any(|p| p[0] > 200), "white figures");
    // The clock box is centred and 22 % of the screen high; its figures end inside it.
    let lowest = with_clock.chunks(4).enumerate().filter(|(_, p)| p[0] > 200).map(|(i, _)| i as u32 / ROOM.0).max().unwrap();
    assert!(lowest < ROOM.1 / 2 + ROOM.1 * 10 / 100, "not cut off at the bottom: {lowest}");

    design.clock = Spot::Off;
    std::fs::write(&scene, design.text()).unwrap();
    live.reload();
    assert!(live.step(None).unwrap());
    let bare = live.stage.read().unwrap();
    assert!(bare.chunks(4).all(|p| p[0].abs_diff(60) <= 1));

    let click = Pointer { x: 0.5, y: 0.5, down: true };
    live.step(Some(click)).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert!(live.step(Some(click)).unwrap(), "the ring spreads");
    assert!(live.stage.read().unwrap().chunks(4).any(|p| p[0] > 80));
}

#[test]
fn every_effect_draws_and_keeps_moving() {
    let dir = tempfile::tempdir().unwrap();
    let picture = dir.path().join("p.png");
    image::RgbaImage::from_pixel(320, 180, image::Rgba([70, 60, 90, 255])).save(&picture).unwrap();
    for name in Design::PRESETS {
        let mut design = Design::default().preset(name);
        design.text = "Hello".into();
        design.clock = Spot::TopRight;
        design.seconds = true;
        let mut live = Live::edit(Stage::new(None, ROOM).unwrap(), &picture, design.clone(), |_| {}).unwrap();
        assert!(live.step(None).unwrap(), "{name}");
        let first = live.stage.read().unwrap();
        assert!(first.chunks(4).any(|p| p[0] > 200), "{name}: the lettering shows");
        if design.moves() {
            std::thread::sleep(std::time::Duration::from_millis(120));
            assert!(live.step(None).unwrap(), "{name} moves");
            assert!(live.stage.read().unwrap() != first, "{name} looks different later");
        }
    }
}

#[test]
fn each_clock_style_looks_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let picture = dir.path().join("p.png");
    image::RgbaImage::from_fn(320, 180, |x, y| image::Rgba([(x % 64) as u8 * 3, (y % 32) as u8 * 5, 90, 255]))
        .save(&picture)
        .unwrap();
    let mut seen: Vec<Vec<u8>> = Vec::new();
    for (clock_style, name, _) in ClockStyle::ALL {
        let design = Design { clock: Spot::Center, clock_style, clock_size: 2.0, ..Default::default() };
        assert_eq!(design.moves(), clock_style != ClockStyle::Plain, "{name}");
        assert_eq!(Design::parse(&design.text()).clock_style, clock_style, "{name}");
        let mut live = Live::edit(Stage::new(None, ROOM).unwrap(), &picture, design, |_| {}).unwrap();
        assert!(live.step(None).unwrap());
        let image = live.stage.read().unwrap();
        assert!(seen.iter().all(|other| *other != image), "{name} is like another");
        if let Some(out) = std::env::var_os("GLYPHWALL_SHOTS") {
            let shot = image::RgbaImage::from_raw(ROOM.0, ROOM.1, image.clone()).unwrap();
            shot.save(std::path::Path::new(&out).join(format!("clock-{name}.png"))).unwrap();
        }
        seen.push(image);
    }
}

#[test]
fn animations_advance() {
    let dir = tempfile::tempdir().unwrap();
    let moving = dir.path().join("moving.gif");
    let file = std::fs::File::create(&moving).unwrap();
    let mut encoder = image::codecs::gif::GifEncoder::new(file);
    for shade in [0, 255] {
        let frame = image::RgbaImage::from_pixel(32, 18, image::Rgba([shade, shade, shade, 255]));
        encoder.encode_frame(image::Frame::new(frame)).unwrap();
    }
    drop(encoder);
    let mut live = open(&moving, Mouse::Off);
    let mut shades = std::collections::BTreeSet::new();
    for _ in 0..20 {
        if live.step(None).unwrap() {
            shades.insert(red(&live.stage.read().unwrap(), 5, 5));
        }
        std::thread::sleep(live.pause_for().unwrap());
    }
    assert!(shades.len() == 2, "{shades:?}");
}

/// Two seconds of grey H.264, made with Windows' own encoder.
fn encode(path: &std::path::Path) -> windows::core::Result<()> {
    use windows::core::HSTRING;
    use windows::Win32::Media::MediaFoundation::*;
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
    const W: u32 = 320;
    const H: u32 = 240;
    const FPS: u32 = 10;
    let pair = |a: u32, b: u32| (a as u64) << 32 | b as u64;
    // SAFETY: straightforward Media Foundation calls on locally owned objects.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
        let writer = MFCreateSinkWriterFromURL(&HSTRING::from(path), None, None)?;
        let kind = |subtype| -> windows::core::Result<IMFMediaType> {
            let t = MFCreateMediaType()?;
            t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            t.SetGUID(&MF_MT_SUBTYPE, subtype)?;
            t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            t.SetUINT64(&MF_MT_FRAME_SIZE, pair(W, H))?;
            t.SetUINT64(&MF_MT_FRAME_RATE, pair(FPS, 1))?;
            Ok(t)
        };
        let output = kind(&MFVideoFormat_H264)?;
        output.SetUINT32(&MF_MT_AVG_BITRATE, 500_000)?;
        let stream = writer.AddStream(&output)?;
        let input = kind(&MFVideoFormat_RGB32)?;
        input.SetUINT32(&MF_MT_DEFAULT_STRIDE, W * 4)?;
        writer.SetInputMediaType(stream, &input, None)?;
        writer.BeginWriting()?;
        for i in 0..2 * FPS {
            let buffer = MFCreateMemoryBuffer(W * H * 4)?;
            let mut data = std::ptr::null_mut();
            buffer.Lock(&mut data, None, None)?;
            std::ptr::write_bytes(data, 128, (W * H * 4) as usize);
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

#[test]
fn a_video_plays_into_the_picture_and_pauses() {
    use std::time::{Duration, Instant};
    let dir = tempfile::tempdir().unwrap();
    let clip = dir.path().join("clip.mp4");
    if let Err(e) = encode(&clip) {
        eprintln!("skipped: no H.264 encoder here: {e}");
        return;
    }
    // Faster than it was made, which the engine has to accept before it starts.
    let mut live = tuned(&clip, Mouse::Off, Tune { speed: 150, ..Tune::default() });
    // The media engine works from threads of its own and needs our messages pumped.
    let run = |live: &mut Live| {
        let mut message = MSG::default();
        // SAFETY: the usual pump.
        unsafe {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&message);
            }
        }
        std::thread::sleep(Duration::from_millis(10));
        live.step(None).unwrap()
    };
    let until = Instant::now() + Duration::from_secs(15);
    let mut drawn = 0;
    while drawn < 4 {
        assert!(Instant::now() < until, "the video does not play");
        drawn += run(&mut live) as u32;
    }
    let shade = red(&live.stage.read().unwrap(), 160, 90);
    assert!((100..160).contains(&shade), "grey arrived: {shade}");
    live.play(false);
    for _ in 0..30 {
        run(&mut live);
    }
    assert!(!(0..30).any(|_| run(&mut live)), "it rests when paused");
}
