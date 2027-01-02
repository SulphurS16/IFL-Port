// Flat particles: smoke, steam, dust, rain, sparks. All of a frame's are one draw over the lit picture, sorted from far to near, each a square with a picture on it. In the middle of an attack that is many times the
// whole screen, and this program runs for every point of it: 0.08 ms of a frame on a rooftop, 0.7 of 3.5 within the Neon Singularity on an RTX 4090 at 2560x1440, and ten times that on a small card (2026-12-31).
//
// It does what the game's own does (4d558e4cf617aa8c), step by step, and leaves out what that one only does because it was written for another machine and is translated word by word: corners taken apart and put
// together again by hand for forty numbers, the material read in six pieces with its limits checked each time, points that ask their neighbours at each fork whether anybody is left. What comes out is the same.
//
// Written by hand for another port of the author's, whose game has the very same two programs (`crates/gnm/programs/flat.frag`, 3627d8f, 2026-12-31). What differs is where the numbers come from: here they lie in the
// stage's record and its constants as the translator lays them out (`crates/shaders`), and `programs.rs`, `by_hand`, looks whether it does so before it takes this one.
#version 460
#extension GL_EXT_buffer_reference : require
#extension GL_EXT_buffer_reference_uvec2 : require
#extension GL_EXT_nonuniform_qualifier : require
#extension GL_EXT_shader_explicit_arithmetic_types_int64 : require
#extension GL_EXT_demote_to_helper_invocation : require

// (What the card's test of depth throws away is never worked out. Nothing is written there, so it comes to the same as testing behind it.)
layout(early_fragment_tests) in;
layout(set = 0, binding = 0) uniform texture2D flats[];
layout(set = 0, binding = 3) uniform texture2DArray layers[];
layout(set = 0, binding = 2) uniform sampler samplers[];
layout(set = 0, binding = 2) uniform samplerShadow compares[];
// The record: four words for the whole (the last picture there is the third), the materials (14), pictures (the sun's map 0, the sheets 8, what is there 9, the sheets 16 to 18), samplers (0, 8, 9).
layout(set = 1, binding = 9, std140) uniform Record { uvec4 rec[5]; };
// The eye (12), the sun (5), where its maps end (6).
layout(set = 1, binding = 10, std140) uniform Eye { vec4 view[3]; };
layout(set = 1, binding = 11, std140) uniform Sun { vec4 sun[7]; };
layout(set = 1, binding = 12, std140) uniform Ends { vec4 ends[13]; };
layout(buffer_reference, std430, buffer_reference_align = 4) readonly buffer Words { uint w[]; };

// (By the console's numbers of what a vertex program hands on.)
layout(location = 15) in vec4 on;              // where on the square, 0 to 1; how much it only adds; one through how far it fades out in front of things
layout(location = 16) noperspective in vec4 at; // where on the screen, its depth
layout(location = 17) in vec4 lit;             // its colour in the light, how thick it is
layout(location = 18) in vec4 own;             // its own light; how much of the sun it takes
layout(location = 19) in vec4 shade;           // where in the sun's map
layout(location = 20) in vec4 eye;             // which way it is seen
layout(location = 21) in vec4 cut;             // which part of its picture
layout(location = 22) flat in vec4 kind;       // its material, the layer (whole numbers)
layout(location = 23) in vec4 fog;             // the air between
layout(location = 24) in vec4 around;          // the light around it
layout(location = 0) out vec4 colour;

// (Endless numbers are kept out: a driver may take it that there are none, as NVIDIA's does for the RTX 50. The game's own way gets nought or one from them in the end, and so does this one.)
const float MOST = 1e30;
uint word(uint i) { return rec[i >> 2][i & 3u]; }
// (A picture that is to be read as light has its twin right behind it: a sampler's highest bit.)
uint picture(uint i, uint sampler0) { return min(word(i) + (sampler0 >> 31), rec[0].z); }

void main() {
    // Its material: how its edge goes out (2), over what depth it is cut (2), how bright what lies in front of things is, how it is bent (+0x1c), how the sun goes through (+0x20), which sheet (+0x2c).
    uint which = floatBitsToUint(kind.x);
    Words of = Words(packUint2x32(uvec2(rec[1].x, rec[1].y & 0xFFFFu)) + uint64_t((which < rec[1].z ? which : 0u) * (rec[1].y >> 16 & 0x3FFFu)));
    vec4 edge = min(uintBitsToFloat(uvec4(of.w[0], of.w[1], of.w[2], of.w[3])), vec4(MOST));
    vec2 uv = on.xy, p = 2.0 * uv - 1.0;
    float r2 = dot(p, p), r = sqrt(r2);
    float round = clamp(edge.x + r * edge.y, 0.0, 1.0);

    // How far in front of what is there: below -1 whole, up to 0 thinner and thinner, at 1 and beyond nothing.
    // (Nothing either beyond its round edge, a fifth of each square: known before anything else is read. The neighbours of a point that is seen go on beside it, unseen: how large
    // its picture is there is told from them.)
    float fade = 1.0;
    if (round > 0.0) {
        vec2 way = view[2].xy;
        float there = textureLod(sampler2D(flats[picture(10u, rec[4].x)], samplers[rec[4].x >> 12 & 4095u]), at.xy, 0.0).x;
        fade = (1.0 / (way.y * at.z + way.x) - 1.0 / (way.x + way.y * there)) * min(on.w, MOST);
    }
    float seen = fade >= 1.0 ? 0.0 : 1.0;
    // (All four go on as long as one is seen, the one across too: the level of the picture comes from the whole block. Without it a small spark was a fifth too bright.)
    float below = dFdyFine(seen);
    if (seen + abs(dFdxFine(seen)) + abs(below) + abs(dFdxFine(below)) == 0.0) discard;
    if (seen == 0.0) demote;
    vec3 more = uintBitsToFloat(uvec3(of.w[6], of.w[7], of.w[8]));
    uint sheet = of.w[11];

    if (abs(more.y) > 0.001) {
        float b = 1.0 - more.y;
        float far = max(b, 0.0) + max(-b, 0.0) * r2;
        uv = 0.5 * p * ((r2 - r2 * abs(b) + far * r) / max(r, 1e-9)) + 0.5;
    }
    uint first = sheet == 0u ? 11u : sheet == 1u ? 12u : sheet == 2u ? 9u : 13u;
    vec4 c = texture(sampler2DArray(layers[nonuniformEXT(picture(first, rec[3].z))], samplers[rec[3].z >> 12 & 4095u]), vec3(cut.xy + uv * cut.zw, roundEven(float(floatBitsToInt(kind.y)))));
    float a = c.w * (3.0 * round * round - 2.0 * round * round * round);
    if (a < 0.001) discard;

    float front = clamp(-fade, 0.0, 1.0);
    front *= front;
    float near = clamp(fade, -1.0, 1.0);
    bool lighted = lit.x + lit.y > -lit.z || on.z < 1.0;
    float alpha = lighted ? clamp((lit.w * a * front - edge.z) * edge.w, 0.0, 1.0) : lit.w;
    // What shines by itself does so a little way into things as well.
    float shines = more.x - 1.0, in_front = clamp(1.0 - near, 0.0, 1.0);
    float glow = clamp((lit.w * a * (front + clamp(shines, 0.0, 1.0) * (in_front * in_front - front)) - edge.z) * edge.w, 0.0, 1.0);
    // (Half of all points that come this far add nothing and hide nothing: known before the sun's map is asked.)
    if (!(glow > 0.0 || lighted && alpha > 0.0)) discard;
    vec3 light = lit.xyz;
    if (lighted && alpha > 0.0) {
        float turned = 0.5 - 0.5 * dot(sun[5].xyz, eye.xyz * inversesqrt(max(dot(eye.xyz, eye.xyz), 1e-20)));
        float through = clamp(more.z * (1.414 * turned * turned - 1.414) + 1.0, 0.0, 1.0);
        float beyond = clamp(ends[12].x * at.z + ends[12].y, 0.0, 1.0);
        vec3 m = shade.xyz * (1.0 / shade.w);
        float open = textureLod(sampler2DShadow(flats[picture(8u, rec[3].w)], compares[rec[3].w & 4095u]), m, 0.0);
        light *= c.xyz * (around.xyz + sun[6].xyz * (own.w * (open + beyond - beyond * open) * through));
    }
    float close = 1.0 - abs(near);
    vec3 sum = light * alpha + glow * own.xyz * c.xyz * (close * close * shines + 1.0);
    float whole = max(alpha, glow) * (1.0 - on.z);
    colour = vec4(mix(sum, fog.xyz * whole, fog.w), whole);
}
