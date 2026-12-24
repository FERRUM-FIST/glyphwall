// A spiral galaxy, seen at a slant and turning slowly.
fn shade(cell: vec2<u32>, pos: vec2<f32>) -> Ink {
    let uv = (pos - 0.5 * g.viewport) / g.viewport.y + g.parallax * 0.015;
    let c = cos(-0.38);
    let s = sin(-0.38);
    var p = vec2<f32>(c * uv.x - s * uv.y, s * uv.x + c * uv.y);
    p.y /= 0.46 + 0.05 * g.parallax.y;
    let r = max(length(p), 1e-3);
    let a = atan2(p.y, p.x);

    let wave = pulses(pos);
    let wind = log(r) * 3.1 + g.time * 0.11;
    let arms = 0.5 + 0.5 * cos(2.0 * (a - wind) + wave * 1.5);
    let ragged = noise(vec2<f32>(a * 3.0 + 9.0, r * 9.0) + 3.0) * 0.5 + noise(p * 13.0 + 7.0) * 0.5;
    let disc = exp(-r * 3.4) * smoothstep(0.02, 0.10, r);
    let dust = pow(arms, 2.2) * (0.35 + 1.05 * ragged) * disc * 1.75;
    let core = exp(-r * r * 85.0) * 1.1 + exp(-r * 11.0) * 0.55;

    // Stars travel with the disc: the pattern is fixed to the turning arms.
    let spin = a - g.time * 0.05;
    let id = floor(vec2<f32>(spin * r * 58.0, r * 62.0));
    let rnd = hash3(id + 0.5);
    let grain = step(0.86 - 0.20 * arms, rnd.x) * (0.35 + 0.65 * rnd.y) * exp(-r * 1.9) * (0.45 + arms);

    let v = clamp(dust + core + 0.35 * cursor_spot(pos, 0.10) * ragged, 0.0, 1.0);
    if grain > v && grain > 0.10 {
        let color = mix(vec3<f32>(0.60, 0.76, 1.0), vec3<f32>(1.0, 0.62, 0.72), step(0.82, rnd.z));
        return Ink(select(select(14u, 11u, grain > 0.35), 10u, grain > 0.62), color * (0.35 + 0.65 * grain));
    }
    if v > 0.045 {
        var color = mix(vec3<f32>(0.26, 0.28, 0.85), vec3<f32>(0.85, 0.40, 0.88), smoothstep(0.35, 0.75, ragged));
        color = mix(color, vec3<f32>(1.0, 0.88, 0.66), clamp(core * 1.5, 0.0, 1.0));
        return Ink(soft(v, cell), color * (0.35 + 0.65 * v));
    }
    let far = hash3(vec2<f32>(cell) + 0.5);
    if far.z > 0.990 {
        let twinkle = 0.55 + 0.45 * sin(g.time * (0.5 + 2.0 * far.x) + far.y * 30.0);
        return Ink(14u, vec3<f32>(0.70, 0.76, 0.95) * twinkle);
    }
    return none();
}

// Drawn on true black: no glow.
fn light(cell: vec2<i32>) -> vec4<f32> {
    return vec4<f32>(0.0);
}
