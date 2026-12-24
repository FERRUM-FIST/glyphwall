// A dark pool: slow domain-warped currents, random raindrops and rings dragged up by the cursor.
fn ring(pos: vec2<f32>, at: vec2<f32>, age: f32, strength: f32) -> f32 {
    let r = distance(pos, at) / g.viewport.y;
    let front = r - age * 0.34;
    let width = 0.035 + age * 0.03;
    let envelope = exp(-front * front / (width * width)) * exp(-age * 1.1);
    return strength * envelope * cos(front * 95.0 / (1.0 + age * 0.5));
}

fn shade(cell: vec2<u32>, pos: vec2<f32>) -> Ink {
    var wave = 0.0;
    for (var i = 0; i < 8; i++) {
        let hit = g.impulses[i];
        if hit.w > 0.0 {
            wave += ring(pos, hit.xy, hit.z, hit.w * 0.8);
        }
    }
    // Three staggered generators keep the surface alive without input.
    for (var i = 0; i < 3; i++) {
        let phase = g.time / 5.5 + f32(i) / 3.0;
        let where_ = hash3(vec2<f32>(floor(phase), f32(i) * 13.0 + 1.0));
        wave += ring(pos, where_.xy * g.viewport, fract(phase) * 5.5, 0.55 + 0.3 * where_.z);
    }

    let uv = pos / g.viewport.y + g.parallax * 0.02;
    let t = g.time * 0.07;
    let warp = vec2<f32>(noise(uv * 2.1 + t), noise(uv * 2.1 + vec2<f32>(5.2, 1.3) - t));
    let flow = noise(uv * 2.6 + warp * 2.4 + wave * 0.35);
    let caustic = pow(1.0 - abs(2.0 * flow - 1.0), 5.0);

    let height = 0.05 + 0.42 * caustic + 1.05 * wave;
    let level = clamp(height + 0.20 * cursor_spot(pos, 0.10), 0.0, 1.0);
    let deep = vec3<f32>(0.03, 0.20, 0.55);
    let mid = vec3<f32>(0.05, 0.66, 0.90);
    let foam = vec3<f32>(0.88, 1.0, 0.98);
    var color = mix(deep, mid, smoothstep(0.03, 0.45, level));
    color = mix(color, foam, smoothstep(0.45, 0.95, level));
    return Ink(soft(level, cell), color);
}

// Drawn on true black: no glow.
fn light(cell: vec2<i32>) -> vec4<f32> {
    return vec4<f32>(0.0);
}
