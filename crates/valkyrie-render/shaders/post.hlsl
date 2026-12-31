// What a lens and an eye do to the light before it is shown: the eye settles on how bright the
// place is, bright things spill a glow around them, and what moves smears along its way.

#include "common.hlsli"

struct Constants
{
    uint source;
    uint into;
    uint other;  // the meter's sum, or the motion of each pixel
    uint amount; // bloom level count, blur length in thousandths, or a fixed exposure
    uint jump;   // the eye takes the new exposure at once
};
ConstantBuffer<Constants> c : register(b0);
SamplerState smooth_edge : register(s1);

float luminance(float3 v)
{
    return dot(v, float3(0.2126, 0.7152, 0.0722));
}

// The logarithms of the brightness at 64 by 36 places, added up in whole numbers.
[numthreads(8, 8, 1)]
void meter_sum(uint3 id : SV_DispatchThreadID)
{
    Texture2D<float4> light = ResourceDescriptorHeap[c.source];
    RWStructuredBuffer<int> sum = ResourceDescriptorHeap[c.other];
    if (any(id.xy >= uint2(64, 36)))
        return;
    uint2 size;
    light.GetDimensions(size.x, size.y);
    float4 at = light[uint2((float2(id.xy) + 0.5) / float2(64, 36) * size)];
    // What is shown as it is says nothing about how bright the place is.
    if (at.a > 0.5)
        return;
    InterlockedAdd(sum[0], int(clamp(log2(max(luminance(at.rgb), 1e-5)), -16, 16) * 1024));
    InterlockedAdd(sum[1], 1);
}

// The exposure moves a part of the way to what the sum calls for, and the sum is emptied.
[numthreads(1, 1, 1)]
void meter_adapt(uint3 id : SV_DispatchThreadID)
{
    RWStructuredBuffer<int> sum = ResourceDescriptorHeap[c.other];
    RWStructuredBuffer<float> exposure = ResourceDescriptorHeap[c.into];
    float mean = sum[1] > 0 ? exp2(float(sum[0]) / 1024 / float(sum[1])) : 0.25;
    sum[0] = 0;
    sum[1] = 0;
    // Only part of the way, so that night still looks like night; and within limits.
    float wanted = clamp(pow(0.25 / mean, 0.6), 0.45, 4.0);
    if (c.amount != 0)
        wanted = asfloat(c.amount);
    float before = exposure[0];
    // 99 parts in 100 of the way in a second, at 60 frames a second.
    exposure[0] = c.jump != 0 || !(before > 0) ? wanted : before * pow(wanted / before, 0.075);
}

float3 four(Texture2D<float4> source, float2 uv, float2 step_by)
{
    float3 sum = 0;
    sum += source.SampleLevel(smooth_edge, uv + float2(-step_by.x, -step_by.y), 0).rgb;
    sum += source.SampleLevel(smooth_edge, uv + float2(step_by.x, -step_by.y), 0).rgb;
    sum += source.SampleLevel(smooth_edge, uv + float2(-step_by.x, step_by.y), 0).rgb;
    sum += source.SampleLevel(smooth_edge, uv + float2(step_by.x, step_by.y), 0).rgb;
    return sum / 4;
}

// Half the size, smoothed.
[numthreads(8, 8, 1)]
void bloom_down(uint3 id : SV_DispatchThreadID)
{
    Texture2D<float4> source = ResourceDescriptorHeap[c.source];
    RWTexture2D<float4> into = ResourceDescriptorHeap[c.into];
    uint2 size, of;
    into.GetDimensions(size.x, size.y);
    source.GetDimensions(of.x, of.y);
    if (any(id.xy >= size))
        return;
    float2 uv = (float2(id.xy) + 0.5) / float2(size);
    float2 texel = 1 / float2(of);
    float3 sum = four(source, uv, texel) * 0.5 + four(source, uv, texel * 2) * 0.5;
    into[id.xy] = float4(sum, 1);
}

// Adds the smaller size below to this one.
[numthreads(8, 8, 1)]
void bloom_up(uint3 id : SV_DispatchThreadID)
{
    Texture2D<float4> source = ResourceDescriptorHeap[c.source];
    RWTexture2D<float4> into = ResourceDescriptorHeap[c.into];
    uint2 size, of;
    into.GetDimensions(size.x, size.y);
    source.GetDimensions(of.x, of.y);
    if (any(id.xy >= size))
        return;
    float2 uv = (float2(id.xy) + 0.5) / float2(size);
    into[id.xy] = float4(into[id.xy].rgb + four(source, uv, 0.75 / float2(of)), 1);
}

// Smears each pixel along the way its surface moved, as a shutter open for part of the frame
// would.
[numthreads(8, 8, 1)]
void motion_blur(uint3 id : SV_DispatchThreadID)
{
    Texture2D<float4> source = ResourceDescriptorHeap[c.source];
    Texture2D<float2> motion = ResourceDescriptorHeap[c.other];
    RWTexture2D<float4> into = ResourceDescriptorHeap[c.into];
    uint2 size;
    into.GetDimensions(size.x, size.y);
    if (any(id.xy >= size))
        return;
    float4 centre = source[id.xy];
    float2 way = motion[id.xy] * (c.amount / 1000.0);
    float length_of = length(way);
    // Long smears are no use and cost taps; drawn lines stay sharp.
    if (length_of < 0.75 || centre.a > 0.5)
    {
        into[id.xy] = centre;
        return;
    }
    way *= min(1, 48 / length_of);
    float3 sum = 0;
    float taps = 0;
    for (int k = -4; k <= 4; k++)
    {
        float2 at = float2(id.xy) + 0.5 + way * (k / 8.0);
        float4 seen = source.SampleLevel(smooth_edge, at / float2(size), 0);
        sum += seen.rgb;
        taps += 1;
    }
    into[id.xy] = float4(sum / taps, centre.a);
}
