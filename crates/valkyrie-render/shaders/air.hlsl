// Lights the thick air. `air_light` gives every cell what it scatters towards the eye: the sky's
// share, the sun where it is not hidden, and one lamp of its place picked by how much it gives,
// each asked with a ray. The answers are blended over frames. `air_sum` then adds the cells up
// from the eye outwards.

#include "light.hlsli"
#include "sky.hlsli"
#include "air.hlsli"

// `air_light` is given the frame, the scene, what rays are cast at, last frame's cells and this
// frame's; `air_sum` the frame, the scene, this frame's cells and the sums.
struct Constants
{
    uint frame;
    uint scene;
    uint first;
    uint second;
    uint third;
    uint has_before; // for `air_light`
};
ConstantBuffer<Constants> c : register(b0);

float3 column_ray(View view, float2 uv)
{
    float2 at = uv * 2 - 1;
    return view.forward.xyz + at.x * view.right.xyz - at.y * view.up.xyz;
}

// Numbers from 0 to 1 that change smoothly from place to place.
float uneven(float3 p)
{
    float3 cell = floor(p), t = frac(p);
    t = t * t * (3 - 2 * t);
    float sum = 0;
    for (uint k = 0; k < 8; k++)
    {
        uint3 at = uint3(int3(cell) + int3(k & 1, (k >> 1) & 1, (k >> 2) & 1));
        uint mixed = at.x * 73856093u ^ at.y * 19349663u ^ at.z * 83492791u;
        float corner = rnd(mixed);
        float3 near = float3((k & 1) != 0 ? t.x : 1 - t.x, (k & 2) != 0 ? t.y : 1 - t.y, (k & 4) != 0 ? t.z : 1 - t.z);
        sum += corner * near.x * near.y * near.z;
    }
    return sum;
}

// Adds the fog volumes at `position` to the air there, `thick` and `tinted` being how thick it is
// and that times the share of each colour it scatters on.
void add_volumes(Scene s, float3 position, inout float thick, inout float3 tinted)
{
    StructuredBuffer<FogRow> volumes = ResourceDescriptorHeap[s.volumes];
    for (uint k = 0; k < s.volume_count; k++)
    {
        FogRow v = volumes[k];
        float3 d = position - v.centre.xyz;
        float3 local = float3(dot(d, v.across.xyz), dot(d, v.up.xyz), dot(d, v.along.xyz));
        float3 half_size = float3(v.across.w, v.up.w, v.along.w);
        float3 room = half_size - abs(local);
        // How far inside the edge, in m.
        float inside = v.shape.x > 0.5 ? (1 - length(local / half_size)) * min(half_size.x, min(half_size.y, half_size.z))
                                       : min(room.x, min(room.y, room.z));
        if (inside <= 0)
            continue;
        float amount = v.centre.w * saturate(inside / v.colour.w);
        if (v.shape.y > 0)
        {
            float3 drift = float3(s.seconds * 0.23, s.seconds * 0.05, s.seconds * 0.11);
            float lumps = uneven(local * 0.8 + drift + v.shape.z * 17.0) * 0.67 +
                          uneven(local * 2.1 - drift + v.shape.z * 29.0) * 0.33;
            amount *= max(1 + v.shape.y * (lumps * 4 - 2), 0.0);
        }
        thick += amount;
        tinted += amount * v.colour.rgb;
    }
}

// How much more goes on forwards than in every direction alike.
float forwards(float cos_angle, float g)
{
    return (1 - g * g) / pow(1 + g * g - 2 * g * cos_angle, 1.5);
}

// What last frame's cells held where `position` is, and false when it was not in them.
bool air_before(Frame f, StructuredBuffer<float4> cells, float3 position, out float4 held)
{
    held = 0;
    float3 q = position - f.previous.eye.xyz;
    float depth = dot(q, f.previous.forward.xyz) / dot(f.previous.forward.xyz, f.previous.forward.xyz);
    if (depth <= AIR_NEAR || depth >= AIR_FAR)
        return false;
    float2 uv = float2(dot(q, f.previous.right.xyz) / (depth * dot(f.previous.right.xyz, f.previous.right.xyz)),
                       -dot(q, f.previous.up.xyz) / (depth * dot(f.previous.up.xyz, f.previous.up.xyz)))
                    * 0.5 + 0.5;
    if (any(uv < 0) || any(uv > 1))
        return false;
    float3 at = float3(uv * AIR.xy, air_slice(depth)) - 0.5;
    at = clamp(at, 0, float3(AIR) - 1);
    uint3 base = uint3(at), next = min(base + 1, AIR - 1);
    float3 t = at - base;
    for (uint k = 0; k < 8; k++)
    {
        bool3 far = bool3(k & 1, k & 2, k & 4);
        uint3 cell = uint3(far.x ? next.x : base.x, far.y ? next.y : base.y, far.z ? next.z : base.z);
        held += cells[air_index(cell)] * (far.x ? t.x : 1 - t.x) * (far.y ? t.y : 1 - t.y) * (far.z ? t.z : 1 - t.z);
    }
    return true;
}

[numthreads(8, 8, 1)]
void air_light(uint3 id : SV_DispatchThreadID)
{
    if (any(id >= AIR))
        return;
    StructuredBuffer<Frame> frames = ResourceDescriptorHeap[c.frame];
    Frame f = frames[0];
    StructuredBuffer<Scene> scenes = ResourceDescriptorHeap[c.scene];
    Scene s = scenes[0];
    holes = s.holes;
    RaytracingAccelerationStructure world = ResourceDescriptorHeap[c.first];
    StructuredBuffer<float4> before = ResourceDescriptorHeap[c.second];
    RWStructuredBuffer<float4> now = ResourceDescriptorHeap[c.third];
    Texture2D<float4> dome = ResourceDescriptorHeap[s.dome];

    // A place in the cell that moves every frame, so that the blend sees all of it.
    float3 jitter = float3(spread(id.xy, s.frame_index, 3 + id.z), spread(id.xy, s.frame_index, 67 + id.z).x);
    float3 ray = column_ray(f.view, (id.xy + jitter.xy) / AIR.xy);
    float3 position = f.view.eye.xyz + ray * air_depth(id.z + jitter.z);
    float3 direction = normalize(ray);
    float height = max(s.eye_world.y + position.y - f.view.eye.y, 0);
    float thick = s.fog * exp(-height / 300);

    // What the air scatters here of the sky and the sun together is what the haze shows far off;
    // half of it is the sun's, and goes where something hides the sun.
    float3 sun = normalize(s.sun_towards.xyz);
    bool lit = sees(world, position, in_cone(sun, s.sun_towards.w, spread(id.xy, s.frame_index, 131 + id.z)), 2000, MASK_ALL);
    float3 source = haze_at(dome, direction) * (lit ? 1.0 : 0.5);

    StructuredBuffer<uint2> cells = ResourceDescriptorHeap[s.cells];
    StructuredBuffer<uint> listed = ResourceDescriptorHeap[s.cell_lamps];
    StructuredBuffer<LampRow> lamps = ResourceDescriptorHeap[s.lamps];
    uint2 cell = cell_of(s, cells, position);
    float3 all = 0, picked = 0;
    float total = 0;
    uint pick = 0;
    uint rng = seed_for(id.xy, s.frame_index, 211 + id.z);
    for (uint k = 0; k < cell.y; k++)
    {
        uint number = listed[cell.x + k];
        float3 to;
        float3 light = lamp_light(lamps[number], position, to) * forwards(dot(to, direction), 0.4);
        float share = luminance(light);
        if (share <= 0)
            continue;
        all += light;
        total += share;
        if (rnd(rng) * total < share)
        {
            pick = number;
            picked = light;
        }
    }
    if (total > 0.0005)
    {
        LampRow lamp = lamps[pick];
        float2 xi = spread(id.xy, s.frame_index, 307 + id.z);
        float z = xi.x * 2 - 1, r = sqrt(max(1 - z * z, 0.0)), angle = xi.y * 2 * PI;
        float3 to = lamp.position + float3(cos(angle) * r, z, sin(angle) * r) * lamp.size - position;
        float far = length(to);
        // For each colour, what that one lamp stands for of what all of them would give.
        float3 stands_for = picked * (total / luminance(picked)) / max(all, 1e-6);
        if (sees(world, position, to / far, far - 0.02, MASK_LAMP))
            source += 0.25 * all * stands_for;
    }

    float3 tinted = thick;
    add_volumes(s, position, thick, tinted);
    // Kept as what a metre of the air sends on (rgb) and how much it stops (a), so that mixing
    // places and frames counts thick air for more than thin, and empty air for nothing.
    float4 value = float4(source * tinted, thick);
    float4 held;
    if (c.has_before != 0 && air_before(f, before, position, held))
        value = lerp(held, value, 0.12);
    now[air_index(id)] = value;
}

[numthreads(8, 8, 1)]
void air_sum(uint3 id : SV_DispatchThreadID)
{
    if (any(id.xy >= AIR.xy))
        return;
    StructuredBuffer<Frame> frames = ResourceDescriptorHeap[c.frame];
    Frame f = frames[0];
    StructuredBuffer<float4> cells = ResourceDescriptorHeap[c.first];
    RWStructuredBuffer<float4> sums = ResourceDescriptorHeap[c.second];
    float stretch = length(column_ray(f.view, (id.xy + 0.5) / AIR.xy));
    float3 light = 0;
    float through = 1, from = 0;
    for (uint k = 0; k < AIR.z; k++)
    {
        float to = air_depth(k + 1);
        float4 cell = cells[air_index(uint3(id.xy, k))];
        float share = exp(-cell.a * (to - from) * stretch);
        light += through * (cell.rgb / max(cell.a, 1e-6)) * (1 - share);
        through *= share;
        from = to;
        sums[air_index(uint3(id.xy, k))] = float4(light, through);
    }
}
