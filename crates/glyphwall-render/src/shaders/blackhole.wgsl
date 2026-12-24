// A black hole with its bright disk turning round it, seen a little from above.
const HOLE: f32 = 0.125;

fn shade(cell: vec2<u32>, pos: vec2<f32>) -> Ink {
    let uv = (pos - 0.5 * g.viewport) / g.viewport.y + g.parallax * 0.02;
    let r = length(uv);
    let warm = 0.6 * cursor_spot(pos, 0.12) + 0.7 * pulses(pos);

    // The disk, flattened by the slant it is seen at.
    let flat_ = vec2<f32>(uv.x, uv.y * 3.6 + uv.x * 0.45);
    let rd = length(flat_);
    let in_front = flat_.y > 0.0;
    if rd > 0.17 && rd < 0.78 && (in_front || r > HOLE) {
        let turn = atan2(flat_.y, flat_.x) - g.time * 0.55 + rd * 7.0;
        let streak = noise(vec2<f32>(cos(turn), sin(turn)) * 2.4 + rd * 24.0);
        let fade = smoothstep(0.78, 0.30, rd) * smoothstep(0.17, 0.21, rd);
        let v = fade * (0.25 + 1.2 * smoothstep(0.30, 0.80, streak)) + warm * fade;
        if v > 0.12 {
            let hot = smoothstep(0.55, 0.18, rd);
            let color = mix(vec3<f32>(0.85, 0.24, 0.05), vec3<f32>(1.0, 0.92, 0.74), hot);
            return Ink(soft(min(v, 1.0), cell), color * (0.40 + 0.60 * min(v, 1.0)));
        }
    }
    if r < HOLE {
        return none();
    }
    // Light from behind, bent over the top and under the bottom.
    let ring = exp(-pow((r - 0.142) / 0.009, 2.0));
    let arc = exp(-pow((r - 0.185) / 0.035, 2.0)) * smoothstep(0.02, -0.14, uv.y);
    let swirl = noise(vec2<f32>(atan2(uv.y, uv.x) * 5.0 - g.time * 0.9, r * 60.0));
    let halo = ring + arc * (0.35 + 0.8 * swirl) + warm * arc;
    if halo > 0.14 {
        let color = mix(vec3<f32>(0.95, 0.42, 0.10), vec3<f32>(1.0, 0.95, 0.82), ring);
        return Ink(soft(min(halo, 1.0), cell), color * (0.45 + 0.55 * min(halo, 1.0)));
    }
    let rnd = hash3(vec2<f32>(cell) + 0.5);
    if rnd.z > 0.988 - 0.01 * warm {
        let twinkle = 0.45 + 0.45 * sin(g.time * (0.5 + 2.0 * rnd.x) + rnd.y * 30.0);
        return Ink(14u, vec3<f32>(0.70, 0.80, 1.0) * twinkle);
    }
    return none();
}

// Drawn on true black: no glow.
fn light(cell: vec2<i32>) -> vec4<f32> {
    return vec4<f32>(0.0);
}
