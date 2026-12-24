// Jellyfish pulsing their way up through dark water.

fn shade(cell: vec2<u32>, pos: vec2<f32>) -> Ink {
    let uv = (pos - 0.5 * g.viewport) / g.viewport.y;
    let half_width = 0.5 * g.viewport.x / g.viewport.y;
    let warm = 0.6 * cursor_spot(pos, 0.12) + 0.8 * pulses(pos);

    for (var i = 0; i < 6; i++) {
        let n = f32(i);
        let seed = hash3(vec2<f32>(n * 5.1 + 1.0, 8.0));
        let size = 0.055 + 0.075 * seed.z * seed.z;
        let stroke = sin(g.time * (1.2 + seed.x) + n * 2.0);
        // Spread across the screen, each rising at its own pace and coming round again.
        let x = ((n + 0.2 + 0.6 * seed.x) / 6.0 * 2.0 - 1.0) * half_width;
        let y = 0.85 - fract(seed.y + g.time * (0.012 + 0.012 * seed.x)) * 1.7;
        let at = vec2<f32>(x + 0.03 * sin(g.time * 0.3 + n), y - 0.010 * stroke) - g.parallax * size * 0.25;
        let to = uv - at;
        let wide = size * (1.0 - 0.14 * stroke);
        if abs(to.x) > wide * 1.3 || to.y < -size * 1.2 || to.y > size * 3.6 {
            continue;
        }
        let tint = 0.5 + 0.5 * sin(n * 2.1 + g.time * 0.15);
        let color = mix(vec3<f32>(0.20, 0.85, 1.0), vec3<f32>(0.95, 0.35, 0.90), tint);
        let dome = length(vec2<f32>(to.x / wide, to.y / (size * 0.8)));
        if to.y < 0.012 * stroke && dome < 1.0 {
            let rim = smoothstep(0.62, 1.0, dome);
            let ribs = 0.5 + 0.5 * sin(to.x / wide * 14.0);
            let v = min(0.22 + 0.75 * rim + 0.18 * ribs + warm, 1.0);
            return Ink(soft(v, cell), mix(color, vec3<f32>(1.0), rim * 0.4) * (0.45 + 0.55 * v));
        }
        if to.y >= 0.0 {
            let down = to.y / (size * 3.4);
            for (var k = 0.0; k < 5.0; k += 1.0) {
                let root = (k - 2.0) / 2.6 * wide;
                let wave = sin(to.y / size * 3.0 - g.time * 2.2 + k * 1.9 + n) * size * 0.16 * (0.3 + down);
                if down < 1.0 && abs(to.x - root * (1.0 - 0.3 * down) - wave) < g.cell.x * 0.55 / g.viewport.y {
                    let v = min((1.0 - down) * 0.8 + warm, 1.0);
                    return Ink(soft(max(v, 0.15), cell), color * (0.30 + 0.60 * v));
                }
            }
        }
    }
    // Specks in the water, drifting up.
    let drift = vec2<f32>(floor(pos.x / g.cell.x), floor((pos.y + g.time * 9.0 + g.parallax.y * 20.0) / g.cell.y));
    let rnd = hash3(drift + 0.5);
    if rnd.z > 0.992 - 0.02 * min(warm, 1.0) {
        return Ink(14u, vec3<f32>(0.35, 0.60, 0.80) * (0.35 + 0.4 * rnd.x + warm));
    }
    return none();
}

// Drawn on true black: no glow.
fn light(cell: vec2<i32>) -> vec4<f32> {
    return vec4<f32>(0.0);
}
