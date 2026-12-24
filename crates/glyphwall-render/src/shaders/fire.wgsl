// A wide fire at the foot of the screen; sparks drift up into the dark.
fn shade(cell: vec2<u32>, pos: vec2<f32>) -> Ink {
    let uv = (pos - 0.5 * g.viewport) / g.viewport.y;
    let up = 0.5 - uv.y;                // 0 at the bottom, 1 at the top
    let wind = g.parallax.x * 0.12 * up + 0.06 * sin(g.time * 0.4) * up;
    let x = uv.x - wind;
    let t = g.time;

    // Tongues: noise that rises, faster and thinner the higher it gets.
    let sway = noise(vec2<f32>(x * 2.0, up * 2.0 - t * 0.7)) - 0.5;
    let q = vec2<f32>(x * 5.0 + sway * 2.4 * up * 3.0, up * 3.6 - t * 1.7);
    let body = noise(q) * 0.55 + noise(q * vec2<f32>(2.1, 2.0) + vec2<f32>(3.0, -t * 0.9)) * 0.30
        + noise(q * vec2<f32>(4.3, 3.6) + vec2<f32>(9.0, -t * 1.6)) * 0.15;
    let hearth = 0.62 + 0.38 * cos(clamp(x * 1.9, -3.1, 3.1));
    let push = 0.35 * cursor_spot(pos, 0.14) + 0.45 * max(pulses(pos), 0.0);
    let heat = body * 1.35 + 0.42 * hearth - up * (2.1 - 0.75 * hearth) + push;
    if heat > 0.34 {
        let h = clamp((heat - 0.34) / 0.95, 0.0, 1.0);
        var color = mix(vec3<f32>(0.42, 0.04, 0.02), vec3<f32>(1.0, 0.30, 0.04), smoothstep(0.0, 0.30, h));
        color = mix(color, vec3<f32>(1.0, 0.78, 0.26), smoothstep(0.28, 0.62, h));
        color = mix(color, vec3<f32>(1.0, 0.97, 0.80), smoothstep(0.70, 1.0, h));
        return Ink(soft(0.10 + 0.90 * h, cell), color);
    }

    // Sparks: one per tall tile, each on its own winding way.
    for (var i = 0; i < 2; i++) {
        let k = f32(i);
        let lane = vec2<f32>(0.10 + 0.05 * k, 0.42);
        let climb = up - t * (0.10 + 0.05 * k);
        let bent = x + 0.03 * sin(up * 11.0 + t * 1.2 + k * 2.0);
        let id = floor(vec2<f32>(bent, climb) / lane);
        let rnd = hash3(id + 19.0 * k);
        let spot = (id + 0.15 + 0.7 * rnd.xy) * lane;
        let miss = abs(vec2<f32>(bent, climb) - spot);
        let life = 1.0 - smoothstep(0.25, 0.95, up + 0.25 * rnd.z);
        if rnd.z > 0.35 && miss.x < 0.5 * g.cell.x / g.viewport.y && miss.y < 0.5 * g.cell.y / g.viewport.y && life > 0.0 {
            let flicker = 0.6 + 0.4 * sin(t * 9.0 + rnd.x * 40.0);
            return Ink(select(14u, 10u, rnd.y > 0.6), vec3<f32>(1.0, 0.55, 0.16) * (0.25 + 0.75 * life) * flicker);
        }
    }
    let smoke = noise(vec2<f32>(x * 2.4, up * 2.0 - t * 0.22)) * (1.0 - up) - 0.30;
    return Ink(soft(smoke * 0.55, cell), vec3<f32>(0.30, 0.13, 0.10));
}

// Drawn on true black: no glow.
fn light(cell: vec2<i32>) -> vec4<f32> {
    return vec4<f32>(0.0);
}
