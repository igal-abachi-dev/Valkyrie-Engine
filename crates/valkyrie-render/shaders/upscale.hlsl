// Temporal upscaling: each frame looks through a slightly different point of each pixel, and
// what has been seen is gathered into a picture of the size that is shown. Ported from the `taa`
// pass of spike 9.

#include "common.hlsli"

struct Constants
{
    uint frame;
    uint light;  // this frame's light, at the size it was worked out; alpha 1: shown as it is
    uint motion; // at that size, in its pixels
    uint before; // what had been gathered, at the size that is shown
    uint distance;     // how far each pixel of the light is
    uint old_distance; // and was, a frame ago
    uint into;
    uint has_before;
};
ConstantBuffer<Constants> c : register(b0);
SamplerState smooth_edge : register(s1);

// Bright lights would outweigh all their neighbours, so they are pressed together for the
// mixing and pulled apart again after.
float3 squash(float3 v)
{
    return v / (1 + dot(v, float3(0.2126, 0.7152, 0.0722)));
}

float3 unsquash(float3 v)
{
    return v / max(1 - dot(v, float3(0.2126, 0.7152, 0.0722)), 1e-4);
}

// Catmull-Rom, which keeps what is gathered sharp; `at` is in the pixels of `before`.
float3 past_at(Texture2D<float4> before, float2 at, int2 size)
{
    float2 from = at - 0.5, t = frac(from);
    int2 base = int2(floor(from));
    float2 w[4] = { t * (-0.5 + t * (1 - 0.5 * t)), 1 + t * t * (-2.5 + 1.5 * t), t * (0.5 + t * (2 - 1.5 * t)),
                    t * t * (-0.5 + 0.5 * t) };
    float3 sum = 0;
    float total = 0;
    for (int y = 0; y < 4; y++)
        for (int x = 0; x < 4; x++)
        {
            // The corners add next to nothing.
            if ((x == 0 || x == 3) && (y == 0 || y == 3))
                continue;
            int2 q = clamp(base + int2(x - 1, y - 1), int2(0, 0), size - 1);
            sum += squash(before[q].rgb) * w[x].x * w[y].y;
            total += w[x].x * w[y].y;
        }
    return max(sum / total, 0);
}

// Whether the surface at pixel `k` could be seen last frame around where it then was. Where it
// was hidden, what was gathered there belongs to what hid it. Any of the pixels around will do:
// at an edge they flip between near and far from frame to frame.
bool was_seen(Frame f, int2 k, float2 was, int2 size)
{
    Texture2D<float> distances = ResourceDescriptorHeap[c.distance];
    Texture2D<float> old_distances = ResourceDescriptorHeap[c.old_distance];
    float distance = distances[k];
    float expected = 0;
    if (distance > 0)
    {
        float3 position = f.view.eye.xyz + ray_through(f.view, k, uint2(size)) * distance;
        expected = dot(position - f.previous.eye.xyz, f.previous.forward.xyz);
    }
    for (int y = -1; y <= 1; y++)
        for (int x = -1; x <= 1; x++)
        {
            float old = old_distances[clamp(int2(was) + int2(x, y), int2(0, 0), size - 1)];
            if (distance > 0 ? abs(old - expected) < 0.03 * expected + 0.15 : old <= 0)
                return true;
        }
    return false;
}

[numthreads(8, 8, 1)]
void upscale(uint3 id : SV_DispatchThreadID)
{
    StructuredBuffer<Frame> frames = ResourceDescriptorHeap[c.frame];
    Frame f = frames[0];
    Texture2D<float4> light = ResourceDescriptorHeap[c.light];
    Texture2D<float2> motion = ResourceDescriptorHeap[c.motion];
    Texture2D<float4> before = ResourceDescriptorHeap[c.before];
    RWTexture2D<float4> into = ResourceDescriptorHeap[c.into];
    uint2 shown;
    into.GetDimensions(shown.x, shown.y);
    if (any(id.xy >= shown))
        return;
    float2 size = float2(f.width, f.height);
    float2 scale = float2(shown) / size;
    // How far this frame looked from the middles of its pixels.
    float2 jitter = float2(f.view.right.w, -f.view.up.w) * size * 0.5;

    // This pixel's middle, in pixels of the light, and the sample that landed nearest to it.
    float2 pos = (float2(id.xy) + 0.5) / scale;
    int2 last = int2(size) - 1;
    int2 k = clamp(int2(floor(pos - jitter)), int2(0, 0), last);
    float4 sample_now = light[k];
    float3 now = squash(sample_now.rgb), mean = 0, square = 0;
    for (int y = -1; y <= 1; y++)
        for (int x = -1; x <= 1; x++)
        {
            float3 v = squash(light[clamp(k + int2(x, y), int2(0, 0), last)].rgb);
            mean += v;
            square += v * v;
        }
    mean /= 9;
    float3 deviation = sqrt(max(square / 9 - mean * mean, 0));

    float2 sampled = float2(k) + 0.5 + jitter; // where on the screen that sample was taken
    float2 was = pos + motion[k] + jitter_moved(f);
    bool usable = c.has_before != 0 && all(was >= 0) && all(was < size) && was_seen(f, k, was, int2(size));
    bool larger = scale.x > 1.001;
    float3 result = now;
    if (usable)
    {
        // When upscaling, a sample counts for more the closer it landed to this pixel.
        float2 off = (sampled - pos) * scale;
        float blend = larger ? lerp(0.015, 0.2, exp(-2.5 * dot(off, off))) : 0.1;
        float wide = larger ? 1.5 : 1.25;
        float3 past = past_at(before, was * scale, int2(shown));
        past = clamp(past, mean - deviation * wide, mean + deviation * wide);
        result = lerp(past, now, blend);
    }
    else if (larger)
    {
        // Nothing gathered here yet: stretch this frame smoothly instead of showing blocks.
        result = squash(light.SampleLevel(smooth_edge, (pos - jitter) / size, 0).rgb);
    }
    into[id.xy] = float4(unsquash(result), sample_now.a);
}
