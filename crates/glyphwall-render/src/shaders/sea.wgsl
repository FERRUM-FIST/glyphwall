// A full moon over a slow sea, with its light broken up by the waves.
const SEA: f32 = 0.05;
const MOON: vec2<f32> = vec2<f32>(0.26, -0.23);

fn shade(cell: vec2<u32>, pos: vec2<f32>) -> Ink {
    let uv = (pos - 0.5 * g.viewport) / g.viewport.y;
    let moon = MOON - g.parallax * 0.012;
    if uv.y < SEA {
        let to = uv - moon;
        let r = length(to);
        if r < 0.125 {
            let marks = noise(to * 17.0 + 3.0) * 0.6 + noise(to * 38.0 + 11.0) * 0.4;
            let round = sqrt(1.0 - r * r / 0.0157);
            let v = (0.62 + 0.38 * round) * (1.0 - 0.50 * smoothstep(0.42, 0.72, marks));
            return Ink(soft(v, cell), mix(vec3<f32>(0.62, 0.68, 0.80), vec3<f32>(1.0, 0.96, 0.84), v));
        }
        // Thin clouds that light up when they pass the moon.
        let p = vec2<f32>(uv.x * 1.6 - g.time * 0.018, uv.y * 7.0);
        let cloud = noise(p) * 0.6 + noise(p * 2.7 + 5.0) * 0.4;
        let halo = exp(-(r - 0.125) * 5.0);
        // The sky right around the moon stays dark, which is what makes it shine.
        let v = smoothstep(0.56, 0.86, cloud) * (0.10 + 0.24 * halo) * smoothstep(0.125, 0.20, r) + 0.25 * cursor_spot(pos, 0.1);
        if v > 0.05 {
            return Ink(soft(v, cell), mix(vec3<f32>(0.22, 0.32, 0.55), vec3<f32>(0.85, 0.88, 0.95), min(v * 1.4, 1.0)));
        }
        let rnd = hash3(vec2<f32>(cell) + 0.5);
        if rnd.z > 0.989 {
            let twinkle = 0.55 + 0.45 * sin(g.time * (0.5 + 2.0 * rnd.x) + rnd.y * 30.0);
            return Ink(14u, vec3<f32>(0.75, 0.84, 1.0) * twinkle);
        }
        return none();
    }

    // Distance grows towards the horizon, so waves get longer and slower towards the viewer.
    let depth = uv.y - SEA + 0.012;
    let away = 0.10 / depth;
    let x = (uv.x + g.parallax.x * 0.03 * depth) / (0.25 + depth * 2.2);
    let swell = noise(vec2<f32>(x * 3.0 + g.time * 0.10, away * 6.0 + g.time * 0.55));
    let chop = noise(vec2<f32>(x * 15.0 - g.time * 0.35, away * 17.0 + g.time * 1.3));
    let wave = swell * 0.55 + chop * 0.45 + 0.5 * pulses(pos);
    let across = (uv.x - moon.x) / (0.035 + depth * 0.42);
    let path = exp(-across * across);
    let glint = smoothstep(0.52 - 0.14 * path, 0.72 - 0.10 * path, wave);
    let v = glint * (0.22 + 0.78 * path) + 0.2 * cursor_spot(pos, 0.1) * wave;
    if v < 0.045 {
        return none();
    }
    let color = mix(vec3<f32>(0.10, 0.30, 0.52), vec3<f32>(1.0, 0.94, 0.80), clamp(path * glint * 1.3, 0.0, 1.0));
    var glyph = 13u;                                    // '-'
    if v > 0.30 { glyph = 94u; }                        // '~'
    if v > 0.62 { glyph = 29u; }                        // '='
    return Ink(glyph, color * (0.40 + 0.60 * v));
}

// Drawn on true black: no glow.
fn light(cell: vec2<i32>) -> vec4<f32> {
    return vec4<f32>(0.0);
}
