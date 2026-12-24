// A city at night in the rain, mirrored in the wet street.
const STREET: f32 = 0.30;

struct House {
    top: f32,       // 0 = no house here
    place: vec2<f32>,
    id: f32,
    side: f32,      // 0..1 across the house
}

// Rows of houses, 0 = nearest.
fn house(x: f32, row: f32) -> House {
    let wide = 0.215 - 0.040 * row;
    let shifted = x + g.parallax.x * (0.035 - 0.011 * row) + row * 0.37;
    let id = floor(shifted / wide) + row * 57.0;
    let side = fract(shifted / wide);
    let tall = 0.04 + 0.13 * row + (0.27 + 0.02 * row) * hash(vec2<f32>(id, 5.0 + row));
    let gap = step(0.10 + 0.24 * hash(vec2<f32>(id, 9.0)), side) * step(side, 0.94);
    return House(tall * gap, vec2<f32>(shifted, row), id, side);
}

fn neon(pick: f32) -> vec3<f32> {
    if pick < 0.34 {
        return vec3<f32>(1.0, 0.16, 0.55);
    }
    return select(vec3<f32>(1.0, 0.62, 0.18), vec3<f32>(0.12, 0.85, 1.0), pick < 0.70);
}

fn city(cell: vec2<u32>, uv: vec2<f32>, size: vec2<f32>) -> Ink {
    let up = STREET - uv.y;
    for (var i = 0; i < 3; i++) {
        let row = f32(i);
        let h = house(uv.x, row);
        if up > h.top || h.top == 0.0 {
            continue;
        }
        let fade = 1.0 - 0.30 * row;
        // A line of light along the roof of some, a sign down the front of others.
        let trait_ = hash(vec2<f32>(h.id, 21.0));
        if up > h.top - 1.1 * size.y {
            let glow = select(0.40, 1.0, trait_ > 0.60);
            return Ink(63u, neon(hash(vec2<f32>(h.id, 33.0))) * glow * fade);
        }
        // Corners, so that every house stands out from the one behind it.
        let left = house(uv.x - size.x, row);
        let right = house(uv.x + size.x, row);
        if left.id != h.id || left.top == 0.0 || right.id != h.id || right.top == 0.0 {
            return Ink(92u, neon(hash(vec2<f32>(h.id, 33.0))) * 0.34 * fade);
        }
        if trait_ < 0.34 && row < 2.0 && abs(h.side - 0.72) < 0.075 && up > h.top * 0.35 && up < h.top * 0.85 {
            let blink = step(0.06, hash(vec2<f32>(h.id, floor(g.time * 7.0))) + step(0.12, trait_));
            let glyph = 33u + u32(hash(vec2<f32>(h.id * 3.0, f32(cell.y))) * 25.99);
            return Ink(glyph, neon(hash(vec2<f32>(h.id, 44.0))) * (0.25 + 0.75 * blink) * fade);
        }
        let pane = vec2<f32>(floor(h.place.x / (2.0 * size.x)), floor(up / (2.0 * size.y)));
        let column = fract(h.place.x / (2.0 * size.x)) < 0.5;
        let floor_ = fract(up / (2.0 * size.y)) < 0.5;
        if column && floor_ {
            // People come home and go to bed: every window changes now and then.
            let rnd = hash3(pane + h.id * 7.0);
            let awake = hash(vec2<f32>(rnd.x * 91.0 + pane.x, floor(g.time * 0.045 + rnd.y * 9.0)));
            if awake > 0.42 {
                let warm = mix(vec3<f32>(1.0, 0.74, 0.34), vec3<f32>(0.55, 0.80, 1.0), step(0.80, rnd.z));
                return Ink(select(26u, 29u, rnd.y > 0.5), warm * (0.55 + 0.45 * rnd.x) * fade);
            }
        }
        // The front itself, barely lit by the street.
        let wall = 0.16 * exp(-up * 7.0) + 0.05 * row;
        return Ink(soft(wall, cell), vec3<f32>(0.20, 0.13, 0.34) * (0.5 + 0.25 * row));
    }
    let haze = 0.42 * exp(-up * 3.2) + 0.05 * noise(vec2<f32>(uv.x * 3.0 + g.time * 0.05, up * 5.0));
    return Ink(soft(haze - 0.06, cell), vec3<f32>(0.42, 0.16, 0.48) * (0.45 + haze));
}

fn shade(cell: vec2<u32>, pos: vec2<f32>) -> Ink {
    let uv = (pos - 0.5 * g.viewport) / g.viewport.y;
    let size = g.cell / g.viewport.y;
    // Rain in front of everything, blown towards the cursor's side.
    let slant = 0.10 + 0.12 * g.parallax.x;
    let lane = floor((uv.x + uv.y * slant) / size.x);
    let rnd = hash3(vec2<f32>(lane, 77.0));
    let fall = fract(uv.y * (0.7 + 0.3 * rnd.x) - g.time * (1.1 + 0.9 * rnd.y) + rnd.z * 7.0);
    let drop = rnd.x > 0.62 && fall > 0.955;

    var ink = none();
    if uv.y < STREET {
        ink = city(cell, uv, size);
    } else {
        // Wet asphalt: the mirror image, stretched and torn by ripples.
        let down = uv.y - STREET;
        let ripple = noise(vec2<f32>(uv.x * 7.0, down * 60.0 - g.time * 1.6)) - 0.5 + 0.6 * pulses(pos);
        let seen = vec2<f32>(uv.x + ripple * (0.012 + 0.09 * down), STREET - down * 1.55);
        ink = city(cell, seen, size);
        ink.color *= (0.75 - 1.6 * down) * (0.55 + 0.9 * hash(vec2<f32>(f32(cell.x), floor(g.time * 5.0) + f32(cell.y))));
        if ink.glyph == 63u || ink.glyph == 29u || ink.glyph == 26u {
            ink.glyph = 94u;
        }
    }
    let lamp = cursor_spot(pos, 0.09);
    ink.color = min(ink.color * (1.0 + 1.2 * lamp), vec3<f32>(1.0));
    if drop && (ink.glyph == BLANK || max(ink.color.r, ink.color.b) < 0.5) {
        return Ink(select(92u, 15u, slant > 0.14), vec3<f32>(0.36, 0.50, 0.66) * (0.35 + 0.35 * rnd.y + lamp));
    }
    return ink;
}

// Drawn on true black: no glow.
fn light(cell: vec2<i32>) -> vec4<f32> {
    return vec4<f32>(0.0);
}
