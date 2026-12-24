// Ranges of mountains one behind the other as the sun goes down, birds crossing.

fn ridge(x: f32, seed: f32) -> f32 {
    return noise(vec2<f32>(x * 2.2 + seed, seed)) * 0.65 + noise(vec2<f32>(x * 7.0 + seed, seed + 3.0)) * 0.28
        + noise(vec2<f32>(x * 19.0, seed + 7.0)) * 0.07;
}

fn shade(cell: vec2<u32>, pos: vec2<f32>) -> Ink {
    let uv = (pos - 0.5 * g.viewport) / g.viewport.y;
    let warm = 0.6 * cursor_spot(pos, 0.11) + 0.8 * pulses(pos);

    // Birds, a loose flock drifting across.
    for (var i = 0; i < 5; i++) {
        let n = f32(i);
        let x = fract(g.time * 0.018 + n * 0.031) * 2.4 - 1.2;
        let at = vec2<f32>(x, -0.26 + 0.05 * sin(n * 2.4) + 0.012 * sin(g.time * 0.7 + n));
        let to = uv - at;
        let flap = 0.55 * sin(g.time * 5.0 + n * 1.7);
        if abs(to.x) < 0.022 && abs(to.y + abs(to.x) * flap) < 0.006 {
            return Ink(soft(0.8, cell), vec3<f32>(0.85, 0.70, 0.66));
        }
    }

    // Nearest range first: it hides what is behind it.
    for (var i = 0; i < 4; i++) {
        let far = f32(3 - i);
        let x = uv.x + g.parallax.x * 0.012 * (4.0 - far) + far * 3.1;
        let top = 0.30 - far * 0.095 - ridge(x, far * 11.0 + 2.0) * 0.20;
        let under = uv.y - top;
        if under >= 0.0 {
            let color = mix(vec3<f32>(0.16, 0.30, 0.55), vec3<f32>(1.0, 0.42, 0.34), far / 3.0);
            // Bright along the crest, thinning into the dark of the valley.
            let v = exp(-under * 22.0) * 0.9 + 0.20 * exp(-under * 6.0) * noise(vec2<f32>(x * 40.0, uv.y * 60.0)) + warm * 0.4;
            if v < 0.09 {
                return none();
            }
            return Ink(soft(min(v, 1.0), cell), color * (0.35 + 0.65 * min(v, 1.0)));
        }
    }

    let sun = uv - vec2<f32>(0.22, -0.04) + g.parallax * 0.008;
    let r = length(sun);
    if r < 0.15 {
        let v = 0.95 - 0.3 * smoothstep(-0.15, 0.15, sun.y) + 0.2 * warm;
        return Ink(soft(min(v, 1.0), cell), mix(vec3<f32>(1.0, 0.86, 0.46), vec3<f32>(1.0, 0.30, 0.30), smoothstep(-0.10, 0.12, sun.y)));
    }
    let cloud = noise(vec2<f32>(uv.x * 2.4 - g.time * 0.03, uv.y * 14.0)) * 0.7 + noise(vec2<f32>(uv.x * 7.0 - g.time * 0.06, uv.y * 30.0)) * 0.3;
    let v = smoothstep(0.62, 0.86, cloud) * smoothstep(0.10, -0.20, uv.y) * smoothstep(-0.48, -0.20, uv.y) + warm * 0.4;
    if v > 0.10 {
        return Ink(soft(min(v, 1.0) * 0.7, cell), vec3<f32>(0.95, 0.45, 0.52) * (0.35 + 0.5 * min(v, 1.0)));
    }
    let rnd = hash3(vec2<f32>(cell) + 0.5);
    if rnd.z > 0.992 && uv.y < -0.2 {
        return Ink(14u, vec3<f32>(0.80, 0.82, 1.0) * (0.5 + 0.4 * sin(g.time * (0.6 + rnd.x) + rnd.y * 30.0)));
    }
    return none();
}

// Drawn on true black: no glow.
fn light(cell: vec2<i32>) -> vec4<f32> {
    return vec4<f32>(0.0);
}
