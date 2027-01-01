// What can be seen through: panes, and marks that let the road show. None of it is in the
// visibility buffer. Each pixel sends a ray as far as the surface it shows, and lays what the ray
// meets over the finished light, the farthest first.

#include "trace.hlsli"
#include "air.hlsli"

struct Constants
{
    uint frame;
    uint scene;
    uint distance;
    uint world;
    uint placed;
    uint vertices;
    uint indices;
    uint first;
    uint materials;
    uint dome;
    uint into;
};
ConstantBuffer<Constants> c : register(b0);

// Things met beyond these are not drawn.
static const uint MOST_LAYERS = 4;
// Only this many of a place's lamps, the strongest, are asked whether they can be seen.
static const uint ASKED = 4;

// The light of the place's lamps. The rest are taken to be hidden as far as the strongest are,
// so the rays do not grow with the lamps. No chance takes part: nothing smooths this pass over
// time, so it must not be noisy.
float3 lamps_at(Scene s, RaytracingAccelerationStructure world, float3 position, float3 from, float3 normal)
{
    StructuredBuffer<uint2> cells = ResourceDescriptorHeap[s.cells];
    StructuredBuffer<uint> listed = ResourceDescriptorHeap[s.cell_lamps];
    StructuredBuffer<LampRow> lamps = ResourceDescriptorHeap[s.lamps];
    uint2 cell = cell_of(s, cells, position);
    float3 all = 0;
    // The strongest so far, the strongest first.
    float3 light_of[ASKED];
    float weight_of[ASKED];
    uint number_of[ASKED];
    for (uint j = 0; j < ASKED; j++)
    {
        light_of[j] = 0;
        weight_of[j] = 0;
        number_of[j] = 0;
    }
    for (uint k = 0; k < cell.y; k++)
    {
        uint number = listed[cell.x + k];
        float3 to;
        float3 light = lamp_light(lamps[number], position, to) * saturate(dot(normal, to));
        float weight = luminance(light);
        if (weight <= 0)
            continue;
        all += light;
        for (uint j = 0; j < ASKED; j++)
            if (weight > weight_of[j])
            {
                // It takes this place, and what was here moves down.
                float3 moved = light_of[j];
                float less = weight_of[j];
                uint other = number_of[j];
                light_of[j] = light;
                weight_of[j] = weight;
                number_of[j] = number;
                light = moved;
                weight = less;
                number = other;
            }
    }
    float3 asked = 0, seen = 0;
    for (uint j = 0; j < ASKED && weight_of[j] > 0; j++)
    {
        float3 way = lamps[number_of[j]].position - from;
        float length_of = length(way);
        asked += light_of[j];
        if (sees(world, from, way / length_of, length_of - 0.02, MASK_LAMP))
            seen += light_of[j];
    }
    float share = luminance(seen) / max(luminance(asked), 1e-6);
    return seen + max(all - asked, 0) * share;
}

[numthreads(8, 8, 1)]
void see_through(uint3 id : SV_DispatchThreadID)
{
    StructuredBuffer<Frame> frames = ResourceDescriptorHeap[c.frame];
    Frame f = frames[0];
    if (id.x >= f.width || id.y >= f.height)
        return;
    StructuredBuffer<Scene> scenes = ResourceDescriptorHeap[c.scene];
    Scene s = scenes[0];
    holes = s.holes;
    Texture2D<float> distances = ResourceDescriptorHeap[c.distance];
    RaytracingAccelerationStructure world = ResourceDescriptorHeap[c.world];
    Texture2D<float4> dome = ResourceDescriptorHeap[c.dome];
    StructuredBuffer<Placed> placed = ResourceDescriptorHeap[c.placed];
    StructuredBuffer<Vertex> vertices = ResourceDescriptorHeap[c.vertices];
    StructuredBuffer<uint> indices = ResourceDescriptorHeap[c.indices];
    StructuredBuffer<uint2> first = ResourceDescriptorHeap[c.first];
    StructuredBuffer<MaterialRow> materials = ResourceDescriptorHeap[c.materials];
    RWTexture2D<float4> into = ResourceDescriptorHeap[c.into];

    float3 ray = ray_through(f.view, id.xy, uint2(f.width, f.height));
    float3 direction = normalize(ray);
    float2 uv = (id.xy + 0.5) / float2(f.width, f.height);
    float distance = distances[id.xy];
    float far = distance > 0 ? distance * length(ray) - 0.001 : 1e5;
    Hits h;
    h.world = c.world;
    h.placed = c.placed;
    h.vertices = c.vertices;
    h.indices = c.indices;
    h.first = c.first;
    h.materials = c.materials;
    h.dome = c.dome;
    uint rng = seed_for(id.xy, s.frame_index, 77);

    float3 light[MOST_LAYERS];
    float cover[MOST_LAYERS];
    uint met[MOST_LAYERS];
    uint count = 0;
    float from = 0.01;
    for (uint k = 0; k < 2 * MOST_LAYERS && count < MOST_LAYERS && from < far; k++)
    {
        RayQuery<RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES | RAY_FLAG_FORCE_OPAQUE> query;
        RayDesc path;
        path.Origin = f.view.eye.xyz;
        path.Direction = direction;
        path.TMin = from;
        path.TMax = far;
        query.TraceRayInline(world, RAY_FLAG_NONE, MASK_CLEAR, path);
        query.Proceed();
        if (query.CommittedStatus() == COMMITTED_NOTHING)
            break;
        float at = query.CommittedRayT();
        from = at + max(at * 1e-5, 2e-4);
        uint number = query.CommittedInstanceID();
        // The far side of a thing already met is not a layer of its own.
        bool again = false;
        for (uint j = 0; j < count; j++)
            again = again || met[j] == number;
        if (again)
            continue;
        Placed p = placed[number];
        MaterialRow m = materials[p.material];
        uint corner = first[number].x + query.CommittedPrimitiveIndex() * 3;
        Vertex a = vertices[indices[corner]], b = vertices[indices[corner + 1]], d = vertices[indices[corner + 2]];
        float3 flat_way = cross(b.position - a.position, d.position - a.position);
        float3 normal = normalize(mul(flat_way, (float3x3)query.CommittedWorldToObject3x4()));
        if (dot(normal, direction) > 0)
            normal = -normal;
        float alpha = m.opacity;
        if (m.feather != 0)
        {
            float across = query.CommittedObjectRayOrigin().x + query.CommittedObjectRayDirection().x * at;
            alpha *= 1 - smoothstep(0.15, 0.5, abs(across));
        }
        float3 albedo = m.colour;
        if (m.colour_map != 0xffffffff)
        {
            Texture2D<float4> map = ResourceDescriptorHeap[NonUniformResourceIndex(m.colour_map)];
            albedo *= map.SampleLevel(anywhere, 0.5, 16).rgb;
        }
        float3 point_hit = f.view.eye.xyz + direction * at;
        float3 lit = albedo;
        if (m.unlit == 0)
        {
            // By the sun where it reaches, by the lamps there, and by the sky, of which a roof
            // overhead leaves a fifth.
            float3 from_hit = lifted(point_hit, normal, at);
            float3 toward = normalize(s.sun_towards.xyz);
            float facing = dot(normal, toward);
            float open = sees(world, from_hit, float3(0, 1, 0), 500, MASK_ALL) ? 1.0 : 0.2;
            lit = albedo * sky_at(dome, float3(0, 1, 0)).rgb * (0.1 + 0.05 * normal.y) * open;
            if (facing > 0 && any(s.sun_colour.rgb > 0) && sees(world, from_hit, toward, 2000, MASK_ALL))
                lit += albedo * s.sun_colour.rgb * facing;
            lit += albedo * lamps_at(s, world, point_hit, from_hit, normal);
        }
        lit += m.glow;
        light[count] = through_air(f, s, dome, uv, ray, at / length(ray), lit, m.unlit == 0) * alpha;
        float3 strength = mirror_strength(normal, -direction, m.roughness, albedo, m.metal, false);
        if (max(strength.x, max(strength.y, strength.z)) > 0.02)
        {
            float away;
            float3 glowing;
            uint emitter;
            float3 shown = along(s, h, lifted(point_hit, normal, at), reflect(direction, normal), 500, rng, away,
                                 glowing, emitter);
            light[count] += (shown + glowing) * strength;
        }
        cover[count] = alpha;
        met[count] = number;
        count++;
    }
    if (count == 0)
        return;
    float4 behind = into[id.xy];
    for (uint j = count; j > 0; j--)
        behind.rgb = behind.rgb * (1 - cover[j - 1]) + light[j - 1];
    into[id.xy] = behind;
}
