// Turns the light into what a screen shows.

#include "common.hlsli"

struct Constants
{
    uint hdr;
    uint into;
};
ConstantBuffer<Constants> c : register(b0);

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
    RWTexture2D<unorm float4> into = ResourceDescriptorHeap[c.into];
    uint2 size;
    into.GetDimensions(size.x, size.y);
    if (any(id.xy >= size))
        return;
    float4 light = hdr[id.xy];
    // Alpha 1: shown as it is.
    float3 colour = light.a > 0.5 ? light.rgb : shoulder(light.rgb);
    into[id.xy] = float4(encode(colour), 1);
}
