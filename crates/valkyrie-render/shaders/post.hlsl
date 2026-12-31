// What a lens and an eye do to the light before it is shown: the eye settles on how bright the
// place is, bright things spill a glow around them, and what moves smears along its way.

#include "common.hlsli"

struct Constants
{
    uint source;
    uint into;
    uint other;  // the meter's sum, or the motion of each pixel
    uint amount; // bloom level count, blur length or strength in thousandths, or a fixed exposure
    uint jump;   // the eye takes the new exposure at once; or, for blur, how the two frames'
    uint more;   // jitters differ, across and down; or the distance in focus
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
    // The motion may be of a smaller picture, and then holds the jitter of both frames.
    uint2 of;
    motion.GetDimensions(of.x, of.y);
    float2 shift = float2(asfloat(c.jump), asfloat(c.more));
    float2 moved = motion[uint2((float2(id.xy) + 0.5) / float2(size) * float2(of))] + shift;
    float2 way = moved * (float2(size) / float2(of)) * (c.amount / 1000.0);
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

// The radius, in pixels, over which a point `depth` metres ahead is spread. 0 metres: nothing
// was hit, and the sky is as far as can be.
float spread_over(float depth, float focus, float most)
{
    return most * (depth <= 0 ? 1 : min(abs(depth - focus) / depth, 1));
}

// What is nearer or farther than the distance in focus is gathered from around it, over a spiral
// of points. A thing behind spreads no wider than the pixel it falls on is blurred itself, so a
// sharp thing keeps its outline; a thing in front spreads over what is behind it.
[numthreads(8, 8, 1)]
void focus_blur(uint3 id : SV_DispatchThreadID)
{
    Texture2D<float4> source = ResourceDescriptorHeap[c.source];
    Texture2D<float> distance = ResourceDescriptorHeap[c.other];
    RWTexture2D<float4> into = ResourceDescriptorHeap[c.into];
    uint2 size, of;
    into.GetDimensions(size.x, size.y);
    distance.GetDimensions(of.x, of.y);
    if (any(id.xy >= size))
        return;
    float4 centre = source[id.xy];
    // What is shown as it is, such as a drawn line, stays sharp.
    if (centre.a > 0.5)
    {
        into[id.xy] = centre;
        return;
    }
    // The strength is in thousandths; at full strength the widest spread is a 45th of the height.
    float focus = asfloat(c.jump), most = c.amount / 1000.0 * size.y / 45.0;
    float2 middle = float2(id.xy) + 0.5;
    float ahead = distance[uint2(middle / float2(size) * float2(of))];
    float mine = spread_over(ahead, focus, most);
    float3 sum = centre.rgb;
    float taps = 1;
    for (int k = 1; k <= 48; k++)
    {
        // The golden angle between one point and the next, spread evenly over the disc.
        float out_to = most * sqrt(k / 48.0), turn = k * 2.39996323;
        float2 at = clamp(middle + float2(cos(turn), sin(turn)) * out_to, 0.5, float2(size) - 0.5);
        float3 seen = source.SampleLevel(smooth_edge, at / float2(size), 0).rgb;
        float depth = distance[uint2(at / float2(size) * float2(of))];
        float theirs = spread_over(depth, focus, most);
        bool behind = depth <= 0 || (ahead > 0 && depth > ahead);
        if (behind)
            theirs = min(theirs, mine);
        sum += lerp(sum / taps, seen, smoothstep(out_to - 0.5, out_to + 0.5, theirs));
        taps += 1;
    }
    into[id.xy] = float4(sum / taps, centre.a);
}
