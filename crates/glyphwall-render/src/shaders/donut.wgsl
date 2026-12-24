// The classic of terminal art: a turning donut, lit from above.
const RING: f32 = 0.255;
const TUBE: f32 = 0.098;

fn donut(p: vec3<f32>) -> f32 {
    return length(vec2<f32>(length(p.xy) - RING, p.z)) - TUBE;
}

fn turn(v: vec2<f32>, a: f32) -> vec2<f32> {
    let c = cos(a);
    let s = sin(a);
    return vec2<f32>(c * v.x - s * v.y, s * v.x + c * v.y);
}

// Undoes the tumbling, which is easier than turning the donut itself.
fn still(p: vec3<f32>, tilt: vec2<f32>) -> vec3<f32> {
    let a = turn(p.yz, tilt.x);
    let b = turn(vec2<f32>(p.x, a.y), tilt.y);
    return vec3<f32>(b.x, a.x, b.y);
}

fn shade(cell: vec2<u32>, pos: vec2<f32>) -> Ink {
    let uv = (pos - 0.5 * g.viewport) / g.viewport.y;
    let size = 1.12 + 0.05 * max(pulses(pos), 0.0);
    let at = uv / size;
    // It rolls around rather than over, so the hole stays in sight.
    let tilt = vec2<f32>(
        0.95 * sin(g.time * 0.61) + g.parallax.y * 0.4,
        0.95 * cos(g.time * 0.47) - g.parallax.x * 0.4,
    );
    if length(at) < RING + TUBE + 0.03 {
        let eye = vec3<f32>(at * 1.0, -1.4);
        let ray = normalize(vec3<f32>(at * 0.12, 1.0));
        var way = 0.9;
        for (var i = 0; i < 44; i++) {
            let gap = donut(still(eye + ray * way, tilt));
            way += gap;
            if gap < 0.003 || way > 2.0 {
                break;
            }
        }
        let hit = eye + ray * way;
        if way < 2.0 && donut(still(hit, tilt)) < 0.012 {
            let e = vec2<f32>(0.004, 0.0);
            let n = normalize(vec3<f32>(
                donut(still(hit + e.xyy, tilt)) - donut(still(hit - e.xyy, tilt)),
                donut(still(hit + e.yxy, tilt)) - donut(still(hit - e.yxy, tilt)),
                donut(still(hit + e.yyx, tilt)) - donut(still(hit - e.yyx, tilt)),
            ));
            let sun = normalize(vec3<f32>(-0.45 + g.parallax.x * 0.5, -0.75 + g.parallax.y * 0.3, -0.55));
            let lit = max(dot(n, sun), 0.0);
            let edge = pow(1.0 - max(-n.z, 0.0), 2.5);
            let shine = pow(max(dot(reflect(-sun, n), vec3<f32>(0.0, 0.0, -1.0)), 0.0), 18.0);
            let v = 0.05 + 0.80 * lit * lit + 0.10 * lit + 0.35 * shine + 0.12 * edge;
            var color = mix(vec3<f32>(0.62, 0.10, 0.42), vec3<f32>(1.0, 0.45, 0.22), smoothstep(0.05, 0.55, lit));
            color = mix(color, vec3<f32>(1.0, 0.90, 0.66), smoothstep(0.55, 1.0, lit + shine));
            color = mix(color, vec3<f32>(0.32, 0.45, 1.0), 0.75 * edge * (1.0 - lit));
            let level = clamp(v, 0.0, 1.0);
            return Ink(select(ramp(level), letter(level, cell), g.letters == 1u), color * (0.42 + 0.58 * level));
        }
    }
    // Faint sums in the background, as if it were being worked out there.
    let row = f32(cell.y);
    let line = hash(vec2<f32>(row, 3.0));
    let along = f32(cell.x) + floor(g.time * (1.0 + 3.0 * line)) * select(-1.0, 1.0, line > 0.5);
    let word = hash(vec2<f32>(floor(along / 9.0), row));
    let near = 0.7 * cursor_spot(pos, 0.12);
    if word > 0.90 - 0.3 * near {
        let digit = 16u + u32(hash(vec2<f32>(along, row)) * 9.99);
        return Ink(digit, vec3<f32>(0.10, 0.12, 0.24) * (0.45 + 0.6 * line + 2.0 * near));
    }
    return none();
}

// Drawn on true black: no glow.
fn light(cell: vec2<i32>) -> vec4<f32> {
    return vec4<f32>(0.0);
}
