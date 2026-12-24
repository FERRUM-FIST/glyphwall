// Shared by every wallpaper. Each scene appends one function:
//     fn shade(cell: vec2<u32>, pos: vec2<f32>) -> Ink
//     fn light(cell: vec2<i32>) -> vec4<f32>
// which run in the vertex stage, per cell; the fragment stage is a single atlas fetch.

struct Globals {
    viewport: vec2<f32>,
    cell: vec2<f32>,        // cell size in pixels, possibly fractional
    origin: vec2<f32>,      // top-left of the grid in pixels
    cursor: vec2<f32>,      // smoothed cursor, output-local pixels
    parallax: vec2<f32>,    // cursor offset from the centre, -1..1
    glow: f32,
    time: f32,
    grid: vec2<u32>,
    atlas_cell: vec2<u32>,
    atlas_cols: u32,
    mode: u32,
    letters: u32,           // 1 = draw soft tones with letters, 0 = with Braille dots
    effect: u32,            // upper half: kind, lower half: progress; 0 = plain picture
    tint: vec4<f32>,        // a = 1 replaces the scene's own palette
    background: vec4<f32>,  // a = strength of the glow around characters
    impulses: array<vec4<f32>, 8>,  // x, y, age, strength
    mouse_color: vec4<f32>,         // a = 1: chosen
    effect_color: vec4<f32>,        // a = 1: chosen
    touch: vec4<u32>,               // x = mouse effect, y = 1: no repeats
    trail: array<vec4<f32>, 8>,     // as impulses, newest first
}

@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var<storage, read> words: array<u32>;
@group(0) @binding(2) var atlas: texture_2d<f32>;

struct Ink {
    glyph: u32,
    color: vec3<f32>,
}

const BLANK: u32 = 0u;
const BLOCK: u32 = 95u;     // U+2580
const BRAILLE: u32 = 127u;  // U+2800
const KANA: u32 = 383u;     // U+FF66
const KANA_COUNT: u32 = 56u;

fn none() -> Ink {
    return Ink(BLANK, vec3<f32>(0.0));
}

// " .:-=+*#%@"
fn ramp(v: f32) -> u32 {
    switch u32(clamp(v, 0.0, 1.0) * 9.0 + 0.5) {
        case 0u: { return 0u; }
        case 1u: { return 14u; }
        case 2u: { return 26u; }
        case 3u: { return 13u; }
        case 4u: { return 29u; }
        case 5u: { return 11u; }
        case 6u: { return 10u; }
        case 7u: { return 3u; }
        case 8u: { return 5u; }
        default: { return 32u; }
    }
}

fn bayer2(x: u32, y: u32) -> u32 {
    return 2u * (x ^ y) + y;
}

// Tone as a Braille pattern: ordered dithering at eight dots per cell keeps soft gradients soft.
fn dots(v: f32, cell: vec2<u32>) -> u32 {
    var mask = 0u;
    for (var i = 0u; i < 8u; i++) {
        let dot = vec2<u32>(i & 1u, i >> 1u);
        let p = cell * vec2<u32>(2u, 4u) + dot;
        let level = 4u * bayer2(p.x & 1u, p.y & 1u) + bayer2((p.x >> 1u) & 1u, (p.y >> 1u) & 1u);
        if v > (f32(level) + 0.5) / 16.0 {
            mask |= 1u << select(dot.y + 3u * dot.x, 6u + dot.x, dot.y == 3u);
        }
    }
    return BRAILLE + mask;
}

// Letters by density: " .,:;+Lcxsoeahk4UwqDR8NQM@"
fn letter(v: f32, cell: vec2<u32>) -> u32 {
    var glyphs = array<u32, 24>(
        0u, 14u, 12u, 26u, 27u, 11u, 44u, 67u, 88u, 83u, 79u, 69u,
        65u, 72u, 75u, 20u, 53u, 87u, 81u, 36u, 50u, 24u, 46u, 32u,
    );
    // Half a step of ordered dithering hides the seams between neighbouring letters.
    let level = 4u * bayer2(cell.x & 1u, cell.y & 1u) + bayer2((cell.x >> 1u) & 1u, (cell.y >> 1u) & 1u);
    let step = clamp(v, 0.0, 1.0) * 22.5 + (f32(level) + 0.5) / 16.0;
    return glyphs[min(u32(step), 23u)];
}

// A soft tone in the chosen style.
fn soft(v: f32, cell: vec2<u32>) -> u32 {
    if g.letters == 1u {
        return letter(v, cell);
    }
    return dots(v, cell);
}

fn hash(p: vec2<f32>) -> f32 {
    var q = fract(vec3<f32>(p.xyx) * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

fn hash3(p: vec2<f32>) -> vec3<f32> {
    var q = fract(vec3<f32>(p.xyx) * vec3<f32>(0.1031, 0.1030, 0.0973));
    q += dot(q, q.yxz + 33.33);
    return fract((q.xxy + q.yzz) * q.zyx);
}

fn noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let top = mix(hash(i), hash(i + vec2<f32>(1.0, 0.0)), u.x);
    let bottom = mix(hash(i + vec2<f32>(0.0, 1.0)), hash(i + vec2<f32>(1.0, 1.0)), u.x);
    return mix(top, bottom, u.y);
}

// Soft spot around the cursor, 0..1.
fn cursor_spot(pos: vec2<f32>, radius: f32) -> f32 {
    let d = (pos - g.cursor) / (radius * g.viewport.y);
    return g.glow * exp(-dot(d, d));
}

// Rings that quick movements of the cursor leave behind.
fn pulses(pos: vec2<f32>) -> f32 {
    var sum = 0.0;
    for (var i = 0; i < 8; i++) {
        let hit = g.impulses[i];
        if hit.w > 0.0 && hit.z < 2.0 {
            let r = distance(pos, hit.xy) / g.viewport.y - hit.z * 0.40;
            sum += hit.w * exp(-r * r * 420.0) * (1.0 - hit.z * 0.5);
        }
    }
    return sum;
}

// ---- breaking apart and rebuilding ----

const SCRAMBLE: u32 = 1u;
const FALL: u32 = 2u;
const SLIDE: u32 = 3u;
const BURN: u32 = 4u;
// Rows per piece of falling text.
const PIECE: f32 = 9.0;

fn flame(heat: f32) -> vec3<f32> {
    if g.effect_color.a > 0.5 {
        // The tips turn pale.
        return mix(g.effect_color.rgb * heat, vec3<f32>(1.0), 0.6 * max(heat - 0.7, 0.0));
    }
    if g.mode != 2u {
        return g.tint.rgb * heat;
    }
    // Deep red to bright red; only the very tips glow orange.
    return clamp(vec3<f32>(1.5 * heat + 0.2, 1.3 * heat - 0.75, 1.0 * heat - 0.7), vec3<f32>(0.0), vec3<f32>(1.0));
}

// Colours of a screen full of loose text: warm and cold bands that drift across.
fn field(at: vec2<f32>, size: vec2<f32>) -> vec3<f32> {
    if g.effect_color.a > 0.5 {
        return g.effect_color.rgb;
    }
    if g.mode != 2u {
        return g.tint.rgb;
    }
    let along = (at.x / size.x + at.y / size.y) * 2.2 - g.time * 0.35;
    let wave = noise(vec2<f32>(along * 1.6, (at.x / size.x - at.y / size.y) * 1.2 + 3.0));
    return mix(vec3<f32>(0.16, 0.36, 1.0), vec3<f32>(1.0, 0.55, 0.22), smoothstep(0.42, 0.62, wave));
}

struct Moved {
    ink: Ink,
    from_cell: vec2<i32>,   // where the picture for this cell comes from
    light: f32,             // 0 = no glow
}

fn gone() -> Moved {
    return Moved(none(), vec2<i32>(0), 0.0);
}

// The scene's ink for a cell, taken from wherever the running effect has moved it.
fn moving(cell: vec2<u32>) -> Moved {
    let at = vec2<f32>(cell);
    let size = vec2<f32>(g.grid);
    let kind = g.effect >> 16u;
    let run = f32(g.effect & 0xffffu) / 65535.0;
    // The first half takes the picture apart, the second half puts it back together.
    let leaving = run < 0.5;
    let t = fract(run * 2.0);
    // 0 = whole, 1 = gone, whichever way it is going.
    let apart = select(1.0 - t, t, leaving);
    let beat = floor(g.time * 10.0);

    var source = at;
    var loose = 0.0;        // share of letters replaced by random ones
    var brightness = 1.0;
    switch kind {
        case SCRAMBLE: {
            // A ragged front sweeps across. Behind it every cell churns through random letters, the
            // whole screen is text, until the picture settles out of it again.
            let sweep = t * 1.5 - 0.1 - 0.62 * at.x / size.x - 0.26 * at.y / size.y - 0.3 * hash(at);
            if (sweep > 0.0) == leaving {
                let pace = 4.0 + floor(8.0 * hash(at + 31.0));
                let glyph = 1u + u32(hash(at * 1.7 + floor(g.time * pace)) * 93.99);
                let shimmer = 0.3 + 0.7 * hash(at * 2.3 + floor(g.time * pace * 0.5));
                return Moved(Ink(glyph, field(at, size) * shimmer), vec2<i32>(0), 0.0);
            }
            // A bright edge where text turns into picture.
            brightness = 1.0 + exp(-abs(sweep) * 40.0) * step(0.001, apart);
            loose = 0.5 * exp(-abs(sweep) * 25.0) * step(0.001, apart);
        }
        case FALL: {
            // Each column tears into short pieces that let go one by one and fall as streaks.
            let own = floor(at.y / PIECE);
            let ahead = select(1.0, -1.0, leaving);
            var covered = false;
            for (var k = 0.0; k <= size.y / PIECE + 1.0; k += 1.0) {
                let piece = own + ahead * k;
                let start = 0.62 * hash(vec2<f32>(at.x, piece * 3.1 + 5.0));
                let u = clamp((apart - start) / (1.0 - 0.62), 0.0, 1.0);
                let way = u * u * size.y * 1.3;
                let place = at.y + ahead * way - piece * PIECE;
                let tail = min(way, 16.0);
                if way >= 1.0 && place >= -tail && place < PIECE {
                    covered = true;
                    source.y = piece * PIECE + max(floor(place), 0.0);
                    let faded = clamp(-place / 16.0, 0.0, 1.0);
                    brightness = select(1.35, 0.9 * (1.0 - faded), place < 0.0);
                    loose = select(0.25, 0.8, place < 0.0);
                    break;
                }
                if k == 0.0 && way < 1.0 {
                    covered = true;     // still standing, unless a streak passes in front
                }
            }
            if !covered || source.y < 0.0 {
                return gone();
            }
        }
        case SLIDE: {
            if leaving {
                // The picture runs out through the middle like water: narrower, faster, gone.
                let sag = apart * apart;
                let middle = 0.5 * size.x;
                let narrow = mix(1.0, 0.05, smoothstep(0.0, 0.85, apart + 0.25 * apart * at.y / size.y));
                let wobble = sin(at.y * 0.25 - g.time * 9.0) * 1.5 * apart;
                source.x = middle + (at.x + wobble - middle) / narrow;
                source.y = at.y - sag * sag * size.y * 1.35;
                loose = 0.35 * apart;
            } else {
                // Slices of it flash up beside their place and snap together.
                let row = floor(at.y / 2.0);
                let start = 0.55 * hash(vec2<f32>(row, 2.0));
                let u = clamp((t - start) / 0.4, 0.0, 1.0);
                let side = hash(vec2<f32>(row, 7.0) + floor(t * 9.0)) - 0.5;
                let off = 1.0 - u;
                if t < start || hash(vec2<f32>(row, beat)) > 0.35 + u {
                    return gone();
                }
                source.x -= round(side * off * off * size.x * 0.55);
                loose = 0.3 * off;
                brightness = 1.0 + 0.4 * off;
            }
        }
        case BURN: {
            // A thin rippling line of flames runs down, taking the picture along or leaving it behind.
            let x = at.x / size.x;
            let ripple = 0.045 * sin(x * 17.0 + g.time * 2.6) + 0.03 * sin(x * 41.0 - g.time * 3.7);
            let front = t * 1.45 - 0.1 + ripple - at.y / size.y;
            let spike = noise(vec2<f32>(at.x * 0.6, g.time * 3.0)) * hash(vec2<f32>(at.x, floor(g.time * 6.0)));
            let heat = 1.0 - front / (0.03 + 0.26 * spike);
            if front > 0.0 && heat > 0.0 {
                let tongue = letter(0.3 + 0.7 * heat * (0.55 + 0.45 * hash(at + beat)), cell);
                return Moved(Ink(tongue, flame(heat)), vec2<i32>(0), 0.0);
            }
            if (front > 0.0) == leaving {
                return gone();
            }
            // The picture is still hot where the fire has just been.
            brightness = 1.0 + 0.8 * exp(-abs(front) * 14.0) * step(0.001, apart);
        }
        default: {}
    }
    source = round(source);
    if any(source < vec2<f32>(0.0)) || any(source >= size) {
        return gone();
    }
    let place = vec2<u32>(source);
    var ink = shade(place, g.origin + (source + 0.5) * g.cell);
    if loose > 0.0 && ink.glyph != BLANK && hash(at + beat * 5.3) < loose {
        ink.glyph = 1u + u32(hash(at * 1.7 + beat) * 93.99);
    }
    ink.color = min(ink.color * brightness, vec3<f32>(1.0));
    if g.effect_color.a > 0.5 && kind != 0u {
        // What is on the move takes the chosen colour and gives it back when it settles.
        let peak = max(ink.color.r, max(ink.color.g, ink.color.b));
        ink.color = mix(ink.color, g.effect_color.rgb * peak, min(apart * 4.0, 1.0));
    }
    return Moved(ink, vec2<i32>(place), min(brightness, 1.0));
}

// ---- the mouse pointer ----

const M_ALL: u32 = 1u;
const M_SPOTLIGHT: u32 = 2u;
const M_RIPPLES: u32 = 3u;
const M_TRAIL: u32 = 4u;
const M_SCATTER: u32 = 5u;

// Light along the way the pointer came, thinner and fainter towards its old end.
fn trail_at(pos: vec2<f32>) -> f32 {
    var best = 0.0;
    for (var i = 0; i < 7; i++) {
        let a = g.trail[i];
        let b = g.trail[i + 1];
        if a.w <= 0.0 || b.w <= 0.0 || b.z - a.z > 0.5 || b.z > 1.0 {
            continue;
        }
        let along = b.xy - a.xy;
        let h = clamp(dot(pos - a.xy, along) / max(dot(along, along), 1.0), 0.0, 1.0);
        let young = 1.0 - clamp(mix(a.z, b.z, h), 0.0, 1.0);
        let wide = (0.012 + 0.038 * young) * g.viewport.y;
        let d = distance(pos, a.xy + along * h) / wide;
        best = max(best, young * exp(-d * d));
    }
    return best;
}

// Draws the chosen effect over whatever the wallpaper put into this cell.
fn touched(ink: Ink, cell: vec2<u32>) -> Ink {
    let kind = g.touch.x;
    // "Everything" in its own colours is what each wallpaper does by itself.
    if kind == 0u || kind > M_SCATTER || (kind == M_ALL && g.mouse_color.a < 0.5) {
        return ink;
    }
    let pos = g.origin + (vec2<f32>(cell) + 0.5) * g.cell;
    var amount = 0.0;
    switch kind {
        case M_ALL: { amount = max(cursor_spot(pos, 0.13), pulses(pos)); }
        case M_SPOTLIGHT: { amount = 1.3 * cursor_spot(pos, 0.17); }
        case M_RIPPLES: { amount = pulses(pos); }
        case M_TRAIL: { amount = 1.3 * trail_at(pos); }
        case M_SCATTER: {
            let head = g.trail[0];
            let d = (pos - head.xy) / (0.13 * g.viewport.y);
            amount = head.w * exp(-dot(d, d));
        }
        default: {}
    }
    amount = clamp(amount, 0.0, 1.0);
    if amount < 0.04 {
        return ink;
    }
    var out = ink;
    let peak = max(ink.color.r, max(ink.color.g, ink.color.b));
    let own = mix(ink.color, vec3<f32>(1.0), 0.35);
    let chosen = select(select(own, vec3<f32>(0.62, 0.80, 1.0), ink.glyph == BLANK), g.mouse_color.rgb, g.mouse_color.a > 0.5);
    let at = vec2<f32>(cell);
    if kind == M_SCATTER {
        let beat = floor(g.time * 12.0);
        if hash(at + beat * 0.37) < amount {
            out.glyph = 1u + u32(hash(at * 1.7 + beat) * 93.99);
            out.color = chosen * (0.45 + 0.55 * hash(at + beat));
        }
        return out;
    }
    if ink.glyph == BLANK {
        // Empty places light up too, so the effect shows on black.
        if amount > 0.08 + 0.3 * hash(at) {
            out.glyph = soft(0.3 + 0.7 * amount, cell);
            out.color = chosen * (0.55 + 0.45 * amount);
        }
        return out;
    }
    out.color = min(mix(ink.color, chosen * max(peak, amount), min(amount * 1.4, 1.0)) * (1.0 + 0.5 * amount), vec3<f32>(1.0));
    return out;
}

struct VertexOut {
    @builtin(position) position: vec4<f32>,
    @location(0) texel: vec2<f32>,
    @location(1) @interpolate(flat) slot: vec2<u32>,
    @location(2) @interpolate(flat) color: vec3<f32>,
    @location(3) glow: vec4<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) vertex: u32, @builtin(instance_index) instance: u32) -> VertexOut {
    var out: VertexOut;
    let cell = vec2<u32>(instance % g.grid.x, instance / g.grid.x);
    let corner = vec2<f32>(f32(vertex & 1u), f32(vertex >> 1u));
    let moved = moving(cell);
    var ink = moved.ink;
    if g.tint.a > 0.5 {
        ink.color = g.tint.rgb * max(ink.color.r, max(ink.color.g, ink.color.b));
    }
    ink = touched(ink, cell);
    // Averaged over the four cells that meet at this corner, so it blends smoothly.
    if moved.light > 0.0 && g.background.w > 0.0 {
        let at = moved.from_cell + vec2<i32>(corner);
        out.glow = 0.25 * moved.light * (light(at) + light(at - vec2<i32>(1, 0))
            + light(at - vec2<i32>(0, 1)) + light(at - vec2<i32>(1, 1)));
    }
    let dark = moved.light == 0.0 || g.background.w == 0.0;
    if dark && (ink.glyph == BLANK || ink.glyph == BRAILLE) {
        // Degenerate quad: blank cells never reach the rasteriser.
        out.position = vec4<f32>(2.0, 2.0, 0.0, 1.0);
        return out;
    }
    // Snap both edges to whole pixels: neighbours share them, so blocks tile without seams.
    let px = round(g.origin + (vec2<f32>(cell) + corner) * g.cell);
    let ndc = px / g.viewport * 2.0 - 1.0;
    out.position = vec4<f32>(ndc.x, -ndc.y, 0.0, 1.0);
    out.texel = corner * vec2<f32>(g.atlas_cell);
    out.slot = vec2<u32>(ink.glyph % g.atlas_cols, ink.glyph / g.atlas_cols) * g.atlas_cell;
    out.color = ink.color;
    return out;
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let texel = min(vec2<u32>(in.texel), g.atlas_cell - 1u);
    let mask = textureLoad(atlas, in.slot + texel, 0).r;
    let behind = g.background.rgb * (1.0 - in.glow.a) + in.glow.rgb;
    return vec4<f32>(mix(behind, in.color, mask), 1.0);
}
