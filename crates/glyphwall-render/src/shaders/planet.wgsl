// A planet with seas, land, clouds and cities on its night side.
const SIZE: f32 = 0.37;

fn patches(n: vec3<f32>, scale: f32, seed: f32) -> f32 {
    let p = n * scale + seed;
    return (noise(p.xy) + noise(p.yz + 17.0) + noise(p.zx + 31.0)) / 3.0;
}

fn spin(n: vec3<f32>, a: f32) -> vec3<f32> {
    return vec3<f32>(cos(a) * n.x + sin(a) * n.z, n.y, cos(a) * n.z - sin(a) * n.x);
}

fn shade(cell: vec2<u32>, pos: vec2<f32>) -> Ink {
    let uv = (pos - 0.5 * g.viewport) / g.viewport.y;
    let at = (uv + g.parallax * 0.012) / SIZE;
    let r = length(at);
    let sun = normalize(vec3<f32>(-0.72 + 0.25 * g.parallax.x, -0.38, -0.50));
    if r < 1.0 {
        let n = vec3<f32>(at, -sqrt(1.0 - r * r));
        // Its axis leans a little.
        let lean = vec3<f32>(0.93 * n.x - 0.37 * n.y, 0.37 * n.x + 0.93 * n.y, n.z);
        let ground = spin(lean, g.time * 0.07);
        let sky = spin(lean, g.time * 0.10);
        let height = patches(ground, 2.1, 5.0) * 0.62 + patches(ground, 5.2, 11.0) * 0.28 + patches(ground, 12.0, 2.0) * 0.10;
        let land = smoothstep(0.495, 0.515, height);
        let cloud = smoothstep(0.53, 0.66, patches(sky, 3.3, 23.0) * 0.6 + patches(sky, 8.0, 41.0) * 0.4 + 0.05 * pulses(pos));
        let polar = smoothstep(0.84, 0.92, abs(lean.y) + 0.08 * (height - 0.5));
        let day = dot(n, sun);
        let lit = smoothstep(-0.12, 0.55, day) + 0.25 * cursor_spot(pos, 0.1);
        let air = pow(r, 7.0);

        if day < 0.02 && land > 0.5 && cloud < 0.4 {
            let town = hash(floor(vec2<f32>(atan2(ground.z, ground.x) * 34.0, ground.y * 38.0)));
            if town > 0.80 {
                return Ink(select(14u, 26u, town > 0.93), vec3<f32>(1.0, 0.70, 0.30) * (0.45 + 0.5 * smoothstep(0.02, -0.25, day)));
            }
        }
        var color = mix(vec3<f32>(0.06, 0.34, 0.86), vec3<f32>(0.30, 0.72, 0.30), land);
        color = mix(color, vec3<f32>(0.80, 0.62, 0.34), land * smoothstep(0.55, 0.62, height));
        color = mix(color, vec3<f32>(0.95, 0.98, 1.0), max(cloud * 0.92, polar));
        color = mix(color, vec3<f32>(0.40, 0.72, 1.0), 0.6 * air);
        let tone = mix(0.34, 0.60, land) + 0.45 * max(cloud, polar);
        let v = clamp(tone * lit + 0.12 * air * lit, 0.0, 1.0);
        if v < 0.05 {
            return none();
        }
        return Ink(soft(v, cell), color * (0.35 + 0.65 * min(lit, 1.0)));
    }
    // Air above the edge, brightest where the sun stands.
    let toward = 0.5 + 0.5 * dot(at / r, normalize(sun.xy));
    let halo = exp(-(r - 1.0) * 13.0) * toward * toward * 0.75;
    if halo > 0.05 {
        return Ink(soft(halo, cell), vec3<f32>(0.22, 0.55, 1.0) * (0.30 + 0.70 * halo));
    }
    let rnd = hash3(vec2<f32>(cell) + 0.5);
    if rnd.z > 0.985 {
        let twinkle = 0.55 + 0.45 * sin(g.time * (0.5 + 2.0 * rnd.x) + rnd.y * 30.0);
        return Ink(select(14u, 11u, rnd.x > 0.8), vec3<f32>(0.80, 0.86, 1.0) * twinkle);
    }
    return none();
}

// Drawn on true black: no glow.
fn light(cell: vec2<i32>) -> vec4<f32> {
    return vec4<f32>(0.0);
}
