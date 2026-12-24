// Curtains of northern light over a dark ridge.
fn shade(cell: vec2<u32>, pos: vec2<f32>) -> Ink {
    let uv = (pos - 0.5 * g.viewport) / g.viewport.y;
    let half_cell = 0.5 * g.cell / g.viewport.y;
    let far = uv.x + g.parallax.x * 0.02;
    let hill = 0.34 - 0.16 * noise(vec2<f32>(far * 2.3, 4.0)) - 0.05 * noise(vec2<f32>(far * 9.0, 8.0));
    if uv.y > hill {
        if uv.y - 2.0 * half_cell.y <= hill {
            return Ink(62u, vec3<f32>(0.16, 0.42, 0.40));
        }
        // Firs on the slope, thinning out towards the viewer.
        let fir = hash(vec2<f32>(cell)) > 0.86 + (uv.y - hill) * 0.9;
        return Ink(select(BLANK, 33u, fir), vec3<f32>(0.05, 0.16, 0.15));
    }

    let stir = pulses(pos) * 0.10 + 0.05 * cursor_spot(pos, 0.2);
    var sum = 0.0;
    var color = vec3<f32>(0.0);
    for (var i = 0; i < 3; i++) {
        let k = f32(i);
        let drift = g.time * (0.030 + 0.012 * k);
        let x = uv.x + g.parallax.x * 0.015 * (3.0 - k) + stir;
        let fold = noise(vec2<f32>(x * 2.6 + drift + k * 7.3, g.time * 0.05 + k * 3.1)) * 0.7
            + noise(vec2<f32>(x * 7.0 - drift * 2.0 + k * 3.7, g.time * 0.08 + k)) * 0.3;
        let hem = 0.40 - 0.72 * fold - 0.06 * k;
        let up = hem - uv.y;
        if up <= 0.0 {
            continue;
        }
        // Rays stand in the folds and run along them.
        let comb = noise(vec2<f32>(x * 34.0 + fold * 30.0 - g.time * 0.5, k * 5.0 + g.time * 0.15));
        let patch_ = noise(vec2<f32>(x * 3.1 - g.time * 0.06, k * 9.0 + g.time * 0.04));
        let rays = (0.12 + 1.15 * comb * comb) * smoothstep(0.18, 0.62, patch_) * 1.5;
        let glow = smoothstep(0.0, 0.025, up) * exp(-up * (3.6 + 1.6 * k)) * rays * (0.95 - 0.2 * k);
        let high = smoothstep(0.02, 0.42, up);
        color += glow * mix(vec3<f32>(0.18, 1.0, 0.52), vec3<f32>(0.62, 0.28, 1.0), high);
        sum += glow;
    }
    if sum > 0.07 {
        let ink = color / max(max(color.r, color.g), color.b);
        return Ink(soft(min(sum * 0.95, 1.0), cell), ink * (0.30 + 0.70 * min(sum * 1.2, 1.0)));
    }
    let rnd = hash3(vec2<f32>(cell) + 0.5);
    if rnd.z > 0.988 {
        let twinkle = 0.55 + 0.45 * sin(g.time * (0.5 + 2.0 * rnd.x) + rnd.y * 30.0);
        return Ink(select(14u, 11u, rnd.x > 0.75), vec3<f32>(0.75, 0.88, 1.0) * twinkle);
    }
    return none();
}

// Drawn on true black: no glow.
fn light(cell: vec2<i32>) -> vec4<f32> {
    return vec4<f32>(0.0);
}
