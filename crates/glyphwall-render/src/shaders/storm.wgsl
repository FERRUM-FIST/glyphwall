// A thunderstorm over dark hills: heavy cloud, slanting rain and now and then a fork of lightning.
const APART: f32 = 4.5;     // seconds between strikes

fn shade(cell: vec2<u32>, pos: vec2<f32>) -> Ink {
    let uv = (pos - 0.5 * g.viewport) / g.viewport.y;
    let half_width = 0.5 * g.viewport.x / g.viewport.y;
    let warm = 0.6 * cursor_spot(pos, 0.12) + 0.8 * pulses(pos);

    let strike = floor(g.time / APART);
    let since = fract(g.time / APART) * APART;
    let luck = hash3(vec2<f32>(strike, 23.0));
    let origin = (luck.x * 1.6 - 0.8) * half_width;
    // Two quick flickers that die away.
    let flash = exp(-since * 5.0) * (0.65 + 0.35 * cos(since * 38.0));
    let ground = 0.34 - 0.09 * noise(vec2<f32>(uv.x * 3.0 + g.parallax.x * 0.05, 4.0)) - 0.02 * noise(vec2<f32>(uv.x * 17.0, 9.0));

    if uv.y > ground {
        let under = uv.y - ground;
        let v = exp(-under * 26.0) * (0.30 + 0.5 * flash) + warm * 0.3;
        if v > 0.09 {
            return Ink(soft(min(v, 1.0), cell), vec3<f32>(0.34, 0.44, 0.70) * (0.35 + 0.65 * min(v, 1.0)));
        }
        return none();
    }
    // The bolt and one branch of it.
    if since < 0.45 && uv.y > -0.30 {
        let jag = (noise(vec2<f32>(uv.y * 16.0, strike)) - 0.5) * 0.16 + (noise(vec2<f32>(uv.y * 55.0, strike + 3.0)) - 0.5) * 0.04;
        let main_ = abs(uv.x - origin - jag - (uv.y + 0.3) * (luck.y - 0.5) * 0.4);
        let fork = uv.y - (-0.08 + 0.1 * luck.z);
        let side = abs(uv.x - origin - jag - fork * sign(luck.z - 0.5) * 0.9 - (uv.y + 0.3) * (luck.y - 0.5) * 0.4);
        let near = g.cell.x * 0.6 / g.viewport.y;
        if main_ < near || (fork > 0.0 && fork < 0.2 && side < near) {
            return Ink(soft(1.0, cell), vec3<f32>(0.92, 0.94, 1.0) * (0.55 + 0.45 * flash));
        }
    }
    let p = vec2<f32>(uv.x * 2.6 - g.time * 0.05 + g.parallax.x * 0.08, uv.y * 6.0);
    let thick = noise(p) * 0.6 + noise(p * 2.6 + vec2<f32>(g.time * 0.04, 3.0)) * 0.4;
    let cover = smoothstep(-0.10, -0.46, uv.y);
    let lit = exp(-pow((uv.x - origin) * 2.2, 2.0)) * flash;
    let v = smoothstep(0.45, 0.82, thick) * cover * (0.42 + 0.9 * lit) + warm * 0.4;
    // Rain, slanting.
    let slant = vec2<f32>(pos.x + pos.y * 0.28 + g.parallax.x * 14.0, pos.y);
    let column = floor(slant.x / g.cell.x);
    let rnd = hash3(vec2<f32>(column, 71.0));
    let fall = fract((slant.y / g.viewport.y) * 1.7 - g.time * (1.5 + rnd.y) + rnd.z);
    if rnd.x > 0.55 && fall > 0.90 && uv.y > -0.38 {
        let drop = (fall - 0.90) * 10.0;
        return Ink(soft(0.2 + 0.4 * drop, cell), vec3<f32>(0.44, 0.58, 0.84) * (0.25 + 0.45 * drop + 0.3 * flash));
    }
    if v > 0.09 {
        return Ink(soft(min(v, 1.0), cell), mix(vec3<f32>(0.20, 0.24, 0.40), vec3<f32>(0.80, 0.82, 1.0), lit) * (0.45 + 0.55 * min(v, 1.0)));
    }
    return none();
}

// Drawn on true black: no glow.
fn light(cell: vec2<i32>) -> vec4<f32> {
    return vec4<f32>(0.0);
}
