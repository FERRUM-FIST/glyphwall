//! A computed moving picture, so every look can be tried before a file is opened.

use glyphwall_convert::Clip;
use std::f32::consts::TAU;

pub const NAME: &str = "Ringed planet";
const SIZE: (usize, usize) = (480, 270);
const FRAMES: usize = 48;
const FPS: u32 = 12;

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t.clamp(0.0, 1.0))
}

fn hash(x: usize, y: usize) -> u32 {
    let h = (x as u32).wrapping_mul(0x9e37_79b9) ^ (y as u32).wrapping_mul(0x85eb_ca6b);
    let h = (h ^ h >> 15).wrapping_mul(0x2c1b_3c6d);
    h ^ h >> 13
}

pub fn clip() -> Clip {
    const RADIUS: f32 = 0.30;
    let (sin, cos) = (-0.32f32).sin_cos();
    Clip::generate(SIZE, FRAMES, FPS, |frame, px, py| {
        // Everything moves by whole turns, so the last frame leads back to the first.
        let turn = frame as f32 / FRAMES as f32 * TAU;
        let x = (px as f32 + 0.5 - SIZE.0 as f32 / 2.0) / SIZE.1 as f32;
        let y = (py as f32 + 0.5) / SIZE.1 as f32 - 0.5;

        let mut color = mix([0.02, 0.03, 0.10], [0.10, 0.04, 0.16], y + 0.5);
        let star = hash(px / 2, py / 2);
        if star.is_multiple_of(211) {
            let twinkle = 0.6 + 0.4 * (turn * (1 + star / 211 % 3) as f32 + star as f32).sin();
            color = [0.8 * twinkle, 0.85 * twinkle, twinkle];
        }

        // The ring lies in a tilted plane; its near half passes in front of the planet.
        let (rx, ry) = (x * cos - y * sin, (x * sin + y * cos) / 0.26);
        let distance = rx.hypot(ry) / RADIUS;
        let ring = (1.32..2.25).contains(&distance) && !(1.78..1.86).contains(&distance);
        let grain = (ry.atan2(rx) * 9.0 - turn * 3.0).sin() * 0.18 + (distance * 40.0).sin() * 0.12;
        let ring_color = mix([0.25, 0.55, 0.62], [0.95, 0.88, 0.70], distance - 1.2).map(|c| c * (0.72 + grain));
        if ring && ry < 0.0 {
            color = ring_color;
        }

        let r2 = (x * x + y * y) / (RADIUS * RADIUS);
        if r2 < 1.0 {
            let z = (1.0 - r2).sqrt();
            let (nx, ny) = (x / RADIUS, y / RADIUS);
            let latitude = ny * cos + nx * sin;
            let longitude = nx.atan2(z) + turn;
            let swirl = (longitude * 3.0 + latitude * 6.0).sin() * 0.5 + (longitude * 2.0).cos() * 0.35;
            let band = 0.5 + 0.5 * (latitude * 13.0 + swirl).sin();
            let surface = mix([0.62, 0.18, 0.30], [1.0, 0.74, 0.44], band);
            let light = (-0.55 * nx - 0.45 * ny + 0.70 * z).max(0.0);
            let rim = (1.0 - z).powi(3) * 0.35;
            color = surface.map(|c| c * (0.06 + 1.05 * light) + rim * 0.5);
        }
        if ring && ry >= 0.0 {
            color = ring_color;
        }
        color.map(|c| (c.clamp(0.0, 1.0).powf(0.85) * 255.0) as u8)
    })
}
