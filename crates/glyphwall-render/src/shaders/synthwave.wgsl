// Neon sun, ridge line and an endless perspective grid.
const HORIZON: f32 = 0.08;

fn ridge(x: f32) -> f32 {
    let n = noise(vec2<f32>(x * 3.1, 2.0)) * 0.65 + noise(vec2<f32>(x * 9.0, 7.0)) * 0.35;
    return n * 0.13 * smoothstep(0.12, 0.65, abs(x));
}

fn floor_grid(cell: vec2<u32>, uv: vec2<f32>, half_cell: vec2<f32>, pos: vec2<f32>) -> Ink {
    // Which grid lines pass through this cell? Compare world coordinates at its edges.
    let top = max(uv.y - half_cell.y - HORIZON, 1e-4);
    let bottom = max(uv.y + half_cell.y - HORIZON, 1e-4);
    let middle = 0.5 * (top + bottom);
    let near = smoothstep(0.0, 0.42, middle);

    let scroll = g.time * 0.9;
    let across = floor(0.42 / top + scroll) != floor(0.42 / bottom + scroll);
    let sway = g.parallax.x * 0.10;
    let world = (uv.x + sway * middle * 2.0) / middle;
    let lane = 0.55;
    let line = round(world / lane) * lane;
    let slope = line * g.cell.y / g.cell.x;
    // Test steep lanes across the cell and shallow ones down it, so both stay connected.
    let left = (uv.x + sway * top * 2.0) / top;
    let right = (uv.x + sway * bottom * 2.0) / bottom;
    let steep = abs(line - world) * middle <= half_cell.x;
    let shallow = (left - line) * (right - line) <= 0.0;
    let along = select(shallow, steep, abs(slope) <= 1.0);

    var pulse = 0.0;
    for (var i = 0; i < 8; i++) {
        let hit = g.impulses[i];
        if hit.w > 0.0 && hit.z < 2.0 {
            let r = distance(pos, hit.xy) / g.viewport.y - hit.z * 0.45;
            pulse += hit.w * exp(-r * r * 500.0) * (1.0 - hit.z * 0.5);
        }
    }
    let glow = 0.30 + 0.70 * near + pulse + 0.4 * cursor_spot(pos, 0.12);
    let color = mix(vec3<f32>(0.95, 0.12, 0.72), vec3<f32>(0.10, 0.85, 1.0), clamp(near + pulse, 0.0, 1.0));
    if along {
        // The lane's on-screen slope picks '|', '/' or '\'.
        var glyph = 92u;
        if slope > 0.45 { glyph = 60u; }
        if slope < -0.45 { glyph = 15u; }
        if abs(slope) > 2.6 { glyph = 13u; }
        if across { glyph = 11u; }
        return Ink(glyph, color * glow);
    }
    if across {
        return Ink(select(13u, 29u, near > 0.55), color * glow);
    }
    // Haze where the lines get too dense to resolve, and light from pulses in between them.
    let haze = 0.45 * exp(-middle * 30.0) + 0.30 * pulse;
    return Ink(soft(haze, cell), vec3<f32>(0.75, 0.10, 0.62) * (0.4 + haze));
}

fn shade(cell: vec2<u32>, pos: vec2<f32>) -> Ink {
    let uv = (pos - 0.5 * g.viewport) / g.viewport.y;
    let half_cell = 0.5 * g.cell / g.viewport.y;
    if uv.y > HORIZON {
        return floor_grid(cell, uv, half_cell, pos);
    }

    let hill = HORIZON - ridge(uv.x + g.parallax.x * 0.025);
    if uv.y > hill {
        if uv.y - half_cell.y * 2.0 <= hill {
            return Ink(62u, vec3<f32>(0.25, 0.80, 1.0));
        }
        let speck = hash(vec2<f32>(cell));
        return Ink(select(BLANK, 26u, speck > 0.72), vec3<f32>(0.22, 0.08, 0.38));
    }

    let to_sun = uv - vec2<f32>(-g.parallax.x * 0.015, HORIZON - 0.17 - g.parallax.y * 0.01);
    let radius = length(to_sun);
    if radius < 0.25 {
        let v = to_sun.y / 0.25;
        // Slits widen towards the bottom and drift down slowly.
        let slit = fract(v * 5.0 - g.time * 0.12);
        if v < -0.05 || slit > 0.12 + 0.42 * v {
            let hot = mix(vec3<f32>(1.0, 0.86, 0.22), vec3<f32>(1.0, 0.16, 0.55), smoothstep(-0.8, 0.75, v));
            let body = 0.72 + 0.28 * smoothstep(0.25, 0.20, radius);
            return Ink(select(ramp(body), letter(body, cell), g.letters == 1u), hot);
        }
        return none();
    }
    let corona = exp(-(radius - 0.25) * 11.0) * 0.55;
    let rnd = hash3(vec2<f32>(cell) + 0.5);
    let twinkle = 0.6 + 0.4 * sin(g.time * (0.5 + 2.0 * rnd.x) + rnd.y * 30.0);
    if rnd.z > 0.985 && corona < 0.2 {
        return Ink(select(14u, 11u, rnd.x > 0.7), vec3<f32>(0.75, 0.80, 1.0) * twinkle);
    }
    return Ink(soft(corona * 0.8 - 0.03, cell), vec3<f32>(0.85, 0.14, 0.55) * (0.25 + corona));
}

// Drawn on true black: no glow.
fn light(cell: vec2<i32>) -> vec4<f32> {
    return vec4<f32>(0.0);
}
