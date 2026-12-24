// Pre-baked .gwall frames.
fn ink_color(word: u32) -> vec3<f32> {
    let value = word >> 16u;
    var color = g.tint.rgb;
    if g.mode == 1u {
        color *= f32(value) / 255.0;
    } else if g.mode == 2u {
        color = vec3<f32>(
            f32(value >> 11u) / 31.0,
            f32((value >> 5u) & 63u) / 63.0,
            f32(value & 31u) / 31.0,
        );
    }
    return color;
}

// Light a cell gives off: colour, and in w how much of it.
fn light(cell: vec2<i32>) -> vec4<f32> {
    let at = vec2<u32>(clamp(cell, vec2<i32>(0), vec2<i32>(g.grid) - 1));
    let word = words[at.y * g.grid.x + at.x];
    let amount = f32((word >> 9u) & 127u) / 127.0;
    // Dense letters glow far more than thin ones, which keeps dark areas dark.
    let spill = g.background.w * amount * sqrt(amount);
    return vec4<f32>(ink_color(word) * spill, spill);
}

fn shade(cell: vec2<u32>, pos: vec2<f32>) -> Ink {
    let word = words[cell.y * g.grid.x + cell.x];
    var color = ink_color(word);
    let lift = cursor_spot(pos, 0.16);
    color = mix(color * (1.0 + 0.5 * lift), vec3<f32>(1.0), 0.25 * lift);
    return Ink(word & 0x1ffu, color);
}
