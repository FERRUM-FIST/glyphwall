//! Renders off-screen on the real DX12 adapter and checks actual pixels. Skipped without a GPU.

use glyphwall_core::{glyphs::slot, ColorMode, BUILTINS, CELL_RANGE, CELL_SIZES};
use glyphwall_core::mouse::Mouse;
use glyphwall_render::{FrameInput, Renderer, Scene};

const SIZE: (u32, u32) = (640, 320);

fn renderer(scene: Scene) -> Option<Renderer> {
    match Renderer::new(scene, Box::new(glyphwall_win::font::rasterizer())) {
        Ok(r) => Some(r),
        Err(e) if e.0.starts_with("no DirectX 12 adapter") => {
            eprintln!("skipped: {e}");
            None
        }
        Err(e) => panic!("{e}"),
    }
}

fn at(time: f32) -> FrameInput {
    FrameInput { time, cursor: [320.0, 160.0], ..Default::default() }
}

fn cells(color: ColorMode) -> Scene {
    Scene::Cells {
        cols: 80,
        rows: 20,
        cell_w: 8,
        cell_h: 16,
        color,
        tint: 0x00ff41,
        background: 0,
        glow: 0.0,
    }
}

fn pixel(image: &[u8], x: u32, y: u32) -> [u8; 3] {
    let i = ((y * SIZE.0 + x) * 4) as usize;
    [image[i], image[i + 1], image[i + 2]]
}

#[test]
fn every_builtin_compiles_animates_and_stays_mostly_black() {
    let mut shared: Option<Renderer> = None;
    for (id, letters) in BUILTINS.iter().flat_map(|(id, _)| [(*id, true), (*id, false)]) {
        let scene = Scene::Builtin { id, cell_px: 16, tint: None, letters };
        let r = match &mut shared {
            Some(r) => {
                r.set_scene(scene).unwrap();
                r
            }
            None => {
                let Some(r) = renderer(scene) else { return };
                shared.insert(r)
            }
        };
        let a = r.capture(SIZE, 1.0, &[], &at(20.0)).unwrap();
        assert_eq!(a, r.capture(SIZE, 1.0, &[], &at(20.0)).unwrap(), "{id} is deterministic");
        assert_ne!(a, r.capture(SIZE, 1.0, &[], &at(21.0)).unwrap(), "{id} moves");
        let black = a.chunks_exact(4).filter(|p| p[..3] == [0, 0, 0]).count();
        let share = black as f32 / (SIZE.0 * SIZE.1) as f32;
        assert!((0.4..0.995).contains(&share), "{id}: {share} black");

        let mut poked = at(20.0);
        poked.glow = 1.0;
        poked.parallax = [0.8, 0.3];
        poked.impulses[0] = [320.0, 220.0, 0.4, 1.0];
        assert_ne!(a, r.capture(SIZE, 1.0, &[], &poked).unwrap(), "{id} reacts to the cursor");
    }
}

#[test]
fn several_scenes_live_side_by_side() {
    let builtin = |id| Scene::Builtin { id, cell_px: 16, tint: None, letters: true };
    let Some(mut r) = renderer(cells(ColorMode::Mono)) else { return };
    let words = vec![slot('█').unwrap() as u32; 80 * 20];
    r.update_cells(0, 0..words.len());
    let full = r.capture(SIZE, 1.0, &words, &at(0.0)).unwrap();
    // The first scene moves to second place and back; its cells are still on the GPU.
    r.set_scenes(vec![builtin("rain"), cells(ColorMode::Mono)], &[]).unwrap();
    assert_ne!(r.capture(SIZE, 1.0, &[], &at(20.0)).unwrap(), full);
    r.set_scenes(vec![cells(ColorMode::Mono), builtin("rain")], &[]).unwrap();
    assert_eq!(r.capture(SIZE, 1.0, &words, &at(0.0)).unwrap(), full);
    // A bad one changes nothing.
    assert!(r.set_scenes(vec![builtin("rain"), builtin("nonsense")], &[]).is_err());
    assert!(r.set_scenes(Vec::new(), &[]).is_err());
    assert_eq!(r.capture(SIZE, 1.0, &words, &at(0.0)).unwrap(), full);
}

#[test]
fn every_cell_size_draws_and_looks_different() {
    let scene = |cell_px| Scene::Builtin { id: "rain", cell_px, tint: None, letters: true };
    let Some(mut r) = renderer(scene(16)) else { return };
    let mut seen: Vec<Vec<u8>> = Vec::new();
    let limits = [*CELL_RANGE.start(), *CELL_RANGE.end()];
    for px in CELL_SIZES.iter().map(|s| s.0).chain(limits) {
        r.set_scene(scene(px)).unwrap();
        let image = r.capture(SIZE, 1.0, &[], &at(20.0)).unwrap();
        assert!(image.chunks_exact(4).any(|p| p[1] > 100), "{px} px draws nothing");
        assert!(!seen.contains(&image), "{px} px looks like another size");
        seen.push(image);
    }
}

#[test]
fn a_tint_replaces_the_palette() {
    let scene = Scene::Builtin { id: "synthwave", cell_px: 16, tint: Some(0xff0000), letters: true };
    let Some(mut r) = renderer(scene) else { return };
    let image = r.capture(SIZE, 1.0, &[], &at(5.0)).unwrap();
    assert!(image.chunks_exact(4).any(|p| p[0] > 100));
    assert!(image.chunks_exact(4).all(|p| p[1] == 0 && p[2] == 0));
}

#[test]
fn cells_land_on_exact_pixels_in_every_colour_mode() {
    let Some(mut r) = renderer(cells(ColorMode::Mono)) else { return };
    let block = slot('█').unwrap() as u32;
    let half = slot('▌').unwrap() as u32;
    let mut words = vec![0u32; 80 * 20];
    words[80 * 3 + 5] = block;
    words[80 * 3 + 6] = half;
    r.update_cells(0, 0..words.len());
    let image = r.capture(SIZE, 1.0, &words, &at(0.0)).unwrap();
    let ink = [0, 255, 0x41];
    for y in 0..SIZE.1 {
        for x in 0..SIZE.0 {
            let lit = (48..64).contains(&y) && (40..52).contains(&x);
            assert_eq!(pixel(&image, x, y), if lit { ink } else { [0; 3] }, "{x},{y}");
        }
    }

    r.set_scene(cells(ColorMode::Tinted)).unwrap();
    words.fill(block | 128 << 16);
    r.update_cells(0, 0..words.len());
    let image = r.capture(SIZE, 1.0, &words, &at(0.0)).unwrap();
    assert_eq!(pixel(&image, 300, 100), [0, 128, 33]);

    r.set_scene(cells(ColorMode::Full)).unwrap();
    words.fill(block | 0xf81f << 16);
    r.update_cells(0, 0..words.len());
    let image = r.capture(SIZE, 1.0, &words, &at(0.0)).unwrap();
    assert!(image.chunks_exact(4).all(|p| p == [255, 0, 255, 255]), "blocks tile without seams");
}

#[test]
fn only_dirty_cells_are_uploaded() {
    let Some(mut r) = renderer(cells(ColorMode::Mono)) else { return };
    let block = slot('█').unwrap() as u32;
    let mut words = vec![0u32; 80 * 20];
    r.update_cells(0, 0..words.len());
    r.capture(SIZE, 1.0, &words, &at(0.0)).unwrap();
    // Two cells change, but only one is reported.
    words[0] = block;
    words[100] = block;
    r.update_cells(0, 100..101);
    let image = r.capture(SIZE, 1.0, &words, &at(0.0)).unwrap();
    assert_eq!(pixel(&image, 4, 8), [0; 3]);
    assert_eq!(pixel(&image, 20 * 8 + 4, 16 + 8), [0, 255, 0x41]);
}

#[test]
fn wallpapers_break_apart_and_come_back_whole() {
    let Some(mut r) = renderer(cells(ColorMode::Tinted)) else { return };
    // A bright box on black, like an emblem.
    let letter = slot('#').unwrap() as u32;
    let boxed = |i: usize| (30..50).contains(&(i % 80)) && (6..14).contains(&(i / 80));
    let words: Vec<u32> = (0..80 * 20).map(|i| if boxed(i) { letter | 200 << 16 } else { 0 }).collect();
    r.update_cells(0, 0..words.len());
    let mut capture = |kind: u32, progress: f32| {
        let effect = kind << 16 | (progress * 65535.0) as u32;
        r.capture(SIZE, 1.0, &words, &FrameInput { time: 3.0, effect, ..Default::default() }).unwrap()
    };
    let lit = |image: &[u8]| image.chunks_exact(4).filter(|p| p[1] > 60).count();
    let plain = capture(0, 0.0);
    assert!(lit(&plain) > 1000);
    for kind in 1..=4 {
        let same = |image: Vec<u8>| {
            let differ = image.chunks_exact(4).zip(plain.chunks_exact(4)).filter(|(a, b)| a != b).count();
            differ as f32 / plain.len() as f32 * 4.0
        };
        assert!(same(capture(kind, 0.002)) < 0.02, "{kind} starts with the picture");
        assert!(same(capture(kind, 0.998)) < 0.02, "{kind} ends with the picture");
        assert!(same(capture(kind, 0.25)) > 0.01, "{kind} moves");
        let between = lit(&capture(kind, 0.4999));
        if kind == 1 {
            assert!(between > 4 * lit(&plain), "the whole screen is text");
        } else {
            assert_eq!(between, 0, "{kind} leaves nothing behind");
        }
        // The seam between both halves must not flash the picture.
        assert!(same(capture(kind, 0.5)) > 0.03, "{kind}");
    }
    // The built-ins use the same code.
    r.set_scene(Scene::Builtin { id: "synthwave", cell_px: 16, tint: None, letters: true }).unwrap();
    let plain = r.capture(SIZE, 1.0, &[], &at(9.0)).unwrap();
    let burning = FrameInput { effect: 4 << 16 | 16000, ..at(9.0) };
    assert_ne!(plain, r.capture(SIZE, 1.0, &[], &burning).unwrap());
}

#[test]
fn every_mouse_effect_draws_in_the_chosen_colour() {
    let Some(mut r) = renderer(cells(ColorMode::Mono)) else { return };
    // Nothing but black, so whatever shows up is the effect.
    let words = vec![0u32; 80 * 24];
    let mut red = |frame: FrameInput| {
        let image = r.capture(SIZE, 1.0, &words, &frame).unwrap();
        image.chunks(4).filter(|p| p[0] > 80 && p[1] < 60 && p[2] < 60).count()
    };
    let mut base = at(2.0);
    base.glow = 1.0;
    base.mouse_color = Some(0xff0000);
    base.impulses[0] = [320.0, 160.0, 0.1, 1.0];
    base.trail[0] = [320.0, 160.0, 0.0, 1.0];
    base.trail[1] = [200.0, 160.0, 0.1, 1.0];
    assert_eq!(red(base), 0, "no effect chosen");
    for (mouse, id, _) in Mouse::ALL {
        let drawn = red(FrameInput { mouse: mouse as u32, ..base });
        let draws = !matches!(mouse, Mouse::Off | Mouse::Depth);
        assert_eq!(drawn > 0, draws, "{id}: {drawn} red pixels");
    }
}

#[test]
fn ready_made_shaders_draw_exactly_what_compiled_ones_draw() {
    let builtin = |id| Scene::Builtin { id, cell_px: 16, tint: None, letters: true };
    let Some(mut ready) = renderer(builtin("starfield")) else { return };
    let mut compiled = renderer(builtin("starfield")).unwrap();
    compiled.compile_shaders_here();
    let mut frame = at(20.0);
    frame.glow = 1.0;
    // Starting on another one, so every wallpaper is set anew in both.
    for (id, _) in BUILTINS.iter().rev() {
        ready.set_scene(builtin(id)).unwrap();
        compiled.set_scene(builtin(id)).unwrap();
        let a = ready.capture(SIZE, 1.0, &[], &frame).unwrap();
        let b = compiled.capture(SIZE, 1.0, &[], &frame).unwrap();
        // `starfield` was already set up in `compiled` with the ready-made shader.
        assert!(a == b, "{id} looks different when compiled here");
    }
    assert_eq!(ready.compiled_here(), 0, "a ready-made shader was refused");
}
