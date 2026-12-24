// Flight through layered stars with a faint nebula behind them.
const LAYERS: i32 = 14;

fn shade(cell: vec2<u32>, pos: vec2<f32>) -> Ink {
    let centre = 0.5 * g.viewport;
    let uv = (pos - centre) / g.viewport.y;
    let half_cell = 0.5 * g.cell / g.viewport.y;

    var best = 0.0;
    var glyph = BLANK;
    var color = vec3<f32>(0.0);
    for (var i = 0; i < LAYERS; i++) {
        let layer = f32(i);
        let depth = fract(layer / f32(LAYERS) + g.time * 0.03);
        let zoom = mix(20.0, 0.7, depth);
        let shift = vec2<f32>(7.31, 3.17) * layer;
        let p = (uv + g.parallax * 0.05 * depth) * zoom + shift;
        let id = floor(p);
        let rnd = hash3(id + layer * 17.0);
        if rnd.z < 0.35 {
            continue;
        }
        let star = (id + 0.25 + 0.5 * rnd.xy - p) / zoom;
        // Near stars smear outwards from the vanishing point.
        let out_dir = normalize(uv + vec2<f32>(1e-4, 1e-4));
        let streak = 0.05 * smoothstep(0.55, 1.0, depth) * length(uv) * 2.0;
        let along = clamp(-dot(star, out_dir), -streak, 0.0);
        let miss = abs(star + out_dir * along);
        if miss.x > half_cell.x || miss.y > half_cell.y {
            continue;
        }
        let fade = smoothstep(0.0, 0.35, depth) * (1.0 - smoothstep(0.92, 1.0, depth));
        let twinkle = 0.8 + 0.2 * sin(g.time * (1.0 + 3.0 * rnd.x) + rnd.y * 40.0);
        let tail = 1.0 - 0.75 * (-along / max(streak, 1e-4)) * step(1e-3, streak);
        let light = fade * twinkle * tail * (0.35 + 0.65 * rnd.z);
        if light > best {
            best = light;
            let warm = vec3<f32>(1.0, 0.82, 0.62);
            let cold = vec3<f32>(0.62, 0.80, 1.0);
            color = mix(cold, warm, smoothstep(0.55, 0.95, rnd.x)) * (0.25 + 0.95 * light);
            if streak > half_cell.x * 2.0 && along < -half_cell.x {
                // '-', '/', '|' or '\' to follow the direction of travel.
                let a = abs(out_dir);
                let falling = out_dir.x * out_dir.y > 0.0;
                glyph = select(select(select(15u, 60u, falling), 92u, a.y > 2.4 * a.x), 13u, a.x > 2.4 * a.y);
            } else {
                glyph = ramp(0.12 + 0.75 * light * smoothstep(0.1, 0.9, depth));
            }
        }
    }
    if glyph != BLANK {
        return Ink(glyph, color);
    }

    let drift = uv * 2.2 + g.parallax * 0.02 + vec2<f32>(g.time * 0.004, 0.0);
    let cloud = noise(drift) * 0.55 + noise(drift * 2.3 + 9.0) * 0.3 + noise(drift * 5.1 + 3.0) * 0.15;
    let dust = smoothstep(0.52, 0.85, cloud) + 0.35 * cursor_spot(pos, 0.12);
    let hue = mix(vec3<f32>(0.20, 0.24, 0.62), vec3<f32>(0.52, 0.18, 0.58), noise(drift * 0.8 + 4.0));
    return Ink(soft(0.62 * dust, cell), hue * (0.28 + 0.75 * dust));
}

// Drawn on true black: no glow.
fn light(cell: vec2<i32>) -> vec4<f32> {
    return vec4<f32>(0.0);
}
