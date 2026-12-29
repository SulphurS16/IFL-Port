#version 460
#extension GL_EXT_nonuniform_qualifier : require
#extension GL_EXT_samplerless_texture_functions : require
#extension GL_EXT_buffer_reference : require
#extension GL_EXT_buffer_reference_uvec2 : require
// A finished picture into the window: scaled (bicubic held within the nearest four pixels, or smooth), sharpened, through the
// game's gamma table, laid under what the port draws over it; as it is, or in an HDR display's terms with the picture's white at
// the paper white and the scene's brightest parts brought up.
layout(set = 0, binding = 0) uniform texture2D images[];
layout(set = 0, binding = 2) uniform sampler samplers[];
layout(buffer_reference, std430, buffer_reference_align = 4) readonly buffer Numbers { float n[]; };
layout(push_constant) uniform Constants {
    uvec2 size;       // of the picture
    uint picture;     // in the table, as is what follows
    uint smoothed;    // a sampler: linear, clamped
    uint over;        // what is drawn over the picture, with alpha
    uint before;      // the picture before the game's HUD and menus
    uvec2 gamma;      // where 1025 steps of red, green, blue lie
    uint flags;
    float sharpen;
    float paper;      // nits of the picture's white
    float ratio;      // the display's brightest over that
    float knee;       // light above this is brought up
    float power;      // the game's own brightness as a curve (in HDR 100 nits stay)
    float scale;      // the game's own HDR: so many times its light, at most so many nits
    float peak;
};
const uint BICUBIC = 1, GAMMA = 2, OVER = 4, PQ = 8, LINEAR = 16, BEFORE = 32, ONLY_MENUS = 64, CODED = 128, TELEVISION = 256;
layout(location = 0) in vec2 at;
layout(location = 0) out vec4 color;

vec3 texel(ivec2 p) {
    return texelFetch(images[picture], clamp(p, ivec2(0), ivec2(size) - 1), 0).rgb;
}
vec3 smoothly(vec2 uv) {
    return textureLod(sampler2D(images[picture], samplers[smoothed]), uv, 0.0).rgb;
}
vec3 bicubic(vec2 p) {
    vec2 f = fract(p - 0.5);
    ivec2 o = ivec2(floor(p - 0.5));
    vec2 w[4];
    w[0] = f * (-0.5 + f * (1.0 - 0.5 * f));
    w[1] = 1.0 + f * f * (-2.5 + 1.5 * f);
    w[2] = f * (0.5 + f * (2.0 - 1.5 * f));
    w[3] = f * f * (-0.5 + 0.5 * f);
    vec3 sum = vec3(0.0), lo = vec3(1e9), hi = vec3(-1e9);
    for (int y = 0; y < 4; y++) {
        for (int x = 0; x < 4; x++) {
            vec3 c = texel(o + ivec2(x - 1, y - 1));
            sum += c * w[x].x * w[y].y;
            if (x >= 1 && x <= 2 && y >= 1 && y <= 2) {
                lo = min(lo, c);
                hi = max(hi, c);
            }
        }
    }
    return clamp(sum, lo, hi);
}
const vec3 LUMA = vec3(0.2126, 0.7152, 0.0722);
// Away from the mean of the four neighbours, less where the contrast is high already, within the neighbourhood's range.
vec3 sharper(vec3 c, vec2 uv) {
    vec2 s = 1.0 / vec2(size);
    vec3 a = smoothly(uv - vec2(s.x, 0)), b = smoothly(uv + vec2(s.x, 0)), d = smoothly(uv - vec2(0, s.y)), e = smoothly(uv + vec2(0, s.y));
    vec3 lo = min(c, min(min(a, b), min(d, e))), hi = max(c, max(max(a, b), max(d, e)));
    float contrast = dot(hi, LUMA) - dot(lo, LUMA);
    return clamp(c + (c - (a + b + d + e) * 0.25) * sharpen * clamp(1.0 - 2.0 * contrast, 0.0, 1.0), lo, hi);
}
float curve(float v, uint channel) {
    float x = clamp(v, 0.0, 1.0) * 1024.0;
    uint i = min(uint(x), 1023u);
    Numbers table = Numbers(gamma);
    return mix(table.n[i * 3 + channel], table.n[i * 3 + 3 + channel], x - float(i));
}
// What the console's video output makes of a picture. The numbers it is given stand for light by the curve of computers' displays (sRGB), those it sends out by that of televisions (BT.709): darker, the
// more so the darker it is. (Held against recordings of a PS4 and a PS4 Pro at 16 levels, 2026-12-29: within half a step of 255.)
vec3 television(vec3 c) {
    c = clamp(c, 0.0, 1.0);
    vec3 l = mix(pow((c + 0.055) / 1.055, vec3(2.4)), c / 12.92, lessThanEqual(c, vec3(0.04045)));
    return mix(1.099 * pow(l, vec3(0.45)) - 0.099, 4.5 * l, lessThan(l, vec3(0.018)));
}
vec3 to_pq(vec3 nits) {
    const float m1 = 0.1593017578125, m2 = 78.84375, c1 = 0.8359375, c2 = 18.8515625, c3 = 18.6875;
    vec3 p = pow(clamp(nits / 10000.0, 0.0, 1.0), vec3(m1));
    return pow((c1 + c2 * p) / (1.0 + c3 * p), vec3(m2));
}
vec3 from_pq(vec3 v) {
    const float m1 = 0.1593017578125, m2 = 78.84375, c1 = 0.8359375, c2 = 18.8515625, c3 = 18.6875;
    vec3 p = pow(clamp(v, 0.0, 1.0), vec3(1.0 / m2));
    return 10000.0 * pow(max(p - c1, 0.0) / (c2 - c3 * p), vec3(1.0 / m1));
}
// The game's own HDR as bright as the player wants it. What would go beyond the display's brightest is brought below it, smoothly from half of that on.
vec3 brighter(vec3 nits) {
    float m = max(nits.r, max(nits.g, nits.b));
    if (m <= 0.0) return nits;
    float to = 100.0 * pow(m / 100.0, power) * scale, from = 0.5 * peak;
    if (to > from) to = from + (peak - from) * (1.0 - exp((from - to) / (peak - from)));
    return nits * (to / m);
}
void main() {
    vec2 p = at * vec2(size);
    vec3 c = (flags & BICUBIC) != 0 ? bicubic(p) : smoothly(at);
    if (sharpen > 0.0) c = sharper(c, at);
    // (The game's own HDR: in HDR10's terms already. As it is for a window that takes those, as light for one that takes that, and for any other display with
    // everything above the paper white cut off.)
    if ((flags & CODED) != 0) {
        bool asItIs = scale == 1.0 && power == 1.0;
        if ((flags & PQ) != 0 && asItIs) {
            color = vec4(c, 1.0);
            return;
        }
        vec3 nits = from_pq(c);
        if (!asItIs) nits = brighter(nits);
        if ((flags & PQ) != 0) {
            float noise = fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715)))) - 0.5;
            color = vec4(to_pq(nits) + noise / 1023.0, 1.0);
            return;
        }
        const mat3 NARROWER = mat3(1.6605, -0.1246, -0.0182, -0.5876, 1.1329, -0.1006, -0.0728, -0.0083, 1.1187);
        vec3 light = NARROWER * nits;
        color = vec4((flags & LINEAR) != 0 ? light / 80.0 : pow(clamp(light / paper, 0.0, 1.0), vec3(1.0 / 2.2)), 1.0);
        return;
    }
    bool dither = false;
    if ((flags & GAMMA) != 0) {
        c = vec3(curve(c.r, 0), curve(c.g, 1), curve(c.b, 2));
        dither = true;
    }
    if ((flags & TELEVISION) != 0) {
        c = television(c);
        dither = true;
    }
    // (The game's own brightness: on the console a curve of the video output.)
    if (power != 1.0) {
        c = pow(max(c, 0.0), vec3(power));
        dither = true;
    }
    // (Noise of one step of the display, so that the curve leaves no bands.)
    float noise = fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715)))) - 0.5;
    vec4 o = (flags & OVER) != 0 ? textureLod(sampler2D(images[over], samplers[smoothed]), at, 0.0) : vec4(0.0);
    o.rgb = (flags & (PQ | LINEAR)) == 0 ? o.rgb * o.a : pow(max(o.rgb, 0.0), vec3(2.2)) * o.a;
    if ((flags & (PQ | LINEAR)) == 0) {
        c = c * (1.0 - o.a) + o.rgb;
        color = vec4(c + (dither ? noise / 255.0 : 0.0), 1.0);
        return;
    }
    vec3 l = pow(max(c, 0.0), vec3(2.2));
    float menu = (flags & ONLY_MENUS) != 0 ? 1.0 : 0.0;
    if ((flags & BEFORE) != 0) {
        vec3 d = abs(texelFetch(images[picture], ivec2(p), 0).rgb - texelFetch(images[before], ivec2(p), 0).rgb);
        menu = max(d.r, max(d.g, d.b)) > 1.5 / 255.0 ? 1.0 : 0.0;
    }
    float y = dot(l, LUMA);
    if (y > knee) {
        float t = clamp((y - knee) / (1.0 - knee), 0.0, 1.0);
        float up = knee + (1.0 - knee) * (t + ((ratio - knee) / (1.0 - knee) - 1.0) * t * t * t);
        l *= mix(up / y, 1.0, menu);
    }
    l = l * (1.0 - o.a) + o.rgb;
    vec3 nits = l * paper;
    if ((flags & PQ) != 0) {
        const mat3 WIDER = mat3(0.6274, 0.0691, 0.0164, 0.3293, 0.9195, 0.0880, 0.0433, 0.0114, 0.8956);
        color = vec4(to_pq(WIDER * nits) + noise / 1023.0, 1.0);
    } else {
        color = vec4(nits / 80.0, 1.0);
    }
}
