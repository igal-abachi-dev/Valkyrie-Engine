// What a ray sent out by the bounce and mirror passes sees: the surface it hits, lit by the sun,
// by one of the lamps there and by some of the sky, or else the sky itself.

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
    uint first; // for each instance, where its mesh's triangles begin in `indices`
    uint materials;
    uint dome;
};

// The light that arrives at `from` along `direction`, and in `away` how far it came from.
float3 along(Scene s, Hits h, float3 from, float3 direction, float far, inout uint rng, out float away)
{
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
    StructuredBuffer<uint> first = ResourceDescriptorHeap[h.first];
    StructuredBuffer<MaterialRow> materials = ResourceDescriptorHeap[h.materials];
    Placed p = placed[number];
    MaterialRow m = materials[p.material];
    uint corner = first[number] + query.CommittedPrimitiveIndex() * 3;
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
    if (m.unlit != 0)
        return albedo + m.glow;
    float3 lit = m.glow;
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
