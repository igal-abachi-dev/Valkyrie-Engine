// Turns the light into what a screen shows: the glow around bright things, the eye's exposure,
// and the screen's curve.

#include "common.hlsli"

struct Constants
{
    uint hdr;
    uint bloom;
    uint exposure;
    uint bloom_share; // thousandths
    uint into;
};
ConstantBuffer<Constants> c : register(b0);
SamplerState smooth_edge : register(s1);

float3 encode(float3 linear_colour)
{
    float3 v = saturate(linear_colour);
    return select(v <= 0.0031308, v * 12.92, 1.055 * pow(v, 1.0 / 2.4) - 0.055);
}

// As it is up to four fifths of white, then bending over towards white: what a material says is
// what is seen, and what is brighter than white still shows its shape.
float3 shoulder(float3 v)
{
    return select(v <= 0.8, v, 0.8 + 0.2 * (1 - exp(-(v - 0.8) / 0.2)));
}

[numthreads(8, 8, 1)]
void tone(uint3 id : SV_DispatchThreadID)
{
    Texture2D<float4> hdr = ResourceDescriptorHeap[c.hdr];
    Texture2D<float4> bloom = ResourceDescriptorHeap[c.bloom];
    StructuredBuffer<float> exposure = ResourceDescriptorHeap[c.exposure];
    RWTexture2D<unorm float4> into = ResourceDescriptorHeap[c.into];
    uint2 size;
    into.GetDimensions(size.x, size.y);
    if (any(id.xy >= size))
        return;
    float4 light = hdr[id.xy];
    float3 colour = light.rgb;
    // Alpha 1: shown as it is.
    if (light.a <= 0.5)
    {
        float3 spilled = bloom.SampleLevel(smooth_edge, (float2(id.xy) + 0.5) / float2(size), 0).rgb / 5;
        colour = shoulder(lerp(colour, spilled, c.bloom_share / 1000.0) * exposure[0]);
    }
    into[id.xy] = float4(encode(colour), 1);
}
