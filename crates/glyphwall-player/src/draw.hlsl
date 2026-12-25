cbuffer C : register(b0) {
    float4 view;    // width, height, seconds, -
    float4 mouse;   // x, y, spotlight, parallax
    float4 color;   // brightness, saturation, hue (radians), vignette
    float4 grade;   // contrast, warmth, grain, aberration
    float4 fx;      // flow, dust, glow, ripples
    float4 sky;     // rain, snow, fireflies, rays
    float4 cam;     // zoom, pan x, pan y, drift
    float4 extra;   // sweep, clock style, mirrored, -
    float4 tint;    // colour of the mouse effects
    float4 air;     // colour of dust, snow, fireflies and rays
    float4 rect;    // clock: x, y, width, height (width 0: hidden)
    float4 ink;     // clock colour
    float4 trect;   // text box
    float4 tink;    // text colour
    float4 ripple[4]; // x, y, age, alive
};
Texture2D photo : register(t0);
Texture2D face : register(t1);
Texture2D words : register(t2);
SamplerState smooth_ : register(s0);

struct V { float4 p : SV_Position; float2 uv : TEXCOORD; };

// Where to look in the photo, which may be shown mirrored.
float2 side(float2 p) { return extra.z > 0.5 ? float2(1 - p.x, p.y) : p; }

V vs(uint i : SV_VertexID) {
    V o;
    o.uv = float2((i << 1) & 2, i & 2);
    o.p = float4(o.uv * float2(2, -2) + float2(-1, 1), 0, 1);
    return o;
}

float hash(float2 p) {
    p = frac(p * float2(123.34, 456.21));
    p += dot(p, p + 45.32);
    return frac(p.x * p.y);
}

float noise(float2 p) {
    float2 i = floor(p), f = frac(p);
    f = f * f * (3 - 2 * f);
    return lerp(lerp(hash(i), hash(i + float2(1, 0)), f.x), lerp(hash(i + float2(0, 1)), hash(i + 1), f.x), f.y);
}

// Soft round specks drifting through cells; `speed` in cells a second.
float motes(float2 q, float cells, float2 speed, float seed, float share, float size) {
    float2 g = q * cells + view.z * speed;
    g.x += sin(view.z * 0.4 + floor(g.y) * 1.7) * 0.25;
    float2 id = floor(g);
    float h = hash(id + seed);
    if (h < 1 - share) return 0;
    float2 f = frac(g) - 0.5 - (float2(hash(id + seed + 3), hash(id + seed + 7)) - 0.5) * 0.6;
    float r = size * (0.5 + hash(id + seed + 11));
    float twinkle = 0.65 + 0.35 * sin(view.z * 1.7 + h * 60);
    return smoothstep(r, r * 0.2, length(f)) * twinkle;
}

float streaks(float2 q, float cells, float speed, float seed) {
    float2 g = float2((q.x + q.y * 0.18) * cells, q.y * cells / 9 - view.z * speed);
    float2 id = floor(g);
    g.y += hash(float2(id.x, seed)) * 7;
    id = floor(g);
    float2 f = frac(g);
    float h = hash(id + seed);
    float x = abs(f.x - 0.2 - 0.6 * hash(id + seed + 5));
    return step(0.55, h) * smoothstep(0.07, 0.0, x) * smoothstep(0, 0.6, f.y) * smoothstep(1, 0.85, f.y);
}

float over(Texture2D t, float4 box, float4 colour, float2 uv, inout float3 c) {
    if (box.z <= 0) return 0;
    float2 u = (uv - box.xy) / box.zw;
    if (any(u < -0.05) || any(u > 1.05)) return 0;
    // A soft shadow from a few taps keeps the letters readable on bright pictures.
    float2 px = float2(0.004, 0.012);
    float shadow = (t.SampleLevel(smooth_, u - px, 0).r + t.SampleLevel(smooth_, u - px * 2.2, 0).r
        + t.SampleLevel(smooth_, u - px * float2(-0.4, 1.8), 0).r) / 3;
    c *= 1 - 0.4 * shadow;
    c = lerp(c, colour.rgb, t.SampleLevel(smooth_, u, 0).r);
    return 0;
}

// The picture and the lean after the pointer, nothing else: what a plain video or picture needs.
float4 ps_plain(V v) : SV_Target {
    float2 p = (v.uv - 0.5) / (cam.x * (1 + 0.05 * mouse.w)) + 0.5 + (mouse.xy - 0.5) * 0.045 * mouse.w;
    return float4(photo.SampleLevel(smooth_, side(p), 0).rgb, 1);
}

float cover_at(float2 u) {
    return any(u < 0) || any(u > 1) ? 0 : face.SampleLevel(smooth_, u, 0).r;
}

// The clock with effects of its own: liquid glass, a neon tube or a sweep of light.
void clock(float2 uv, float2 p, float t, inout float3 c) {
    if (rect.z <= 0) return;
    float2 u = (uv - rect.xy) / rect.zw;
    if (any(u < -0.25) || any(u > 1.25)) return;
    float style = extra.y;
    // One hundredth of the box's height, in the box's own coordinates.
    float2 unit = rect.w * view.y * 0.01 / (rect.zw * view.xy);
    float m = cover_at(u);
    float shadow = (cover_at(u - unit * 2) + cover_at(u - unit * float2(0, 4)) + cover_at(u - unit * float2(-2, 3))) / 3;
    if (style < 0.5) {
        // The slope of a rounded drop of glass, taken near and a little further out.
        float2 slope = 0;
        float2 near_ = unit * 1.6, far = unit * 4;
        slope.x = cover_at(u + float2(near_.x, 0)) - cover_at(u - float2(near_.x, 0))
            + cover_at(u + float2(far.x, 0)) - cover_at(u - float2(far.x, 0));
        slope.y = cover_at(u + float2(0, near_.y)) - cover_at(u - float2(0, near_.y))
            + cover_at(u + float2(0, far.y)) - cover_at(u - float2(0, far.y));
        slope *= 0.5;
        c *= 1 - 0.28 * shadow * (1 - m);
        if (m <= 0) return;
        float2 bent = p - slope * rect.w * 0.3;
        float2 soft = 3.0 / view.xy;
        float3 behind = (photo.SampleLevel(smooth_, side(bent + soft), 0).rgb
            + photo.SampleLevel(smooth_, side(bent - soft), 0).rgb
            + photo.SampleLevel(smooth_, side(bent + soft * float2(1, -1)), 0).rgb
            + photo.SampleLevel(smooth_, side(bent - soft * float2(1, -1)), 0).rgb) * 0.25 * color.x;
        float3 glass = behind * 1.15 + ink.rgb * 0.38;
        float rim = saturate(length(slope) * 1.5);
        float lit = dot(slope / max(length(slope), 0.001), normalize(float2(0.6, 0.8)));
        glass += ink.rgb * rim * (0.18 + 0.75 * saturate(lit) + 0.3 * saturate(-lit));
        float at = frac(t / 6.0) * 2.8 - 0.7;
        float band = u.x + u.y * 0.35 - at;
        glass += exp(-band * band * 70) * 0.45;
        c = lerp(c, saturate(glass), m);
    } else if (style < 1.5) {
        float halo = 0;
        for (int i = 0; i < 16; i++) {
            float a = i * 0.3927;
            float2 way = float2(cos(a), sin(a)) * unit;
            halo += cover_at(u + way * 1.2) * 0.45 + cover_at(u + way * 2.6) * 0.35 + cover_at(u + way * 4.4) * 0.2;
        }
        float beat = 0.85 + 0.35 * sin(t * 2.2);
        c *= 1 - 0.2 * shadow * (1 - m);
        c += ink.rgb * saturate(halo / 8) * beat * (1 - m);
        c = lerp(c, lerp(ink.rgb, 1, 0.65), m);
    } else {
        c *= 1 - 0.4 * shadow * (1 - m);
        float at = frac(t / 4.0) * 2.6 - 0.6;
        float band = u.x + u.y * 0.4 - at;
        // Metal in the clock's colour: darker towards the foot, with a bright streak crossing.
        float3 metal = ink.rgb * (1.05 - 0.45 * u.y) + exp(-band * band * 45) * 0.8;
        c = lerp(c, saturate(metal), m);
    }
}

float4 ps(V v) : SV_Target {
    float2 wide = float2(view.x / view.y, 1);
    float2 uv = v.uv;
    float t = view.z;

    // The camera: zoom, a slow drift and the lean after the pointer.
    float zoom = cam.x * (1 + cam.w * 0.09 * (0.5 - 0.5 * cos(t * 0.13))) * (1 + 0.05 * mouse.w);
    float2 pan = cam.yz + cam.w * 0.5 * float2(sin(t * 0.071), sin(t * 0.053));
    float2 p = (uv - 0.5) / zoom + 0.5 + clamp(pan, -1, 1) * (1 - 1 / zoom) * 0.5
        + (mouse.xy - 0.5) * 0.045 * mouse.w;
    float lit = 0;
    for (int i = 0; i < 4; i++) {
        if (ripple[i].w > 0) {
            float2 d = (uv - ripple[i].xy) * wide;
            float r = length(d);
            float age = ripple[i].z;
            float off = (r - age * 0.55) * 22;
            float fade = saturate(1 - age / 1.8);
            float ring = exp(-off * off) * fade * fade * fx.w;
            p -= d / max(r, 0.001) * ring * off * 0.022 / wide;
            lit += ring;
        }
    }

    float2 split = (uv - 0.5) * grade.w * 0.012;
    float3 c = photo.Sample(smooth_, side(p)).rgb;
    if (grade.w > 0) {
        c.r = photo.Sample(smooth_, side(p + split)).r;
        c.b = photo.Sample(smooth_, side(p - split)).b;
    }

    float3 grey = 0.57735;
    float ca = cos(color.z), sa = sin(color.z);
    c = c * ca + cross(grey, c) * sa + grey * dot(grey, c) * (1 - ca);
    float l = dot(c, float3(0.299, 0.587, 0.114));
    c = lerp(l.xxx, c, color.y);
    c = (c - 0.5) * grade.x + 0.5;
    c *= color.x * (1 + grade.y * float3(0.14, 0.02, -0.16));

    float2 q = uv * wide;
    c += c * smoothstep(0.5, 1, l) * fx.z * (0.3 + 0.2 * sin(t * 1.3 + l * 6));

    if (fx.x > 0) {
        float a = dot(q, float2(0.94, -0.36));
        float wave = sin(a * 4.2 - t * 0.9) * 0.6 + sin(a * 9.0 - t * 1.6 + noise(q * 2) * 2) * 0.4;
        c *= 1 + wave * fx.x * 0.2;
    }
    if (extra.x > 0) {
        float at = frac(t / 7.0) * 3.2 - 0.8;
        float band = dot(q, float2(0.9, 0.44)) - at * wide.x;
        c += (0.12 + l * 0.5) * exp(-band * band * 60) * extra.x * 0.55;
    }
    if (sky.w > 0) {
        float2 d = q - float2(0.15, -0.25) * wide;
        float a = atan2(d.y, d.x);
        float beam = noise(float2(a * 14 + t * 0.12, 1)) * noise(float2(a * 31 - t * 0.2, 7));
        c += air.rgb * smoothstep(0.12, 0.7, beam) * exp(-length(d) * 1.1) * sky.w * 0.55;
    }

    if (fx.y > 0) {
        float far = motes(q, 34, float2(0.25, 0.12), 1, 0.12, 0.07);
        float near_ = motes(q, 14, float2(-0.18, 0.09), 17, 0.09, 0.08);
        c += air.rgb * (far * 0.45 + near_ * 0.7) * fx.y;
    }
    if (sky.y > 0) {
        float s = motes(q, 30, float2(0.1, -1.5), 31, 0.3, 0.09) * 0.5
            + motes(q, 17, float2(-0.05, -1.3), 47, 0.3, 0.12) * 0.75
            + motes(q, 8, float2(0.04, -0.9), 61, 0.18, 0.13);
        c = lerp(c, air.rgb, saturate(s * sky.y));
    }
    if (sky.x > 0) {
        float s = streaks(q, 70, 2.4, 3) * 0.3 + streaks(q, 44, 2.0, 13) * 0.45 + streaks(q, 26, 1.7, 29) * 0.55;
        c += float3(0.7, 0.8, 0.95) * s * sky.x;
    }
    if (sky.z > 0) {
        for (int k = 0; k < 2; k++) {
            float cells = k ? 9 : 5.5;
            float2 g = q * cells + float2(sin(t * 0.23 + k * 2), cos(t * 0.19 + k)) * 0.9 + k * 3.1;
            float2 id = floor(g);
            float h = hash(id + 71);
            if (h > 0.62) {
                float2 f = frac(g) - 0.5 - float2(sin(t * (0.5 + h) + h * 40), cos(t * (0.4 + h) + h * 23)) * 0.28;
                float r = length(f);
                float pulse = smoothstep(-0.2, 0.9, sin(t * (0.8 + h) + h * 90));
                c += air.rgb * (exp(-r * r * 900) + exp(-r * r * 60) * 0.35) * pulse * sky.z;
            }
        }
    }

    float2 m = (uv - mouse.xy) * wide;
    float near = exp(-dot(m, m) * 11) * mouse.z;
    c *= 1 + near * 0.5;
    c += tint.rgb * near * 0.06;
    c += tint.rgb * lit * 0.12;

    c *= 1 - color.w * smoothstep(0.25, 0.8, length(uv - 0.5));
    if (extra.y > 2.5) over(face, rect, ink, uv, c);
    else clock(uv, p, t, c);
    over(words, trect, tink, uv, c);
    // Grain for the film look; a trace of noise always, so smooth skies do not band.
    float n = hash(v.p.xy + frac(t * 13.7) * 289);
    c += (n - 0.5) * (1.0 / 255 + grade.z * 0.14);
    return float4(saturate(c), 1);
}
