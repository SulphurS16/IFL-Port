#version 460
#extension GL_EXT_ray_query : require
#extension GL_EXT_samplerless_texture_functions : require
#extension GL_EXT_nonuniform_qualifier : require
// Whether the sun sees each point, by rays: in the place of the steps that look at a shadow map (2c44f560a1223418 nearer by, 7a54514d8792b142 far off). Each of
// them has one of the sun's three maps; what was drawn into it is what the rays meet, where it stands on the map. The map looks along the sun's light, so
// the way to the sun is its third axis. What has holes (leaves, fences) is on a map of its own, and is looked at there as the game does.
// The step's constants, how it goes over from one map to the next and how its share is added to the others' stay the game's.
layout(set = 0, binding = 0) uniform texture2D images[];
layout(set = 0, binding = 0) uniform utexture2D marks[];
layout(set = 0, binding = 2) uniform samplerShadow compares[];
layout(set = 1, binding = 9) uniform Record { uvec4 record[3]; };
layout(set = 1, binding = 10) uniform Light { vec4 light[6]; };
layout(set = 1, binding = 11) uniform Map {
    vec4 map[26];
    vec2 off;
};
layout(set = 1, binding = 12) uniform View { vec4 view[7]; };
layout(push_constant) uniform Way {
    uvec2 tree;
    uint rays;
    uint holes;
};
// (Of the step's own vertex program: the way from the camera through the point, over a fourth number.)
layout(location = 16) noperspective in vec4 base;
layout(location = 0) out vec4 result;

// How wide the sun is, as seen from here: the sine of half its angle (a little more than it has, so that edges are soft some metres from what throws them).
const float SUN = 0.008;
// Centimetres after which nothing is looked for.
const float LONGEST = 30000.0;

vec3 unfolded(vec2 t) {
    vec2 e = t * 2.0 - 1.0;
    vec3 n = vec3(e, 1.0 - abs(e.x) - abs(e.y));
    if (n.z < 0.0) n.xy = (1.0 - abs(e.yx)) * vec2(e.x >= 0.0 ? 1.0 : -1.0, e.y >= 0.0 ? 1.0 : -1.0);
    return normalize(n);
}

void main() {
    ivec2 p = ivec2(gl_FragCoord.xy);
    float z = texelFetch(images[record[1].y], p, 0).x;
    // How much of the light is this map's to say here, and how far it goes over into none.
    float share = clamp((z - map[13].x) * map[13].z, 0.0, 1.0) * clamp((z - map[13].y) * map[13].w, 0.0, 1.0);
    float ending = clamp(map[12].x * z + map[12].y, 0.0, 1.0);
    if (share <= 0.0) {
        result = vec4(0.0);
        return;
    }
    // The point, from the camera, in centimetres.
    vec4 w = view[6] * z + base;
    vec3 at = w.xyz / w.w;
    vec3 n = unfolded(texelFetch(images[record[1].w], p, 0).zw);
    // (What light shines through is lifted towards the light, whichever side of it is seen.)
    bool through = (texelFetch(marks[record[1].z], p, 0).x & 4u) != 0u;
    vec3 to_sun = normalize(vec3(map[8].z, map[9].z, map[10].z));
    float side = through ? sign(dot(to_sun, n)) : 1.0;
    float lit = 0.0;
    if (through || dot(to_sun, n) > 0.0) {
        vec3 from = at + n * (side * mix(off.x, off.y, clamp(map[12].z * z + map[12].w, 0.0, 1.0)));
        // Where that is on the map.
        vec3 u = vec3(map[8].x, map[9].x, map[10].x), v = vec3(map[8].y, map[9].y, map[10].y), far = vec3(map[8].z, map[9].z, map[10].z);
        vec3 on = vec3(dot(u, from) + map[11].x, dot(v, from) + map[11].y, dot(far, from) + map[11].z);
        vec3 start = vec3(2.0 * on.x - 1.0, 1.0 - 2.0 * on.y, on.z);
        vec3 t = normalize(cross(to_sun, abs(to_sun.z) < 0.9 ? vec3(0.0, 0.0, 1.0) : vec3(1.0, 0.0, 0.0))), b = cross(to_sun, t);
        float turn = 6.2831853 * fract(52.9829189 * fract(dot(vec2(p), vec2(0.06711056, 0.00583715))));
        // A few rays over the sun's disc; more where they don't agree, which is along a shadow's edge.
        uint free = 0u, sent = 0u, most = rays;
        for (uint i = 0u; i < most; i++) {
            float r = SUN * sqrt((float(i) + 0.5) / float(rays * 4u)), a = turn + 2.3999632 * float(i);
            if (i < rays) r = SUN * sqrt((float(i) + 0.5) / float(rays));
            vec3 way = normalize(to_sun + t * (r * cos(a)) + b * (r * sin(a)));
            rayQueryEXT q;
            rayQueryInitializeEXT(q, accelerationStructureEXT(tree), gl_RayFlagsOpaqueEXT | gl_RayFlagsTerminateOnFirstHitEXT, 0xFF, start, 0.0, vec3(2.0 * dot(u, way), -2.0 * dot(v, way), dot(far, way)), LONGEST);
            rayQueryProceedEXT(q);
            free += rayQueryGetIntersectionTypeEXT(q, true) == gl_RayQueryCommittedIntersectionNoneEXT ? 1u : 0u;
            sent++;
            if (i + 1u == rays && free != 0u && free != rays) most = rays * 4u;
        }
        lit = float(free) / float(sent);
        // Leaves and the like.
        if (holes != ~0u && lit > 0.0) {
            uint s = record[2].x & 0x7FFFFFFFu;
            vec2 step_ = vec2(map[25].y * 1.5);
            float sum = 0.0;
            for (int i = 0; i < 9; i++) {
                vec2 o = vec2(float(i % 3 - 1), float(i / 3 - 1)) * step_;
                sum += textureLod(sampler2DShadow(images[holes], compares[s]), vec3(on.xy + o, on.z), 0.0);
            }
            lit *= clamp(map[25].z * (sum / 9.0) + map[25].w, 0.0, 1.0);
        }
    }
    result = vec4(share * mix(lit, 1.0, ending));
}
