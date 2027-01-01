// What the lighting passes share: noise, the surface's own reflection, the lamps of a place and
// rays. The constants are in `Scene`, made from the Rust declarations.

#include "common.hlsli"
#include "surface.hlsli"
#include "cut.hlsli"

static const float PI = 3.14159265;

uint pcg(inout uint state)
{
    state = state * 747796405u + 2891336453u;
    uint word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

float rnd(inout uint state)
{
    return (pcg(state) >> 8) * (1.0 / 16777216.0);
}

uint seed_for(uint2 pixel, uint frame, uint salt)
{
    uint s = pixel.x * 1973u + pixel.y * 9277u + frame * 26699u + salt * 104729u;
    pcg(s);
    return s;
}

// An even spread of values over the screen that moves every frame, so that averaging over time
// comes to the true answer.
float2 spread(uint2 pixel, uint frame, uint k)
{
    float2 at = float2(pixel) + k * 5.588238;
    float n = float(frame % 64);
    return float2(frac(52.9829189 * frac(dot(at, float2(0.06711056, 0.00583715))) + n * 0.7548776662),
                  frac(52.9829189 * frac(dot(at.yx + 19.19, float2(0.06711056, 0.00583715))) + n * 0.5698402910));
}

float luminance(float3 c)
{
    return dot(c, float3(0.2126, 0.7152, 0.0722));
}

// A direction within `angle` of `axis`.
float3 in_cone(float3 axis, float angle, float2 xi)
{
    float3 t = normalize(cross(abs(axis.y) < 0.9 ? float3(0, 1, 0) : float3(1, 0, 0), axis));
    float3 b = cross(axis, t);
    float r = sqrt(xi.x) * angle, a = xi.y * 2 * PI;
    return normalize(axis + t * (cos(a) * r) + b * (sin(a) * r));
}

// GGX: the sheen a surface of this roughness sends from direction l toward v.
float3 glossy(float3 n, float3 v, float3 l, float rough, float3 f0)
{
    float3 h = normalize(v + l);
    float a = max(rough * rough, 0.025), a2 = a * a;
    float ndh = saturate(dot(n, h)), ndv = max(dot(n, v), 0.02), ndl = max(dot(n, l), 0.02), vdh = saturate(dot(v, h));
    float k = ndh * ndh * (a2 - 1) + 1;
    float d = a2 / (PI * k * k);
    float vis = 0.5 / (ndl * sqrt(ndv * ndv * (1 - a2) + a2) + ndv * sqrt(ndl * ndl * (1 - a2) + a2));
    return d * vis * (f0 + (1 - f0) * pow(1 - vdh, 5));
}

// Everything about a point that light falling on it needs.
struct Point
{
    float3 position, normal, view;
    float3 diffuse, f0;
    float rough;
};

// What comes back to the eye of light arriving from `toward`, `light` being what a white surface
// facing it would show.
float3 reflected(Point p, float3 toward, float3 light)
{
    float facing = dot(p.normal, toward);
    if (facing <= 0)
        return 0;
    float3 sheen = min(glossy(p.normal, p.view, toward, p.rough, p.f0) * PI, 16.0);
    return light * facing * (p.diffuse + sheen);
}

// How much of what a mirror would show a surface sends to the eye.
float3 mirror_strength(float3 n, float3 v, float rough, float3 albedo, float metal, bool water)
{
    float away = pow(1 - saturate(dot(n, v)), 5);
    if (water)
        return 0.02 + 0.98 * away;
    float3 f0 = lerp(0.04, albedo, metal);
    // A rough surface's reflection is as soft as the light from all round, and is left to that.
    return (f0 + (max(1 - rough, f0) - f0) * away) * saturate(1 - rough * 1.8);
}

// Which of the four pixels a half size one looked through in a frame: each in turn.
uint2 full_pixel(uint2 size, uint frame, uint2 half_at)
{
    static const uint2 TURN[4] = { uint2(0, 0), uint2(1, 1), uint2(1, 0), uint2(0, 1) };
    return min(half_at * 2 + TURN[frame & 3], size - 1);
}

uint2 cell_of(Scene s, StructuredBuffer<uint2> cells, float3 position)
{
    int2 at = int2(floor((position.xz - s.grid.xy) / s.grid.z));
    int dim = int(s.grid.w);
    if (any(at < 0) || any(at >= dim))
        return uint2(0, 0);
    return cells[at.y * dim + at.x];
}

// What a lamp sends to a point if nothing is in the way.
float3 lamp_light(LampRow lamp, float3 position, out float3 toward)
{
    float3 d = lamp.position - position;
    float d2 = max(dot(d, d), max(lamp.size * lamp.size, 0.01));
    toward = d / sqrt(max(dot(d, d), 1e-8));
    // Fades to nothing at its reach.
    float x = d2 / (lamp.reach * lamp.reach);
    float window = saturate(1 - x * x);
    // A lamp that shines all round has no aim and a bias of 1.
    float cone = saturate(dot(-toward, lamp.aim) + lamp.bias);
    return lamp.colour * (window * window * cone * cone / d2);
}

// Whether nothing is in the way for `far` m.
bool sees(RaytracingAccelerationStructure scene, float3 from, float3 direction, float far, uint mask)
{
    RayQuery<RAY_FLAG_ACCEPT_FIRST_HIT_AND_END_SEARCH | RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES> query;
    RayDesc ray;
    ray.Origin = from;
    ray.Direction = direction;
    ray.TMin = 0.001;
    ray.TMax = far;
    query.TraceRayInline(scene, RAY_FLAG_NONE, mask, ray);
    THROUGH_HOLES(query);
    return query.CommittedStatus() == COMMITTED_NOTHING;
}

static const uint MASK_ALL = 1;
static const uint MASK_LAMP = 2;
// What can be seen through, and nothing else: no other ray meets it.
static const uint MASK_CLEAR = 4;

// A little off the surface towards where light comes from, so a ray does not hit where it starts.
float3 lifted(float3 position, float3 normal, float distance)
{
    return position + normal * (0.004 + distance * 0.0006);
}
