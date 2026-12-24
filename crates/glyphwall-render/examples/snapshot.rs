//! Renders wallpapers off-screen to PNG, without touching the desktop.
//!
//! cargo run --release -p glyphwall-render --example snapshot -- OUT_DIR [BUILT-IN|FILE.gwall]...
//!
//! `KIND` (scramble, fall, slide or burn) among the names draws all following ones that
//! far into the effect. `SNAPSHOT_TIME` picks another moment than second 42.

use glyphwall_core::{builtin_id, Effect, Player, Reader, BUILTINS};
use glyphwall_render::{FrameInput, Renderer, Scene};
use std::path::Path;
use std::time::Duration;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let out = args.next().ok_or("usage: snapshot OUT_DIR [WALLPAPER]...")?;
    let mut names: Vec<String> = args.collect();
    if names.is_empty() {
        names = BUILTINS.iter().map(|(id, _)| id.to_string()).collect();
    }
    std::fs::create_dir_all(&out)?;
    let size = (1920, 1080);
    let mut frame = FrameInput { time: std::env::var("SNAPSHOT_TIME").ok().and_then(|t| t.parse().ok()).unwrap_or(42.0), cursor: [1300.0, 620.0], mouse: 1, parallax: [0.35, 0.15], glow: 1.0, ..Default::default() };
    frame.impulses[0] = [1300.0, 700.0, 0.7, 1.0];
    frame.impulses[1] = [1100.0, 800.0, 1.1, 0.8];
    // `SNAPSHOT_MOUSE=name[,#rrggbb]` previews one mouse effect.
    if let Ok(choice) = std::env::var("SNAPSHOT_MOUSE") {
        let (name, color) = choice.split_once(',').unwrap_or((&choice, "auto"));
        frame.mouse = glyphwall_core::mouse::Mouse::parse(name).ok_or("unknown mouse effect")? as u32;
        frame.mouse_color = glyphwall_core::config::parse_color(color).ok_or("bad colour")?;
        for (i, point) in frame.trail.iter_mut().enumerate() {
            let back = i as f32;
            *point = [1300.0 - back * 90.0, 620.0 + (back * 0.7).sin() * 110.0, back * 0.11, 1.0];
        }
        if frame.mouse != 1 && frame.mouse != 3 {
            frame.impulses = Default::default();
        }
    }
    let mut renderer: Option<Renderer> = None;
    let mut suffix = String::new();
    for name in names {
        if let Some((kind, percent)) = name.split_once('@') {
            let kind = Effect::parse(kind).ok_or("unknown effect")? as u32 - 1;
            frame.effect = kind << 16 | (percent.parse::<f32>()?.clamp(0.0, 100.0) * 655.35) as u32;
            suffix = format!("-{}", name.replace('@', "-"));
            continue;
        }
        let (scene, mut player) = match builtin_id(&name) {
            Some(id) => (Scene::Builtin { id, cell_px: 16, tint: None, letters: true }, None),
            None => {
                let player = Player::new(Reader::open(Path::new(&name))?);
                (Scene::from_header(player.header()), Some(player))
            }
        };
        let r = match &mut renderer {
            Some(r) => {
                r.set_scene(scene)?;
                r
            }
            None => renderer.insert(Renderer::new(scene, Box::new(glyphwall_win::font::rasterizer()))?),
        };
        let words = match &mut player {
            Some(p) => {
                r.update_cells(0, p.advance(Duration::ZERO)?);
                p.words()
            }
            None => &[],
        };
        let rgba = r.capture(size, 1.0, words, &frame)?;
        let stem = Path::new(&name).file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let path = Path::new(&out).join(format!("{stem}{suffix}.png"));
        image::save_buffer(&path, &rgba, size.0, size.1, image::ColorType::Rgba8)?;
        println!("{} on {}", path.display(), r.adapter_name());
    }
    Ok(())
}
