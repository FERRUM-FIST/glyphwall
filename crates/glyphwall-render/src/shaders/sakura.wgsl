// Cherry blossom on a moonlit night, petals drifting down.

// Distance to a branch that thins from `a` to `b`, less its thickness.
fn limb(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>, thick: f32, thin: f32) -> f32 {
    let along = b - a;
    let h = clamp(dot(p - a, along) / dot(along, along), 0.0, 1.0);
    return distance(p, a + along * h) - mix(thick, thin, h);
}

fn bloom(p: vec2<f32>, at: vec2<f32>, size: f32) -> f32 {
    return 1.0 - length((p - at) * vec2<f32>(1.0, 1.25)) / size;
}

fn shade(cell: vec2<u32>, pos: vec2<f32>) -> Ink {
    let uv = (pos - 0.5 * g.viewport) / g.viewport.y;
    let left = -0.5 * g.viewport.x / g.viewport.y;
    let warm = 0.7 * cursor_spot(pos, 0.11) + 0.8 * pulses(pos);

    // Petals in two depths, the nearer ones larger and quicker.
    for (var layer = 0; layer < 2; layer++) {
        let near = f32(layer);
        let scale = 13.0 - 5.0 * near;
        var p = uv * scale + g.parallax * (0.15 + 0.35 * near);
        p += vec2<f32>(-g.time * (0.35 + 0.3 * near), -g.time * (0.55 + 0.45 * near));
        p.x += 0.35 * sin(p.y * 1.3 + g.time);
        let id = floor(p);
        let rnd = hash3(id + 40.0 * near);
        if rnd.x > 0.80 - 0.1 * min(warm, 1.0) {
            let to = fract(p) - 0.25 - 0.5 * rnd.yz;
            let spin = g.time * (1.0 + rnd.y) + rnd.z * 6.0;
            let c = cos(spin);
            let s = sin(spin);
            let q = vec2<f32>(to.x * c - to.y * s, (to.x * s + to.y * c) * 2.2);
            let d = length(q);
            if d < 0.11 + 0.04 * near {
                let v = 0.40 + 0.30 * near + warm;
                return Ink(soft(min(v, 1.0), cell), vec3<f32>(1.0, 0.62, 0.76) * min(v, 1.0));
            }
        }
    }

    let p = uv + g.parallax * 0.015;
    let sway = vec2<f32>(0.0, 0.006 * sin(g.time * 0.8 + p.x * 4.0));
    let b = p - sway * smoothstep(left, 0.2, p.x);
    let tip = left + 1.15;
    var wood = limb(b, vec2<f32>(left, -0.36), vec2<f32>(left + 0.45, -0.22), 0.032, 0.020);
    wood = min(wood, limb(b, vec2<f32>(left + 0.45, -0.22), vec2<f32>(tip - 0.30, -0.25), 0.020, 0.010));
    wood = min(wood, limb(b, vec2<f32>(tip - 0.30, -0.25), vec2<f32>(tip, -0.10), 0.010, 0.003));
    wood = min(wood, limb(b, vec2<f32>(left + 0.34, -0.25), vec2<f32>(left + 0.56, -0.02), 0.014, 0.003));
    wood = min(wood, limb(b, vec2<f32>(left + 0.70, -0.24), vec2<f32>(left + 0.92, -0.40), 0.010, 0.002));
    var flower = bloom(b, vec2<f32>(left + 0.10, -0.35), 0.14);
    flower = max(flower, bloom(b, vec2<f32>(left + 0.47, -0.27), 0.13));
    flower = max(flower, bloom(b, vec2<f32>(left + 0.57, -0.01), 0.11));
    flower = max(flower, bloom(b, vec2<f32>(left + 0.92, -0.40), 0.12));
    flower = max(flower, bloom(b, vec2<f32>(tip - 0.28, -0.22), 0.10));
    flower = max(flower, bloom(b, vec2<f32>(tip, -0.09), 0.09));
    if flower > 0.0 {
        let clump = noise(b * 46.0) * 0.65 + noise(b * 110.0) * 0.35;
        let v = smoothstep(0.26, 0.66, clump) * (0.45 + flower) + warm * 0.5;
        if v > 0.30 {
            let color = mix(vec3<f32>(0.80, 0.30, 0.52), vec3<f32>(1.0, 0.86, 0.90), smoothstep(0.55, 0.85, clump));
            return Ink(soft(min(v, 1.0), cell), color);
        }
    }
    if wood < 0.0 {
        return Ink(soft(0.55 + 0.25 * noise(b * 90.0), cell), vec3<f32>(0.52, 0.34, 0.34));
    }

    let moon = p - vec2<f32>(0.46, -0.14);
    let r = length(moon);
    if r < 0.17 {
        let marks = smoothstep(0.45, 0.75, noise(moon * 14.0 + 2.0));
        let v = 0.85 - 0.35 * marks + 0.2 * warm;
        return Ink(soft(min(v, 1.0), cell), vec3<f32>(1.0, 0.90, 0.86) * (0.55 + 0.4 * v));
    }
    let rnd = hash3(vec2<f32>(cell) + 0.5);
    if rnd.z > 0.993 {
        return Ink(14u, vec3<f32>(0.70, 0.72, 0.95) * (0.5 + 0.4 * sin(g.time * (0.6 + rnd.x) + rnd.y * 30.0)));
    }
    return none();
}

// Drawn on true black: no glow.
fn light(cell: vec2<i32>) -> vec4<f32> {
    return vec4<f32>(0.0);
}
