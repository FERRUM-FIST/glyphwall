// Rain running down a window at night, the lights of the town out of focus behind it.

fn shade(cell: vec2<u32>, pos: vec2<f32>) -> Ink {
    let uv = (pos - 0.5 * g.viewport) / g.viewport.y;
    let half_width = 0.5 * g.viewport.x / g.viewport.y;
    let warm = 0.6 * cursor_spot(pos, 0.12) + 0.8 * pulses(pos);

    // Drops run down in lanes, halting now and then, and leave a wet track.
    let lane = floor(pos.x / (g.cell.x * 3.0));
    let pick = hash3(vec2<f32>(lane, 17.0));
    if pick.x > 0.35 && floor(pos.x / g.cell.x) == lane * 3.0 + 1.0 {
        let span = 1.6 + pick.z;
        let t = g.time * (0.10 + 0.14 * pick.y) + pick.z * 7.0;
        let run = t + 0.055 * sin(t * 9.0 + pick.y * 6.0);
        let head = fract(run) * span - 0.8;
        let behind = head - uv.y;
        if abs(behind) < 0.012 {
            return Ink(soft(1.0, cell), vec3<f32>(0.86, 0.94, 1.0));
        }
        if behind > 0.0 && behind < 0.34 {
            let v = 1.0 - behind / 0.34;
            if hash(vec2<f32>(cell)) < 0.3 + 0.7 * v {
                return Ink(soft(0.15 + 0.5 * v, cell), vec3<f32>(0.46, 0.66, 0.90) * (0.30 + 0.70 * v));
            }
        }
    }
    let rnd = hash3(vec2<f32>(cell) + 0.5);
    if rnd.z > 0.982 {
        let shine = 0.30 + 0.25 * sin(g.time * (0.3 + rnd.x) + rnd.y * 30.0) + warm;
        return Ink(select(14u, 79u, rnd.x > 0.7), vec3<f32>(0.60, 0.76, 0.95) * min(shine, 1.0));
    }

    // The lights: soft discs low on the glass, swelling and fading.
    var sum = vec3<f32>(0.0);
    var most = 0.0;
    for (var i = 0; i < 16; i++) {
        let seed = hash3(vec2<f32>(f32(i) * 7.3, 3.0));
        let at = vec2<f32>((seed.x * 2.0 - 1.0) * half_width, 0.04 + 0.40 * seed.y) - g.parallax * (0.01 + 0.02 * seed.z);
        let radius = 0.035 + 0.055 * seed.z;
        let d = distance(uv, at) / radius;
        if d < 1.0 {
            let beat = 0.62 + 0.38 * sin(g.time * (0.25 + 0.6 * seed.y) + seed.x * 20.0);
            let v = (1.0 - smoothstep(0.55, 1.0, d)) * beat;
            var color = vec3<f32>(1.0, 0.66, 0.24);
            if seed.z > 0.68 {
                color = vec3<f32>(1.0, 0.30, 0.40);
            } else if seed.z < 0.30 {
                color = vec3<f32>(0.30, 0.72, 1.0);
            }
            sum += color * v;
            most = max(most, v);
        }
    }
    let v = min(most + warm * 0.4, 1.0);
    if v > 0.08 {
        return Ink(soft(v * 0.8, cell), min(sum / max(most, 0.01), vec3<f32>(1.0)) * (0.25 + 0.55 * v));
    }
    if warm > 0.2 {
        return Ink(soft(warm * 0.6, cell), vec3<f32>(0.55, 0.75, 1.0) * min(warm, 1.0));
    }
    return none();
}

// Drawn on true black: no glow.
fn light(cell: vec2<i32>) -> vec4<f32> {
    return vec4<f32>(0.0);
}
