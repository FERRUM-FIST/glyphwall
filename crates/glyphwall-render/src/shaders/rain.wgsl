// Falling code. Two depth layers per column; the near one wins.
fn stream(cell: vec2<u32>, layer: f32) -> f32 {
    let rnd = hash3(vec2<f32>(f32(cell.x) + 0.5, layer * 91.7 + 3.0));
    let rows = f32(g.grid.y);
    let tail = mix(10.0, 34.0, rnd.y);
    let speed = mix(7.0, 22.0, rnd.x) * mix(1.0, 0.55, layer);
    let head = (g.time * speed + rnd.z * 977.0) % (rows + tail * (1.4 + rnd.y));
    let behind = floor(head) - f32(cell.y);
    if behind < 0.0 || behind > tail {
        return 0.0;
    }
    if behind < 1.0 {
        return 2.0;
    }
    return pow(1.0 - behind / tail, 1.4);
}

fn shade(cell: vec2<u32>, pos: vec2<f32>) -> Ink {
    let spot = cursor_spot(pos, 0.13);
    // Parallax slides the far layer sideways by whole columns behind the near one.
    let slide = u32(i32(g.grid.x) + i32(round(g.parallax.x * 4.0)));
    let far_cell = vec2<u32>((cell.x + slide) % g.grid.x, cell.y);
    let near = stream(cell, 0.0);
    let far = stream(far_cell, 1.0) * 0.38;
    var light = max(near, far);

    // Impulses knock a bright ring out of the rain.
    for (var i = 0; i < 8; i++) {
        let hit = g.impulses[i];
        if hit.w <= 0.0 || hit.z > 1.6 {
            continue;
        }
        let r = distance(pos, hit.xy) / g.viewport.y - hit.z * 0.32;
        light += hit.w * 0.5 * exp(-r * r * 1800.0) * (1.0 - hit.z / 1.6);
    }
    light += spot * 0.35;
    if light < 0.05 {
        return none();
    }

    let seed = vec2<f32>(cell);
    let churn = floor(g.time * mix(0.4, 6.0, pow(hash(seed + 7.7), 4.0) + spot) + hash(seed) * 31.0);
    let pick = hash(seed + vec2<f32>(churn * 1.7, churn * 3.1));
    // Mostly katakana, some digits.
    var glyph = KANA + min(u32(pick * 1.2 * f32(KANA_COUNT)), KANA_COUNT - 1u);
    if pick > 0.83 {
        glyph = 16u + u32((pick - 0.83) * 58.0);
    }
    if g.letters == 1u {
        // Capitals and small letters, then digits.
        let n = u32(pick * 61.99);
        glyph = select(select(16u + n - 52u, 65u + n - 26u, n < 52u), 33u + n, n < 26u);
    }
    if near >= 2.0 {
        return Ink(glyph, vec3<f32>(0.82, 1.0, 0.88));
    }
    light = min(light, 1.15);
    return Ink(glyph, vec3<f32>(0.10 * light, light, 0.32 * light * light + 0.06));
}

// Drawn on true black: no glow.
fn light(cell: vec2<i32>) -> vec4<f32> {
    return vec4<f32>(0.0);
}
