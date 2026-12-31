// What a ray sent out by the bounce and mirror passes sees: the surface it hits, lit by the sun,
// by one of the lamps there and by some of the sky, or else the sky itself. And rays aimed straight
// at glowing things, which the others would mostly miss.

#include "light.hlsli"
#include "sky.hlsli"

SamplerState anywhere : register(s0);

// Where a hit's parts are found.
struct Hits
{
    uint world;
    uint placed;
    uint vertices;
    uint indices;
    uint first; // for each instance, where its mesh's triangles begin and its place in the glowing things
    uint materials;
    uint dome;
};

static const uint NOT_AIMED = 0xffffffff;

// The light that arrives at `from` along `direction`, and in `away` how far it came from. The
// glow of what is hit is apart, in `glowing`, with its place among the things aimed at.
float3 along(Scene s, Hits h, float3 from, float3 direction, float far, inout uint rng, out float away,
             out float3 glowing, out uint emitter)
{
    glowing = 0;
    emitter = NOT_AIMED;
    RaytracingAccelerationStructure world = ResourceDescriptorHeap[h.world];
    Texture2D<float4> dome = ResourceDescriptorHeap[h.dome];
    RayQuery<RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES | RAY_FLAG_FORCE_OPAQUE> query;
    RayDesc ray;
    ray.Origin = from;
    ray.Direction = direction;
    ray.TMin = 0.001;
    ray.TMax = far;
    query.TraceRayInline(world, RAY_FLAG_NONE, MASK_ALL, ray);
    query.Proceed();
    if (query.CommittedStatus() == COMMITTED_NOTHING)
    {
        away = far;
        return direction.y > 0 ? sky_at(dome, direction).rgb : haze_at(dome, direction) * 0.3;
    }
    away = query.CommittedRayT();
    uint number = query.CommittedInstanceID();
    StructuredBuffer<Placed> placed = ResourceDescriptorHeap[h.placed];
    StructuredBuffer<Vertex> vertices = ResourceDescriptorHeap[h.vertices];
    StructuredBuffer<uint> indices = ResourceDescriptorHeap[h.indices];
    StructuredBuffer<uint2> first = ResourceDescriptorHeap[h.first];
    StructuredBuffer<MaterialRow> materials = ResourceDescriptorHeap[h.materials];
    Placed p = placed[number];
    MaterialRow m = materials[p.material];
    emitter = first[number].y;
    uint corner = first[number].x + query.CommittedPrimitiveIndex() * 3;
    Vertex a = vertices[indices[corner]], b = vertices[indices[corner + 1]], c = vertices[indices[corner + 2]];
    float3 flat_way = cross(b.position - a.position, c.position - a.position);
    float3 normal = normalize(mul(flat_way, (float3x3)query.CommittedWorldToObject3x4()));
    if (dot(normal, direction) > 0)
        normal = -normal;
    float3 point_hit = from + direction * away;

    float3 albedo = m.colour;
    if (m.colour_map != 0xffffffff)
    {
        // The smallest size of the picture: its colour on the whole.
        Texture2D<float4> map = ResourceDescriptorHeap[NonUniformResourceIndex(m.colour_map)];
        albedo *= map.SampleLevel(anywhere, 0.5, 16).rgb;
    }
    glowing = m.glow;
    if (m.unlit != 0)
    {
        glowing += albedo;
        return 0;
    }
    float3 lit = 0;
    float3 lifted_hit = lifted(point_hit, normal, away);
    float3 toward = normalize(s.sun_towards.xyz);
    float facing = dot(normal, toward);
    if (facing > 0 && any(s.sun_colour.rgb > 0) && sees(world, lifted_hit, toward, 2000, MASK_ALL))
        lit += albedo * s.sun_colour.rgb * facing;

    StructuredBuffer<uint2> cells = ResourceDescriptorHeap[s.cells];
    StructuredBuffer<uint> listed = ResourceDescriptorHeap[s.cell_lamps];
    StructuredBuffer<LampRow> lamps = ResourceDescriptorHeap[s.lamps];
    uint2 cell = cell_of(s, cells, point_hit);
    if (cell.y > 0)
    {
        // One of a few of them, by how much each would give, is asked whether it can be seen.
        float total = 0, picked = 0;
        uint pick = 0;
        uint tries = min(cell.y, 8);
        for (uint k = 0; k < tries; k++)
        {
            uint number_of = listed[cell.x + (cell.y <= 8 ? k : min(uint(rnd(rng) * cell.y), cell.y - 1))];
            float3 to;
            float3 light = lamp_light(lamps[number_of], point_hit, to);
            float share = luminance(light) * saturate(dot(normal, to));
            total += share;
            if (share > 0 && rnd(rng) * total < share)
            {
                pick = number_of;
                picked = share;
            }
        }
        if (picked > 0)
        {
            LampRow lamp = lamps[pick];
            float3 to;
            float3 light = lamp_light(lamp, point_hit, to) * saturate(dot(normal, to));
            float3 way = lamp.position - lifted_hit;
            float length_of = length(way);
            if (sees(world, lifted_hit, way / length_of, length_of - 0.02, MASK_LAMP))
                lit += albedo * light * (total / picked * cell.y / tries);
        }
    }
    // Stands in for the light that bounces on from here.
    lit += albedo * sky_at(dome, float3(0, 1, 0)).rgb * (0.1 + 0.05 * normal.y);
    return lit;
}

// A glowing thing is its box. From `p` up to three of its faces are seen; each is picked as often
// as it takes up sight: its area by how squarely its middle faces p, given in `weight`.
float faces(EmitterRow e, float3 p, out float3x3 side, out float3 weight, out float3 toward)
{
    side = float3x3(e.side_x, e.side_y, e.side_z);
    float3 out_from = p - e.middle;
    weight = 0;
    toward = 1;
    for (uint i = 0; i < 3; i++)
    {
        float3 a = side[i];
        float height = dot(out_from, a), square = dot(a, a);
        toward[i] = height > 0 ? 1 : -1;
        if (abs(height) <= square)
            continue;
        float3 from_face = out_from - a * toward[i];
        float area = 4 * length(cross(side[(i + 1) % 3], side[(i + 2) % 3]));
        weight[i] = area * (abs(height) - square) / sqrt(square * max(dot(from_face, from_face), 1e-12));
    }
    return weight.x + weight.y + weight.z;
}

// How densely, by solid angle, rays aimed at a box go the way to the point of face `i` that is
// `far` m off along `direction`.
float density(float3x3 side, float3 weight, float total, uint i, float3 direction, float far)
{
    float area = 4 * length(cross(side[(i + 1) % 3], side[(i + 2) % 3]));
    float squarely = abs(dot(normalize(side[i]), direction));
    return squarely > 1e-4 ? far * far / squarely * (weight[i] / total) / area : 0;
}

// A way from `p` to a point of the box, by three numbers from 0 to 1. `pdf` 0: no way there.
float3 aim(EmitterRow e, float3 p, float3 pick, out float far, out float pdf)
{
    float3x3 side;
    float3 weight, toward;
    float total = faces(e, p, side, weight, toward);
    far = 0;
    pdf = 0;
    if (total <= 0)
        return float3(0, 1, 0);
    float at = pick.x * total;
    uint i = at < weight.x ? 0 : (at < weight.x + weight.y ? 1 : 2);
    if (weight[i] <= 0)
        return float3(0, 1, 0);
    float3 to = e.middle + side[i] * toward[i] + side[(i + 1) % 3] * (pick.y * 2 - 1)
                + side[(i + 2) % 3] * (pick.z * 2 - 1) - p;
    far = length(to);
    float3 direction = to / max(far, 1e-6);
    pdf = density(side, weight, total, i, direction, far);
    return direction;
}

// The same density for a way that hit the box by itself.
float aimed_at(EmitterRow e, float3 p, float3 direction)
{
    float3x3 side;
    float3 weight, toward;
    float total = faces(e, p, side, weight, toward);
    if (total <= 0)
        return 0;
    // Where the ray enters the box: the last of the three pairs of faces it comes between.
    float entry = 0;
    uint face = 3;
    for (uint i = 0; i < 3; i++)
    {
        float square = dot(side[i], side[i]);
        float at = dot(p - e.middle, side[i]) / square, way = dot(direction, side[i]) / square;
        if (abs(way) < 1e-12)
            continue;
        float t = (-sign(way) - at) / way;
        if (t > entry)
        {
            entry = t;
            face = i;
        }
    }
    if (face == 3 || weight[face] <= 0)
        return 0;
    return density(side, weight, total, face, direction, entry);
}

// Of a way that both an aimed ray and a ray by the cosine may go, how much the aimed one is to
// count; the other counts for the rest, so that nothing is added twice.
float aimed_share(float aimed, float cosine)
{
    float a = aimed * aimed, b = cosine * cosine;
    return a > 0 ? a / (a + b) : 0;
}

// The light of glowing things at `p`, by one ray aimed at one of them, in the measure of a ray by
// the cosine.
float3 glow_aimed(Scene s, Hits h, float3 p, float3 normal, float3 pick, inout uint rng)
{
    if (s.emitter_count == 0)
        return 0;
    StructuredBuffer<EmitterRow> emitters = ResourceDescriptorHeap[s.emitters];
    // One of a few of them, by how much each may give.
    float total = 0, picked = 0;
    uint chosen = 0;
    uint tries = min(s.emitter_count, 8);
    for (uint k = 0; k < tries; k++)
    {
        uint number = s.emitter_count <= 8 ? k : min(uint(rnd(rng) * s.emitter_count), s.emitter_count - 1);
        EmitterRow e = emitters[number];
        float3 to = e.middle - p;
        float square = max(dot(to, to), 1e-6);
        float reach = length(e.side_x) + length(e.side_y) + length(e.side_z);
        float area = length(cross(e.side_x, e.side_y)) + length(cross(e.side_y, e.side_z))
                     + length(cross(e.side_z, e.side_x));
        // Above nothing as long as any part of it may be over the surface's horizon.
        float above = saturate((dot(normal, to) + reach) / sqrt(square));
        float share = luminance(float3(e.red, e.green, e.blue)) * min(4 * area / square, 4 * PI) * above;
        total += share;
        if (share > 0 && rnd(rng) * total < share)
        {
            chosen = number;
            picked = share;
        }
    }
    if (picked <= 0)
        return 0;
    EmitterRow e = emitters[chosen];
    float far, pdf;
    float3 direction = aim(e, p, pick, far, pdf);
    float cosine = dot(normal, direction) / PI;
    if (pdf <= 0 || cosine <= 0)
        return 0;
    RaytracingAccelerationStructure world = ResourceDescriptorHeap[h.world];
    RayQuery<RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES | RAY_FLAG_FORCE_OPAQUE> query;
    RayDesc ray;
    ray.Origin = p;
    ray.Direction = direction;
    ray.TMin = 0.001;
    ray.TMax = far + 0.01;
    query.TraceRayInline(world, RAY_FLAG_NONE, MASK_ALL, ray);
    query.Proceed();
    // Counted only if the ray comes to the thing itself first: nothing stands between.
    if (query.CommittedStatus() == COMMITTED_NOTHING || query.CommittedInstanceID() != e.number)
        return 0;
    float chances = total / picked * s.emitter_count / tries;
    return float3(e.red, e.green, e.blue) * (cosine / pdf * aimed_share(pdf, cosine) * chances);
}
