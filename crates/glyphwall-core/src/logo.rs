//! The GlyphWall mark, drawn from scratch at every size: a glowing G set in lines of type, coming
//! apart into characters at its open end, on a pane of dark glass.

const AMBER: [f32; 3] = [255.0, 201.0, 92.0];
const RED: [f32; 3] = [255.0, 84.0, 42.0];
const ROSE: [f32; 3] = [232.0, 40.0, 104.0];

/// Centre of the ring, its radius, half its thickness.
const CENTER: (f32, f32) = (0.475, 0.535);
const RADIUS: f32 = 0.235;
const HALF: f32 = 0.068;
/// Height of a line of type: ten of them fill the ring, and the bar is two.
const ROW: f32 = (RADIUS + HALF) / 5.0;
/// The ring runs clockwise from the bar at three o'clock up to here, in degrees.
const END: f32 = 296.0;
/// Characters that have left the ring: x, y, size, brightness.
const LOOSE: [(f32, f32, f32, f32); 7] = [
    (0.655, 0.325, 0.088, 1.0),
    (0.740, 0.375, 0.054, 0.85),
    (0.745, 0.250, 0.066, 0.95),
    (0.655, 0.215, 0.044, 0.75),
    (0.825, 0.320, 0.038, 0.60),
    (0.835, 0.185, 0.046, 0.70),
    (0.745, 0.155, 0.028, 0.50),
];

/// Straight-alpha RGBA, `size` x `size`. Not `lit`: in grey, for a wallpaper that rests.
pub fn rgba(size: usize, lit: bool) -> Vec<u8> {
    // Enough samples for smooth edges; big pictures have their own.
    let fine = (256 / size.max(1)).clamp(3, 8);
    let step = 1.0 / (size * fine) as f32;
    let mut out = Vec::with_capacity(size * size * 4);
    for y in 0..size {
        for x in 0..size {
            let mut sum = [0.0f32; 4];
            for s in 0..fine * fine {
                let at = |p: usize, s: usize| ((p * fine + s) as f32 + 0.5) * step;
                let [r, g, b, a] = sample(at(x, s % fine), at(y, s / fine), size);
                sum = [sum[0] + r * a, sum[1] + g * a, sum[2] + b * a, sum[3] + a];
            }
            let alpha = sum[3].max(1e-6);
            let mut rgb = [sum[0] / alpha, sum[1] / alpha, sum[2] / alpha];
            if !lit {
                let grey = 0.3 * rgb[0] + 0.55 * rgb[1] + 0.15 * rgb[2];
                rgb = [grey * 0.96, grey, grey * 1.06];
            }
            out.extend(rgb.map(|c| c.round().clamp(0.0, 255.0) as u8));
            out.push((sum[3] / (fine * fine) as f32 * 255.0).round() as u8);
        }
    }
    out
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

/// Distance to a rounded square around the middle; negative inside.
fn tile(x: f32, y: f32, small: bool) -> f32 {
    let (half, round) = if small { (0.5, 0.21) } else { (0.47, 0.215) };
    let (dx, dy) = ((x - 0.5).abs() - (half - round), (y - 0.5).abs() - (half - round));
    dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - round
}

fn sample(x: f32, y: f32, size: usize) -> [f32; 4] {
    let small = size < 40;
    let edge = tile(x, y, small);
    if edge > 0.0 {
        return [0.0; 4];
    }
    let mut color = mix([38.0, 44.0, 58.0], [9.0, 11.0, 17.0], y * 1.25);
    // The rim catches light from above.
    let rim = if small { 1.0 / size as f32 } else { 0.012 };
    if edge > -rim {
        color = mix(color, [255.0; 3], 0.42 - 0.34 * y);
    }

    let (dx, dy) = (x - CENTER.0, y - CENTER.1);
    // Down in small icons, where detail turns into dirt, the strokes grow instead.
    let half = if small { HALF + 0.028 } else { HALF };
    let radius = if small { RADIUS + 0.030 } else { RADIUS };
    let reach = dx.hypot(dy);
    let angle = dy.atan2(dx).to_degrees().rem_euclid(360.0);
    let ring = (reach - radius).abs() <= half && angle <= END;
    let bar = dy.abs() <= if small { half * 0.95 } else { ROW } && dx >= 0.015 && dx <= radius + half;
    let ink = mix(mix(AMBER, RED, (y - 0.24) * 2.2), ROSE, (y - 0.52) * 2.6);

    // Warm light on the glass around the letter.
    if !small {
        let off = ((reach - radius).abs() - half).max(0.0);
        let light = 0.32 * (-off * off / 0.010).exp();
        color = mix(color, ink, light);
    }
    // Lines of type: thin gaps between rows.
    let gap = !small && dy < 4.0 * ROW && (dy / ROW + 8.0).fract() > if size < 96 { 0.78 } else { 0.85 };
    if (ring || bar) && !gap {
        return [ink[0], ink[1], ink[2], 1.0];
    }
    for (i, (mut cx, mut cy, side, glow)) in LOOSE.into_iter().enumerate() {
        if small && i > 2 {
            break;
        }
        let side = if small { side * 1.4 } else { side };
        if small {
            (cx, cy) = (cx + 0.035, cy - 0.035);
        }
        if (x - cx).abs().max((y - cy).abs()) <= side / 2.0 {
            color = mix(color, AMBER, glow);
        }
    }
    [color[0], color[1], color[2], 1.0]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_a_tile_with_light_in_it_at_every_size() {
        for size in [16, 20, 24, 32, 48, 256] {
            let image = rgba(size, true);
            assert_eq!(image.len(), size * size * 4);
            assert_eq!(image[3], 0, "round corners");
            let bright = image.chunks_exact(4).filter(|p| p[0] > 200 && p[3] == 255).count();
            let share = bright as f32 / (size * size) as f32;
            assert!((0.12..0.40).contains(&share), "{size}: {share}");
            let grey = rgba(size, false);
            assert!(grey.chunks_exact(4).all(|p| p[0].abs_diff(p[2]) < 40));
        }
    }
}
