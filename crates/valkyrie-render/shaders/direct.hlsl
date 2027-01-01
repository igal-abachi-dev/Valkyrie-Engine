// Sun and lamps with soft shadows. The light as if nothing were in the way is worked out in full
// and kept sharp; only the share that gets through is noisy, so only that is smoothed, over time
// and then over space.

#include "light.hlsli"

struct Constants
{
    uint frame;
    uint scene;
    uint distance; // how far along the view each pixel is, 0 for sky
    uint normal;
    uint colour;
    uint extra;
    // direct
    uint world; // what rays are traced through
    uint sun_light;
    uint lamp_light;
    uint raw; // the share that got through in this frame's rays: x of the sun, yzw of the lamps
    // the two smoothing passes
    uint motion;
    uint old_distance;
    uint old_normal;
    uint old_history;
    uint old_count;
    uint history; // the shares gathered over frames
    uint count;   // and of how many frames
    uint smooth;
};
ConstantBuffer<Constants> c : register(b0);

Frame frame_of()
{
    StructuredBuffer<Frame> frames = ResourceDescriptorHeap[c.frame];
    return frames[0];
}

Scene scene_of()
{
    StructuredBuffer<Scene> scenes = ResourceDescriptorHeap[c.scene];
    holes = scenes[0].holes;
    return scenes[0];
}

[numthreads(8, 8, 1)]
void direct(uint3 id : SV_DispatchThreadID)
{
    Frame f = frame_of();
    if (id.x >= f.width || id.y >= f.height)
        return;
    Scene s = scene_of();
    Texture2D<float> distances = ResourceDescriptorHeap[c.distance];
    RWTexture2D<float4> sun_out = ResourceDescriptorHeap[c.sun_light];
    RWTexture2D<float4> lamp_out = ResourceDescriptorHeap[c.lamp_light];
    RWTexture2D<float4> raw = ResourceDescriptorHeap[c.raw];
    float distance = distances[id.xy];
    Texture2D<float4> extras = ResourceDescriptorHeap[c.extra];
    float4 extra = extras[id.xy];
    if (distance <= 0 || extra.b > 0.5)
    {
        sun_out[id.xy] = 0;
        lamp_out[id.xy] = 0;
        raw[id.xy] = 1;
        return;
    }
    Texture2D<uint> normals = ResourceDescriptorHeap[c.normal];
    Texture2D<float4> colours = ResourceDescriptorHeap[c.colour];
    float4 colour = colours[id.xy];
    float3 albedo = colour.rgb * colour.rgb;

    Point p;
    float3 ray = ray_through(f.view, id.xy, uint2(f.width, f.height));
    p.position = f.view.eye.xyz + ray * distance;
    p.normal = unpack_normal(normals[id.xy]);
    p.view = -normalize(ray);
    p.diffuse = albedo * (1 - extra.r);
    p.f0 = lerp(0.04, albedo, extra.r);
    p.rough = colour.a;
    float3 from = lifted(p.position, p.normal, distance);
    RaytracingAccelerationStructure world = ResourceDescriptorHeap[c.world];

    float4 reached = 1;
    float3 toward = normalize(s.sun_towards.xyz);
    float3 sun = reflected(p, toward, s.sun_colour.rgb);
    if (any(sun > 0))
        reached.x = sees(world, from, in_cone(toward, s.sun_towards.w, spread(id.xy, s.frame_index, 0)), 2000, MASK_ALL);

    // Every lamp of the cell is added up as if unshadowed; one of them, picked by its share, is
    // then asked whether it can be seen.
    StructuredBuffer<uint2> cells = ResourceDescriptorHeap[s.cells];
    StructuredBuffer<uint> listed = ResourceDescriptorHeap[s.cell_lamps];
    StructuredBuffer<LampRow> lamps = ResourceDescriptorHeap[s.lamps];
    uint2 cell = cell_of(s, cells, p.position);
    float3 all = 0, picked = 0;
    float total = 0;
    uint pick = 0;
    uint rng = seed_for(id.xy, s.frame_index, 1);
    for (uint k = 0; k < cell.y; k++)
    {
        uint number = listed[cell.x + k];
        float3 to;
        float3 light = lamp_light(lamps[number], p.position, to);
        float3 back = reflected(p, to, light);
        float share = luminance(back);
        if (share <= 0)
            continue;
        all += back;
        total += share;
        if (rnd(rng) * total < share)
        {
            pick = number;
            picked = back;
        }
    }
    if (total > 0.002)
    {
        LampRow lamp = lamps[pick];
        float2 xi = spread(id.xy, s.frame_index, 2);
        float z = xi.x * 2 - 1, r = sqrt(max(1 - z * z, 0.0)), angle = xi.y * 2 * PI;
        float3 to = lamp.position + float3(cos(angle) * r, z, sin(angle) * r) * lamp.size - from;
        float far = length(to);
        // For each colour, what that one lamp stands for of what all of them would give: on
        // average the right share, also where lamps of different colours are shadowed apart.
        float3 stands_for = picked * (total / luminance(picked)) / max(all, 1e-6);
        reached.yzw = sees(world, from, to / far, far - 0.02, MASK_LAMP) ? stands_for : 0;
    }
    sun_out[id.xy] = float4(sun, 0);
    lamp_out[id.xy] = float4(all, 0);
    raw[id.xy] = reached;
}

// Where this pixel's surface was last frame, and whether what was there then is the same one.
bool was_there(Frame f, float3 position, float3 normal, int2 at, Texture2D<float> distances, Texture2D<uint> normals)
{
    if (any(at < 0) || at.x >= int(f.width) || at.y >= int(f.height))
        return false;
    float old = distances[at];
    float expected = dot(position - f.previous.eye.xyz, f.previous.forward.xyz);
    return old > 0 && abs(old - expected) < 0.02 * expected + 0.1 && dot(normal, unpack_normal(normals[at])) > 0.8;
}

[numthreads(8, 8, 1)]
void shadow_temporal(uint3 id : SV_DispatchThreadID)
{
    Frame f = frame_of();
    if (id.x >= f.width || id.y >= f.height)
        return;
    Scene s = scene_of();
    Texture2D<float4> raw = ResourceDescriptorHeap[c.raw];
    Texture2D<float> distances = ResourceDescriptorHeap[c.distance];
    RWTexture2D<float4> history = ResourceDescriptorHeap[c.history];
    RWTexture2D<float> counts = ResourceDescriptorHeap[c.count];
    float4 now = raw[id.xy];
    float count = 1;
    float distance = distances[id.xy];
    if (distance > 0 && s.has_history != 0)
    {
        Texture2D<float2> motion = ResourceDescriptorHeap[c.motion];
        Texture2D<float> old_distances = ResourceDescriptorHeap[c.old_distance];
        Texture2D<uint> normals = ResourceDescriptorHeap[c.normal];
        Texture2D<uint> old_normals = ResourceDescriptorHeap[c.old_normal];
        Texture2D<float4> old = ResourceDescriptorHeap[c.old_history];
        Texture2D<float> old_counts = ResourceDescriptorHeap[c.old_count];
        float3 position = f.view.eye.xyz + ray_through(f.view, id.xy, uint2(f.width, f.height)) * distance;
        float3 normal = unpack_normal(normals[id.xy]);
        // The four pixels around where it was, each only if it showed the same surface.
        float2 at = float2(id.xy) + motion[id.xy] + jitter_moved(f);
        int2 base = int2(floor(at));
        float2 t = at - base;
        float4 sum = 0;
        float weight = 0, of = 0;
        for (uint k = 0; k < 4; k++)
        {
            int2 q = base + int2(k & 1, k >> 1);
            float w = ((k & 1) != 0 ? t.x : 1 - t.x) * ((k >> 1) != 0 ? t.y : 1 - t.y);
            if (w <= 0 || !was_there(f, position, normal, q, old_distances, old_normals))
                continue;
            sum += old[q] * w;
            of += old_counts[q] * w;
            weight += w;
        }
        if (weight > 0.01)
        {
            // What was gathered must agree with what the rays see now, here and all around, or a
            // shadow would trail behind what throws it and hardly show while that moves. In the
            // soft edge of a shadow the rays disagree among themselves, which leaves it room.
            int2 last = int2(f.width, f.height) - 1;
            float4 mean = 0, square = 0;
            for (int y = -1; y <= 1; y++)
                for (int x = -1; x <= 1; x++)
                {
                    float4 v = raw[clamp(int2(id.xy) + int2(x, y) * 2, int2(0, 0), last)];
                    mean += v;
                    square += v * v;
                }
            mean /= 9;
            float4 room = sqrt(max(square / 9 - mean * mean, 0)) * 1.5 + 0.08;
            count = min(of / weight + 1, 24);
            now = lerp(clamp(sum / weight, mean - room, mean + room), now, 1 / count);
        }
    }
    history[id.xy] = now;
    counts[id.xy] = count;
}

[numthreads(8, 8, 1)]
void shadow_filter(uint3 id : SV_DispatchThreadID)
{
    Frame f = frame_of();
    if (id.x >= f.width || id.y >= f.height)
        return;
    Scene s = scene_of();
    Texture2D<float4> history = ResourceDescriptorHeap[c.history];
    Texture2D<float> distances = ResourceDescriptorHeap[c.distance];
    Texture2D<float> counts = ResourceDescriptorHeap[c.count];
    RWTexture2D<float4> smoothed = ResourceDescriptorHeap[c.smooth];
    float4 centre = history[id.xy];
    float count = counts[id.xy];
    float distance = distances[id.xy];
    int2 size = int2(f.width, f.height);
    // Where all around agree there is nothing to smooth.
    static const int2 RING[8] = { int2(-4, 0), int2(4, 0), int2(0, -4), int2(0, 4), int2(-2, -2), int2(2, -2), int2(-2, 2), int2(2, 2) };
    bool plain = true;
    for (uint k = 0; k < 8 && plain; k++)
        plain = all(abs(history[clamp(int2(id.xy) + RING[k], 0, size - 1)] - centre) < 0.02);
    float4 sum = centre;
    float weight = 1;
    if (!plain && distance > 0)
    {
        Texture2D<uint> normals = ResourceDescriptorHeap[c.normal];
        float3 position = f.view.eye.xyz + ray_through(f.view, id.xy, uint2(size)) * distance;
        float3 normal = unpack_normal(normals[id.xy]);
        // Wider while there is little history. A long one is near the truth by itself, and only
        // neighbours that agree with it are let in, so that the edges of shadows stay where they are.
        int step = count < 6 ? 3 : count < 16 ? 2 : 1;
        float trust = max(count - 4, 0) * 0.3;
        for (int y = -2; y <= 2; y++)
            for (int x = -2; x <= 2; x++)
            {
                // Turned a little each frame, so the gaps between taps average out.
                int2 q = int2(id.xy) + int2(x, y) * step + int2(s.frame_index & 1, (s.frame_index >> 1) & 1) * int2(x != 0, y != 0);
                if ((x == 0 && y == 0) || any(q < 0) || any(q >= size))
                    continue;
                float other = distances[q];
                if (other <= 0)
                    continue;
                float3 at = f.view.eye.xyz + ray_through(f.view, q, uint2(size)) * other;
                float w = exp(-(x * x + y * y) / 4.0) * pow(saturate(dot(normal, unpack_normal(normals[q]))), 32)
                          * exp(-abs(dot(at - position, normal)) / (0.004 * distance + 0.02));
                float4 other_share = history[q];
                w *= exp(-dot(abs(other_share - centre), float4(1, 0.3, 0.6, 0.1)) * trust);
                sum += other_share * w;
                weight += w;
            }
    }
    smoothed[id.xy] = sum / weight;
}
