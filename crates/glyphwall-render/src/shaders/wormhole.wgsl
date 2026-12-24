// Falling through a tunnel whose walls are covered in text.
fn shade(cell: vec2<u32>, pos: vec2<f32>) -> Ink {
    let uv = (pos - 0.5 * g.viewport) / g.viewport.y;
    let t = g.time;
    let middle = vec2<f32>(0.10 * sin(t * 0.31), 0.07 * cos(t * 0.23)) + g.parallax * vec2<f32>(0.09, 0.06);
    let to = uv - middle * (1.0 - smoothstep(0.0, 0.9, length(uv)));
    let r = max(length(to), 1e-3);
    let far = 0.22 / r;
    let twist = 0.35 * sin(t * 0.13) * far + t * 0.05;
    let around = fract(atan2(to.y, to.x) / 6.2831853 + twist * 0.16 + 1.0);

    // Tiles on the wall; each carries one character along.
    let deep = far * 5.0 + t * 2.6;
    let id = vec2<f32>(floor(around * 56.0), floor(deep));
    let rnd = hash3(id + 0.5);
    let near = smoothstep(0.03, 0.42, r);
    let ring = pow(0.5 + 0.5 * cos(deep * 0.42), 10.0);
    let stripe = step(0.80, hash(vec2<f32>(id.x, 3.0)));
    var v = near * (0.30 + 0.55 * rnd.y) * step(0.50 - 0.25 * stripe, rnd.x);
    v += ring * (0.18 + 0.75 * near) + 0.6 * max(pulses(pos), 0.0) + 0.4 * cursor_spot(pos, 0.12);
    if v < 0.06 {
        return none();
    }
    let hue = 0.5 + 0.5 * sin(deep * 0.21 + around * 6.2831853);
    var color = mix(vec3<f32>(0.10, 0.62, 1.0), vec3<f32>(0.95, 0.20, 0.72), hue);
    color = mix(color, vec3<f32>(0.92, 0.97, 1.0), clamp(ring * near * 0.8 + v * 0.15, 0.0, 1.0));
    var glyph = 33u + u32(rnd.z * 25.99);
    if rnd.z > 0.75 {
        glyph = 16u + u32((rnd.z - 0.75) * 39.99);
    }
    if r < 0.13 {
        glyph = select(14u, 26u, v > 0.4);      // too far away to read
    }
    return Ink(glyph, color * min(0.18 + v, 1.0));
}

// Drawn on true black: no glow.
fn light(cell: vec2<i32>) -> vec4<f32> {
    return vec4<f32>(0.0);
}
